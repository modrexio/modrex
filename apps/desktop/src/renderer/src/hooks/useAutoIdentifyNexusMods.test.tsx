// @vitest-environment happy-dom
import { renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { InstalledMod } from '../../../shared/types'

const isNexusSignedIn = vi.fn<() => Promise<boolean>>()
const identifyModViaNexusContent =
    vi.fn<(uid: string, gamePath: string, gameId: string) => Promise<{ kind: string }>>()

vi.mock('../api', () => ({
    api: {
        isNexusSignedIn: () => isNexusSignedIn(),
        identifyModViaNexusContent: (uid: string, gamePath: string, gameId: string) =>
            identifyModViaNexusContent(uid, gamePath, gameId),
    },
}))
vi.mock('../sources', () => ({ hasSource: () => true }))
vi.mock('../requestPriority', () => ({ waitForForegroundClear: async () => {} }))
vi.mock('../nexusModCache', () => ({ useNexusAuthEpoch: () => 0 }))

const { useAutoIdentifyNexusMods } = await import('./useAutoIdentifyNexusMods')

const unidentified = { uid: 'a.pak', name: 'A' } as unknown as InstalledMod

function run(mod = unidentified) {
    return renderHook(() =>
        useAutoIdentifyNexusMods({
            installed: [mod],
            gamePath: '/game',
            activeGame: 'pd3',
            onRefreshInstalled: async () => {},
        })
    )
}

describe('useAutoIdentifyNexusMods', () => {
    beforeEach(() => {
        isNexusSignedIn.mockReset()
        identifyModViaNexusContent.mockReset()
        identifyModViaNexusContent.mockResolvedValue({ kind: 'notFound' })
    })

    it('spends no Nexus request while signed out', async () => {
        isNexusSignedIn.mockResolvedValue(false)
        run()
        await waitFor(() => expect(isNexusSignedIn).toHaveBeenCalled())
        await new Promise((resolve) => setTimeout(resolve, 0))
        expect(identifyModViaNexusContent).not.toHaveBeenCalled()
    })

    it('stops when the user signs out partway through the pass', async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true })
        const second = { uid: 'b.pak', name: 'B' } as unknown as InstalledMod
        isNexusSignedIn.mockResolvedValueOnce(true).mockResolvedValue(false)
        renderHook(() =>
            useAutoIdentifyNexusMods({
                installed: [unidentified, second],
                gamePath: '/game',
                activeGame: 'pd3',
                onRefreshInstalled: async () => {},
            })
        )
        await waitFor(() => expect(identifyModViaNexusContent).toHaveBeenCalledTimes(1))
        await vi.advanceTimersByTimeAsync(5000)
        await waitFor(() => expect(isNexusSignedIn).toHaveBeenCalledTimes(2))
        expect(identifyModViaNexusContent).toHaveBeenCalledTimes(1)
        vi.useRealTimers()
    })

    it('identifies an unidentified mod while signed in', async () => {
        isNexusSignedIn.mockResolvedValue(true)
        run()
        await waitFor(() =>
            expect(identifyModViaNexusContent).toHaveBeenCalledWith('a.pak', '/game', 'pd3')
        )
    })

    it('asks about a missed mod again only after a few days', async () => {
        isNexusSignedIn.mockResolvedValue(true)
        const day = 24 * 60 * 60 * 1000
        const missed = (days: number) => ({
            ...unidentified,
            nexusMissedAt: new Date(Date.now() - days * day).toISOString(),
        })
        run(missed(1))
        await new Promise((resolve) => setTimeout(resolve, 0))
        expect(identifyModViaNexusContent).not.toHaveBeenCalled()
        run(missed(4))
        await waitFor(() => expect(identifyModViaNexusContent).toHaveBeenCalledTimes(1))
    })

    it('keeps going after each identification refreshes the installed list', async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true })
        isNexusSignedIn.mockResolvedValue(true)
        const mods = ['a.pak', 'b.pak', 'c.pak'].map(
            (uid) => ({ uid, name: uid }) as unknown as InstalledMod
        )
        let installed = mods
        const { rerender } = renderHook(() =>
            useAutoIdentifyNexusMods({
                installed,
                gamePath: '/game',
                activeGame: 'pd3',
                onRefreshInstalled: async () => {
                    // A refresh always hands back a new list, as the real one does.
                    installed = [...installed]
                    rerender()
                },
            })
        )
        for (let step = 0; step < 3; step++) await vi.advanceTimersByTimeAsync(5000)
        await waitFor(() => expect(identifyModViaNexusContent).toHaveBeenCalledTimes(3))
        expect(identifyModViaNexusContent.mock.calls.map(([uid]) => uid)).toEqual(
            mods.map((m) => m.uid)
        )
        vi.useRealTimers()
    })

    it('carries on in a later pass after a failed sign-in check', async () => {
        vi.spyOn(console, 'error').mockImplementation(() => {})
        isNexusSignedIn.mockRejectedValueOnce(new Error('ipc closed')).mockResolvedValue(true)
        let installed = [unidentified]
        const { rerender } = renderHook(() =>
            useAutoIdentifyNexusMods({
                installed,
                gamePath: '/game',
                activeGame: 'pd3',
                onRefreshInstalled: async () => {},
            })
        )
        await waitFor(() => expect(isNexusSignedIn).toHaveBeenCalledTimes(1))
        installed = [...installed]
        rerender()
        await waitFor(() =>
            expect(identifyModViaNexusContent).toHaveBeenCalledWith('a.pak', '/game', 'pd3')
        )
        vi.mocked(console.error).mockRestore()
    })
})
