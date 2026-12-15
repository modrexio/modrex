import { beforeEach, describe, expect, it, vi } from 'vitest'

const requestNexusDownload = vi.fn(async () => {})
const nexusInstallDirect =
    vi.fn<(gameId: string, modId: number, fileId: number) => Promise<'started' | 'needsWebsite'>>()
const membership = vi.fn<() => Promise<'premium' | 'free' | 'unknown'>>()

vi.mock('./api', () => ({
    api: {
        requestNexusDownload: (...args: unknown[]) => requestNexusDownload(...(args as [])),
        nexusInstallDirect: (gameId: string, modId: number, fileId: number) =>
            nexusInstallDirect(gameId, modId, fileId),
    },
}))
vi.mock('./nexusMembership', () => ({ nexusMembership: () => membership() }))

const { startNexusDownload } = await import('./nexusDownload')
const { acceptNexusInstall, getInstallOperations, finishInstall } = await import('./installState')

function operationsFor(modId: number) {
    return getInstallOperations('pd3').filter((op) => op.target.modId === modId)
}

const URL = 'https://www.nexusmods.com/payday3/mods/12?tab=files&file_id=34&nmm=1'

describe('startNexusDownload', () => {
    beforeEach(() => {
        requestNexusDownload.mockClear()
        nexusInstallDirect.mockReset()
        membership.mockReset()
    })

    it('sends a free account to the website', async () => {
        membership.mockResolvedValue('free')
        await startNexusDownload('pd3', 12, URL, 34)
        expect(nexusInstallDirect).not.toHaveBeenCalled()
        expect(requestNexusDownload).toHaveBeenCalledWith('pd3', 12, URL, 34)
    })

    it('sends an unknown membership to the website', async () => {
        membership.mockResolvedValue('unknown')
        await startNexusDownload('pd3', 12, URL, 34)
        expect(nexusInstallDirect).not.toHaveBeenCalled()
        expect(requestNexusDownload).toHaveBeenCalled()
    })

    it('downloads directly for Premium', async () => {
        membership.mockResolvedValue('premium')
        nexusInstallDirect.mockResolvedValue('started')
        await startNexusDownload('pd3', 13, URL, 35)
        expect(nexusInstallDirect).toHaveBeenCalledWith('pd3', 13, 35)
        expect(requestNexusDownload).not.toHaveBeenCalled()
        expect(operationsFor(13).map((op) => op.phase)).toEqual(['preparing'])
        finishInstall(operationsFor(13)[0]!.id)
    })

    it('falls back to the website when Nexus refuses the direct link', async () => {
        membership.mockResolvedValue('premium')
        nexusInstallDirect.mockResolvedValue('needsWebsite')
        await startNexusDownload('pd3', 14, URL, 36)
        expect(requestNexusDownload).toHaveBeenCalledWith('pd3', 14, URL, 36)
        expect(operationsFor(14)).toEqual([])
    })

    it('releases the download and rethrows when the direct request fails', async () => {
        membership.mockResolvedValue('premium')
        nexusInstallDirect.mockRejectedValue(new Error('nxm: no game path configured'))
        await expect(startNexusDownload('pd3', 15, URL, 37)).rejects.toThrow('no game path')
        expect(requestNexusDownload).not.toHaveBeenCalled()
        expect(operationsFor(15)).toEqual([])
    })

    it('lets a link that arrives during the membership lookup take over', async () => {
        let answer: (value: 'free') => void = () => {}
        membership.mockReturnValue(new Promise((resolve) => (answer = resolve)))
        const started = startNexusDownload('pd3', 17, URL, 39)
        acceptNexusInstall({ gameId: 'pd3', source: 'nexus', modId: 17, fileId: 39 })
        answer('free')
        await started
        expect(requestNexusDownload).not.toHaveBeenCalled()
        expect(operationsFor(17).map((op) => op.phase)).toEqual(['preparing'])
        finishInstall(operationsFor(17)[0]!.id)
    })

    it('treats a second click during the membership lookup as busy', async () => {
        let answer: (value: 'free') => void = () => {}
        membership.mockReturnValue(new Promise((resolve) => (answer = resolve)))
        const first = startNexusDownload('pd3', 16, URL, 38)
        await expect(startNexusDownload('pd3', 16, URL, 38)).rejects.toThrow()
        answer('free')
        await first
        expect(requestNexusDownload).toHaveBeenCalledTimes(1)
        expect(operationsFor(16)).toEqual([])
    })
})
