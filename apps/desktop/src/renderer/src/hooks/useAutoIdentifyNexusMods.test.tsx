// @vitest-environment happy-dom
import { renderHook, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { InstalledMod } from '../../../shared/types'

const isNexusSignedIn = vi.fn<() => Promise<boolean>>()
const identifyModViaNexusContent = vi.fn(async () => 'notFound')

vi.mock('../api', () => ({
    api: {
        isNexusSignedIn: () => isNexusSignedIn(),
        identifyModViaNexusContent: (...args: unknown[]) => identifyModViaNexusContent(...args),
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
        identifyModViaNexusContent.mockClear()
    })

    it('spends no Nexus request while signed out', async () => {
        isNexusSignedIn.mockResolvedValue(false)
        run()
        await waitFor(() => expect(isNexusSignedIn).toHaveBeenCalled())
        await new Promise((resolve) => setTimeout(resolve, 0))
        expect(identifyModViaNexusContent).not.toHaveBeenCalled()
    })

    it('identifies an unidentified mod while signed in', async () => {
        isNexusSignedIn.mockResolvedValue(true)
        run()
        await waitFor(() =>
            expect(identifyModViaNexusContent).toHaveBeenCalledWith('a.pak', '/game', 'pd3')
        )
    })
})
