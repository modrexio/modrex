import { warn } from '@tauri-apps/plugin-log'
import { useSyncExternalStore } from 'react'
import type { Mod, ModFile, ModSummary } from '../../shared/types'
import { api, type NexusFileCheck } from './api'
import { waitForForegroundClear } from './requestPriority'
import { INSTALLED_META_TTL_MS } from './modCache'

// Counts the Nexus sign-ins this session. Anything a caller recorded about a mod having
// already been tried - a failure, a fetched-at stamp, an "already attempted" uid - was
// recorded against a token that no longer exists, so it stops being a reason not to ask
// again the moment a new session starts. Without this the whole installed list keeps the
// metadata it could not fetch on the dead token until the app restarts.
//
// Deliberately not bumped when a session expires: the retries would only fail again
// against the same rate-limited quota, and the caches below hold successful mod metadata,
// which stays true no matter who is signed in.
let authEpoch = 0
const authListeners = new Set<() => void>()

function subscribeNexusAuth(onChange: () => void): () => void {
    authListeners.add(onChange)
    return () => {
        authListeners.delete(onChange)
    }
}

function getNexusAuthEpoch(): number {
    return authEpoch
}

/** Re-renders the caller whenever a new Nexus session begins. */
export function useNexusAuthEpoch(): number {
    return useSyncExternalStore(subscribeNexusAuth, getNexusAuthEpoch)
}

// Registered once at module load; the listener lives for the app's lifetime, mirroring
// SourceSelect's own sign-in listener, which drops its cached per-source counts for the
// same reason.
api.onNexusOAuthSignedIn(() => {
    authEpoch++
    for (const notify of authListeners) notify()
})

// Deliberately separate from modCache.ts's cache, not merged into it: Nexus mod ids are
// only unique within a game domain (they repeat across games, same as the nxm progress-id
// convention in NexusBrowsePage) and can also collide numerically with a modworkshop id.
// Keying by gameId:modId avoids both. Session-only, no localStorage persistence. This
// only backs the detail page today, not a bulk refresh path like installedMetaCache.
const TTL_MS = 5 * 60 * 1000

interface NexusModCacheEntry {
    mod: Mod
    fetchedAt: number
    request: number
}

// Numbers each detail and files request. Two requests for one mod can finish out of
// order, and the older answer must not replace the newer one a reopened page would read.
let requests = 0

const cache = new Map<string, NexusModCacheEntry>()

function key(gameId: string, modId: number): string {
    return `${gameId}:${modId}`
}

export function getNexusModCacheEntry(
    gameId: string,
    modId: number
): NexusModCacheEntry | undefined {
    return cache.get(key(gameId, modId))
}

export async function getCachedNexusMod(gameId: string, modId: number): Promise<Mod> {
    const k = key(gameId, modId)
    const entry = cache.get(k)
    if (entry && Date.now() - entry.fetchedAt < TTL_MS) return entry.mod
    const request = ++requests
    const mod = await api.nexusGetModDetail(gameId, modId)
    if ((cache.get(k)?.request ?? 0) < request)
        cache.set(k, { mod, fetchedAt: Date.now(), request })
    return mod
}

interface NexusFilesCacheEntry {
    files: ModFile[]
    fetchedAt: number
    request: number
}

const filesCache = new Map<string, NexusFilesCacheEntry>()

export function getNexusFilesCacheEntry(
    gameId: string,
    modId: number
): NexusFilesCacheEntry | undefined {
    return filesCache.get(key(gameId, modId))
}

export async function getCachedNexusModFiles(gameId: string, modId: number): Promise<ModFile[]> {
    const k = key(gameId, modId)
    const entry = filesCache.get(k)
    if (entry && Date.now() - entry.fetchedAt < TTL_MS) return entry.files
    const request = ++requests
    const { data } = await api.nexusListModFiles(gameId, modId)
    if ((filesCache.get(k)?.request ?? 0) < request)
        filesCache.set(k, { files: data, fetchedAt: Date.now(), request })
    return data
}

type InstalledModMeta = ModSummary & { version: string }

interface NexusInstalledMetaEntry {
    mod: InstalledModMeta
    files: NexusFileCheck[]
    fetchedAt: number
    // When files were last asked of Nexus. fetchedAt moves on every reuse, so without its
    // own stamp a reused check would never expire.
    filesCheckedAt: number
}

const installedMetaCache = new Map<string, NexusInstalledMetaEntry>()

export function getNexusInstalledMetaEntry(
    gameId: string,
    modId: number
): NexusInstalledMetaEntry | undefined {
    return installedMetaCache.get(key(gameId, modId))
}

const BATCH_SIZE = 100

// A batch that fails as a whole failed for a reason its mods share, such as a rate limit
// or a dead session, so asking for each of them one at a time would only spend a hundred
// more requests on the same answer. Only mods a working batch leaves out are asked singly.
async function fetchBatch(gameId: string, ids: number[], cancelled: () => boolean) {
    await waitForForegroundClear()
    if (cancelled()) return undefined
    const mods = new Map<number, InstalledModMeta>()
    for (const mod of await api.nexusInstalledMods(gameId, ids)) {
        if (mod.display_version != null && mod.bumped_at)
            mods.set(mod.id, { ...mod, version: mod.display_version })
    }
    return mods
}

async function checkInstalled(
    gameId: string,
    modId: number,
    fileIds: number[],
    page: InstalledModMeta | undefined,
    cancelled: () => boolean
) {
    const previous = getNexusInstalledMetaEntry(gameId, modId)
    if (
        page &&
        previous &&
        Date.now() - previous.filesCheckedAt < INSTALLED_META_TTL_MS &&
        page.version === previous.mod.version &&
        page.bumped_at === previous.mod.bumped_at &&
        fileIds.length === previous.files.length &&
        fileIds.every((id) => previous.files.some((file) => file.fileId === id))
    )
        return { mod: page, files: previous.files, filesCheckedAt: previous.filesCheckedAt }

    if (!page) await waitForForegroundClear()
    if (cancelled()) return undefined
    const mod = page ?? (await api.nexusGetModDetail(gameId, modId))
    if (!fileIds.length) return { mod, files: [], filesCheckedAt: Date.now() }
    await waitForForegroundClear()
    if (cancelled()) return undefined
    const files = await api.nexusCheckInstalled(gameId, modId, fileIds)
    return { mod, files, filesCheckedAt: Date.now() }
}

/** cancelled is asked before every request, and a cancelled pass reports and caches nothing more. */
export async function fetchInstalledNexusModsMeta(
    gameId: string,
    installedFiles: ReadonlyMap<number, number[]>,
    onResult?: (modId: number, mod: InstalledModMeta | null, files: NexusFileCheck[]) => void,
    cancelled: () => boolean = () => false
): Promise<{ mods: Map<number, InstalledModMeta>; failedIds: number[] }> {
    const mods = new Map<number, InstalledModMeta>()
    const failedIds: number[] = []
    const ids = [...installedFiles.keys()]
    for (let i = 0; i < ids.length; i += BATCH_SIZE) {
        if (cancelled()) break
        const batch = ids.slice(i, i + BATCH_SIZE)
        let pages
        try {
            pages = await fetchBatch(gameId, batch, cancelled)
        } catch (error) {
            if (cancelled()) break
            void warn(`Nexus batch of ${batch.length} mods failed for ${gameId}: ${String(error)}`)
            for (const id of batch) {
                failedIds.push(id)
                onResult?.(id, null, [])
            }
            continue
        }
        if (pages === undefined) break
        for (const id of batch) {
            if (cancelled()) break
            let check
            try {
                check = await checkInstalled(
                    gameId,
                    id,
                    installedFiles.get(id)!,
                    pages.get(id),
                    cancelled
                )
            } catch (error) {
                if (cancelled()) break
                void warn(`Nexus update check of mod ${id} failed for ${gameId}: ${String(error)}`)
                failedIds.push(id)
                onResult?.(id, null, [])
                continue
            }
            if (check === undefined || cancelled()) break
            installedMetaCache.set(key(gameId, id), { ...check, fetchedAt: Date.now() })
            mods.set(id, check.mod)
            onResult?.(id, check.mod, check.files)
        }
    }
    return { mods, failedIds }
}
