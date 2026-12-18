import { DisclosureSummary } from './components/ui/DisclosureSummary'
import {
    useState,
    useEffect,
    useCallback,
    useSyncExternalStore,
    useRef,
    memo,
    type ReactNode,
} from 'react'
import { error as logError } from '@tauri-apps/plugin-log'
import type { GameId, ModSummary, InstalledMod, ModFolder } from '../../shared/types'
import { GAMES } from '../../shared/types'
import { api, type ModFolderInfo, type OpenModRequest, type StartupPhase } from './api'
import { hasSource, sourcesForGame } from './sources'
import { t, useLocale } from './i18n'
import {
    getGameData,
    subscribeGameData,
    refreshGamePath,
    refreshInstalled as refreshGameInstalled,
    clearFailedDetection,
} from './gameData'
import { detectSettingsInstalls, getSettingsCache, setSettingsCache } from './settingsCache'
import { readGameView, saveGameView, type GameView } from './navigation'
import { useModIdentificationTracking } from './lib/analytics/useModIdentificationTracking'
import { Button } from './components/ui/Button'
import { Sidebar } from './components/Sidebar'
import { GameTopBar } from './components/GameTopBar'
import { useProfiles } from './hooks/useProfiles'
import type { TopBarProps } from './components/TopBar'
import { BrowsePage } from './components/BrowsePage'
import { NexusBrowsePage } from './components/NexusBrowsePage'
import { InstalledPage } from './components/InstalledPage'
import { NewsPage } from './components/NewsPage'
import { ModDetailPage } from './components/ModDetailPage'
import { SettingsPage, type AppSettingsProps } from './components/SettingsPage'
import { GameSettings } from './components/GameSettings'
import { GameFolders } from './components/GameFolders'
import { EngineIniSettings } from './components/EngineIniSettings'
import { GraphicsConfigSettings } from './components/GraphicsConfigSettings'
import { ResourceRecoveryDialog } from './components/ResourceRecoveryDialog'
import { useAutoIdentifyNexusMods } from './hooks/useAutoIdentifyNexusMods'
import { useFileDropTarget } from './components/FileDropInstall'

const InstalledPageMemo = memo(InstalledPage)
const BrowsePageMemo = memo(BrowsePage)
const emptyMods: InstalledMod[] = []
const emptyFolders: ModFolder[] = []

function readBrowseSource(gameId: string): string | null {
    const saved = localStorage.getItem(`modrex:${gameId}:browse-source`)
    return saved && hasSource(gameId, saved) ? saved : (sourcesForGame(gameId)[0]?.id ?? null)
}

interface Props {
    activeGame: GameId
    onShowWelcome: () => void
    settings: Omit<AppSettingsProps, 'isActive'>
    topBar: TopBarProps
    banners: ReactNode
    onStartupPhase: (phase: StartupPhase) => void
    modLink: OpenModRequest | null
    onModLinkOpened: () => void
}

export function GameWorkspace({
    activeGame,
    onShowWelcome,
    settings,
    topBar,
    banners,
    onStartupPhase,
    modLink,
    onModLinkOpened,
}: Props) {
    const [recoveryOpen, setRecoveryOpen] = useState(false)
    const locale = useLocale()
    const [browseSource, setBrowseSource] = useState(() => readBrowseSource(activeGame))
    const [view, setView] = useState<GameView | 'detail'>(() => {
        const saved = readGameView(activeGame)
        return saved === 'browse' && browseSource === null ? 'installed' : saved
    })
    const [prevView, setPrevView] = useState<'browse' | 'installed'>('browse')
    const [detailStack, setDetailStack] = useState<
        {
            modId: number
            initialMod?: ModSummary
            source?: 'nexus'
            linkOpen?: number
        }[]
    >([])
    const [restoreError, setRestoreError] = useState<string | null>(null)
    const [loadError, setLoadError] = useState<string | null>(null)
    const refreshRequest = useRef(0)
    const workspaceMounted = useRef(true)
    const subscribe = useCallback(
        (listener: () => void) => subscribeGameData(activeGame, listener),
        [activeGame]
    )
    const snapshot = useCallback(() => getGameData(activeGame), [activeGame])
    const data = useSyncExternalStore(subscribe, snapshot)
    const gamePath = data.path ?? null
    const gamePathReady = data.path !== undefined
    const configContext = `${activeGame}:${gamePath}:${getSettingsCache(activeGame)?.settings.launcher ?? ''}`
    const installed = data.installed?.mods ?? emptyMods
    const folders = data.installed?.folders ?? emptyFolders
    const resourceRecoveryPending = data.installed?.resourceRecoveryPending ?? false
    const resourceNeedsReview =
        resourceRecoveryPending ||
        installed.some(
            (mod) => mod.resourceStatus === 'blocked' || mod.resourceStatus === 'diverged'
        )
    const refreshInstalled = useCallback(async () => {
        const request = ++refreshRequest.current
        try {
            await refreshGameInstalled(activeGame)
            if (!workspaceMounted.current || request !== refreshRequest.current) return
            setLoadError(null)
            onStartupPhase('ready')
        } catch (error) {
            if (workspaceMounted.current && request === refreshRequest.current) {
                setLoadError(String(error))
                onStartupPhase('error')
            }
            throw error
        }
    }, [activeGame, onStartupPhase])

    useAutoIdentifyNexusMods({
        installed,
        gamePath,
        activeGame,
        onRefreshInstalled: refreshInstalled,
    })
    useModIdentificationTracking(installed, activeGame)
    // Profiles span every page: the menu sits beside the launch buttons, and a switch started
    // anywhere reloads the installed list.
    const profiles = useProfiles(activeGame, gamePath, refreshInstalled)
    useFileDropTarget({ activeGame, gamePath, installed })

    useEffect(() => {
        workspaceMounted.current = true
        let cancelled = false
        async function refresh() {
            const request = ++refreshRequest.current
            try {
                onStartupPhase('game')
                await refreshGamePath(activeGame)
                if (cancelled || request !== refreshRequest.current) return
                onStartupPhase('mods')
                await refreshGameInstalled(activeGame)
                if (cancelled || request !== refreshRequest.current) return
                setLoadError(null)
                onStartupPhase('ready')
            } catch (error) {
                if (cancelled || request !== refreshRequest.current) return
                setLoadError(String(error))
                void logError('Game refresh failed: ' + String(error))
                onStartupPhase('error')
            }
        }
        void refresh()
        let timer: ReturnType<typeof setTimeout> | undefined
        function onFocus() {
            clearTimeout(timer)
            timer = setTimeout(refresh, 500)
        }
        window.addEventListener('focus', onFocus)
        return () => {
            cancelled = true
            workspaceMounted.current = false
            refreshRequest.current += 1
            clearTimeout(timer)
            window.removeEventListener('focus', onFocus)
        }
    }, [activeGame, onStartupPhase])

    const [modFolders, setModFolders] = useState<ModFolderInfo[] | Error>()
    useEffect(() => {
        api.listModFolders(activeGame).then(setModFolders, (error: unknown) =>
            setModFolders(error instanceof Error ? error : new Error(String(error)))
        )
    }, [activeGame])

    useEffect(() => {
        if (getSettingsCache(activeGame)) return
        Promise.all([api.getGameSettings(activeGame), detectSettingsInstalls(activeGame)])
            .then(([gameSettings, installs]) =>
                setSettingsCache(activeGame, { settings: gameSettings, installs })
            )
            .catch((error) => logError('Settings prefetch failed: ' + String(error)))
    }, [activeGame])

    const handleGamePathSet = useCallback(async () => {
        clearFailedDetection(activeGame)
        await refreshGamePath(activeGame)
        await refreshInstalled()
    }, [activeGame, refreshInstalled])

    async function handleRestoreMods() {
        setRestoreError(null)
        try {
            await api.restoreMods(activeGame)
            await refreshInstalled()
        } catch (error) {
            setRestoreError(String(error))
        }
    }

    const openDetail = useCallback(
        (
            modId: number,
            from: 'browse' | 'installed',
            initialMod?: ModSummary,
            source?: 'nexus',
            linkOpen?: number
        ) => {
            setPrevView(from)
            setDetailStack([{ modId, initialMod, source, linkOpen }])
            setView('detail')
        },
        []
    )

    const openDetailFromInstalled = useCallback(
        (id: number, source?: 'nexus') => openDetail(id, 'installed', undefined, source),
        [openDetail]
    )

    const pushDetail = useCallback((modId: number, source?: 'nexus') => {
        setDetailStack((prev) => {
            const existingIndex = prev.findIndex((d) => d.modId === modId && d.source === source)
            if (existingIndex !== -1) return prev.slice(0, existingIndex + 1)
            return [...prev, { modId, source }]
        })
    }, [])

    function closeDetail() {
        if (detailStack.length > 1) {
            setDetailStack((prev) => prev.slice(0, -1))
            return
        }
        setView(prevView)
        setDetailStack([])
    }

    const handleSidebarChange = useCallback(
        (next: GameView) => {
            saveGameView(activeGame, next)
            setDetailStack([])
            setView(next)
        },
        [activeGame]
    )

    const openDetailFromBrowse = useCallback(
        (modId: number, initialMod?: ModSummary) => openDetail(modId, 'browse', initialMod),
        [openDetail]
    )

    const openDetailFromNexus = useCallback(
        (modId: number, initialMod?: ModSummary) =>
            openDetail(modId, 'browse', initialMod, 'nexus'),
        [openDetail]
    )

    const goToSettings = useCallback(() => handleSidebarChange('settings'), [handleSidebarChange])

    const handleSourceChange = useCallback(
        (next: string) => {
            setBrowseSource(next)
            localStorage.setItem(`modrex:${activeGame}:browse-source`, next)
        },
        [activeGame]
    )

    // Each link mounts a fresh page, so clicking a badge again retries a page that failed.
    // Back from it returns to browsing the site the mod came from, without saving that site
    // as the user's choice for this game.
    const linkOpens = useRef(0)
    useEffect(() => {
        if (!modLink) return
        linkOpens.current += 1
        setBrowseSource(modLink.source)
        const source = modLink.source === 'nexus' ? 'nexus' : undefined
        openDetail(modLink.modId, 'browse', undefined, source, linkOpens.current)
        onModLinkOpened()
    }, [modLink, onModLinkOpened, openDetail])

    const activePane = view === 'browse' ? browseSource : view === 'detail' ? null : view
    const [visitedPanes, setVisitedPanes] = useState(() => new Set<string>())
    if (activePane !== null && !visitedPanes.has(activePane)) {
        setVisitedPanes(new Set(visitedPanes).add(activePane))
    }

    const sidebarView = view === 'detail' ? prevView : view
    return (
        <div key={locale} className="contents">
            <GameTopBar
                {...topBar}
                activeGame={activeGame}
                gamePath={gamePath}
                profiles={profiles}
                onOpenMod={(modId) => openDetailFromInstalled(modId)}
            />
            {loadError && (
                <div role="alert" className="shrink-0 px-4 py-2 bg-danger text-xs text-danger-text">
                    {loadError}
                </div>
            )}
            {data.installed?.stateUnreadable && (
                <div className="shrink-0 px-4 py-2 bg-warning/10 border-b border-warning/30 text-xs text-warning">
                    {data.installed.stateNewer ? t('app.stateNewer') : t('app.stateUnreadable')}
                </div>
            )}
            {data.installed?.resourceError && (
                <div
                    role="alert"
                    className="shrink-0 px-4 py-3 flex items-center justify-between gap-4 bg-warning/10 border-b border-warning/30 text-xs text-warning"
                >
                    <div>
                        <p>
                            {t(
                                resourceNeedsReview
                                    ? 'resources.recovery.required'
                                    : 'resources.recovery.inspectionFailed'
                            )}
                        </p>
                        <details className="mt-1 text-text-muted">
                            <DisclosureSummary className="cursor-pointer">
                                {t('resources.details')}
                            </DisclosureSummary>
                            <p className="mt-2 whitespace-pre-wrap">
                                {data.installed.resourceError}
                            </p>
                        </details>
                    </div>
                    {resourceNeedsReview && (
                        <Button
                            variant="secondary"
                            size="sm"
                            onClick={() =>
                                resourceRecoveryPending
                                    ? setRecoveryOpen(true)
                                    : setView('installed')
                            }
                        >
                            {t(
                                resourceRecoveryPending
                                    ? 'resources.recovery.review'
                                    : 'resources.recovery.openInstalled'
                            )}
                        </Button>
                    )}
                </div>
            )}
            {recoveryOpen && (
                <ResourceRecoveryDialog
                    activeGame={activeGame}
                    onClose={() => setRecoveryOpen(false)}
                />
            )}
            {data.installed?.modsHidden && (
                <div className="shrink-0 flex items-center justify-between gap-4 px-4 py-2 bg-warning/10 border-b border-warning/30 text-xs text-warning">
                    <span>{t('app.modsHidden')}</span>
                    <div className="flex items-center gap-3 shrink-0">
                        {restoreError && <span className="text-danger-text">{restoreError}</span>}
                        <Button
                            variant="ghost"
                            size="sm"
                            onClick={handleRestoreMods}
                            className="bg-warning/20 hover:bg-warning/30 text-warning"
                        >
                            {t('app.restoreMods')}
                        </Button>
                    </div>
                </div>
            )}
            {banners}
            <div className="flex flex-1 overflow-hidden">
                <Sidebar
                    navigation={{
                        kind: 'game',
                        activeGame,
                        view: sidebarView,
                        onViewChange: handleSidebarChange,
                    }}
                    onShowWelcome={onShowWelcome}
                />
                {/* Panes mount on first activation, then visibility preserves their layout and images. */}
                <main className="relative flex-1 overflow-hidden">
                    <div
                        className={`absolute inset-0 ${view === 'browse' && browseSource === 'modworkshop' ? '' : 'invisible pointer-events-none'}`}
                    >
                        {visitedPanes.has('modworkshop') &&
                            GAMES[activeGame].workshopId !== undefined &&
                            hasSource(activeGame, 'modworkshop') && (
                                <BrowsePageMemo
                                    key={activeGame}
                                    activeGame={activeGame}
                                    workshopId={GAMES[activeGame].workshopId}
                                    isActive={view === 'browse' && browseSource === 'modworkshop'}
                                    source="modworkshop"
                                    onSourceChange={handleSourceChange}
                                    gamePath={gamePath}
                                    gamePathReady={gamePathReady}
                                    installed={installed}
                                    onRefreshInstalled={refreshInstalled}
                                    onOpenDetail={openDetailFromBrowse}
                                    onGoToSettings={goToSettings}
                                />
                            )}
                    </div>
                    <div
                        className={`absolute inset-0 ${view === 'browse' && browseSource === 'nexus' ? '' : 'invisible pointer-events-none'}`}
                    >
                        {visitedPanes.has('nexus') && hasSource(activeGame, 'nexus') && (
                            <NexusBrowsePage
                                key={activeGame}
                                activeGame={activeGame}
                                isActive={view === 'browse' && browseSource === 'nexus'}
                                source="nexus"
                                onSourceChange={handleSourceChange}
                                gamePath={gamePath}
                                installed={installed}
                                onRefreshInstalled={refreshInstalled}
                                onOpenDetail={openDetailFromNexus}
                            />
                        )}
                    </div>
                    <div
                        className={`absolute inset-0 ${view === 'installed' ? '' : 'invisible pointer-events-none'}`}
                    >
                        {visitedPanes.has('installed') && (
                            <InstalledPageMemo
                                activeGame={activeGame}
                                gamePath={gamePath}
                                installed={installed}
                                folders={folders}
                                installedReady={data.installed !== undefined}
                                isActive={view === 'installed'}
                                onRefreshInstalled={refreshInstalled}
                                onOpenDetail={openDetailFromInstalled}
                                pendingShared={profiles.list?.pending.length ?? 0}
                                onShowPendingShared={() => profiles.showPending(true)}
                            />
                        )}
                    </div>
                    <div
                        className={`absolute inset-0 ${view === 'news' ? '' : 'invisible pointer-events-none'}`}
                    >
                        {visitedPanes.has('news') && (
                            <NewsPage isActive={view === 'news'} activeGame={activeGame} />
                        )}
                    </div>
                    <div
                        className={`absolute inset-0 ${view === 'settings' ? '' : 'invisible pointer-events-none'}`}
                    >
                        {visitedPanes.has('settings') && (
                            <SettingsPage
                                {...settings}
                                isActive={view === 'settings'}
                                game={{
                                    name: GAMES[activeGame].name,
                                    content: (
                                        <GameSettings
                                            activeGame={activeGame}
                                            gamePath={gamePath}
                                            gamePathReady={gamePathReady}
                                            onGamePathChange={handleGamePathSet}
                                        />
                                    ),
                                    folders:
                                        data.path === null
                                            ? null
                                            : modFolders && (
                                                  <GameFolders
                                                      activeGame={activeGame}
                                                      modFolders={modFolders}
                                                      disabled={!gamePathReady}
                                                  />
                                              ),
                                    advanced:
                                        GAMES[activeGame].configPresets ||
                                        GAMES[activeGame].graphicsConfig
                                            ? (openGameSettings, isActive) => (
                                                  <>
                                                      {GAMES[activeGame].configPresets && (
                                                          <EngineIniSettings
                                                              key={`ini:${configContext}`}
                                                              activeGame={activeGame}
                                                              isActive={isActive}
                                                              gamePath={data.path}
                                                              onOpenGameSettings={openGameSettings}
                                                          />
                                                      )}
                                                      {GAMES[activeGame].graphicsConfig && (
                                                          <GraphicsConfigSettings
                                                              key={`graphics:${configContext}`}
                                                              activeGame={activeGame}
                                                              isActive={isActive}
                                                              gamePath={data.path}
                                                              onOpenGameSettings={openGameSettings}
                                                              filename={
                                                                  GAMES[activeGame].graphicsConfig
                                                                      .filename
                                                              }
                                                          />
                                                      )}
                                                  </>
                                              )
                                            : undefined,
                                }}
                            />
                        )}
                    </div>
                    {detailStack.map(({ modId, initialMod, source, linkOpen }, i) => (
                        <div
                            key={`${source ?? 'modworkshop'}:${modId}:${linkOpen ?? 0}`}
                            className={`absolute inset-0 ${view === 'detail' && i === detailStack.length - 1 ? '' : 'invisible pointer-events-none'}`}
                        >
                            <ModDetailPage
                                modId={modId}
                                initialMod={initialMod}
                                source={source}
                                isActive={view === 'detail' && i === detailStack.length - 1}
                                gamePath={gamePath}
                                installed={installed}
                                activeGame={activeGame}
                                onBack={closeDetail}
                                onRefreshInstalled={refreshInstalled}
                                onOpenDetail={pushDetail}
                            />
                        </div>
                    ))}
                </main>
            </div>
        </div>
    )
}
