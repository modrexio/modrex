import { beforeEach, describe, expect, it, vi } from 'vitest'

type Account = { membership: 'premium' | 'free'; name: string | null; avatar: string | null }
const lookup = vi.fn<() => Promise<Account>>()
const account = (membership: Account['membership']): Account => ({
    membership,
    name: 'Tannin42',
    avatar: null,
})

vi.mock('./api', () => ({ api: { nexusAccount: () => lookup() } }))
vi.mock('@tauri-apps/plugin-log', () => ({ error: vi.fn() }))

const { nexusMembership, resetNexusMembership } = await import('./nexusMembership')

describe('nexusMembership', () => {
    beforeEach(() => {
        resetNexusMembership()
        lookup.mockReset()
    })

    it('drops the answer of a lookup from an earlier session', async () => {
        let answerOld: (value: Account) => void = () => {}
        lookup.mockReturnValueOnce(new Promise((resolve) => (answerOld = resolve)))
        const waiting = nexusMembership()
        resetNexusMembership()
        lookup.mockResolvedValueOnce(account('free'))
        answerOld(account('premium'))
        expect(await waiting).toBe('free')
        expect(await nexusMembership()).toBe('free')
        expect(lookup).toHaveBeenCalledTimes(2)
    })
})
