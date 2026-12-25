import { ScrollArea } from './components/ScrollArea'
import { useState, useEffect, useLayoutEffect, useCallback, useRef, startTransition } from 'react'
import { error as logError } from '@tauri-apps/plugin-log'
import { Button } from './components/ui/Button'
import { X, ExternalLink, Download, RefreshCw } from 'lucide-react'
import { GAMES, isGameId, type GameId } from '../../shared/types'
import { loadLoaderRegistry } from './loaders'
import { loadSourceRegistry } from './sources'
import { t, useLocale } from './i18n'
import { MarkdownContent, usePrefetchMarkdownRenderer } from './components/MarkdownContent'
import { Sidebar } from './components/Sidebar'
import { SettingsPage } from './components/SettingsPage'
import { WelcomeScreen } from './components/WelcomeScreen'
import { TopBar } from './components/TopBar'
import { ResizeHandles } from './components/ResizeHandles'
import { SupportPromptBanner } from './components/SupportPromptBanner'
import { NexusSessionBanner } from './components/NexusSessionBanner'
import { NexusHandoffBanner } from './components/NexusHandoffBanner'
import { ModLinkFailedBanner } from './components/ModLinkFailedBanner'
import { primeModDetail } from './modCache'
import { resetNexusMembership } from './nexusMembership'
import { UpdatedBanner } from './components/UpdatedBanner'
import {
    api,
    type AnalyticsConsent,
    type OpenModFailure,
    type OpenModRequest,
    type StartupPhase,
    type UpdateChannel,
    type UpdatedNotice,
} from './api'
import { isNightlyBuild } from './appVersion'
import { reportLanguage } from './lib/analytics/events'
import { TelemetryConsentDialog } from './components/TelemetryConsentDialog'
import { TelemetryPolicyDialog } from './components/TelemetryPolicyDialog'
import { Dialog } from './components/Dialog'
import { TooltipProvider } from './components/Tooltip'
import { FileDropInstall } from './components/FileDropInstall'
import { GameWorkspace } from './GameWorkspace'
import { readAppRoute, saveAppRoute, type AppRoute } from './navigation'
import { refreshInstalled } from './gameData'
import { ResourceInstallDialog } from './components/ResourceInstallDialog'
import { requestResourceReview } from './resourceInstall'
import { InstallChoiceDialog } from './components/InstallChoiceDialog'
import { finishResourceInstall } from './installState'
function reportStartupPhase(phase: StartupPhase) {
    void api
        .reportStartupPhase(phase)
        .catch((error) => logError('Failed to report startup phase: ' + String(error)))
}

function logUpdateCheckFailure(error: unknown) {
    void logError('Update check failed: ' + String(error))
}

export default function App({ updated = null }: { updated?: UpdatedNotice | null }) {
    useEffect(() => api.observeInstalls(), [])
    usePrefetchMarkdownRenderer()
    const locale = useLocale()
    const [route, setRoute] = useState<AppRoute>(readAppRoute)
    const [sourceLoad, setSourceLoad] = useState<
        { status: 'loading' | 'ready' } | { status: 'failed'; error: string }
    >({ status: 'loading' })
    const [sourceLoadAttempt, setSourceLoadAttempt] = useState(0)
    const startupPending = useRef(true)
    const onStartupPhase = useCallback((phase: StartupPhase) => {
        if (!startupPending.current) return
        reportStartupPhase(phase)
        if (phase === 'ready') startupPending.current = false
    }, [])

    useLayoutEffect(() => {
        reportStartupPhase('interface')
    }, [])
    useEffect(() => {
        saveAppRoute(route)
        if (route.kind !== 'game') onStartupPhase('ready')
    }, [route, onStartupPhase])

    const presenceGame = route.kind === 'game' ? GAMES[route.gameId].name : ''
    useEffect(() => {
        void api.updateDiscordPresence(presenceGame)
    }, [presenceGame])

    // Held until the workspace for its game has opened the page, so a link that switches
    // games opens it once the new workspace mounts. Navigating by hand abandons it.
    const [modLink, setModLink] = useState<OpenModRequest | null>(null)
    function handleShowWelcome() {
        setModLink(null)
        setRoute({ kind: 'picker' })
    }
    function handleGlobalSettings() {
        setModLink(null)
        setRoute({ kind: 'global-settings' })
    }
    function handleGameChange(gameId: GameId) {
        setModLink(null)
        startTransition(() => setRoute({ kind: 'game', gameId }))
    }
    const clearModLink = useCallback(() => setModLink(null), [])
    const [modLinkFailure, setModLinkFailure] = useState<{
        reason: OpenModFailure
        page: string | null
    } | null>(null)
    useEffect(
        () =>
            api.onOpenModLink((event) => {
                // A newer link replaces one still waiting for its game's workspace.
                if (event.kind === 'failed') {
                    setModLink(null)
                    setModLinkFailure({ reason: event.reason, page: event.page })
                    return
                }
                const { request } = event
                if (!isGameId(request.gameId)) {
                    void logError('Mod link for an unknown game: ' + request.gameId)
                    setModLink(null)
                    setModLinkFailure({ reason: 'unsupportedGame', page: null })
                    return
                }
                const gameId = request.gameId
                if (request.detail) primeModDetail(request.modId, request.detail)
                setModLinkFailure(null)
                setModLink(request)
                startTransition(() => setRoute({ kind: 'game', gameId }))
            }),
        []
    )

    const [update, setUpdate] = useState<{
        version: string
        strategy: 'auto' | 'manual' | 'browser'
        phase: 'available' | 'downloading' | 'ready'
        percent: number | null
        body: string
        releaseUrl: string
    } | null>(null)
    const [showUpdateModal, setShowUpdateModal] = useState(false)
    const [installFailed, setInstallFailed] = useState(false)
    const [updatedNotice, setUpdatedNotice] = useState(updated)
    const [showSupportPrompt, setShowSupportPrompt] = useState(false)
    // A discarded Nexus session is app-wide, not per page: it silently stops installed
    // metadata, update checks and background identification everywhere, so it is reported
    // here rather than only on the pages that happen to make a request.
    const [nexusSessionExpired, setNexusSessionExpired] = useState(false)

    // Analytics consent, owned here as the single source of truth so the consent pop-up
    // and the Settings toggle stay in sync. undefined = not loaded yet.
    const [analyticsConsent, setAnalyticsConsent] = useState<AnalyticsConsent | undefined>(
        undefined
    )
    useEffect(() => {
        void api.getAnalyticsConsent().then(setAnalyticsConsent)
    }, [])
    const handleAnalyticsConsent = useCallback((enabled: boolean) => {
        setAnalyticsConsent(enabled ? 'granted' : 'declined')
        // A choice that was not saved is not in effect, so the toggle goes back to the saved one.
        // An unanswered dialog counts as declined until the next launch, since it cannot be
        // dismissed and would keep the user out of the app.
        api.setAnalyticsConsent(enabled).catch(async (error) => {
            void logError('Saving analytics consent failed: ' + String(error))
            const saved = await api.getAnalyticsConsent()
            setAnalyticsConsent(saved === 'granted' ? 'granted' : 'declined')
        })
    }, [])
    useEffect(() => {
        reportLanguage(locale)
    }, [locale])

    const [appUpdatesSupported, setAppUpdatesSupported] = useState<boolean | null>()
    useEffect(() => {
        api.appUpdatesSupported().then(setAppUpdatesSupported, (error) => {
            setAppUpdatesSupported(null)
            void logError('Reading update support failed: ' + String(error))
        })
    }, [])
    const [updateChannel, setUpdateChannel] = useState<UpdateChannel | null>()
    useEffect(() => {
        api.getUpdateChannel().then(setUpdateChannel, (error) => {
            setUpdateChannel(null)
            void logError('Reading update channel failed: ' + String(error))
        })
    }, [])
    // Saving waits for a running update download, so until then the picked channel shows and the
    // update found on the previous one is hidden. A save that fails brings both back.
    const [pendingChannel, setPendingChannel] = useState<UpdateChannel | null>(null)
    const handleUpdateChannel = useCallback(async (channel: UpdateChannel) => {
        setPendingChannel(channel)
        try {
            await api.setUpdateChannel(channel)
            setUpdateChannel(channel)
            setUpdate(null)
            setShowUpdateModal(false)
        } finally {
            setPendingChannel(null)
        }
    }, [])

    const [discordPresenceEnabled, setDiscordPresenceEnabled] = useState(true)
    const handleDiscordPresenceEnabled = useCallback((enabled: boolean) => {
        setDiscordPresenceEnabled(enabled)
        void api.setDiscordPresenceEnabled(enabled)
    }, [])
    // The loader registry backs synchronous lookups in render paths (dep warnings,
    // loader badges), so it is loaded once here before those pages can be reached.
    useEffect(() => {
        void loadLoaderRegistry()
    }, [])

    useEffect(() => {
        let cancelled = false
        async function load() {
            try {
                await loadSourceRegistry()
                if (cancelled) return
                setSourceLoad({ status: 'ready' })
            } catch (error) {
                if (cancelled) return
                setSourceLoad({ status: 'failed', error: String(error) })
                void logError('Mod source initialization failed: ' + String(error))
                onStartupPhase('error')
            }
        }
        void load()
        return () => {
            cancelled = true
        }
    }, [sourceLoadAttempt, onStartupPhase])

    function retrySources() {
        setSourceLoad({ status: 'loading' })
        setSourceLoadAttempt((attempt) => attempt + 1)
    }

    useEffect(() => {
        // Dev builds run whatever version the branch has and would nag about the
        // latest release on every launch, the check only makes sense for real installs.
        if (import.meta.env.DEV || !appUpdatesSupported) return
        // A nightly build may own the update on open, so Rust decides whether the pop-up runs.
        const check = isNightlyBuild ? api.checkAfterStartupGate() : api.checkForUpdates()
        check.catch(logUpdateCheckFailure)
    }, [appUpdatesSupported])

    useEffect(
        () =>
            api.onNxmResourceReview(({ gameId, reviewHandle }) => {
                if (!isGameId(gameId)) {
                    void logError('Nexus resource review for an unknown game: ' + gameId)
                    void api.cancelResourceReview(reviewHandle)
                    return
                }
                void requestResourceReview(reviewHandle)
                    .then((installed) => (installed ? refreshInstalled(gameId) : undefined))
                    .catch((error) => logError('Installed refresh failed: ' + String(error)))
                    .finally(() => finishResourceInstall(reviewHandle))
            }),
        []
    )

    useEffect(() => {
        const offAvailable = api.onUpdateAvailable(({ version, strategy, body, releaseUrl }) => {
            setUpdate({
                version,
                strategy,
                phase: 'available',
                percent: null,
                body,
                releaseUrl,
            })
            setInstallFailed(false)
            setShowUpdateModal(true)
        })
        const offProgress = api.onUpdateProgress((percent) =>
            setUpdate((prev) => (prev ? { ...prev, percent } : prev))
        )
        const offReady = api.onUpdateReady(() =>
            setUpdate((prev) => (prev ? { ...prev, phase: 'ready' } : prev))
        )
        return () => {
            offAvailable()
            offProgress()
            offReady()
        }
    }, [])

    useEffect(() => api.onSupportPromptEligible(() => setShowSupportPrompt(true)), [])

    useEffect(() => {
        const offExpired = api.onNexusSessionExpired(() => {
            resetNexusMembership()
            setNexusSessionExpired(true)
        })
        // Signing in from anywhere resolves it, including the Settings section, so this
        // listens for the outcome rather than being wired to the banner's own button.
        const offSignedIn = api.onNexusOAuthSignedIn(() => {
            resetNexusMembership()
            setNexusSessionExpired(false)
        })
        const offSignedOut = api.onNexusSignedOut(() => {
            resetNexusMembership()
            setNexusSessionExpired(false)
        })
        return () => {
            offExpired()
            offSignedIn()
            offSignedOut()
        }
    }, [])

    async function handleUpdate() {
        if (!update) return
        setUpdate((prev) => (prev ? { ...prev, phase: 'downloading', percent: 0 } : prev))
        try {
            await api.download()
        } catch {
            setUpdate((prev) => (prev ? { ...prev, phase: 'available', percent: null } : prev))
            setShowUpdateModal(true)
        }
    }

    async function handleInstallUpdate() {
        setInstallFailed(false)
        try {
            await api.installUpdate()
        } catch (error) {
            void logError('Update install failed: ' + String(error))
            setInstallFailed(true)
            setShowUpdateModal(true)
        }
    }

    const settings = {
        analyticsConsent: analyticsConsent === 'granted' || analyticsConsent === 'outdated',
        onAnalyticsConsent: handleAnalyticsConsent,
        discordPresenceEnabled,
        onDiscordPresenceEnabled: handleDiscordPresenceEnabled,
        appUpdatesSupported,
        updateChannel: pendingChannel ?? updateChannel,
        onUpdateChannel: handleUpdateChannel,
    }
    const topBar = {
        update:
            update && !pendingChannel && update.phase !== 'available' && !showUpdateModal
                ? { phase: update.phase, percent: update.percent }
                : null,
        onDismissUpdate: () => setUpdate(null),
        onInstallUpdate: handleInstallUpdate,
    }
    const updatedBanner = updatedNotice && (
        <UpdatedBanner notice={updatedNotice} onClose={() => setUpdatedNotice(null)} />
    )
    const banners = (
        <>
            {nexusSessionExpired && (
                <NexusSessionBanner onDismiss={() => setNexusSessionExpired(false)} />
            )}
            {modLinkFailure && (
                <ModLinkFailedBanner
                    {...modLinkFailure}
                    onDismiss={() => setModLinkFailure(null)}
                />
            )}
            <NexusHandoffBanner />
            {showSupportPrompt && (
                <SupportPromptBanner onClose={() => setShowSupportPrompt(false)} />
            )}
            {updatedBanner}
        </>
    )

    return (
        <TooltipProvider delayDuration={400}>
            <FileDropInstall>
                <ResourceInstallDialog />
                <InstallChoiceDialog />
                <div className="flex flex-col h-screen bg-surface text-text">
                    {navigator.userAgent.includes('Linux') && <ResizeHandles />}
                    {/* Workspace source lookups are synchronous, so the registry must load before mounting. */}
                    {route.kind === 'game' && sourceLoad.status === 'ready' ? (
                        <GameWorkspace
                            key={route.gameId}
                            activeGame={route.gameId}
                            onShowWelcome={handleShowWelcome}
                            settings={settings}
                            topBar={topBar}
                            banners={banners}
                            onStartupPhase={onStartupPhase}
                            modLink={modLink?.gameId === route.gameId ? modLink : null}
                            onModLinkOpened={clearModLink}
                        />
                    ) : (
                        <div key={locale} className="contents">
                            <TopBar {...topBar} />
                            {route.kind === 'global-settings' && banners}
                            {/* An update on open can relaunch onto the picker, so only its notice shows there. */}
                            {route.kind === 'picker' && updatedBanner}
                            <div className="flex flex-1 overflow-hidden">
                                <Sidebar
                                    navigation={{
                                        kind: 'global',
                                        view:
                                            route.kind === 'global-settings'
                                                ? 'settings'
                                                : 'picker',
                                        onViewChange: handleGlobalSettings,
                                    }}
                                    onShowWelcome={handleShowWelcome}
                                />
                                <main className="relative flex-1 overflow-hidden">
                                    {route.kind === 'game' ? (
                                        <div className="flex h-full flex-col items-center justify-center gap-4 p-6 text-center">
                                            {sourceLoad.status === 'failed' ? (
                                                <div role="alert" className="space-y-2">
                                                    <p>{t('app.sourcesLoadFailed')}</p>
                                                    <p className="text-xs text-text-muted whitespace-pre-wrap">
                                                        {sourceLoad.error}
                                                    </p>
                                                    <Button
                                                        variant="secondary"
                                                        onClick={retrySources}
                                                    >
                                                        {t('app.sourcesRetry')}
                                                    </Button>
                                                </div>
                                            ) : (
                                                <p role="status">{t('app.sourcesLoading')}</p>
                                            )}
                                            <Button variant="ghost" onClick={handleShowWelcome}>
                                                {t('sidebar.changeGame')}
                                            </Button>
                                        </div>
                                    ) : route.kind === 'picker' ? (
                                        <WelcomeScreen onSelectGame={handleGameChange} />
                                    ) : (
                                        <SettingsPage {...settings} isActive />
                                    )}
                                </main>
                            </div>
                        </div>
                    )}
                    <Dialog
                        open={showUpdateModal && !!update && !pendingChannel}
                        onOpenChange={(open) => !open && setShowUpdateModal(false)}
                        title={update ? t('app.updateNotesTitle', { version: update.version }) : ''}
                        className="w-full max-w-lg max-h-[80vh]"
                    >
                        {update && (
                            <>
                                <div className="flex items-center justify-between px-5 py-4 border-b border-border shrink-0">
                                    <h2 className="text-sm font-semibold">
                                        {t('app.updateNotesTitle', { version: update.version })}
                                    </h2>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        onClick={() => setShowUpdateModal(false)}
                                        className="-m-1"
                                    >
                                        <X className="w-4 h-4" />
                                    </Button>
                                </div>
                                {update.body && (
                                    <ScrollArea
                                        hostClassName="flex-1"
                                        className="overflow-y-auto px-5 py-4 [&>div>:first-child]:mt-0"
                                    >
                                        <MarkdownContent text={update.body} />
                                    </ScrollArea>
                                )}
                                {installFailed && update.phase === 'ready' && (
                                    <p className="px-5 pt-3 text-xs text-danger-text">
                                        {t('app.updateInstallFailed')}
                                    </p>
                                )}
                                <div className="px-5 py-4 border-t border-border shrink-0 flex items-center justify-between">
                                    <Button
                                        variant="ghost"
                                        size="sm"
                                        onClick={() => api.openExternal(update.releaseUrl)}
                                        className="-mx-2 px-2"
                                    >
                                        <ExternalLink className="w-3.5 h-3.5" />
                                        {t('app.updateViewOnGithub')}
                                    </Button>
                                    <div className="flex items-center gap-2">
                                        {update.phase === 'available' && (
                                            <Button
                                                variant="ghost"
                                                size="sm"
                                                onClick={() => setShowUpdateModal(false)}
                                            >
                                                {t('app.updateLater')}
                                            </Button>
                                        )}
                                        {update.phase === 'ready' && (
                                            <Button variant="accent" onClick={handleInstallUpdate}>
                                                <RefreshCw className="w-3.5 h-3.5" />
                                                {t('app.updateInstall')}
                                            </Button>
                                        )}
                                        {update.phase === 'available' &&
                                            update.strategy !== 'browser' && (
                                                <Button variant="accent" onClick={handleUpdate}>
                                                    <Download className="w-3.5 h-3.5" />
                                                    {t('app.updateAction')}
                                                </Button>
                                            )}
                                        {update.phase === 'available' &&
                                            update.strategy === 'browser' && (
                                                <Button
                                                    variant="accent"
                                                    onClick={() =>
                                                        api.openExternal(update.releaseUrl)
                                                    }
                                                >
                                                    <ExternalLink className="w-3.5 h-3.5" />
                                                    {t('app.updateDownload')}
                                                </Button>
                                            )}
                                    </div>
                                </div>
                                {update.phase === 'downloading' && (
                                    <div className="absolute bottom-0 left-0 right-0 h-4">
                                        <span className="absolute right-2 bottom-1 text-[10px] text-text-muted">
                                            {update.percent ?? 0}%
                                        </span>
                                        <div
                                            role="progressbar"
                                            aria-label={t('common.downloading')}
                                            aria-valuemin={0}
                                            aria-valuemax={100}
                                            aria-valuenow={update.percent ?? 0}
                                            className="absolute bottom-0 left-0 right-0 h-0.5 bg-surface-active"
                                        >
                                            <div
                                                className="h-full w-full origin-left bg-accent transition-[scale] duration-feedback"
                                                style={{
                                                    scale: `${(update.percent ?? 0) / 100} 1`,
                                                }}
                                            />
                                        </div>
                                    </div>
                                )}
                            </>
                        )}
                    </Dialog>

                    <TelemetryConsentDialog
                        open={analyticsConsent === 'unasked'}
                        onChoice={handleAnalyticsConsent}
                    />
                    <TelemetryPolicyDialog
                        open={analyticsConsent === 'outdated'}
                        onChoice={handleAnalyticsConsent}
                    />
                </div>
            </FileDropInstall>
        </TooltipProvider>
    )
}
