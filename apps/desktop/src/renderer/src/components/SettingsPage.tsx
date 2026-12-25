import { setIncludeAdultMods, useIncludeAdultMods } from '../nexusAdultContent'
import { ScrollArea } from './ScrollArea'
import { useState, useEffect, useMemo, useRef, type ReactNode } from 'react'
import { error as logError } from '@tauri-apps/plugin-log'
import { SettingsSection as Section } from './SettingsSection'
import NexusIcon from '../../../../assets/icons/nexusmods.svg?react'
import { useNexusSignIn } from '../hooks/useNexusSignIn'
import { NexusSignInStatus } from './NexusSignInStatus'
import { NexusAccountSummary } from './NexusAccountSummary'
import { TITLE_ROW_MIN_H } from './pageHeader'
import { Button } from './ui/Button'
import {
    FolderOpen,
    RefreshCw,
    ScrollText,
    Gamepad2,
    AppWindow,
    Wrench,
    Heart,
    Globe,
    Info,
    TriangleAlert,
} from 'lucide-react'
import type { LucideIcon } from 'lucide-react'
import { siGithub, siDiscord, siX, siBluesky, siInstagram } from 'simple-icons'
import { t, getLocale, setLocale } from '../i18n'
import { LOCALE_IDS, localeLabel, type LocaleId } from '../locales'
import { ACCENT_COLORS, setAccentColor, useAccentColor, type AccentColor } from '../accentColor'
import { Select } from './Select'
import { CornerRadiusSetting } from './CornerRadiusSetting'
import { Dialog, DialogHeader } from './Dialog'
import { Toggle } from './Toggle'
import { TelemetryConsentDialog } from './TelemetryConsentDialog'
import { TranslationStatusDialog } from './TranslationStatusDialog'
import { InstallNightlyDialog } from './InstallNightlyDialog'
import { Tooltip } from './Tooltip'
import { SkeletonBar } from './Skeleton'
import { StorageSettings } from './StorageSettings'
import { SisrSettings } from './SisrSettings'
import { api, type UpdateChannel } from '../api'
import { isNightlyBuild } from '../appVersion'

const iconClass = 'w-3.5 h-3.5 shrink-0 fill-current'

const APP_VERSION = import.meta.env.DEV ? 'v-dev' : `v${import.meta.env.VITE_APP_VERSION}`

const GITHUB_URL = 'https://github.com/modrexio/modrex'
const SPONSOR_URL = 'https://github.com/sponsors/modrexio'
const DISCORD_URL = 'https://modrex.net/discord'
const X_URL = 'https://x.com/modrexio'
const BLUESKY_URL = 'https://bsky.app/profile/modrex.net'
const INSTAGRAM_URL = 'https://www.instagram.com/modrexio/'
const WEBSITE_URL = 'https://modrex.net/'

type SettingsTab = 'game' | 'application' | 'advanced' | 'about'

const GAME_TAB_KEY = 'modrex:settings-tab'
const GLOBAL_TAB_KEY = 'modrex:settings-tab:global'

// For navigation into a specific tab from outside the page: the page re-reads
// the saved tab on every activation, so writing before switching views lands there.
export function saveSettingsTab(tab: SettingsTab) {
    localStorage.setItem(GAME_TAB_KEY, tab)
}

function readSavedTab(hasGameSettings: boolean): SettingsTab {
    const saved = localStorage.getItem(hasGameSettings ? GAME_TAB_KEY : GLOBAL_TAB_KEY)
    if (!hasGameSettings) {
        return saved === 'application' || saved === 'advanced' || saved === 'about'
            ? saved
            : 'application'
    }
    return saved === 'game' || saved === 'application' || saved === 'advanced' || saved === 'about'
        ? saved
        : 'game'
}

export interface AppSettingsProps {
    isActive: boolean
    analyticsConsent: boolean
    onAnalyticsConsent: (enabled: boolean) => void
    discordPresenceEnabled: boolean
    onDiscordPresenceEnabled: (enabled: boolean) => void
    appUpdatesSupported: boolean | undefined | null
    updateChannel: UpdateChannel | undefined | null
    onUpdateChannel: (channel: UpdateChannel) => Promise<void>
}

export function SettingsPage({
    isActive,
    analyticsConsent,
    onAnalyticsConsent,
    discordPresenceEnabled,
    onDiscordPresenceEnabled,
    appUpdatesSupported,
    updateChannel,
    onUpdateChannel,
    game,
}: AppSettingsProps & {
    game?: {
        name: string
        content: ReactNode
        folders: ReactNode
        advanced?: (openGameSettings: () => void, isActive: boolean) => ReactNode
    }
}) {
    const [checkState, setCheckState] = useState<'idle' | 'checking' | 'upToDate' | 'failed'>(
        'idle'
    )
    const [channelError, setChannelError] = useState<string | null>(null)
    const hasGameSettings = game !== undefined
    const [showAnalyticsDetails, setShowAnalyticsDetails] = useState(false)
    const [showInstallNightly, setShowInstallNightly] = useState(false)
    const [showTranslationStatus, setShowTranslationStatus] = useState(false)
    const translationStatusTrigger = useRef<HTMLButtonElement>(null)
    const [activeTab, setActiveTabState] = useState<SettingsTab>(() =>
        readSavedTab(hasGameSettings)
    )
    const includeAdult = useIncludeAdultMods()
    const [nexusSignedIn, setNexusSignedIn] = useState<boolean | string | null>(null)
    // Signed out because the session lapsed rather than because the user asked, which
    // needs saying: the sign-in button alone gives no hint that anything was lost.
    const [nexusSessionExpired, setNexusSessionExpired] = useState(false)
    const {
        status: nexusSignInStatus,
        error: nexusSignInError,
        signIn: handleNexusSignIn,
    } = useNexusSignIn()
    const [secretStoreAvailable, setSecretStoreAvailable] = useState<boolean | null>(null)
    const [confirmNexusSignOut, setConfirmNexusSignOut] = useState(false)
    const [nexusSignOutError, setNexusSignOutError] = useState<string | null>(null)
    const accentColor = useAccentColor()
    const accentColorOptions = useMemo(
        () =>
            (Object.keys(ACCENT_COLORS) as AccentColor[]).map((color) => ({
                value: color,
                label: t(`settings.accentColor.${color}`),
                icon: (
                    <span
                        className="w-2.5 h-2.5 rounded-full shrink-0"
                        style={{ backgroundColor: ACCENT_COLORS[color].swatch }}
                    />
                ),
            })),
        []
    )

    const languageOptions = useMemo(
        () => LOCALE_IDS.map((id) => ({ value: id, label: localeLabel(id) })),
        []
    )

    const navItems: { id: SettingsTab; label: string; icon: LucideIcon }[] = useMemo(
        () => [
            { id: 'game', label: t('settings.nav.game'), icon: Gamepad2 },
            { id: 'application', label: t('settings.nav.application'), icon: AppWindow },
            { id: 'advanced', label: t('settings.nav.advanced'), icon: Wrench },
            { id: 'about', label: t('settings.nav.about'), icon: Info },
        ],
        []
    )

    // Re-read on activation, not just mount: the page stays mounted as a hidden
    // pane, and other pages can request a tab via saveSettingsTab before navigating.
    useEffect(() => {
        if (isActive) setActiveTabState(readSavedTab(hasGameSettings))
    }, [isActive, hasGameSettings])

    function setActiveTab(tab: SettingsTab) {
        setActiveTabState(tab)
        localStorage.setItem(hasGameSettings ? GAME_TAB_KEY : GLOBAL_TAB_KEY, tab)
    }

    useEffect(() => {
        let cancelled = false
        api.isNexusSignedIn().then(
            (signedIn) => {
                if (!cancelled) setNexusSignedIn((current) => current ?? signedIn)
            },
            (error) => {
                if (!cancelled) setNexusSignedIn((current) => current ?? String(error))
            }
        )
        // Not tied to sign-in state: this reflects a static OS fact, checked once
        // per session, so the warning below is accurate even for an existing session.
        void api.secretStoreAvailable().then((available) => {
            if (!cancelled) setSecretStoreAvailable(available)
        })
        const offSignedIn = api.onNexusOAuthSignedIn(() => {
            setNexusSignedIn(true)
            setNexusSessionExpired(false)
            setNexusSignOutError(null)
        })
        // A sign-out says so before it finishes revoking, and a new sign-in can land in
        // that wait, so the section follows the events rather than the sign-out call.
        const offSignedOut = api.onNexusSignedOut(() => {
            setNexusSignedIn(false)
            setNexusSessionExpired(false)
        })
        // The backend already cleared the stored sign-in, so this section has to follow it
        // down rather than keep offering a Sign out button for credentials that are gone.
        const offExpired = api.onNexusSessionExpired(() => {
            setNexusSignedIn(false)
            setNexusSessionExpired(true)
            setNexusSignOutError(null)
        })
        return () => {
            cancelled = true
            offSignedIn()
            offSignedOut()
            offExpired()
        }
    }, [])

    async function handleCheckForUpdates() {
        setCheckState('checking')
        try {
            const version = await api.checkForUpdates()
            if (version) {
                setCheckState('idle')
                return
            }
            setCheckState('upToDate')
            setTimeout(() => setCheckState('idle'), 3000)
        } catch (error) {
            void logError('Update check failed: ' + String(error))
            setCheckState('failed')
        }
    }

    async function handleChannelChange(channel: UpdateChannel) {
        if (channel === 'nightly' && !isNightlyBuild) {
            setShowInstallNightly(true)
            return
        }
        setChannelError(null)
        try {
            await onUpdateChannel(channel)
        } catch (error) {
            void logError('Saving the update channel failed: ' + String(error))
            setChannelError(String(error))
            return
        }
        if (import.meta.env.DEV) return
        await handleCheckForUpdates()
    }

    async function handleNexusSignOut() {
        setConfirmNexusSignOut(false)
        setNexusSignOutError(null)
        try {
            await api.nexusSignOut()
        } catch (error) {
            setNexusSignOutError(String(error))
        }
    }

    const foldersPending = game !== undefined && game.folders === undefined
    const updatesPending =
        appUpdatesSupported === undefined ||
        (appUpdatesSupported === true && updateChannel === undefined)
    const visibleTabs = game ? navItems : navItems.filter((item) => item.id !== 'game')

    return (
        <div className="h-full flex flex-col">
            <div className="px-6 py-4 border-b border-border shrink-0">
                <div className={`flex flex-col justify-center ${TITLE_ROW_MIN_H}`}>
                    <h1 className="text-lg font-semibold">{t('settings.title')}</h1>
                    {game && <p className="text-xs text-text-subtle mt-0.5">{game.name}</p>}
                </div>
            </div>

            <div className="flex-1 flex overflow-hidden">
                <nav className="w-44 border-r border-border shrink-0 flex flex-col gap-1 p-2">
                    {visibleTabs.map(({ id, label, icon: Icon }) => (
                        <button
                            key={id}
                            onClick={() => setActiveTab(id)}
                            className={`w-full px-2 py-2 gap-2.5 flex items-center rounded text-sm transition-colors ${
                                activeTab === id
                                    ? 'bg-surface-active text-text'
                                    : 'text-text-muted hover:bg-surface-hover hover:text-text'
                            }`}
                        >
                            <Icon className="w-4 h-4 shrink-0" />
                            <span className="truncate">{label}</span>
                        </button>
                    ))}
                </nav>

                <ScrollArea hostClassName="flex-1" className="overflow-y-auto px-6 py-6">
                    <div className="max-w-xl flex flex-col gap-6">
                        {activeTab === 'game' && game?.content}
                        {activeTab === 'application' && (
                            <>
                                <Section
                                    title={t('settings.language.title')}
                                    description={t('settings.language.description')}
                                    badge={
                                        <Tooltip content={t('settings.language.status')}>
                                            <Button
                                                variant="ghost"
                                                size="icon"
                                                className="focus-visible:ring-2 focus-visible:ring-accent/60"
                                                aria-label={t('settings.language.status')}
                                                aria-haspopup="dialog"
                                                onClick={(event) => {
                                                    translationStatusTrigger.current =
                                                        event.currentTarget
                                                    setShowTranslationStatus(true)
                                                }}
                                            >
                                                <Info className="w-3.5 h-3.5" aria-hidden />
                                            </Button>
                                        </Tooltip>
                                    }
                                >
                                    <div className="mt-1">
                                        <Select
                                            value={getLocale()}
                                            onChange={(value) => setLocale(value as LocaleId)}
                                            options={languageOptions}
                                            icon={<Globe className="w-3.5 h-3.5" />}
                                        />
                                    </div>
                                </Section>

                                <Section
                                    title={t('settings.accentColor.title')}
                                    description={t('settings.accentColor.description')}
                                >
                                    <div className="mt-1">
                                        <Select
                                            value={accentColor}
                                            onChange={(value) =>
                                                setAccentColor(value as AccentColor)
                                            }
                                            options={accentColorOptions}
                                        />
                                    </div>
                                </Section>

                                <CornerRadiusSetting />

                                {updatesPending && (
                                    <SkeletonBar
                                        className="h-20 animate-pulse"
                                        aria-hidden="true"
                                    />
                                )}
                                {appUpdatesSupported === null && (
                                    <Section title={t('settings.updates.title')}>
                                        <p className="text-xs text-danger-text">
                                            {t('settings.updates.checkFailed')}
                                        </p>
                                    </Section>
                                )}
                                {appUpdatesSupported === false && (
                                    <Section title={t('settings.updates.title')}>
                                        <p className="text-xs text-text-subtle">
                                            {t('settings.updates.managedOutside')}
                                        </p>
                                    </Section>
                                )}
                                {appUpdatesSupported && !updatesPending && (
                                    <Section
                                        title={t('settings.updates.title')}
                                        description={t('settings.updates.description')}
                                    >
                                        <div className="flex flex-wrap items-center gap-3 mt-1">
                                            {updateChannel && (
                                                <Select
                                                    ariaLabel={t('settings.updates.channel')}
                                                    value={updateChannel}
                                                    onChange={(value) =>
                                                        handleChannelChange(value as UpdateChannel)
                                                    }
                                                    options={[
                                                        {
                                                            value: 'stable',
                                                            label: t(
                                                                'settings.updates.channelStable'
                                                            ),
                                                        },
                                                        {
                                                            value: 'nightly',
                                                            label: t(
                                                                'settings.updates.channelNightly'
                                                            ),
                                                        },
                                                    ]}
                                                />
                                            )}
                                            <Button
                                                variant="secondary"
                                                size="md"
                                                className="self-stretch"
                                                disabled={checkState === 'checking'}
                                                onClick={handleCheckForUpdates}
                                            >
                                                <RefreshCw
                                                    className={`w-3.5 h-3.5 ${checkState === 'checking' ? 'animate-spin' : ''}`}
                                                />
                                                {checkState === 'checking'
                                                    ? t('settings.updates.checking')
                                                    : t('settings.updates.check')}
                                            </Button>
                                            {checkState === 'upToDate' && (
                                                <span className="text-xs text-success-text">
                                                    {t('settings.updates.upToDate')}
                                                </span>
                                            )}
                                            {channelError && (
                                                <span className="text-xs text-danger-text">
                                                    {channelError}
                                                </span>
                                            )}
                                            {checkState === 'failed' && (
                                                <span className="text-xs text-danger-text">
                                                    {t('settings.updates.checkFailed')}
                                                </span>
                                            )}
                                        </div>
                                        {updateChannel === 'nightly' && (
                                            <div className="flex gap-2 px-3 py-2 mt-1 bg-warning/10 border border-warning/30 rounded-lg text-xs text-warning">
                                                <TriangleAlert className="w-3.5 h-3.5 shrink-0" />
                                                {t('settings.updates.nightlyWarning')}
                                            </div>
                                        )}
                                        {updateChannel === 'stable' && isNightlyBuild && (
                                            <p className="text-xs text-text-subtle">
                                                {t('settings.updates.stableNote')}
                                            </p>
                                        )}
                                    </Section>
                                )}

                                {!updatesPending && (
                                    <>
                                        <Section title={t('telemetry.settingsTitle')}>
                                            <div className="flex items-center justify-between gap-3 px-4 py-3 rounded-lg border border-border mt-1">
                                                <span className="text-sm text-text-muted pr-4">
                                                    {t('telemetry.settingsDescription')}
                                                </span>
                                                <Toggle
                                                    checked={analyticsConsent === true}
                                                    onChange={onAnalyticsConsent}
                                                />
                                            </div>
                                            <button
                                                onClick={() => setShowAnalyticsDetails(true)}
                                                className="text-xs text-accent hover:underline self-start"
                                            >
                                                {t('telemetry.detailsToggle')}
                                            </button>
                                        </Section>

                                        <Section title={t('telemetry.discordPresenceTitle')}>
                                            <div className="flex items-center justify-between gap-3 px-4 py-3 rounded-lg border border-border mt-1">
                                                <span className="text-sm text-text-muted pr-4">
                                                    {t('telemetry.discordPresenceDescription')}
                                                </span>
                                                <Toggle
                                                    checked={discordPresenceEnabled}
                                                    onChange={onDiscordPresenceEnabled}
                                                />
                                            </div>
                                        </Section>
                                    </>
                                )}
                            </>
                        )}

                        {activeTab === 'about' && (
                            <>
                                <div className="flex flex-col items-center gap-1 py-6 text-center">
                                    <span
                                        style={{
                                            fontFamily: "'Bebas Neue', sans-serif",
                                            fontSize: '3rem',
                                            letterSpacing: '0.05em',
                                            lineHeight: 1,
                                        }}
                                    >
                                        <span style={{ color: 'var(--color-text)' }}>MOD</span>
                                        <span style={{ color: 'var(--color-accent)' }}>REX</span>
                                    </span>
                                    <span className="text-xs text-text-subtle">{APP_VERSION}</span>
                                    <p className="text-sm text-text-muted mt-2">
                                        {t('settings.about.tagline')}
                                    </p>
                                </div>

                                <Section title={t('settings.about.supportTitle')}>
                                    <div className="flex flex-col gap-3 px-4 py-3 rounded-lg border border-border bg-surface-raised mt-1">
                                        <p className="text-sm text-text-muted">
                                            {t('settings.about.supportBody')}
                                        </p>
                                        <div className="flex flex-wrap items-center gap-2">
                                            <Button
                                                variant="accent"
                                                size="md"
                                                onClick={() => api.openExternal(SPONSOR_URL)}
                                            >
                                                <Heart className="w-3.5 h-3.5 shrink-0" />
                                                {t('settings.about.sponsor')}
                                            </Button>
                                            <Button
                                                variant="secondary"
                                                size="md"
                                                onClick={() => api.openExternal(GITHUB_URL)}
                                            >
                                                <svg
                                                    viewBox="0 0 24 24"
                                                    className={iconClass}
                                                    aria-hidden
                                                >
                                                    <path d={siGithub.path} />
                                                </svg>
                                                {t('settings.about.star')}
                                            </Button>
                                        </div>
                                    </div>
                                </Section>

                                <Section title={t('settings.about.communityTitle')}>
                                    <div className="flex flex-wrap items-center gap-2 mt-1">
                                        <Button
                                            variant="secondary"
                                            size="md"
                                            onClick={() => api.openExternal(DISCORD_URL)}
                                        >
                                            <svg
                                                viewBox="0 0 24 24"
                                                className={iconClass}
                                                aria-hidden
                                            >
                                                <path d={siDiscord.path} />
                                            </svg>
                                            {t('settings.about.discord')}
                                        </Button>
                                        <Button
                                            variant="secondary"
                                            size="md"
                                            onClick={() => api.openExternal(X_URL)}
                                        >
                                            <svg
                                                viewBox="0 0 24 24"
                                                className={iconClass}
                                                aria-hidden
                                            >
                                                <path d={siX.path} />
                                            </svg>
                                            {t('settings.about.x')}
                                        </Button>
                                        <Button
                                            variant="secondary"
                                            size="md"
                                            onClick={() => api.openExternal(BLUESKY_URL)}
                                        >
                                            <svg
                                                viewBox="0 0 24 24"
                                                className={iconClass}
                                                aria-hidden
                                            >
                                                <path d={siBluesky.path} />
                                            </svg>
                                            {t('settings.about.bluesky')}
                                        </Button>
                                        <Button
                                            variant="secondary"
                                            size="md"
                                            onClick={() => api.openExternal(INSTAGRAM_URL)}
                                        >
                                            <svg
                                                viewBox="0 0 24 24"
                                                className={iconClass}
                                                aria-hidden
                                            >
                                                <path d={siInstagram.path} />
                                            </svg>
                                            {t('settings.about.instagram')}
                                        </Button>
                                        <Button
                                            variant="secondary"
                                            size="md"
                                            onClick={() => api.openExternal(WEBSITE_URL)}
                                        >
                                            <Globe className="w-3.5 h-3.5 shrink-0" />
                                            {t('settings.about.website')}
                                        </Button>
                                    </div>
                                </Section>

                                <p className="text-xs text-text-subtle">
                                    {t('settings.about.disclaimer')}
                                </p>
                            </>
                        )}

                        {game?.advanced && (
                            <div hidden={activeTab !== 'advanced'} className="flex flex-col gap-4">
                                {game.advanced(
                                    () => setActiveTab('game'),
                                    isActive && activeTab === 'advanced'
                                )}
                            </div>
                        )}
                        {activeTab === 'advanced' && (
                            <>
                                {(import.meta.env.MODE === 'preview' ||
                                    !navigator.userAgent.includes('Linux')) && (
                                    <SisrSettings isActive={isActive} />
                                )}

                                <Section
                                    title={t('settings.logs.title')}
                                    description={t('settings.logs.description')}
                                >
                                    <div className="mt-1">
                                        <Button
                                            variant="secondary"
                                            size="md"
                                            onClick={() => api.openLog()}
                                        >
                                            <ScrollText className="w-3.5 h-3.5" />
                                            {t('settings.logs.open')}
                                        </Button>
                                    </div>
                                </Section>

                                <Section
                                    title={t('settings.nexusAccount.title')}
                                    icon={<NexusIcon className="w-4 h-4 shrink-0" />}
                                    description={t('settings.nexusAccount.description')}
                                >
                                    <div className="flex items-center justify-between gap-3 mt-1 min-h-14">
                                        {nexusSignedIn === null ? (
                                            <SkeletonBar
                                                className="h-7 w-44 animate-pulse"
                                                aria-hidden="true"
                                            />
                                        ) : typeof nexusSignedIn === 'string' ? (
                                            <p className="text-xs text-danger-text" role="alert">
                                                {nexusSignedIn}
                                            </p>
                                        ) : nexusSignedIn ? (
                                            <>
                                                <NexusAccountSummary />
                                                <Button
                                                    variant="secondary"
                                                    size="md"
                                                    className="shrink-0 whitespace-nowrap"
                                                    onClick={() => setConfirmNexusSignOut(true)}
                                                >
                                                    {t('settings.nexusAccount.signOut')}
                                                </Button>
                                            </>
                                        ) : (
                                            <Button
                                                variant="accent"
                                                size="md"
                                                onClick={handleNexusSignIn}
                                            >
                                                {t('settings.nexusAccount.signIn')}
                                            </Button>
                                        )}
                                    </div>
                                    <div className="flex items-center justify-between gap-3 mt-3 text-sm text-text-muted">
                                        {t('nexus.includeAdult')}
                                        <Toggle
                                            checked={includeAdult}
                                            onChange={setIncludeAdultMods}
                                            label={t('nexus.includeAdult')}
                                        />
                                    </div>
                                    {nexusSessionExpired && (
                                        <div className="mt-2 flex items-start gap-2 px-3 py-2 bg-warning/10 border border-warning/30 rounded text-xs text-warning">
                                            <TriangleAlert className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                                            <span>{t('settings.nexusAccount.sessionExpired')}</span>
                                        </div>
                                    )}
                                    {nexusSignInError === null && (
                                        <NexusSignInStatus
                                            status={nexusSignInStatus}
                                            className="block"
                                        />
                                    )}
                                    {nexusSignInError !== null && (
                                        <p className="text-xs text-danger-text">
                                            {t('settings.nexusAccount.failed', {
                                                error: nexusSignInError,
                                            })}
                                        </p>
                                    )}
                                    {nexusSignOutError !== null && (
                                        <p className="text-xs text-danger-text">
                                            {t('settings.nexusAccount.signOutFailed', {
                                                error: nexusSignOutError,
                                            })}
                                        </p>
                                    )}
                                    {nexusSignedIn === true && secretStoreAvailable === false && (
                                        <div className="mt-2 flex items-start gap-2 px-3 py-2 bg-warning/10 border border-warning/30 rounded text-xs text-warning">
                                            <TriangleAlert className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                                            <span>
                                                {t('settings.nexusAccount.insecureStorage')}
                                            </span>
                                        </div>
                                    )}
                                    <Dialog
                                        open={confirmNexusSignOut}
                                        onOpenChange={(open) =>
                                            !open && setConfirmNexusSignOut(false)
                                        }
                                        title={t('settings.nexusAccount.signOutConfirmTitle')}
                                        className="w-80"
                                    >
                                        <DialogHeader
                                            title={t('settings.nexusAccount.signOutConfirmTitle')}
                                            subtitle={t('settings.nexusAccount.signOutConfirmBody')}
                                            onClose={() => setConfirmNexusSignOut(false)}
                                            wrapSubtitle
                                        />
                                        <div className="flex items-center justify-end gap-2 px-5 py-4 shrink-0">
                                            <Button
                                                variant="secondary"
                                                size="md"
                                                onClick={() => setConfirmNexusSignOut(false)}
                                            >
                                                {t('common.cancel')}
                                            </Button>
                                            <Button
                                                variant="accent"
                                                size="md"
                                                onClick={handleNexusSignOut}
                                            >
                                                {t('settings.nexusAccount.signOutConfirm')}
                                            </Button>
                                        </div>
                                    </Dialog>
                                </Section>
                                <Section
                                    title={t('settings.folders.title')}
                                    description={t('settings.folders.description')}
                                >
                                    {foldersPending ? (
                                        <SkeletonBar
                                            className="mt-1 h-7.5 w-36 animate-pulse"
                                            aria-hidden="true"
                                        />
                                    ) : (
                                        <div className="flex flex-wrap items-center gap-2 mt-1 [&>button]:min-w-30">
                                            {game?.folders}
                                            <Button
                                                variant="secondary"
                                                size="md"
                                                onClick={() => api.openDataFolder()}
                                            >
                                                <FolderOpen className="w-3.5 h-3.5" />
                                                {t('settings.folders.dataFolder')}
                                            </Button>
                                            <Button
                                                variant="secondary"
                                                size="md"
                                                onClick={() => api.openAppFolder()}
                                            >
                                                <FolderOpen className="w-3.5 h-3.5" />
                                                {t('settings.folders.appFolder')}
                                            </Button>
                                        </div>
                                    )}
                                </Section>

                                {!foldersPending && <StorageSettings />}
                            </>
                        )}
                    </div>
                </ScrollArea>
            </div>

            {showInstallNightly && (
                <InstallNightlyDialog onClose={() => setShowInstallNightly(false)} />
            )}
            <TranslationStatusDialog
                open={showTranslationStatus}
                onClose={() => setShowTranslationStatus(false)}
                returnFocus={() => translationStatusTrigger.current?.focus()}
            />
            <TelemetryConsentDialog
                open={showAnalyticsDetails}
                dismissable
                onClose={() => setShowAnalyticsDetails(false)}
                onChoice={(enabled) => {
                    onAnalyticsConsent(enabled)
                    setShowAnalyticsDetails(false)
                }}
            />
        </div>
    )
}
