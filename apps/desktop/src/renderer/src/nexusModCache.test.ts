import { beforeEach, afterEach, describe, it, expect, vi } from 'vitest'
import type * as NexusModCacheMod from './nexusModCache'
import type { Mod } from '../../shared/types'

function makeMod(id: number): Mod {
    return {
        id,
        name: `Mod ${id}`,
        desc: '',
        short_desc: '',
        version: '1.0',
        legacy_markup: false,
        downloads: 0,
        likes: 0,
        views: 0,
        published_at: '',
        bumped_at: '',
        category_id: 0,
        has_download: false,
        disable_mod_managers: null,
        download_type: null,
        thumbnail: null,
        download: null,
        user: { id: null, name: 'Test', donation_url: null, avatar: null, avatar_has_thumb: null },
        download_id: null,
        files_are_versions: null,
        changelog: null,
        instructions: null,
        license: null,
        repo_url: null,
        donation: null,
        banner: null,
        images: [],
        dependencies: [],
        instructs_template: null,
        tags: [],
        members: [],
    }
}

let mockNexusGetModDetail: ReturnType<typeof vi.fn>
let mockNexusCheckInstalled: ReturnType<typeof vi.fn>
let mockNexusListModFiles: ReturnType<typeof vi.fn>

const { mockWarn } = vi.hoisted(() => ({ mockWarn: vi.fn() }))
vi.mock('@tauri-apps/plugin-log', () => ({ warn: mockWarn }))
const batch = vi.fn()
const page = (id: number, version = '1', updated = '2026-01-01') => ({
    ...makeMod(id),
    display_version: version,
    bumped_at: updated,
})
const installedIds = (...ids: number[]) => new Map(ids.map((id) => [id, []]))
let cache!: typeof NexusModCacheMod

beforeEach(async () => {
    vi.resetModules()
    vi.useFakeTimers()
    vi.setSystemTime(new Date(0))

    batch.mockReset()
    mockNexusGetModDetail = vi.fn()
    mockNexusCheckInstalled = vi.fn()
    mockNexusListModFiles = vi.fn()
    vi.doMock('./api', () => ({
        api: {
            nexusInstalledMods: batch,
            nexusGetModDetail: mockNexusGetModDetail,
            nexusCheckInstalled: mockNexusCheckInstalled,
            nexusListModFiles: mockNexusListModFiles,
            // Subscribed to at module load to track Nexus sign-ins.
            onNexusOAuthSignedIn: () => () => {},
        },
    }))

    cache = await import('./nexusModCache')
})

afterEach(() => {
    vi.useRealTimers()
})

describe('getCachedNexusMod', () => {
    it('calls api.nexusGetModDetail on a miss and caches the result', async () => {
        const mod = makeMod(1)
        mockNexusGetModDetail.mockResolvedValue(mod)
        const result = await cache.getCachedNexusMod('pd3', 1)
        expect(mockNexusGetModDetail).toHaveBeenCalledWith('pd3', 1)
        expect(result).toBe(mod)
        expect(cache.getNexusModCacheEntry('pd3', 1)!.mod).toBe(mod)
    })

    it('keys by gameId so the same numeric id in two games never collides', async () => {
        mockNexusGetModDetail
            .mockResolvedValueOnce(makeMod(1))
            .mockResolvedValueOnce({ ...makeMod(1), name: 'Crime Boss version' })
        await cache.getCachedNexusMod('pd3', 1)
        await cache.getCachedNexusMod('cb', 1)
        expect(mockNexusGetModDetail).toHaveBeenCalledTimes(2)
        expect(cache.getNexusModCacheEntry('pd3', 1)!.mod.name).toBe('Mod 1')
        expect(cache.getNexusModCacheEntry('cb', 1)!.mod.name).toBe('Crime Boss version')
    })

    it('keeps the newer answer when an older request finishes last', async () => {
        const answers: ((value: unknown) => void)[] = []
        const pending = () => new Promise((resolve) => answers.push(resolve))
        mockNexusGetModDetail.mockImplementation(pending)
        mockNexusListModFiles.mockImplementation(pending)
        const older = [cache.getCachedNexusMod('pd3', 1), cache.getCachedNexusModFiles('pd3', 1)]
        const newer = [cache.getCachedNexusMod('pd3', 1), cache.getCachedNexusModFiles('pd3', 1)]
        answers[2]!({ ...makeMod(1), name: 'Newer' })
        answers[3]!({ data: [{ id: 2 }] })
        await Promise.all(newer)
        answers[0]!({ ...makeMod(1), name: 'Older' })
        answers[1]!({ data: [{ id: 1 }] })
        await Promise.all(older)
        expect(cache.getNexusModCacheEntry('pd3', 1)!.mod.name).toBe('Newer')
        expect(cache.getNexusFilesCacheEntry('pd3', 1)!.files).toEqual([{ id: 2 }])
    })
})

describe('fetchInstalledNexusModsMeta', () => {
    it('matches unordered pages by id and falls back only for omissions', async () => {
        batch.mockResolvedValue([page(3), page(1)])
        mockNexusGetModDetail.mockResolvedValue(makeMod(2))
        const onResult = vi.fn()
        const { mods } = await cache.fetchInstalledNexusModsMeta(
            'pd3',
            installedIds(1, 2, 3),
            onResult
        )
        expect(batch).toHaveBeenCalledExactlyOnceWith('pd3', [1, 2, 3])
        expect(mockNexusGetModDetail).toHaveBeenCalledExactlyOnceWith('pd3', 2)
        expect(mockNexusCheckInstalled).not.toHaveBeenCalled()
        expect([...mods.keys()]).toEqual([1, 2, 3])
        expect(onResult).toHaveBeenCalledTimes(3)
        expect(cache.getNexusInstalledMetaEntry('pd3', 3)?.mod.id).toBe(3)
    })

    it('chunks large games and skips empty games', async () => {
        batch.mockImplementation((_: string, ids: number[]) => ids.map((id) => page(id)))
        await cache.fetchInstalledNexusModsMeta('pd3', installedIds())
        const ids = Array.from({ length: 101 }, (_, i) => i + 1)
        await cache.fetchInstalledNexusModsMeta('pd3', installedIds(...ids))
        expect(batch.mock.calls).toEqual([
            ['pd3', ids.slice(0, 100)],
            ['pd3', [101]],
        ])
    })

    it('reuses a replacement until the timestamp, version, game or file changes', async () => {
        const files = [{ fileId: 7, update: { status: 'replaced', fileId: 8, version: '1' } }]
        mockNexusCheckInstalled.mockResolvedValue(files)
        const refresh = (game = 'pd3', id = 7) =>
            cache.fetchInstalledNexusModsMeta(game, new Map([[1, [id]]]))
        batch.mockResolvedValue([page(1)])
        await refresh()
        vi.advanceTimersByTime(1740000)
        await refresh()
        expect(mockNexusCheckInstalled).toHaveBeenCalledExactlyOnceWith('pd3', 1, [7])
        expect(cache.getNexusInstalledMetaEntry('pd3', 1)).toMatchObject({
            files,
            fetchedAt: 1740000,
        })
        batch.mockResolvedValue([page(1, '1', '2026-01-02')])
        await refresh()
        expect(mockNexusCheckInstalled).toHaveBeenCalledTimes(2)
        batch.mockResolvedValue([page(1, '2', '2026-01-02')])
        await refresh()
        expect(mockNexusCheckInstalled).toHaveBeenCalledTimes(3)
        await refresh('cb')
        await refresh('pd3', 8)
        expect(mockNexusCheckInstalled).toHaveBeenCalledTimes(5)
        expect(mockNexusCheckInstalled).toHaveBeenLastCalledWith('pd3', 1, [8])
    })

    it('fails a whole batch without asking for each mod in it', async () => {
        batch.mockRejectedValue(new Error('429'))
        const onResult = vi.fn()
        const { mods, failedIds } = await cache.fetchInstalledNexusModsMeta(
            'pd3',
            installedIds(1, 2),
            onResult
        )
        expect(failedIds).toEqual([1, 2])
        expect(mods.size).toBe(0)
        expect(onResult).toHaveBeenCalledWith(1, null, [])
        expect(onResult).toHaveBeenCalledWith(2, null, [])
        expect(mockNexusGetModDetail).not.toHaveBeenCalled()
        expect(mockNexusCheckInstalled).not.toHaveBeenCalled()
    })

    it('isolates the failure of a mod the batch left out', async () => {
        batch.mockResolvedValue([])
        mockNexusGetModDetail
            .mockRejectedValueOnce(new Error('429'))
            .mockResolvedValueOnce(makeMod(2))
        mockNexusCheckInstalled.mockResolvedValue([{ fileId: 7, update: { status: 'unknown' } }])
        const onResult = vi.fn()
        const { mods, failedIds } = await cache.fetchInstalledNexusModsMeta(
            'pd3',
            new Map([
                [1, []],
                [2, [7]],
            ]),
            onResult
        )
        expect(failedIds).toEqual([1])
        expect(onResult).toHaveBeenCalledWith(1, null, [])
        expect(mockWarn).toHaveBeenCalledWith(expect.stringContaining('mod 1 failed for pd3'))
        expect(mods.get(2)?.version).toBe('1.0')
        expect(mockNexusCheckInstalled).toHaveBeenCalledExactlyOnceWith('pd3', 2, [7])
    })

    it('asks Nexus about reused files again once their check is old', async () => {
        mockNexusCheckInstalled.mockResolvedValue([{ fileId: 7, update: { status: 'unknown' } }])
        batch.mockResolvedValue([page(1)])
        const refresh = () => cache.fetchInstalledNexusModsMeta('pd3', new Map([[1, [7]]]))
        await refresh()
        vi.advanceTimersByTime(20 * 60 * 1000)
        await refresh()
        expect(mockNexusCheckInstalled).toHaveBeenCalledTimes(1)
        vi.advanceTimersByTime(20 * 60 * 1000)
        await refresh()
        expect(mockNexusCheckInstalled).toHaveBeenCalledTimes(2)
    })

    it('stops asking and caching once the pass is cancelled', async () => {
        batch.mockResolvedValue([])
        let stop = false
        mockNexusGetModDetail.mockImplementation(async (_game: string, id: number) => {
            stop = true
            return makeMod(id)
        })
        await cache.fetchInstalledNexusModsMeta('pd3', installedIds(1, 2), undefined, () => stop)
        expect(mockNexusGetModDetail).toHaveBeenCalledTimes(1)
        expect(cache.getNexusInstalledMetaEntry('pd3', 1)).toBeUndefined()
    })

    it('sends no request a pass cancelled while it waited', async () => {
        let asked = 0
        // Cancelled once the pass has started its batch and is waiting its turn.
        const cancelled = () => asked++ > 0
        const onResult = vi.fn()
        await cache.fetchInstalledNexusModsMeta('pd3', installedIds(1), onResult, cancelled)
        expect(batch).not.toHaveBeenCalled()
        expect(onResult).not.toHaveBeenCalled()
    })

    it('checks no files of a mod whose detail arrived after cancelling', async () => {
        batch.mockResolvedValue([])
        let stop = false
        mockNexusGetModDetail.mockImplementation(async (_game: string, id: number) => {
            stop = true
            return makeMod(id)
        })
        const onResult = vi.fn()
        await cache.fetchInstalledNexusModsMeta('pd3', new Map([[1, [7]]]), onResult, () => stop)
        expect(mockNexusCheckInstalled).not.toHaveBeenCalled()
        expect(onResult).not.toHaveBeenCalled()
    })

    it('reports nothing for a batch that failed after cancelling', async () => {
        let stop = false
        batch.mockImplementation(async () => {
            stop = true
            throw new Error('429')
        })
        const onResult = vi.fn()
        const { failedIds } = await cache.fetchInstalledNexusModsMeta(
            'pd3',
            installedIds(1),
            onResult,
            () => stop
        )
        expect(failedIds).toEqual([])
        expect(onResult).not.toHaveBeenCalled()
    })
})
