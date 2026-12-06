import { memo } from 'react'
import { GAMES, type InstalledMod } from '../../../shared/types'
import { identityKey, workshopMetadataId, type ModGroup } from '../hooks/installedUtils'
import { joinsFileSet } from '../hooks/installedTabs'
import { useInstalledContext } from './InstalledContext'
import { InstalledModItem } from './InstalledModItem'

function sameFiles(left: InstalledMod[] | undefined, right: InstalledMod[] | undefined) {
    if (left === right) return true
    if (!left || !right || left.length !== right.length) return false
    // Scans can return fresh records with the same data. Actions need every file field.
    return left.every(
        (file, i) => file === right[i] || JSON.stringify(file) === JSON.stringify(right[i])
    )
}

const MemoizedModItem = memo(
    InstalledModItem,
    (left, right) =>
        left.viewMode === right.viewMode &&
        left.activeGame === right.activeGame &&
        left.gamePath === right.gamePath &&
        left.rowActions === right.rowActions &&
        left.showSkeleton === right.showSkeleton &&
        left.showManageFiles === right.showManageFiles &&
        left.isLoading === right.isLoading &&
        left.isDragging === right.isDragging &&
        left.dropIndicator === right.dropIndicator &&
        left.elsewhere?.tabs === right.elsewhere?.tabs &&
        (left.apiMod === right.apiMod ||
            JSON.stringify(left.apiMod) === JSON.stringify(right.apiMod)) &&
        sameFiles(left.mods, right.mods) &&
        sameFiles(left.elsewhere?.files, right.elsewhere?.files)
)

export function InstalledRow({ mods }: { mods: ModGroup }) {
    const {
        viewMode,
        activeGame,
        gamePath,
        rowActions,
        modData,
        failedIds,
        loadingMod,
        dragItem,
        dropTarget,
        manageFilesKey,
        elsewhereByIdentity,
    } = useInstalledContext()
    const ins = mods[0]
    const groupKey = identityKey(ins)
    const apiMod = modData.get(ins.id)
    const elsewhere = joinsFileSet(ins) ? elsewhereByIdentity.get(groupKey) : undefined
    const isLoading =
        loadingMod !== null &&
        (mods.some((m) => loadingMod === m.uid) ||
            elsewhere?.files.some((m) => loadingMod === m.uid) === true)
    const dropIndicator =
        (dropTarget?.kind === 'before-mod' || dropTarget?.kind === 'after-mod') &&
        dropTarget.uid === ins.uid
            ? dropTarget.kind
            : null
    // Only records fetched by useModData can wait on a skeleton. Nexus displays local data
    // while its rate-limited fetch is pending.
    const showSkeleton =
        !apiMod &&
        !failedIds.has(ins.id) &&
        GAMES[activeGame].workshopId !== undefined &&
        workshopMetadataId(ins) !== undefined

    return (
        <MemoizedModItem
            mods={mods}
            viewMode={viewMode}
            activeGame={activeGame}
            gamePath={gamePath}
            rowActions={rowActions}
            apiMod={apiMod}
            elsewhere={elsewhere}
            showSkeleton={showSkeleton}
            showManageFiles={manageFilesKey === groupKey}
            isLoading={isLoading}
            isDragging={dragItem?.kind === 'mod' && dragItem.uid === ins.uid}
            dropIndicator={dropIndicator}
        />
    )
}
