import { beforeEach, describe, expect, it, vi } from 'vitest'

const requestNexusDownload = vi.fn(async () => {})
const nexusInstallDirect = vi.fn<() => Promise<'started' | 'needsWebsite'>>()
const membership = vi.fn<() => Promise<'premium' | 'free' | 'unknown'>>()

vi.mock('./api', () => ({
    api: {
        requestNexusDownload: (...args: unknown[]) => requestNexusDownload(...(args as [])),
        nexusInstallDirect: () => nexusInstallDirect(),
    },
}))
vi.mock('./nexusMembership', () => ({ nexusMembership: () => membership() }))

const { startNexusDownload } = await import('./nexusDownload')
const { getInstallOperations } = await import('./installState')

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
        expect(requestNexusDownload).not.toHaveBeenCalled()
        expect(getInstallOperations('pd3').some((op) => op.target.modId === 13)).toBe(true)
    })

    it('falls back to the website when Nexus refuses the direct link', async () => {
        membership.mockResolvedValue('premium')
        nexusInstallDirect.mockResolvedValue('needsWebsite')
        await startNexusDownload('pd3', 14, URL, 36)
        expect(requestNexusDownload).toHaveBeenCalledWith('pd3', 14, URL, 36)
        const ops = getInstallOperations('pd3').filter((op) => op.target.modId === 14)
        expect(ops.some((op) => op.phase === 'failed')).toBe(false)
    })
})
