import { ScrollArea } from './ScrollArea'
import { useState, useMemo, useEffect, useRef, useId } from 'react'
import { TITLE_ROW_H } from './pageHeader'
import { Button } from './ui/Button'
import { SearchClearButton } from './ui/SearchClearButton'
import { EmptyState } from './ui/EmptyState'
import {
    X,
    Search,
    LayoutGrid,
    List,
    FolderOpen,
    PackageOpen,
    SearchX,
    FolderPlus,
    RefreshCw,
    Activity,
} from 'lucide-react'
import { getLocale, t } from '../i18n'
import { Tooltip } from './Tooltip'
import { useInstallChoiceOpen } from '../installChoices'
import { clearInstallError, useFailedSourceInstall } from '../installState'
import { Ue4ssRemoveModal } from './Ue4ssRemoveModal'
import { MoveCrimeBossTargetModal } from './MoveCrimeBossTargetModal'
import { UpdatesModal } from './UpdatesModal'
import { HealthCheckModal, type Leftovers } from './HealthCheckModal'
import { DeleteFolderModal } from './DeleteFolderModal'
import { FolderSection, NewFolderInput } from './FolderSection'
import { InstalledRow } from './InstalledRow'
import { SkeletonCard } from './SkeletonCard'
import { SkeletonListRow } from './SkeletonListRow'
import { ResourceRecoveryDialog } from './ResourceRecoveryDialog'
import { MisplacedPluginsBanner } from './MisplacedPluginsBanner'
import { InstalledProvider } from './InstalledContext'
import {
    InstalledTabBar,
    installedTabId,
    installedTabPanelId,
    type InstalledTab,
} from './InstalledTabBar'
import { folderLabel } from './folderLabel'
import type { InstalledMod, ModFolder, GameId } from '../../../shared/types'
import { GAME_STORAGE_KEY, GAMES } from '../../../shared/types'
import { useModData } from '../hooks/useModData'
import { useDragDrop } from '../hooks/useDragDrop'
import { useFolderActions } from '../hooks/useFolderActions'
import { useModActions } from '../hooks/useModActions'
import { UpdateFileModal } from './UpdateFileModal'
import { NexusMatchModal } from './NexusMatchModal'
import {
    computeChildren,
    groupChildren,
    normalizeModScopes,
    foldersEmptiedByNormalize,
    filterInstalled,
    getAllModsInFolder,
    modworkshopRemoteIds,
    identityKey,
    withDeclaredMetadata,
    type ModGroup,
} from '../hooks/installedUtils'
import { checkMissingDependencies, type HealthItem } from '../hooks/healthCheck'
import {
    GAME_FILES_TAB,
    activeTabKey,
    filesOnOtherTabs,
    foldersHoldingMods,
    installedTabKey,
    needsAttention,
    orderedTabKeys,
} from '../hooks/installedTabs'
import { loadLoaderRegistry, loadersForGame } from '../loaders'
import { api, type LoaderInfo, type ModFolderInfo } from '../api'

type ViewMode = 'grid' | 'list'

type Locations = { targets: ModFolderInfo[]; loaders: LoaderInfo[] }

// Targets are compiled package data and the loader registry is fixed for the session.
const locationsCache = new Map<GameId, Locations>()

function uniqueModCount(mods: InstalledMod[]): number {
    return new Set(mods.map(identityKey)).size
}

function getSavedViewMode(): ViewMode {
    const saved = localStorage.getItem(`modrex:${GAME_STORAGE_KEY}:installed-view`)
    return saved === 'list' ? 'list' : 'grid'
}

interface Props {
    activeGame: GameId
    gamePath: string | null
    installed: InstalledMod[]
    folders: ModFolder[]
    installedReady: boolean
    isActive: boolean
    onRefreshInstalled: () => Promise<void>
    onOpenDetail: (modId: number, source?: 'nexus') => void
    // Shared mods the active profile is still waiting for, listed by the profile menu.
    pendingShared: number
    onShowPendingShared: () => void
}

export function InstalledPage({
    activeGame,
    gamePath,
    installed: tracked,
    folders,
    installedReady,
    isActive,
    onRefreshInstalled,
    onOpenDetail,
    pendingShared,
    onShowPendingShared,
}: Props) {
    // Applied once here so search, grouping and every row agree on what a mod is called.
    const installed = useMemo(() => tracked.map(withDeclaredMetadata), [tracked])
    const [viewMode, setViewMode] = useState<ViewMode>(getSavedViewMode)
    const [scanPhase, setScanPhase] = useState<{ phase: string; total: number } | null>(null)
    const { modData, failedIds, updatable, updateVersions, nexusUpdateFiles } = useModData(
        installed,
        GAMES[activeGame].workshopId,
        activeGame
    )
    const [showUpdates, setShowUpdates] = useState(false)
    const [showHealth, setShowHealth] = useState(false)
    const [recoveryResource, setRecoveryResource] = useState<InstalledMod | null>(null)
    const [checkingHealth, setCheckingHealth] = useState(false)
    const [healthProgress, setHealthProgress] = useState<{ checked: number; total: number } | null>(
        null
    )
    const [healthMissingDeps, setHealthMissingDeps] = useState<HealthItem[]>([])
    const [healthLeftovers, setHealthLeftovers] = useState<Leftovers>({ sets: [], error: null })
    const cancelHealthRef = useRef(false)
    const showDepsTab = !!gamePath && modworkshopRemoteIds(installed).length > 0

    useEffect(() => {
        return api.onInstallScan((info) => setScanPhase(info))
    }, [])

    function cancelHealthCheck() {
        cancelHealthRef.current = true
        setCheckingHealth(false)
        setHealthProgress(null)
    }

    // Runs eagerly on click rather than lazily inside the modal, since the dependency check
    // a network fetch per mod, so the modal only opens once the full report is ready.
    async function runHealthCheck() {
        if (checkingHealth) return
        cancelHealthRef.current = false
        setCheckingHealth(true)
        const positiveIds = modworkshopRemoteIds(installed)
        setHealthProgress(positiveIds.length > 0 ? { checked: 0, total: positiveIds.length } : null)
        try {
            const [deps, leftovers] = await Promise.all([
                gamePath
                    ? checkMissingDependencies(
                          installed,
                          positiveIds,
                          gamePath,
                          activeGame,
                          (checked, total) => setHealthProgress({ checked, total })
                      )
                    : Promise.resolve([]),
                loadLeftovers(),
            ])
            if (!cancelHealthRef.current) {
                setHealthMissingDeps(deps)
                setHealthLeftovers(leftovers)
                setShowHealth(true)
            }
        } finally {
            setHealthProgress(null)
            setCheckingHealth(false)
        }
    }
    async function loadLeftovers(): Promise<Leftovers> {
        try {
            return { sets: await api.listLeftoverFiles(activeGame), error: null }
        } catch (e) {
            return { sets: [], error: String(e) }
        }
    }

    // Two api.getInstalled calls: onRefreshInstalled updates App state but doesn't
    // return the fresh list, so we fetch once more (local filesystem, ~2ms).
    async function handleDepInstalled() {
        if (!gamePath) return
        await onRefreshInstalled()
        const fresh = await api.getInstalled(activeGame)
        const positiveIds = modworkshopRemoteIds(fresh.mods)
        const deps = await checkMissingDependencies(fresh.mods, positiveIds, gamePath, activeGame)
        setHealthMissingDeps(deps)
    }

    // Loaders route their mods to a tab, so the targets are only taken once the loader
    // registry has landed, and the page stays a single list until both have.
    const [locations, setLocations] = useState<Locations | null>(
        () => locationsCache.get(activeGame) ?? null
    )
    const [locationsError, setLocationsError] = useState<string | null>(null)
    useEffect(() => {
        if (locationsCache.has(activeGame)) return
        let cancelled = false
        Promise.all([api.listModFolders(activeGame), loadLoaderRegistry()]).then(
            ([targets]) => {
                const resolved = { targets, loaders: loadersForGame(activeGame) }
                locationsCache.set(activeGame, resolved)
                if (!cancelled) setLocations(resolved)
            },
            (error: unknown) => {
                if (!cancelled) setLocationsError(String(error))
            }
        )
        return () => {
            cancelled = true
        }
    }, [activeGame])
    const targets = locations?.targets
    const primaryTag = targets?.[0]?.tag

    const tabOf = useMemo(() => {
        const byUid = new Map<string, string>()
        if (!locations || !primaryTag) return byUid
        const targetTags = locations.targets.map((target) => target.tag)
        const hosts = new Map<string, InstalledMod>()
        for (const mod of installed) {
            if (
                (mod.source ?? 'modworkshop') !== 'modworkshop' ||
                mod.location?.startsWith('host:')
            )
                continue
            if (mod.remoteId && !hosts.has(mod.remoteId)) hosts.set(mod.remoteId, mod)
        }
        for (const m of installed) {
            byUid.set(m.uid, installedTabKey(m, hosts, primaryTag, locations.loaders, targetTags))
        }
        return byUid
    }, [installed, primaryTag, locations])
    const tabKeys = useMemo(
        () =>
            orderedTabKeys(
                (targets ?? []).map((target) => target.tag),
                tabOf.values()
            ),
        [targets, tabOf]
    )

    const tabStorageKey = `modrex:${GAMES[activeGame].storageKey}:installed-tab`
    const [savedTab, setSavedTab] = useState(() => localStorage.getItem(tabStorageKey))
    // Null while the page has one location, which renders the whole library as one list.
    const activeTab = activeTabKey(tabKeys, savedTab)
    // App folders live in the primary target's tree, so only its tab creates, renames, moves
    // or deletes them. Another tab shows the folders holding its own mods, read-only. A game
    // whose mods are laid over the game folder has no such tree and no app folders at all.
    const foldersEditable =
        GAMES[activeGame].appFolders && (activeTab === null || activeTab === primaryTag)
    const tabMods = useMemo(
        () =>
            activeTab === null
                ? installed
                : installed.filter((m) => tabOf.get(m.uid) === activeTab),
        [installed, tabOf, activeTab]
    )
    const tabFolders = useMemo(
        () => (foldersEditable ? folders : foldersHoldingMods(tabMods, folders)),
        [foldersEditable, folders, tabMods]
    )

    const [filterQuery, setFilterQuery] = useState('')
    // Which group's ManageFilesModal is open. Lives here (not in InstalledModItem)
    // because items remount when their uid-derived keys shift after a deletion.
    const [manageFilesKey, setManageFilesKey] = useState<string | null>(null)

    const {
        loadingMod,
        reinstallError,
        clearReinstallError,
        reinstallChoice,
        chooseReinstallFile,
        clearReinstallChoice,
        modActionError,
        clearModActionError,
        refreshing,
        removingLoader,
        clearRemovingLoader,
        movingCrimeBossTarget,
        crimeBossMoveBusy,
        crimeBossMoveError,
        identifyNexusResult,
        dismissIdentifyNexusResult,
        handleRefresh,
        handleUninstall,
        handleEnable,
        handleDisable,
        handleReinstall,
        handleIdentifyViaNexus,
        nexusChoice,
        clearNexusChoice,
        requestMoveCrimeBossTarget,
        confirmMoveCrimeBossTarget,
        cancelMoveCrimeBossTarget,
    } = useModActions(gamePath, onRefreshInstalled, activeGame)

    const choiceOpen = useInstallChoiceOpen()
    // A Nexus download fails after its start returned, often once the Updates dialog that
    // started it has closed, so this page reports it.
    const failedNexusInstall = useFailedSourceInstall(activeGame, 'nexus')

    const folderActions = useFolderActions(gamePath, folders, onRefreshInstalled, activeGame)

    const {
        dragItem,
        dropTarget,
        dropError,
        clearDropError,
        cancelDrag,
        scrollContainerRef,
        onModPointerDown,
        onFolderPointerDown,
    } = useDragDrop({
        tabMods,
        folders,
        gamePath,
        modData,
        onRefreshInstalled,
        activeGame,
    })

    const query = filterQuery.trim()
    const isFiltering = query.length > 0
    const filtered = useMemo(
        () => (query.length > 0 ? filterInstalled(installed, folders, query) : null),
        [installed, folders, query]
    )
    const matchedMods = filtered?.mods ?? installed
    const displayMods = useMemo(
        () =>
            activeTab === null
                ? matchedMods
                : matchedMods.filter((m) => tabOf.get(m.uid) === activeTab),
        [matchedMods, tabOf, activeTab]
    )
    // The folders holding this tab's matches, so a folder whose matches are all on another
    // tab does not show here as an empty drop zone.
    const visibleFolderIds = useMemo(
        () =>
            isFiltering
                ? new Set(foldersHoldingMods(displayMods, folders).map((folder) => folder.id))
                : undefined,
        [isFiltering, displayMods, folders]
    )

    const totalUniqueMods = uniqueModCount(tabMods)
    const filteredUniqueMods = uniqueModCount(displayMods)

    const tabs = useMemo((): InstalledTab[] => {
        if (activeTab === null) return []
        return tabKeys.map((key) => {
            const mods = installed.filter((m) => tabOf.get(m.uid) === key)
            const matches = matchedMods.filter((m) => tabOf.get(m.uid) === key)
            return {
                key,
                label:
                    key === GAME_FILES_TAB
                        ? t('installed.tabs.gameFiles')
                        : folderLabel(targets!.find((target) => target.tag === key)!),
                count: uniqueModCount(matches),
                hasProblem: mods.some(needsAttention),
            }
        })
    }, [activeTab, tabKeys, installed, matchedMods, tabOf, targets])
    const otherTabMatch = isFiltering
        ? tabs.find((tab) => tab.key !== activeTab && tab.count > 0)
        : undefined
    const activeTabLabel = tabs.find((tab) => tab.key === activeTab)?.label

    const listFormatter = new Intl.ListFormat(getLocale(), { type: 'conjunction' })

    // Labels of the given tab keys in tab order, as one localized list.
    function listTabs(keys: Set<string>): string {
        const labels = tabs.filter((tab) => keys.has(tab.key)).map((tab) => tab.label)
        return listFormatter.format(labels)
    }

    // Each card acts on its mod's whole file set, so it carries the files on other tabs and
    // names those tabs.
    const elsewhereByIdentity = new Map<string, { files: InstalledMod[]; tabs: string }>()
    if (activeTab !== null) {
        for (const [key, entry] of filesOnOtherTabs(installed, tabOf, activeTab)) {
            elsewhereByIdentity.set(key, {
                files: entry.files,
                tabs: listTabs(new Set(entry.tabKeys)),
            })
        }
    }

    // Deleting a folder moves its contents to the parent in every target, so the confirmation
    // names the other tabs whose mods move with it.
    function deletingFolderOtherTabs(folderId: string): string | null {
        if (activeTab === null) return null
        const affected = new Set(
            getAllModsInFolder(installed, folders, folderId)
                .map((m) => tabOf.get(m.uid)!)
                .filter((tab) => tab !== activeTab)
        )
        return affected.size > 0 ? listTabs(affected) : null
    }

    const tabBaseId = useId()

    function selectTab(key: string) {
        // The drag's drop targets belong to the tab it started on.
        cancelDrag()
        setSavedTab(key)
        localStorage.setItem(tabStorageKey, key)
        scrollContainerRef.current?.scrollTo({ top: 0 })
    }

    function setView(mode: ViewMode) {
        setViewMode(mode)
        localStorage.setItem(`modrex:${GAME_STORAGE_KEY}:installed-view`, mode)
    }

    const renderMods = useMemo(() => normalizeModScopes(displayMods), [displayMods])

    const hiddenFolderIds = useMemo(
        () => foldersEmptiedByNormalize(displayMods, renderMods, tabFolders),
        [displayMods, renderMods, tabFolders]
    )

    const rootChildren = useMemo(
        () => computeChildren(renderMods, tabFolders, null, visibleFolderIds, hiddenFolderIds),
        [renderMods, tabFolders, visibleFolderIds, hiddenFolderIds]
    )

    function renderRootMod(mods: ModGroup, isFolderDropZone = false) {
        const repUid = mods[0].uid
        const isDropBefore =
            isFolderDropZone &&
            dragItem?.kind === 'folder' &&
            dropTarget?.kind === 'before-child' &&
            dropTarget.id === repUid
        const isDropAfter =
            isFolderDropZone &&
            dragItem?.kind === 'folder' &&
            dropTarget?.kind === 'after-child' &&
            dropTarget.id === repUid

        if (viewMode === 'list') {
            return (
                <div
                    key={repUid}
                    data-drop-child={isFolderDropZone ? repUid : undefined}
                    data-parent-id={isFolderDropZone ? '' : undefined}
                >
                    {isDropBefore && <div className="h-0.5 rounded-full bg-accent mx-2 mb-1" />}
                    <InstalledRow mods={mods} />
                    {isDropAfter && <div className="h-0.5 rounded-full bg-accent mx-2 mt-1" />}
                </div>
            )
        }
        return (
            <div key={repUid} className="relative">
                <InstalledRow mods={mods} />
            </div>
        )
    }

    const ctx = {
        modData,
        failedIds,
        viewMode,
        activeGame,
        gamePath,
        isFiltering,
        visibleFolderIds,
        hiddenFolderIds,
        renderMods,
        folders,
        tabFolders,
        foldersEditable,
        elsewhereByIdentity,
        installed,
        onRefreshInstalled,
        onOpenDetail,
        manageFilesKey,
        setManageFilesKey,
        loadingMod,
        reinstallError,
        clearReinstallError,
        handleUninstall,
        handleEnable,
        handleDisable,
        handleReinstall,
        handleIdentifyViaNexus,
        requestMoveCrimeBossTarget,
        folderActions,
        reviewResource: setRecoveryResource,
        dragItem,
        dropTarget,
        onModPointerDown,
        onFolderPointerDown,
    }

    return (
        <InstalledProvider value={ctx}>
            <div className="h-full flex flex-col">
                {reinstallChoice && (
                    <UpdateFileModal
                        gameId={activeGame}
                        mod={reinstallChoice.mod}
                        files={reinstallChoice.files}
                        installed={reinstallChoice.mods}
                        onChoose={(fileId) => void chooseReinstallFile(fileId)}
                        onCancel={clearReinstallChoice}
                    />
                )}
                {nexusChoice && (
                    <NexusMatchModal
                        modName={nexusChoice.mod.name}
                        matches={nexusChoice.matches}
                        onChoose={(fileId) => void handleIdentifyViaNexus(nexusChoice.mod, fileId)}
                        onCancel={clearNexusChoice}
                    />
                )}
                {removingLoader && gamePath && (
                    <Ue4ssRemoveModal
                        gameId={activeGame}
                        gamePath={gamePath}
                        onRefreshInstalled={onRefreshInstalled}
                        onClose={clearRemovingLoader}
                    />
                )}
                {movingCrimeBossTarget && (
                    <MoveCrimeBossTargetModal
                        modName={movingCrimeBossTarget.name}
                        toLegacy={!movingCrimeBossTarget.location}
                        busy={crimeBossMoveBusy}
                        error={crimeBossMoveError}
                        onConfirm={confirmMoveCrimeBossTarget}
                        onCancel={cancelMoveCrimeBossTarget}
                    />
                )}
                <div className="px-6 py-4 border-b border-border shrink-0 flex flex-col gap-3">
                    <div className={`flex items-center justify-between gap-2 ${TITLE_ROW_H}`}>
                        <div className="flex items-center gap-2 min-w-0">
                            <div className="flex items-center gap-2 shrink-0">
                                <h1 className="text-lg font-semibold">{t('installed.title')}</h1>
                                <Tooltip content={t('installed.refresh')}>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        aria-label={t('installed.refresh')}
                                        onClick={handleRefresh}
                                        disabled={refreshing}
                                        className="p-1 rounded bg-surface-hover hover:bg-surface-active disabled:opacity-40 disabled:cursor-not-allowed text-text-subtle hover:text-text transition-colors"
                                    >
                                        <RefreshCw
                                            className={`w-3.5 h-3.5 ${refreshing ? 'animate-spin' : ''}`}
                                        />
                                    </Button>
                                </Tooltip>
                                <Tooltip
                                    content={
                                        checkingHealth
                                            ? t('installed.health.cancel')
                                            : t('installed.health.title')
                                    }
                                >
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        aria-label={
                                            checkingHealth
                                                ? t('installed.health.cancel')
                                                : t('installed.health.title')
                                        }
                                        onClick={
                                            checkingHealth
                                                ? cancelHealthCheck
                                                : () => void runHealthCheck()
                                        }
                                        className="group flex items-center gap-1.5 p-1 rounded transition-colors bg-surface-hover hover:bg-surface-active text-text-subtle hover:text-text cursor-pointer"
                                    >
                                        {checkingHealth ? (
                                            <>
                                                <RefreshCw className="group-hover:hidden w-3.5 h-3.5 animate-spin" />
                                                <X className="hidden group-hover:block w-3.5 h-3.5" />
                                                {healthProgress && (
                                                    <span className="pr-1 text-[10px] font-medium leading-none tabular-nums">
                                                        {healthProgress.checked}/
                                                        {healthProgress.total}
                                                    </span>
                                                )}
                                            </>
                                        ) : (
                                            <Activity className="w-3.5 h-3.5" />
                                        )}
                                    </Button>
                                </Tooltip>
                                {gamePath && activeTab === null && (
                                    <Tooltip content={t('installed.openFolder')}>
                                        <Button
                                            variant="ghost"
                                            size="icon"
                                            aria-label={t('installed.openFolder')}
                                            onClick={() => api.openModsFolder(activeGame)}
                                            className="p-1 rounded bg-surface-hover hover:bg-surface-active text-text-subtle hover:text-text transition-colors"
                                        >
                                            <FolderOpen className="w-3.5 h-3.5" />
                                        </Button>
                                    </Tooltip>
                                )}
                            </div>
                            {activeTab !== null && (
                                <InstalledTabBar
                                    baseId={tabBaseId}
                                    tabs={tabs}
                                    activeKey={activeTab}
                                    onSelect={selectTab}
                                    onOpenFolder={(tag) => api.openModFolder(activeGame, tag)}
                                />
                            )}
                        </div>
                        <div className="flex items-center gap-3 shrink-0">
                            {activeTab === null && installed.length > 0 && (
                                <span className="text-xs text-text-subtle">
                                    {isFiltering
                                        ? t('installed.modCountFiltered', {
                                              count: filteredUniqueMods,
                                              total: totalUniqueMods,
                                          })
                                        : t(
                                              totalUniqueMods === 1
                                                  ? 'installed.modCountSingle'
                                                  : 'installed.modCount',
                                              { count: totalUniqueMods }
                                          )}
                                </span>
                            )}
                            {gamePath && foldersEditable && (
                                <Tooltip content={t('installed.newFolder')}>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        aria-label={t('installed.newFolder')}
                                        onClick={() => folderActions.startCreateFolder(null)}
                                        className="p-1 rounded bg-surface-hover hover:bg-surface-active text-text-subtle hover:text-text transition-colors"
                                    >
                                        <FolderPlus className="w-3.5 h-3.5" />
                                    </Button>
                                </Tooltip>
                            )}
                            <div className="flex items-center gap-1 bg-surface-hover rounded p-0.5">
                                <Tooltip content={t('installed.gridView')}>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        aria-label={t('installed.gridView')}
                                        onClick={() => setView('grid')}
                                        className={`p-1 rounded transition-colors ${viewMode === 'grid' ? 'bg-surface-active text-text' : 'text-text-subtle hover:text-text hover:bg-surface-active/50'}`}
                                    >
                                        <LayoutGrid className="w-3.5 h-3.5" />
                                    </Button>
                                </Tooltip>
                                <Tooltip content={t('installed.listView')}>
                                    <Button
                                        variant="ghost"
                                        size="icon"
                                        aria-label={t('installed.listView')}
                                        onClick={() => setView('list')}
                                        className={`p-1 rounded transition-colors ${viewMode === 'list' ? 'bg-surface-active text-text' : 'text-text-subtle hover:text-text hover:bg-surface-active/50'}`}
                                    >
                                        <List className="w-3.5 h-3.5" />
                                    </Button>
                                </Tooltip>
                            </div>
                        </div>
                    </div>
                    {installed.length > 0 && (
                        <div className="relative flex-1">
                            <Search className="absolute left-2.5 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-text-subtle pointer-events-none" />
                            <input
                                value={filterQuery}
                                onChange={(e) => setFilterQuery(e.target.value)}
                                placeholder={t('installed.filterPlaceholder')}
                                className={`w-full text-sm pl-8 py-1.5 rounded bg-surface-hover border border-border text-text placeholder:text-text-subtle focus:outline-none focus:border-accent transition-colors ${filterQuery ? 'pr-7' : 'pr-3'}`}
                            />
                            {filterQuery && (
                                <SearchClearButton onClick={() => setFilterQuery('')} />
                            )}
                        </div>
                    )}
                </div>

                {locationsError && (
                    <div className="px-6 py-2 shrink-0 flex items-center justify-between gap-3 bg-danger/10 border-b border-danger/30 text-danger text-xs">
                        <span className="truncate">
                            {t('installed.tabs.loadFailed', { error: locationsError })}
                        </span>
                        <button
                            onClick={() => setLocationsError(null)}
                            aria-label={t('common.dismiss')}
                            className="shrink-0 hover:opacity-70 transition-opacity"
                        >
                            <X className="w-3.5 h-3.5" />
                        </button>
                    </div>
                )}
                {modActionError && (
                    <div className="px-6 py-2 shrink-0 flex items-center justify-between gap-3 bg-danger/10 border-b border-danger/30 text-danger text-xs">
                        <span className="truncate">{modActionError}</span>
                        <button
                            onClick={clearModActionError}
                            aria-label={t('common.dismiss')}
                            className="shrink-0 hover:opacity-70 transition-opacity"
                        >
                            <X className="w-3.5 h-3.5" />
                        </button>
                    </div>
                )}
                {dropError && (
                    <div className="px-6 py-2 shrink-0 flex items-center justify-between gap-3 bg-danger/10 border-b border-danger/30 text-danger text-xs">
                        <span className="truncate">{dropError}</span>
                        <button
                            onClick={clearDropError}
                            aria-label={t('common.dismiss')}
                            className="shrink-0 hover:opacity-70 transition-opacity"
                        >
                            <X className="w-3.5 h-3.5" />
                        </button>
                    </div>
                )}
                {folderActions.folderActionError && (
                    <div className="px-6 py-2 shrink-0 flex items-center justify-between gap-3 bg-danger/10 border-b border-danger/30 text-danger text-xs">
                        <span className="truncate">{folderActions.folderActionError}</span>
                        <button
                            onClick={folderActions.clearFolderActionError}
                            aria-label={t('common.dismiss')}
                            className="shrink-0 hover:opacity-70 transition-opacity"
                        >
                            <X className="w-3.5 h-3.5" />
                        </button>
                    </div>
                )}
                {reinstallError && (
                    <div className="px-6 py-2 shrink-0 flex items-center justify-between gap-3 bg-danger/10 border-b border-danger/30 text-danger text-xs">
                        <span className="truncate">
                            {t('installed.reinstallFailed', { error: reinstallError })}
                        </span>
                        <button
                            onClick={clearReinstallError}
                            aria-label={t('common.dismiss')}
                            className="shrink-0 hover:opacity-70 transition-opacity"
                        >
                            <X className="w-3.5 h-3.5" />
                        </button>
                    </div>
                )}
                {failedNexusInstall && (
                    <div className="px-6 py-2 shrink-0 flex items-center justify-between gap-3 bg-danger/10 border-b border-danger/30 text-danger text-xs">
                        <span className="truncate">
                            {t('nexus.handoff.failed', { error: failedNexusInstall.error! })}
                        </span>
                        <button
                            onClick={() => clearInstallError(failedNexusInstall.id)}
                            aria-label={t('common.dismiss')}
                            className="shrink-0 hover:opacity-70 transition-opacity"
                        >
                            <X className="w-3.5 h-3.5" />
                        </button>
                    </div>
                )}
                {identifyNexusResult && (
                    <div
                        className={`px-6 py-2 shrink-0 flex items-center justify-between gap-3 border-b text-xs ${
                            identifyNexusResult.kind === 'error'
                                ? 'bg-danger/10 border-danger/30 text-danger'
                                : 'bg-success/10 border-success/30 text-success-text'
                        }`}
                    >
                        <span className="truncate">{identifyNexusResult.message}</span>
                        <button
                            onClick={dismissIdentifyNexusResult}
                            aria-label={t('common.dismiss')}
                            className="shrink-0 hover:opacity-70 transition-opacity"
                        >
                            <X className="w-3.5 h-3.5" />
                        </button>
                    </div>
                )}
                {gamePath && installedReady && (
                    <MisplacedPluginsBanner
                        activeGame={activeGame}
                        gamePath={gamePath}
                        installed={installed}
                        onRefreshInstalled={onRefreshInstalled}
                    />
                )}
                <ScrollArea
                    hostClassName="flex-1"
                    ref={scrollContainerRef}
                    className="overflow-y-auto px-6 py-4 flex flex-col gap-3"
                    role={activeTab === null ? undefined : 'tabpanel'}
                    id={activeTab === null ? undefined : installedTabPanelId(tabBaseId)}
                    aria-labelledby={
                        activeTab === null ? undefined : installedTabId(tabBaseId, activeTab)
                    }
                >
                    {/* Above the list and its empty state, since a fresh import can install nothing yet. */}
                    {pendingShared > 0 && (
                        <div className="flex items-center justify-between px-4 py-3 rounded-lg bg-accent/10 border border-accent/30">
                            <span className="text-sm font-medium text-accent">
                                {t(
                                    pendingShared === 1
                                        ? 'installed.pendingSharedSingle'
                                        : 'installed.pendingShared',
                                    { count: pendingShared }
                                )}
                            </span>
                            <Button variant="accent" size="sm" onClick={onShowPendingShared}>
                                {t('installed.showPendingShared')}
                            </Button>
                        </div>
                    )}
                    {!installedReady && scanPhase?.phase === 'hashing' ? (
                        <div className="flex items-center justify-center h-full text-text-subtle text-sm">
                            {t('installed.identifyingNew', { count: scanPhase.total })}
                        </div>
                    ) : !installedReady ? (
                        <div
                            role="status"
                            aria-label={t('common.loading')}
                            className={
                                viewMode === 'list'
                                    ? 'flex flex-col gap-1.5'
                                    : 'grid grid-cols-2 gap-4 xl:grid-cols-3 2xl:grid-cols-4'
                            }
                        >
                            {viewMode === 'list'
                                ? Array.from({ length: 24 }, (_, i) => <SkeletonListRow key={i} />)
                                : Array.from({ length: 24 }, (_, i) => <SkeletonCard key={i} />)}
                        </div>
                    ) : installed.length === 0 && folders.length === 0 ? (
                        <EmptyState icon={PackageOpen}>{t('installed.empty')}</EmptyState>
                    ) : isFiltering && displayMods.length === 0 && otherTabMatch ? (
                        <EmptyState icon={SearchX}>
                            {t(
                                otherTabMatch.count === 1
                                    ? 'installed.tabs.matchesElsewhereSingle'
                                    : 'installed.tabs.matchesElsewhere',
                                { query, count: otherTabMatch.count, tab: otherTabMatch.label }
                            )}
                            <Button
                                variant="secondary"
                                size="sm"
                                onClick={() => selectTab(otherTabMatch.key)}
                            >
                                {t('installed.tabs.showTab', { tab: otherTabMatch.label })}
                            </Button>
                        </EmptyState>
                    ) : isFiltering && displayMods.length === 0 ? (
                        <EmptyState icon={SearchX}>
                            {t('installed.filterEmpty', { query })}
                        </EmptyState>
                    ) : (
                        <>
                            {updatable.length > 0 && (
                                <div className="flex items-center justify-between px-4 py-3 rounded-lg bg-accent/10 border border-accent/30">
                                    <span className="text-sm font-medium text-accent">
                                        {t(
                                            updatable.length === 1
                                                ? 'installed.updatesAvailableSingle'
                                                : 'installed.updatesAvailable',
                                            { count: updatable.length }
                                        )}
                                    </span>
                                    <Button
                                        variant="accent"
                                        size="sm"
                                        onClick={() => setShowUpdates(true)}
                                    >
                                        {t('installed.reviewUpdates')}
                                    </Button>
                                </div>
                            )}

                            {foldersEditable && folderActions.creatingFolderParentId === null && (
                                <NewFolderInput />
                            )}

                            {activeTab !== null &&
                                !isFiltering &&
                                rootChildren.length === 0 &&
                                folderActions.creatingFolderParentId !== null && (
                                    <div className="flex-1 flex items-center justify-center text-text-subtle text-sm">
                                        {t('installed.tabs.empty', { tab: activeTabLabel! })}
                                    </div>
                                )}

                            {viewMode === 'list' ? (
                                <div className="flex flex-col gap-1.5">
                                    {rootChildren.map((item) =>
                                        item.type === 'folder' ? (
                                            <FolderSection
                                                key={item.folder.id}
                                                folder={item.folder}
                                            />
                                        ) : (
                                            renderRootMod(item.mods)
                                        )
                                    )}
                                </div>
                            ) : (
                                <div className="flex flex-col gap-3">
                                    {groupChildren(rootChildren).map((group) => {
                                        if (group.type === 'folder') {
                                            return (
                                                <FolderSection
                                                    key={group.folder.id}
                                                    folder={group.folder}
                                                />
                                            )
                                        }
                                        const leaderId = group.groups[0][0].uid
                                        const isGroupDropBefore =
                                            dragItem?.kind === 'folder' &&
                                            dropTarget?.kind === 'before-child' &&
                                            dropTarget.id === leaderId
                                        const isGroupDropAfter =
                                            dragItem?.kind === 'folder' &&
                                            dropTarget?.kind === 'after-child' &&
                                            dropTarget.id === leaderId
                                        return (
                                            <div
                                                key={`rg-${leaderId}`}
                                                className="relative grid grid-cols-2 gap-4 xl:grid-cols-3 2xl:grid-cols-4"
                                                data-drop-child={leaderId}
                                                data-parent-id=""
                                            >
                                                {isGroupDropBefore && (
                                                    <div className="absolute -top-1 left-0 right-0 h-0.5 rounded-full bg-accent pointer-events-none" />
                                                )}
                                                {isGroupDropAfter && (
                                                    <div className="absolute -bottom-1 left-0 right-0 h-0.5 rounded-full bg-accent pointer-events-none" />
                                                )}
                                                {group.groups.map((mods) => renderRootMod(mods))}
                                            </div>
                                        )
                                    })}
                                </div>
                            )}
                        </>
                    )}
                </ScrollArea>

                {recoveryResource && (
                    <ResourceRecoveryDialog
                        activeGame={activeGame}
                        resource={recoveryResource}
                        onClose={() => setRecoveryResource(null)}
                    />
                )}
                {showUpdates && (
                    <UpdatesModal
                        updateVersions={updateVersions}
                        nexusUpdateFiles={nexusUpdateFiles}
                        updatable={updatable}
                        modData={modData}
                        installed={installed}
                        gamePath={gamePath}
                        gameId={activeGame}
                        visible={isActive && !choiceOpen && !reinstallChoice}
                        onRefreshInstalled={onRefreshInstalled}
                        onClose={() => setShowUpdates(false)}
                        onOpenDetail={onOpenDetail}
                    />
                )}

                {showHealth && (
                    <HealthCheckModal
                        updateVersions={updateVersions}
                        installed={installed}
                        updatable={updatable}
                        modData={modData}
                        missingDeps={healthMissingDeps}
                        showDepsTab={showDepsTab}
                        leftovers={healthLeftovers}
                        onLeftoversChanged={async () => setHealthLeftovers(await loadLeftovers())}
                        gamePath={gamePath}
                        gameId={activeGame}
                        loadingMod={loadingMod}
                        visible={isActive && !choiceOpen && !reinstallChoice}
                        onOpenDetail={onOpenDetail}
                        onReinstall={handleReinstall}
                        onDepInstalled={handleDepInstalled}
                        onReviewUpdates={() => {
                            setShowHealth(false)
                            setShowUpdates(true)
                        }}
                        onReviewResource={(mod) => {
                            setShowHealth(false)
                            setRecoveryResource(mod)
                        }}
                        onClose={() => setShowHealth(false)}
                    />
                )}

                {folderActions.deletingFolderId !== null && (
                    <DeleteFolderModal
                        otherTabs={deletingFolderOtherTabs(folderActions.deletingFolderId)}
                        onConfirm={folderActions.confirmDeleteFolder}
                        onCancel={folderActions.cancelDelete}
                    />
                )}
            </div>
        </InstalledProvider>
    )
}
