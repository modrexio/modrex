import { warn } from '@tauri-apps/plugin-log'
import { useSyncExternalStore } from 'react'
import type { Mod, ModFile, ModSummary } from '../../shared/types'
import { api, type NexusFileCheck } from './api'
import { waitForForegroundClear } from './requestPriority'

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
}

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
    const mod = await api.nexusGetModDetail(gameId, modId)
    cache.set(k, { mod, fetchedAt: Date.now() })
    return mod
}

interface NexusFilesCacheEntry {
    files: ModFile[]
    fetchedAt: number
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
    const { data } = await api.nexusListModFiles(gameId, modId)
    filesCache.set(k, { files: data, fetchedAt: Date.now() })
    return data
}

type InstalledModMeta = ModSummary & { version: string }

interface NexusInstalledMetaEntry {
    mod: InstalledModMeta
    files: NexusFileCheck[]
    fetchedAt: number
}

const installedMetaCache = new Map<string, NexusInstalledMetaEntry>()

export function getNexusInstalledMetaEntry(
    gameId: string,
    modId: number
): NexusInstalledMetaEntry | undefined {
    return installedMetaCache.get(key(gameId, modId))
}

const BATCH_SIZE = 100

async function fetchBatch(gameId: string, ids: number[]) {
    await waitForForegroundClear()
    const mods = new Map<number, InstalledModMeta>()
    try {
        for (const mod of await api.nexusInstalledMods(gameId, ids)) {
            if (mod.display_version != null && mod.bumped_at)
                mods.set(mod.id, { ...mod, version: mod.display_version })
        }
    } catch (error) {
        void warn(`Nexus batch failed for ${gameId}, checking individually: ${String(error)}`)
    }
    return mods
}

async function checkInstalled(
    gameId: string,
    modId: number,
    fileIds: number[],
    page: InstalledModMeta | undefined
) {
    const previous = getNexusInstalledMetaEntry(gameId, modId)
    if (
        page &&
        previous &&
        page.version === previous.mod.version &&
        page.bumped_at === previous.mod.bumped_at &&
        fileIds.length === previous.files.length &&
        fileIds.every((id) => previous.files.some((file) => file.fileId === id))
    )
        return { mod: page, files: previous.files }

    if (!page) await waitForForegroundClear()
    const mod = page ?? (await api.nexusGetModDetail(gameId, modId))
    if (!fileIds.length) return { mod, files: [] }
    await waitForForegroundClear()
    const files = await api.nexusCheckInstalled(gameId, modId, fileIds)
    return { mod, files }
}

export async function fetchInstalledNexusModsMeta(
    gameId: string,
    installedFiles: ReadonlyMap<number, number[]>,
    onResult?: (modId: number, mod: InstalledModMeta | null, files: NexusFileCheck[]) => void
): Promise<{ mods: Map<number, InstalledModMeta>; failedIds: number[] }> {
    const mods = new Map<number, InstalledModMeta>()
    const failedIds: number[] = []
    const ids = [...installedFiles.keys()]
    for (let i = 0; i < ids.length; i += BATCH_SIZE) {
        const batch = ids.slice(i, i + BATCH_SIZE)
        const pages = await fetchBatch(gameId, batch)
        for (const id of batch) {
            let check
            try {
                check = await checkInstalled(gameId, id, installedFiles.get(id)!, pages.get(id))
            } catch {
                failedIds.push(id)
                onResult?.(id, null, [])
                continue
            }
            installedMetaCache.set(key(gameId, id), { ...check, fetchedAt: Date.now() })
            mods.set(id, check.mod)
            onResult?.(id, check.mod, check.files)
        }
    }
    return { mods, failedIds }
}
