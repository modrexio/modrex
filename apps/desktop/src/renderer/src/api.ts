import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import {
    commands,
    type InstallOutcome as BackendInstallOutcome,
    type LoaderPage,
    type LoaderPresence,
    type PrepareArchiveEntry,
    type ReplacementPlan,
    type ThumbnailSize,
} from '../../shared/bindings'
import type {
    NxmInstallFailure,
    NxmResourceReview,
    OpenModEvent,
    OpenModFailure,
    OpenModRequest,
    DetectedInstall,
    LeftoverFiles,
    LoaderInfo,
    PluginInstallReport,
    ModFolderInfo,
    SourceInfo,
    NexusArchiveIdentity,
    NexusFileCheck,
    NexusContentIdentifyOutcome,
    PakAsset,
    SisrLaunchIssue,
    SisrStatus,
    GameLaunchStatus,
} from '../../shared/bindings'
export type {
    LoaderPage,
    LoaderPresence,
    OpenModEvent,
    OpenModFailure,
    OpenModRequest,
    ReplacementPlan,
    ThumbnailSize,
}
export type {
    DetectedInstall,
    LeftoverFiles,
    LoaderInfo,
    MisplacedPlugin,
    PluginInstallReport,
    ModFolderInfo,
    SourceInfo,
    NexusArchiveIdentity,
    NexusFileCheck,
    NexusHashMatch,
    NexusContentIdentifyOutcome,
    NexusMatch,
    PakAsset,
    SisrLaunchIssue,
    SisrStatus,
} from '../../shared/bindings'
export type {
    ResourceSelection,
    ResourceRecognition,
    MovieRecognitionScan,
    ResourceRecoveryReview,
    ConfigFileLocation,
    PendingGameLaunch,
    GameLaunchStatus,
} from '../../shared/bindings'
import type {
    ResourceSelection,
    ResourceReview as BackendResourceReview,
} from '../../shared/bindings'
import { isGameId, type GameId } from '../../shared/types'
export type ResourceReview = Omit<BackendResourceReview, 'gameId'> & { gameId: GameId }
import { requestResourceReview } from './resourceInstall'
import { refreshInstalled } from './gameData'
import { reportNexusHandoffProblem } from './nexusHandoff'
import { t } from './i18n'
import { describeNexusError } from './nexusErrors'
import { error as logError } from '@tauri-apps/plugin-log'
import {
    acceptNexusInstall,
    archiveHandleForOutcome,
    beginInstall,
    finishArchiveInstall,
    finishInstall,
    getArchiveInstall,
    getDownloadInstall,
    getInstallOperations,
    getModInstall,
    getResourceInstall,
    updateInstall,
    type InstallTarget,
} from './installState'
export type InstallOutcome =
    | Exclude<BackendInstallOutcome, { needsResourceReview: unknown }>
    | 'cancelled'

// The library declares this union without exporting it.
export type ResizeDirection = Parameters<
    ReturnType<typeof getCurrentWindow>['startResizeDragging']
>[0]
import type {
    Mod,
    ModSummary,
    ModFile,
    ModLink,
    Category,
    ModTag,
    Paginated,
    InstalledMod,
    ModFolder,
    TopLevelItem,
    ListModsParams,
    IndexModFile,
    NewsResult,
} from '../../shared/types'

export type { StartupPhase } from '../../shared/bindings'
export type {
    ExportedProfileShare,
    PendingShareMember,
    PreviewFile,
    ProfileList,
    ProfileShare,
    ProfileSharePreview,
    ProfileImportResult,
    ProfileSource,
    ProfileSummary,
} from '../../shared/bindings'
import type {
    ExportedProfileShare,
    MemberOutcome,
    PendingShareMember,
    PreviewFile,
    ProfileList,
    ProfileShare,
    ProfileSharePreview,
    ProfileImportResult,
    ProfileSource,
    ProfileSummary,
} from '../../shared/bindings'
import type { StartupPhase } from '../../shared/bindings'
export type { AnalyticsConsent, UpdateChannel, UpdatedNotice } from '../../shared/bindings'
import type { AnalyticsConsent, UpdateChannel, UpdatedNotice } from '../../shared/bindings'

type Settings = {
    gamePath?: string
    launcher?: string
    launchOptions?: string
    skipFileOpenLogWarning?: boolean
    dismissedDepsWarnings?: number[]
}

export type GameSettings = {
    gamePath?: string
    launcher?: string
    launchOptions?: string
    suppressCrashReporter?: boolean
    // Crime Boss only: 'auto' (default) or 'ask'. Absent behaves as 'auto'.
    crimebossInstallMode?: string
}

// Feeds the one-time "star us on GitHub" prompt (settings.rs::record_successful_install).
// Any real install error suppresses the prompt for this session; a needs-a-decision
// outcome is flow control, not a failure, so it neither counts nor poisons.
let installErrorThisSession = false

async function trackInstall(install: Promise<unknown>): Promise<void> {
    try {
        await install
    } catch (e) {
        installErrorThisSession = true
        throw e
    }
    void commands.recordSuccessfulInstall(!installErrorThisSession)
}

async function trackInstallOutcome(
    install: Promise<BackendInstallOutcome>,
    onResourceReview?: (handle: string) => void
): Promise<InstallOutcome> {
    let outcome: BackendInstallOutcome
    try {
        outcome = await install
    } catch (e) {
        installErrorThisSession = true
        throw e
    }
    if (typeof outcome === 'object' && outcome.needsResourceReview !== undefined) {
        onResourceReview?.(outcome.needsResourceReview.reviewHandle)
        const installed = await requestResourceReview(outcome.needsResourceReview.reviewHandle)
        return installed ? 'installed' : 'cancelled'
    }
    if (outcome === 'installed') {
        void commands.recordSuccessfulInstall(!installErrorThisSession)
    }
    return outcome
}

async function trackModInstall(
    target: InstallTarget,
    install: () => Promise<BackendInstallOutcome>
): Promise<InstallOutcome> {
    if (!isGameId(target.gameId)) throw new Error('Unknown installation game: ' + target.gameId)
    const operation = beginInstall(target)
    try {
        const outcome = await trackInstallOutcome(install(), (reviewHandle) =>
            updateInstall(operation.id, { phase: 'review', reviewHandle })
        )
        if (typeof outcome === 'object') {
            updateInstall(operation.id, {
                phase: 'review',
                archiveHandle: archiveHandleForOutcome(outcome),
            })
            return outcome
        }
        if (outcome === 'installed') {
            await refreshInstalled(target.gameId)
        }
        finishInstall(operation.id)
        return outcome
    } catch (error) {
        updateInstall(operation.id, { phase: 'failed', error: String(error) })
        throw error
    }
}

async function trackArchiveInstall(handle: string, install: () => Promise<unknown>): Promise<void> {
    const operation = getArchiveInstall(handle)
    if (operation) updateInstall(operation.id, { phase: 'installing', error: undefined })
    try {
        await trackInstall(install())
        if (operation) updateInstall(operation.id, { phase: 'review' })
    } catch (error) {
        if (operation) updateInstall(operation.id, { phase: 'review', error: String(error) })
        throw error
    }
}

async function trackResourceInstall<T>(handle: string, install: () => Promise<T>): Promise<T> {
    const operation = getResourceInstall(handle)
    if (operation) updateInstall(operation.id, { phase: 'installing', error: undefined })
    try {
        const result = await install()
        if (operation) updateInstall(operation.id, { phase: 'review' })
        return result
    } catch (error) {
        if (operation) updateInstall(operation.id, { phase: 'review', error: String(error) })
        throw error
    }
}

async function completeArchiveInstall(
    handle: string,
    install: () => Promise<unknown>
): Promise<void> {
    const operation = getArchiveInstall(handle)
    try {
        await trackArchiveInstall(handle, install)
        if (operation && isGameId(operation.target.gameId)) {
            await refreshInstalled(operation.target.gameId)
        }
        finishArchiveInstall(handle)
    } catch (error) {
        if (operation) updateInstall(operation.id, { phase: 'review', error: String(error) })
        throw error
    }
}

function onEvent<T>(
    eventName: string,
    callback: (payload: T) => void,
    onListening?: () => void
): () => void {
    let unlistenFn: (() => void) | null = null
    let cancelled = false
    void listen<T>(eventName, (event) => callback(event.payload)).then((fn) => {
        if (cancelled) {
            fn()
            return
        }
        unlistenFn = fn
        onListening?.()
    })
    return () => {
        cancelled = true
        unlistenFn?.()
    }
}

function handleNxmFailure({
    gameId,
    modId,
    fileId,
    message,
    linkRejected,
}: NxmInstallFailure): void {
    const found =
        gameId === null || modId === null || fileId === null
            ? undefined
            : getModInstall(getInstallOperations(gameId), 'nexus', modId, fileId)
    const operation = linkRejected && found?.phase !== 'awaitingNexus' ? undefined : found
    void logError('Nexus handoff failed: ' + message)
    if (operation && !operation.unrequested) {
        updateInstall(operation.id, { phase: 'failed', error: describeNexusError(message) })
        return
    }
    // A link opened outside Modrex has no row the user is watching, so it is reported on
    // the app banner wherever the user is.
    if (operation) finishInstall(operation.id)
    reportNexusHandoffProblem(t('nexus.handoff.failed', { error: describeNexusError(message) }))
}

async function handleEarlyNxmFailures(): Promise<void> {
    const failures = await commands.takeEarlyNxmFailures()
    failures.forEach(handleNxmFailure)
}

function observeInstalls(): () => void {
    const unsubscribe = [
        onEvent<{ download_id: string; game_id: string | null; downloaded: number; total: number }>(
            'download:progress',
            ({ download_id, game_id, downloaded, total }) => {
                if (!game_id) return
                const operation = getDownloadInstall(game_id, download_id)
                if (!operation || !['preparing', 'downloading'].includes(operation.phase)) return
                updateInstall(operation.id, { phase: 'downloading', downloaded, total })
            }
        ),
        onEvent<{ download_id: string; game_id: string | null }>(
            'download:finished',
            ({ download_id, game_id }) => {
                if (!game_id) return
                const operation = getDownloadInstall(game_id, download_id)
                if (!operation || !['preparing', 'downloading'].includes(operation.phase)) return
                updateInstall(operation.id, { phase: 'installing' })
            }
        ),
        onEvent<{ gameId: string; modId: number; fileId: number }>(
            'nxm:install-started',
            ({ gameId, modId, fileId }) => {
                acceptNexusInstall({ gameId, source: 'nexus', modId, fileId })
            }
        ),
        onEvent<{ gameId: string; modId: number; fileId: number; reviewHandle: string }>(
            'nxm:resource-review',
            ({ gameId, modId, fileId, reviewHandle }) => {
                const operation = acceptNexusInstall({ gameId, source: 'nexus', modId, fileId })
                updateInstall(operation.id, { phase: 'review', reviewHandle })
            }
        ),
        onEvent<{ gameId: string; modId: number; fileId: number }>(
            'nxm:install-complete',
            ({ gameId, modId, fileId }) => {
                const operation = getModInstall(
                    getInstallOperations(gameId),
                    'nexus',
                    modId,
                    fileId
                )
                if (!isGameId(gameId)) {
                    void logError('Nexus install completed for an unknown game: ' + gameId)
                    return
                }
                void refreshInstalled(gameId).then(
                    () => {
                        if (operation && !operation.reviewHandle) finishInstall(operation.id)
                    },
                    (error) => {
                        void logError('Installed refresh failed: ' + String(error))
                        // The install finished, so its row must not read as a failed
                        // download. The stale list is what went wrong, and the app banner
                        // says so wherever the user is.
                        if (operation?.reviewHandle) {
                            updateInstall(operation.id, { phase: 'review' })
                        } else if (operation) {
                            finishInstall(operation.id)
                        }
                        reportNexusHandoffProblem(
                            t('installed.refreshFailed', { error: String(error) })
                        )
                    }
                )
            }
        ),
        onEvent<{ gameId: string; modId: number; fileId: number }>(
            'nxm:review-closed',
            ({ gameId, modId, fileId }) => {
                const operation = getModInstall(
                    getInstallOperations(gameId),
                    'nexus',
                    modId,
                    fileId
                )
                if (operation) finishInstall(operation.id)
            }
        ),
        // A link that launched Modrex can fail before this listener exists. Rust holds
        // those failures until they are taken, which must happen after registration.
        onEvent<NxmInstallFailure>('nxm:install-failed', handleNxmFailure, () => {
            handleEarlyNxmFailures().catch((error) =>
                logError('Early Nexus handoff failures could not be read: ' + String(error))
            )
        }),
    ]
    return () => unsubscribe.forEach((off) => off())
}

export const api = {
    observeInstalls,
    nexusAccount() {
        return commands.nexusAccount()
    },
    nexusInstallDirect(gameId: string, modId: number, fileId: number) {
        return commands.nexusInstallDirect(gameId, modId, fileId)
    },
    async requestNexusDownload(
        gameId: string,
        modId: number,
        url: string,
        fileId?: number
    ): Promise<void> {
        const operation = beginInstall({ gameId, source: 'nexus', modId, fileId }, 'awaitingNexus')
        const timer = globalThis.setTimeout(() => {
            const current = getInstallOperations(gameId).find((value) => value.id === operation.id)
            if (current?.phase !== 'awaitingNexus') return
            finishInstall(operation.id)
            reportNexusHandoffProblem(t('nexus.handoff.timedOut'))
        }, 180_000)
        try {
            await commands.shellOpenExternal(url)
        } catch (error) {
            globalThis.clearTimeout(timer)
            // Every caller shows the rejection itself, so a failed row would repeat it.
            finishInstall(operation.id)
            throw error
        }
    },
    inspectMovieResources(gameId: string) {
        return commands.inspectMovieResources(gameId)
    },
    getEngineIniLocation(gameId: string) {
        return commands.getEngineIniLocation(gameId)
    },
    openEngineIni(gameId: string) {
        return commands.openEngineIni(gameId)
    },
    pickEngineIni(gameId: string, title: string, folder = false) {
        return commands.pickEngineIni(gameId, title, folder)
    },
    getGraphicsConfigLocation(gameId: string) {
        return commands.getGraphicsConfigLocation(gameId)
    },
    openGraphicsConfig(gameId: string) {
        return commands.openGraphicsConfig(gameId)
    },
    pickGraphicsConfig(gameId: string, title: string) {
        return commands.pickGraphicsConfig(gameId, title)
    },
    openResourceRecoveryFolder() {
        return commands.openResourceRecoveryFolder()
    },
    async getResourceReview(reviewHandle: string): Promise<ResourceReview> {
        const review = await commands.getResourceReview(reviewHandle)
        if (!isGameId(review.gameId)) throw new Error('Resource review belongs to an unknown game.')
        const operation = getResourceInstall(reviewHandle)
        if (operation && review.pakPicker) {
            updateInstall(operation.id, { archiveHandle: review.pakPicker.archiveHandle })
        }
        return { ...review, gameId: review.gameId }
    },
    installReviewedResources(reviewHandle: string, selections: ResourceSelection[]) {
        return trackResourceInstall(reviewHandle, () =>
            commands.installReviewedResources(reviewHandle, selections)
        )
    },
    cancelResourceReview(reviewHandle: string) {
        return commands.cancelResourceReview(reviewHandle)
    },
    // The game, install, archive and Nexus identity all come from the review on the Rust side.
    installNexusReviewPak(reviewHandle: string, entryId: number, folderId: string | null) {
        return trackResourceInstall(reviewHandle, () =>
            trackInstall(commands.installNexusReviewPak({ reviewHandle, entryId, folderId }))
        )
    },
    reviewResourceRecovery(gameId: GameId, uid: string | null) {
        return commands.reviewResourceRecovery(gameId, uid)
    },
    keepCurrentResources(reviewHandle: string) {
        return commands.keepCurrentResources(reviewHandle)
    },
    cancelResourceRecovery(reviewHandle: string) {
        return commands.cancelResourceRecovery(reviewHandle)
    },
    // ── Startup ────────────────────────────────────────────────────────────────
    async reportStartupPhase(phase: StartupPhase): Promise<void> {
        await commands.reportStartupPhase(phase)
    },
    getStartupPhase(): Promise<StartupPhase> {
        return commands.getStartupPhase()
    },
    async finishStartup(): Promise<void> {
        await commands.finishStartup()
    },
    waitForStartupGate(): Promise<UpdatedNotice | null> {
        return commands.waitForStartupGate()
    },
    skipStartupUpdate(): Promise<void> {
        return commands.skipStartupUpdate()
    },
    // Resolves once the listener is registered, so a snapshot requested afterwards can never
    // be older than an event this listener misses.
    listenStartupProgress(callback: (phase: StartupPhase) => void): Promise<() => void> {
        return listen<StartupPhase>('startup:progress', (event) => callback(event.payload))
    },

    // ── Browse / API ───────────────────────────────────────────────────────────
    getModVersions(ids: number[]) {
        return commands.getModVersions(ids)
    },

    listMods(gameId: number, params?: ListModsParams): Promise<Paginated<ModSummary>> {
        const p = params ?? {}
        return commands.listMods(gameId, {
            query: p.query ?? null,
            limit: p.limit ?? null,
            sort: p.sort ?? null,
            category_id: p.category_id ?? null,
            page: p.page ?? null,
            ids: p.ids ?? null,
            tags: p.tags ?? null,
            block_tags: p.block_tags ?? null,
        })
    },
    listCategories(gameId: number): Promise<Paginated<Category>> {
        return commands.listCategories(gameId) as Promise<Paginated<Category>>
    },
    listTags(gameId: number): Promise<Paginated<ModTag>> {
        return commands.listTags(gameId) as Promise<Paginated<ModTag>>
    },
    getMod(id: number): Promise<Mod> {
        return commands.getMod(id)
    },
    listModFiles(modId: number): Promise<Paginated<ModFile>> {
        return commands.listModFiles(modId)
    },
    listModLinks(modId: number): Promise<Paginated<ModLink>> {
        return commands.listModLinks(modId)
    },

    // ── Settings ───────────────────────────────────────────────────────────────
    getSettings(): Promise<Settings> {
        return commands.getSettings() as Promise<Settings>
    },
    getGameSettings(gameId: string): Promise<GameSettings> {
        return commands.getGameSettings(gameId) as unknown as Promise<GameSettings>
    },
    async findGamePath(gameId: string): Promise<string | null> {
        await commands.configureGamePath(gameId, null)
        const gs = await commands.getGameSettings(gameId)
        return gs.gamePath ?? null
    },
    setGamePath(gamePath: string | null, gameId: string): Promise<boolean> {
        return commands.configureGamePath(gameId, gamePath)
    },
    selectGameInstall(gameId: string, launcher: string, gamePath: string): Promise<boolean> {
        return commands.selectGameInstall(gameId, launcher, gamePath)
    },
    async setLaunchOptions(launchOptions: string, gameId: string): Promise<void> {
        await commands.setLaunchOptions(gameId, launchOptions)
    },
    setCrimeBossInstallMode(mode: string): Promise<void> {
        return commands.setCrimebossInstallMode(mode)
    },
    setSuppressCrashReporter(suppress: boolean, gameId: string): Promise<void> {
        return commands.setSuppressCrashReporter(gameId, suppress)
    },
    setSkipFileOpenLogWarning(skip: boolean): Promise<void> {
        return commands.setSkipFileopenlogWarning(skip)
    },
    dismissDepsWarning(modId: number): Promise<void> {
        return commands.dismissDepsWarning(modId)
    },
    pickFolder(title: string, defaultPath?: string): Promise<string | null> {
        return commands.pickFolder(title, defaultPath ?? null)
    },
    openLog(): Promise<void> {
        return commands.openLogFile()
    },
    openDataFolder(): Promise<void> {
        return commands.openDataFolder()
    },
    openAppFolder(): Promise<void> {
        return commands.openAppFolder()
    },

    // ── Storage / data management ─────────────────────────────────────────────
    // Cache sizes/clears are in bytes; clear commands return the bytes freed.
    getStorageUsage(): Promise<{ thumbnails: number; indexDb: number; news: number }> {
        return commands.getStorageUsage()
    },
    clearThumbnailCache(): Promise<number> {
        return commands.clearThumbnailCache()
    },
    clearIndexCache(): Promise<number> {
        return commands.clearIndexCache()
    },
    clearNewsCache(): Promise<number> {
        return commands.clearNewsCache()
    },
    async resetAppSettings(): Promise<void> {
        await commands.resetAppSettings()
    },

    // Nexus
    // OAuth2 PKCE sign-in: opens the browser to users.nexusmods.com; the result
    // comes back asynchronously via the nexus-oauth:signed-in / failed events.
    async nexusOAuthStart(): Promise<void> {
        await commands.nexusOauthStart()
    },
    isNexusSignedIn(): Promise<boolean> {
        return commands.nexusOauthSignedIn()
    },
    async nexusSignOut(): Promise<void> {
        await commands.nexusOauthSignOut()
    },
    // Whether the OS credential store (Windows Credential Manager / Linux Secret
    // Service) is currently usable. Not Nexus-specific, but Nexus sign-in is the one
    // feature today that needs it, so this is what gates the Settings warning banner.
    secretStoreAvailable(): Promise<boolean> {
        return commands.secretStoreAvailable()
    },
    // GraphQL v2 search, verified live via schema introspection. Empty query omits
    // the name filter (browse-by-sort instead of search). sort is one of
    // "relevance" | "downloads" | "endorsements" | "updatedAt".
    nexusSearchMods(
        gameId: string,
        query: string,
        sort: string,
        offset: number,
        includeAdult: boolean,
        includeTags: string[],
        excludeTags: string[]
    ): Promise<Paginated<ModSummary>> {
        return commands.nexusSearchMods(gameId, query, sort, offset, includeAdult, {
            include: includeTags,
            exclude: excludeTags,
        })
    },
    nexusListTags(gameId: string, includeAdult: boolean): Promise<ModTag[]> {
        return commands.nexusListTags(gameId, includeAdult)
    },
    nexusGetModDetail(gameId: string, modId: number): Promise<Mod> {
        return commands.nexusGetModDetail(gameId, modId)
    },
    nexusInstalledMods(gameId: string, modIds: number[]): Promise<ModSummary[]> {
        return commands.nexusInstalledMods(gameId, modIds)
    },
    nexusCheckInstalled(
        gameId: string,
        modId: number,
        fileIds: number[]
    ): Promise<NexusFileCheck[]> {
        return commands.nexusCheckInstalled(gameId, modId, fileIds)
    },
    // REST v1 /mods/{id}/files.json. Files carry no direct download_url for a free
    // account, only a per-file link to the Nexus site's Mod Manager Download button.
    nexusListModFiles(gameId: string, modId: number): Promise<Paginated<ModFile>> {
        return commands.nexusListModFiles(gameId, modId)
    },
    // Archive-level MD5 lookup for a dropped file, ahead of installDroppedFile. A
    // notFound or ambiguous result is not an error - the caller falls through to
    // the existing unidentified install path either way.
    identifyDroppedArchive(gameId: string, path: string): Promise<NexusArchiveIdentity> {
        return commands.identifyDroppedArchive(gameId, path)
    },

    // ── Analytics ────────────────────────────────────────────────────────────────
    // Fire-and-forget: the Rust side gates on consent and swallows errors, so callers
    // never need to await or catch.
    trackEvent(name: string, params?: Record<string, string | number | boolean>): Promise<void> {
        return commands.trackEvent(name, params ?? {})
    },
    getAnalyticsConsent(): Promise<AnalyticsConsent> {
        return commands.getAnalyticsConsent()
    },
    setAnalyticsLanguage(appLocale: string, systemLocale: string): Promise<void> {
        return commands.setAnalyticsLanguage(appLocale, systemLocale)
    },
    async setAnalyticsConsent(enabled: boolean): Promise<void> {
        await commands.setAnalyticsConsent(enabled)
    },
    setDiscordPresenceEnabled(enabled: boolean): Promise<void> {
        return commands.setDiscordPresenceEnabled(enabled)
    },
    updateDiscordPresence(game: string): Promise<void> {
        return commands.updateDiscordPresence(game)
    },

    // ── Installed mods ─────────────────────────────────────────────────────────
    getInstalled(gameId: string): Promise<{
        mods: InstalledMod[]
        folders: ModFolder[]
        modsHidden: boolean
        stateUnreadable: boolean
        stateNewer: boolean
        resourceError?: string | null
        resourceRecoveryPending: boolean
    }> {
        return commands.getInstalled(gameId) as unknown as Promise<{
            mods: InstalledMod[]
            folders: ModFolder[]
            modsHidden: boolean
            stateUnreadable: boolean
            stateNewer: boolean
            resourceError?: string | null
            resourceRecoveryPending: boolean
        }>
    },
    async openModsFolder(gameId: string): Promise<void> {
        await commands.openModsFolder(gameId)
    },
    listModFolders(gameId: string): Promise<ModFolderInfo[]> {
        return commands.listModFolders(gameId)
    },
    async openModFolder(gameId: string, tag: string): Promise<void> {
        await commands.openModFolder(gameId, tag)
    },
    installMod(
        modId: number,
        gamePath: string,
        gameId: string,
        fileId?: number
    ): Promise<InstallOutcome> {
        return trackModInstall({ gameId, source: 'modworkshop', modId, fileId }, () =>
            commands.installMod(modId, fileId ?? null, gamePath, null, gameId)
        )
    },
    installDroppedFile(
        path: string,
        gamePath: string,
        gameId: string,
        folderId?: string
    ): Promise<InstallOutcome> {
        return trackInstallOutcome(
            commands.installDroppedFile(path, gamePath, folderId ?? null, gameId)
        )
    },
    installModFile(
        modId: number,
        modName: string,
        fileId: number,
        downloadUrl: string,
        fileType: string,
        modVersion: string,
        gamePath: string,
        gameId: string
    ): Promise<InstallOutcome> {
        return trackModInstall({ gameId, source: 'modworkshop', modId, fileId }, () =>
            commands.installFile(
                modId,
                modName,
                fileId,
                downloadUrl,
                fileType,
                modVersion,
                gamePath,
                gameId
            )
        )
    },
    async prepareArchiveEntries(
        archiveHandle: string,
        entries: PrepareArchiveEntry[],
        gameId: string,
        entryKind?: string
    ): Promise<void> {
        await commands.prepareArchiveEntries(archiveHandle, entries, gameId, entryKind ?? null)
    },
    async discardStagedArchive(archiveHandle: string): Promise<void> {
        await commands.discardStagedArchive(archiveHandle)
        finishArchiveInstall(archiveHandle)
    },
    getIndexModFiles(modId: number, gameId: string): Promise<IndexModFile[]> {
        return commands.getIndexModFiles(modId, gameId)
    },

    listPakAssets(gameId: string, uid: string): Promise<PakAsset[]> {
        return commands.listPakAssets(gameId, uid)
    },

    // ── News ───────────────────────────────────────────────────────────────────
    fetchNews(gameId: string): Promise<NewsResult> {
        return commands.fetchNews(gameId)
    },
    refreshNews(gameId: string): Promise<NewsResult> {
        return commands.refreshNews(gameId)
    },
    fetchNewsPage(gameId: string, page: number): Promise<NewsResult> {
        return commands.fetchNewsPage(gameId, page)
    },
    installFromZipEntry(
        archiveHandle: string,
        entryId: number,
        modId: number,
        modName: string,
        fileId: number,
        fileType: string,
        modVersion: string,
        gamePath: string,
        gameId: string,
        folderId?: string | null,
        locationTag?: string,
        entryKind?: string
    ): Promise<void> {
        return trackArchiveInstall(archiveHandle, () =>
            commands.installFromZipEntry({
                archiveHandle,
                entryId,
                modId,
                modName,
                fileId,
                fileType,
                modVersion,
                gamePath,
                folderId: folderId ?? null,
                gameId,
                locationTag: locationTag ?? null,
                entryKind: entryKind ?? null,
            })
        )
    },
    installConfirmedLoader(
        archiveHandle: string,
        gameId: string,
        gamePath: string,
        page: LoaderPage | null
    ): Promise<void> {
        return completeArchiveInstall(archiveHandle, () =>
            commands.installConfirmedLoader({ archiveHandle, gameId, gamePath, page })
        )
    },
    installCbFlatArchive(
        archiveHandle: string,
        modId: number,
        modName: string,
        fileId: number,
        fileType: string,
        modVersion: string,
        gamePath: string,
        folderId?: string | null
    ): Promise<void> {
        return completeArchiveInstall(archiveHandle, () =>
            commands.installCbFlatArchive(
                archiveHandle,
                modId,
                modName,
                fileId,
                fileType,
                modVersion,
                gamePath,
                folderId ?? null
            )
        )
    },
    installHostPack(
        archiveHandle: string,
        entryName: string,
        modId: number,
        modName: string,
        fileId: number,
        fileType: string,
        modVersion: string,
        gamePath: string,
        hostModId: number,
        hostSubpath: string,
        gameId: string
    ): Promise<void> {
        return trackArchiveInstall(archiveHandle, () =>
            commands.installHostPack({
                archiveHandle,
                entryName,
                modId,
                modName,
                fileId,
                fileType,
                modVersion,
                gamePath,
                hostModId,
                hostSubpath,
                gameId,
            })
        )
    },
    async uninstallMod(uid: string, gamePath: string, gameId: string): Promise<void> {
        await commands.uninstallMod(gamePath, uid, gameId)
    },
    async enableMod(uid: string, gamePath: string, gameId: string): Promise<void> {
        await commands.enableMod(gamePath, uid, gameId)
    },
    async disableMod(uid: string, gamePath: string, gameId: string): Promise<void> {
        await commands.disableMod(gamePath, uid, gameId)
    },
    // chosenFile answers an earlier ambiguous outcome with one of its matches.
    identifyModViaNexusContent(
        uid: string,
        gamePath: string,
        gameId: string,
        chosenFile?: number
    ): Promise<NexusContentIdentifyOutcome> {
        return commands.identifyModViaNexusContent(gamePath, uid, gameId, chosenFile ?? null)
    },
    async moveCrimeBossModTarget(uid: string, gamePath: string): Promise<void> {
        await commands.moveCrimebossModTarget(gamePath, uid)
    },
    async reorderModsInFolder(
        folderId: string | null,
        orderedUids: string[],
        gamePath: string,
        gameId: string
    ): Promise<void> {
        await commands.reorderInFolder(gamePath, folderId, orderedUids, gameId)
    },
    async moveModToFolder(
        uid: string,
        targetFolderId: string | null,
        targetPosition: number,
        gamePath: string,
        gameId: string
    ): Promise<void> {
        await commands.moveToFolder(gamePath, uid, targetFolderId, targetPosition, gameId)
    },
    async reorderChildren(
        parentId: string | null,
        items: TopLevelItem[],
        gamePath: string,
        gameId: string
    ): Promise<void> {
        await commands.reorderChildren(gamePath, parentId, items, gameId)
    },
    async moveFolder(
        folderId: string,
        targetParentId: string | null,
        gamePath: string,
        gameId: string
    ): Promise<void> {
        await commands.moveFolder(gamePath, folderId, targetParentId, gameId)
    },
    createFolder(
        displayName: string,
        parentId: string | null,
        gamePath: string,
        gameId: string
    ): Promise<ModFolder> {
        return commands.createFolder(gamePath, displayName, parentId, gameId)
    },
    async renameFolder(
        folderId: string,
        displayName: string,
        gamePath: string,
        gameId: string
    ): Promise<void> {
        await commands.renameFolder(gamePath, folderId, displayName, gameId)
    },
    async deleteFolder(folderId: string, gamePath: string, gameId: string): Promise<void> {
        await commands.deleteFolder(gamePath, folderId, gameId)
    },

    listProfiles(gameId: string, gamePath: string): Promise<ProfileList> {
        return commands.listProfiles(gameId, gamePath)
    },
    exportProfileShare(
        gameId: string,
        gamePath: string,
        profileId: string
    ): Promise<ExportedProfileShare> {
        return commands.exportProfileShare(gameId, gamePath, profileId)
    },
    parseProfileShare(input: string): Promise<ProfileShare> {
        return commands.parseProfileShare(input)
    },
    previewProfileShare(
        input: string,
        gameId: string,
        gamePath: string
    ): Promise<ProfileSharePreview> {
        return commands.previewProfileShare(input, gameId, gamePath)
    },
    importProfileShare(
        input: string,
        gameId: string,
        gamePath: string,
        name: string,
        choices: Record<number, number>
    ): Promise<ProfileImportResult> {
        return commands.importProfileShare(input, gameId, gamePath, name, choices)
    },
    onProfileImportProgress(
        callback: (
            progress: ProfileImportResult['members'][number] & { done: number; total: number }
        ) => void
    ): () => void {
        return onEvent('profile-share:import-progress', callback)
    },
    onProfileShareProgress(
        callback: (progress: { done: number; total: number }) => void
    ): () => void {
        return onEvent('profile-share:progress', callback)
    },
    onNexusInstallComplete(
        callback: (installed: { gameId: string; modId: number; fileId: number }) => void
    ): () => void {
        return onEvent('nxm:install-complete', callback)
    },
    saveProfileShareFile(
        gameId: string,
        gamePath: string,
        profileId: string,
        title: string
    ): Promise<number | null> {
        return commands.saveProfileShareFile(gameId, gamePath, profileId, title)
    },
    openProfileShareFile(title: string): Promise<string | null> {
        return commands.openProfileShareFile(title)
    },
    pendingShareMemberFiles(
        gameId: string,
        gamePath: string,
        memberKey: number
    ): Promise<PreviewFile[]> {
        return commands.pendingShareMemberFiles(gameId, gamePath, memberKey)
    },
    choosePendingShareFile(
        gameId: string,
        gamePath: string,
        memberKey: number,
        fileId: number
    ): Promise<PendingShareMember> {
        return commands.choosePendingShareFile(gameId, gamePath, memberKey, fileId)
    },
    installPendingShareMember(
        gameId: string,
        gamePath: string,
        memberKey: number
    ): Promise<MemberOutcome> {
        return commands.installPendingShareMember(gameId, gamePath, memberKey)
    },
    async dismissPendingShareMember(
        gameId: string,
        gamePath: string,
        memberKey: number
    ): Promise<void> {
        await commands.dismissPendingShareMember(gameId, gamePath, memberKey)
    },
    createProfile(
        gameId: string,
        gamePath: string,
        name: string,
        source: ProfileSource
    ): Promise<ProfileSummary> {
        return commands.createProfile(gameId, gamePath, name, source)
    },
    async renameProfile(
        gameId: string,
        gamePath: string,
        profileId: string,
        name: string
    ): Promise<void> {
        await commands.renameProfile(gameId, gamePath, profileId, name)
    },
    async deleteProfile(gameId: string, gamePath: string, profileId: string): Promise<void> {
        await commands.deleteProfile(gameId, gamePath, profileId)
    },
    async switchProfile(gameId: string, gamePath: string, profileId: string): Promise<void> {
        await commands.switchProfile(gameId, gamePath, profileId)
    },

    listLeftoverFiles(gameId: string): Promise<LeftoverFiles[]> {
        return commands.listLeftoverFiles(gameId)
    },

    async deleteLeftoverFiles(sets: LeftoverFiles[], gameId: string): Promise<void> {
        await commands.deleteLeftoverFiles(gameId, sets)
    },

    checkPluginInstalls(gameId: string): Promise<PluginInstallReport> {
        return commands.checkPluginInstalls(gameId)
    },

    isPd2Diesel3(gamePath: string): Promise<boolean> {
        return commands.isPd2Diesel3(gamePath)
    },

    // ── Mod loaders (registry-driven) ──────────────────────────────────────────
    // The registry (src-tauri/src/commands/loaders.rs) owns which loaders exist, the
    // modworkshop ids they are published under, and which games they serve, so the
    // renderer reads it instead of restating those tables.
    listLoaders(): Promise<LoaderInfo[]> {
        return commands.listLoaders()
    },
    // The source registry: which sources exist, the games each serves, and the id each
    // knows a game by. Replaces per-source fields on the game spec.
    listSources(): Promise<SourceInfo[]> {
        return commands.listSources()
    },
    checkLoader(loaderId: string, gameId: string, gamePath: string): Promise<boolean> {
        return commands.checkLoader(loaderId, gameId, gamePath)
    },
    ue4ssPresence(gameId: string, gamePath: string): Promise<LoaderPresence> {
        return commands.ue4ssPresence(gameId, gamePath)
    },
    ue4ssPlan(gameId: string, gamePath: string): Promise<ReplacementPlan> {
        return commands.ue4ssPlan(gameId, gamePath)
    },
    async uninstallUe4ss(gameId: string, gamePath: string): Promise<void> {
        await commands.uninstallUe4ss(gameId, gamePath)
    },
    async installLoader(loaderId: string, gamePath: string): Promise<void> {
        await commands.installLoader(loaderId, gamePath)
    },

    // ── Launchers & system ─────────────────────────────────────────────────────
    isGameRunning(gameId: string): Promise<boolean> {
        return commands.isGameRunning(gameId)
    },
    getGameLaunchStatus(gameId: string): Promise<GameLaunchStatus> {
        return commands.getGameLaunchStatus(gameId)
    },
    cancelDownload(downloadId: string): Promise<void> {
        return commands.cancelDownload(downloadId)
    },
    async cancelPendingGameLaunch(gameId: string): Promise<void> {
        await commands.cancelPendingGameLaunch(gameId)
    },
    async stopGame(gameId: string): Promise<void> {
        await commands.stopGame(gameId)
    },
    launchModded(gameId: string): Promise<SisrLaunchIssue | null> {
        return commands.launchGame(gameId)
    },
    launchWithoutMods(gameId: string): Promise<SisrLaunchIssue | null> {
        return commands.launchWithoutMods(gameId)
    },
    async restoreMods(gameId: string): Promise<void> {
        await commands.restoreMods(gameId)
    },
    getDetectedInstalls(gameId: string): Promise<DetectedInstall[]> {
        return commands.detectedInstalls(gameId)
    },
    detectInstalledGames(): Promise<string[]> {
        return commands.detectInstalledGames()
    },
    openExternal(url: string): Promise<void> {
        return commands.shellOpenExternal(url)
    },
    async openGameFolder(gameId: string): Promise<void> {
        await commands.openGameFolder(gameId)
    },
    getSisrStatus(): Promise<SisrStatus> {
        return commands.getSisrStatus()
    },
    async setAutoLaunchSisr(enabled: boolean): Promise<void> {
        await commands.setAutoLaunchSisr(enabled)
    },

    // ── Events ─────────────────────────────────────────────────────────────────
    onInstallScan(callback: (info: { phase: string; total: number }) => void): () => void {
        return onEvent<{ phase: string; total: number }>('installed:scan', callback)
    },
    onNexusOAuthCallbackReceived(callback: () => void): () => void {
        return onEvent<null>('nexus-oauth:callback-received', () => callback())
    },
    onNexusOAuthSignedIn(callback: () => void): () => void {
        return onEvent<null>('nexus-oauth:signed-in', () => callback())
    },
    onNexusSignedOut(callback: () => void): () => void {
        return onEvent<null>('nexus-oauth:signed-out', () => callback())
    },
    onNexusOAuthFailed(callback: (error: string) => void): () => void {
        return onEvent<string>('nexus-oauth:failed', callback)
    },
    // The backend discarded a stored sign-in that can no longer be refreshed (see
    // nexus_oauth.rs's end_session). Distinct from onNexusOAuthFailed, which reports a
    // sign-in attempt the user just made: this arrives unprompted, so every surface that
    // reports sign-in state has to react rather than keep claiming to be signed in.
    onNexusSessionExpired(callback: () => void): () => void {
        return onEvent<null>('nexus-oauth:expired', () => callback())
    },
    // An nxm download carrying movies or Engine.ini presets installs nothing until reviewed.
    // nxm:install-complete follows only once something from the review is actually installed.
    onNxmResourceReview(callback: (info: NxmResourceReview) => void): () => void {
        // A link that launched Modrex can reach its review before this listener exists.
        // Rust holds those reviews until they are taken, which must happen after registration.
        return onEvent<NxmResourceReview>('nxm:resource-review', callback, () => {
            commands.takeEarlyNxmReviews().then(
                (reviews) => reviews.forEach((review) => callback(review)),
                (error) => logError('Early Nexus reviews could not be read: ' + String(error))
            )
        })
    },
    // A modrex://mod link from a mod author's "Open in Modrex" badge. One that launched
    // Modrex arrives before this listener exists, and Rust holds it until it is taken.
    onOpenModLink(callback: (event: OpenModEvent) => void): () => void {
        // A live link that lands while the early one is being taken is the newer click.
        let liveArrived = false
        const live = (event: OpenModEvent) => {
            liveArrived = true
            callback(event)
        }
        return onEvent<OpenModEvent>('open-mod', live, () => {
            commands.takeEarlyOpenMod().then(
                (event) => event && !liveArrived && callback(event),
                (error) => logError('Early mod link could not be read: ' + String(error))
            )
        })
    },
    onUpdateAvailable(
        callback: (info: {
            version: string
            strategy: 'auto' | 'manual' | 'browser'
            body: string
            releaseUrl: string
        }) => void
    ): () => void {
        return onEvent('updater:update-available', callback)
    },
    onUpdateProgress(callback: (percent: number) => void): () => void {
        return onEvent<number>('updater:update-progress', callback)
    },
    onUpdateReady(callback: () => void): () => void {
        return onEvent<void>('updater:update-ready', () => callback())
    },
    onSupportPromptEligible(callback: () => void): () => void {
        return onEvent<void>('support-prompt:eligible', () => callback())
    },
    // Native OS file-drop paths (dragDropEnabled: true). 'enter'/'over' fire while files
    // hover the window; 'drop' delivers the final absolute paths; 'leave' on cancel.
    onFileDrop(
        callback: (info: { type: 'enter' | 'over' | 'drop' | 'leave'; paths: string[] }) => void
    ): () => void {
        let unlistenFn: (() => void) | null = null
        let cancelled = false
        void getCurrentWebview()
            .onDragDropEvent((event) => {
                const p = event.payload
                callback({ type: p.type, paths: 'paths' in p ? p.paths : [] })
            })
            .then((fn) => {
                if (cancelled) fn()
                else unlistenFn = fn
            })
        return () => {
            cancelled = true
            unlistenFn?.()
        }
    },

    // ── Thumbnails ─────────────────────────────────────────────────────────────
    getThumbnail(filename: string, size: ThumbnailSize = 'small'): Promise<string> {
        return commands.getThumbnail(filename, size)
    },

    // ── Updater ────────────────────────────────────────────────────────────────
    async download(): Promise<void> {
        await commands.downloadUpdate()
    },
    async installUpdate(): Promise<void> {
        await commands.installUpdate()
    },
    appUpdatesSupported(): Promise<boolean> {
        return commands.appUpdatesSupported()
    },
    checkForUpdates(): Promise<string | null> {
        return commands.checkForUpdate()
    },
    checkAfterStartupGate(): Promise<string | null> {
        return commands.checkAfterStartupGate()
    },
    getUpdateChannel(): Promise<UpdateChannel> {
        return commands.getUpdateChannel()
    },
    async setUpdateChannel(channel: UpdateChannel): Promise<void> {
        await commands.setUpdateChannel(channel)
    },
    installNightly(): Promise<boolean> {
        return commands.installNightly()
    },

    // ── Window controls (custom title bar) ─────────────────────────────────────
    windowMinimize(): Promise<void> {
        return getCurrentWindow().minimize()
    },
    windowToggleMaximize(): Promise<void> {
        return getCurrentWindow().toggleMaximize()
    },
    windowClose(): Promise<void> {
        return getCurrentWindow().close()
    },
    windowIsMaximized(): Promise<boolean> {
        return getCurrentWindow().isMaximized()
    },
    windowStartResizeDragging(direction: ResizeDirection): Promise<void> {
        return getCurrentWindow().startResizeDragging(direction)
    },
    onWindowResized(callback: () => void): () => void {
        let unlisten: (() => void) | null = null
        let cancelled = false
        void getCurrentWindow()
            .onResized(() => callback())
            .then((fn) => {
                if (cancelled) fn()
                else unlisten = fn
            })
        return () => {
            cancelled = true
            unlisten?.()
        }
    },
}
