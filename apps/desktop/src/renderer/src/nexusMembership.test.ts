import { beforeEach, describe, expect, it, vi } from 'vitest'

const lookup = vi.fn<() => Promise<'premium' | 'free'>>()

vi.mock('./api', () => ({ api: { nexusMembership: () => lookup() } }))
vi.mock('@tauri-apps/plugin-log', () => ({ error: vi.fn() }))

const { nexusMembership, resetNexusMembership } = await import('./nexusMembership')

describe('nexusMembership', () => {
    beforeEach(() => {
        resetNexusMembership()
        lookup.mockReset()
    })

    it('drops the answer of a lookup from an earlier session', async () => {
        let answerOld: (value: 'premium') => void = () => {}
        lookup.mockReturnValueOnce(new Promise((resolve) => (answerOld = resolve)))
        const waiting = nexusMembership()
        resetNexusMembership()
        lookup.mockResolvedValueOnce('free')
        answerOld('premium')
        expect(await waiting).toBe('free')
        expect(await nexusMembership()).toBe('free')
        expect(lookup).toHaveBeenCalledTimes(2)
    })
})
