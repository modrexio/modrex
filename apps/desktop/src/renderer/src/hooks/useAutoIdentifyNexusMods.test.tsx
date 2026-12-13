// @vitest-environment happy-dom
import { renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { InstalledMod } from '../../../shared/types'

const isNexusSignedIn = vi.fn<() => Promise<boolean>>()
const identifyModViaNexusContent =
    vi.fn<(uid: string, gamePath: string, gameId: string) => Promise<string>>()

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

function run() {
    return renderHook(() =>
        useAutoIdentifyNexusMods({
            installed: [unidentified],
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
        identifyModViaNexusContent.mockResolvedValue('notFound')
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
})
