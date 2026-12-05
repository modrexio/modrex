import { createContext, useContext, useLayoutEffect, useRef } from 'react'
import type { PointerEvent as ReactPointerEvent, ReactNode, RefObject } from 'react'
import type { GameId, InstalledMod, ModFolder, ModSummary } from '../../../shared/types'
import type { FolderActions } from '../hooks/useFolderActions'
import type { DragItem, DropTarget } from '../hooks/useDragDrop'
import type { ModGroup } from '../hooks/installedUtils'

export interface InstalledContextValue {
    modData: Map<number, ModSummary>
    failedIds: Set<number>
    viewMode: 'grid' | 'list'
    activeGame: GameId
    gamePath: string | null
    isFiltering: boolean
    visibleFolderIds: Set<string> | undefined
    hiddenFolderIds: Set<string>
    renderMods: InstalledMod[]
    folders: ModFolder[]
    // The folders the tab on screen shows, and whether this tab may change them.
    tabFolders: ModFolder[]
    foldersEditable: boolean
    // A mod's files on other tabs and the names of those tabs, keyed by project identity.
    elsewhereByIdentity: Map<string, { files: InstalledMod[]; tabs: string }>
    installed: InstalledMod[]
    onRefreshInstalled: () => Promise<void>
    onOpenDetail: (modId: number, source?: 'nexus') => void
    manageFilesKey: string | null
    setManageFilesKey: (key: string | null) => void
    loadingMod: string | null
    reinstallError: string | null
    clearReinstallError: () => void
    handleUninstall: (mods: ModGroup) => Promise<void>
    handleEnable: (mods: ModGroup) => Promise<void>
    handleDisable: (mods: ModGroup) => Promise<void>
    handleReinstall: (mods: ModGroup) => Promise<string | null>
    handleIdentifyViaNexus: (mod: InstalledMod) => Promise<void>
    requestMoveCrimeBossTarget: (mod: InstalledMod) => void
    reviewResource: (mod: InstalledMod) => void
    folderActions: FolderActions
    dragItem: DragItem | null
    dropTarget: DropTarget
    onModPointerDown: (e: ReactPointerEvent, uid: string) => void
    onFolderPointerDown: (e: ReactPointerEvent, folderId: string) => void
}

export type InstalledRowActions = Pick<
    InstalledContextValue,
    | 'onOpenDetail'
    | 'setManageFilesKey'
    | 'handleUninstall'
    | 'handleEnable'
    | 'handleDisable'
    | 'handleReinstall'
    | 'handleIdentifyViaNexus'
    | 'requestMoveCrimeBossTarget'
    | 'reviewResource'
    | 'onModPointerDown'
>

type InstalledState = InstalledContextValue & { rowActions: RefObject<InstalledRowActions> }
const InstalledContext = createContext<InstalledState | null>(null)

export function InstalledProvider({
    value,
    children,
}: {
    value: InstalledContextValue
    children: ReactNode
}) {
    const rowActions = useRef<InstalledRowActions>(value)
    // Row events need the handlers from the committed page even when the row skips a render.
    useLayoutEffect(() => {
        rowActions.current = value
    }, [value])
    return (
        <InstalledContext.Provider value={{ ...value, rowActions }}>
            {children}
        </InstalledContext.Provider>
    )
}

export function useInstalledContext(): InstalledState {
    const ctx = useContext(InstalledContext)
    if (!ctx) throw new Error('useInstalledContext used outside InstalledContext.Provider')
    return ctx
}
