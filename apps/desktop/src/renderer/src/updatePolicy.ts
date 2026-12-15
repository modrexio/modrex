import type { InstalledMod, Mod, ModFile, ModSummary } from '../../shared/types'
import type { NexusFileCheck } from './api'
import type { VersionState } from './modVersions'

export function updatableMods(
    installed: InstalledMod[],
    versions: ReadonlyMap<number, VersionState>,
    summaries: ReadonlyMap<number, ModSummary>,
    nexusFiles: ReadonlyMap<number, readonly NexusFileCheck[]>
): InstalledMod[] {
    const groups = new Map<number, InstalledMod[]>()
    for (const mod of installed) {
        const group = groups.get(mod.id)
        if (group) group.push(mod)
        else groups.set(mod.id, [mod])
    }
    const updates: InstalledMod[] = []
    for (const [id, group] of groups) {
        const remote = versions.get(id)
        if (remote?.status !== 'known') continue
        const summary = summaries.get(id)
        if (summary?.download_type === 'link' || summary?.disable_mod_managers) continue
        const present = group.filter((mod) => !mod.missing)
        // A Nexus chain proves a replacement even when the author reuses a version.
        // Without a successor only the ordinary version comparison is available, unless
        // Nexus lists the file as one the page version does not describe.
        const checks = nexusFiles.get(id)
        const statusOf = (mod: InstalledMod) => nexusFileUpdate(mod, checks)?.status
        const installedFiles = new Set(present.map(nexusFileId))
        const replaced = present.find((mod) => {
            const update = nexusFileUpdate(mod, checks)
            // A replacement the user already installed beside the old file is no update.
            return update?.status === 'replaced' && !installedFiles.has(update.fileId)
        })
        if (replaced) {
            updates.push(replaced)
            continue
        }
        const confirmed = present.find((mod) => mod.updateStatus === 'outdated')
        if (confirmed) {
            updates.push(confirmed)
            continue
        }
        const comparable = present.filter(
            (mod) =>
                mod.updateStatus !== 'unknown' &&
                mod.version &&
                statusOf(mod) !== 'current' &&
                statusOf(mod) !== 'replaced'
        )
        if (
            comparable.length &&
            comparable.every(
                (mod) =>
                    mod.version !== remote.version && !isNoNewerVersion(remote.version, mod.version)
            )
        ) {
            updates.push(comparable[0]!)
        }
    }
    return updates
}

// A page version is free text that its author can leave behind the file they uploaded,
// so a page reading the same as or older than the install is no update. Only plain
// dotted numbers have an order, and 2.1 equals 2.1.0. Any other pair returns false and
// keeps the plain inequality check.
export function isNoNewerVersion(candidate: string, installed: string): boolean {
    const a = dottedVersion(candidate)
    const b = dottedVersion(installed)
    if (!a || !b) return false
    for (let i = 0; i < Math.max(a.length, b.length); i++) {
        const diff = (a[i] ?? 0) - (b[i] ?? 0)
        if (diff) return diff < 0
    }
    return true
}

function dottedVersion(version: string): number[] | undefined {
    const match = /^v?(\d+(?:\.\d+)*)$/i.exec(version.trim())
    return match?.[1]!.split('.').map(Number)
}

/** The file a Nexus chain says replaces this installed one, if any. */
export function nexusReplacement(
    mod: InstalledMod,
    checks: readonly NexusFileCheck[] | undefined
): { fileId: number; version: string } | undefined {
    const update = nexusFileUpdate(mod, checks)
    return update?.status === 'replaced' ? update : undefined
}

function nexusFileUpdate(mod: InstalledMod, checks: readonly NexusFileCheck[] | undefined) {
    return checks?.find((check) => check.fileId === nexusFileId(mod))?.update
}

export function nexusFileId(mod: InstalledMod): number | undefined {
    const id = Number(mod.fileRemoteId ?? mod.fileId)
    return Number.isInteger(id) && id > 0 && id <= 0xffff_ffff ? id : undefined
}

export type UpdateTarget =
    | { status: 'unchanged' }
    | { status: 'unavailable' }
    | { status: 'install' }
    | { status: 'choose' }

export function resolveUpdateTarget(
    installed: InstalledMod[],
    detail: Mod,
    files: ModFile[]
): UpdateTarget {
    const present = installed.filter((mod) => !mod.missing)
    const hasOutdatedBytes = present.some((mod) => mod.updateStatus === 'outdated')
    if (
        !detail.version ||
        (!hasOutdatedBytes &&
            present.some(
                (mod) =>
                    mod.version === detail.version || isNoNewerVersion(detail.version, mod.version)
            ))
    )
        return { status: 'unchanged' }
    const download = detail.download
    if (
        detail.disable_mod_managers ||
        (download && !download.download_url) ||
        (!download && !files.length)
    )
        return { status: 'unavailable' }
    return defaultFileIsUnambiguous(present, detail, files)
        ? { status: 'install' }
        : { status: 'choose' }
}

// Any other listed file may be a variant the user picked.
export function defaultFileIsUnambiguous(
    installed: InstalledMod[],
    detail: Mod,
    files: ModFile[]
): boolean {
    const download = detail.download
    const replaceable = (mod: InstalledMod) =>
        mod.fileId === download?.id ||
        (mod.fileId !== undefined && !files.some((file) => file.id === mod.fileId))
    if (download && installed.length && installed.every(replaceable)) return true
    if (detail.files_are_versions === true && detail.download_id === null) return true
    return files.length === 1
}
