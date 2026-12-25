// @vitest-environment happy-dom
import { beforeEach, describe, it, expect, vi } from 'vitest'
import { act, renderHook, waitFor, render, screen, fireEvent } from '@testing-library/react'
import type { InstalledMod } from '../../../shared/types'

const disableMod = vi.fn<(uid: string, gamePath: string, gameId: string) => Promise<void>>()
const enableMod = vi.fn<(uid: string, gamePath: string, gameId: string) => Promise<void>>()

function mod(uid: string, name: string): InstalledMod {
    return {
        uid,
        id: 1,
        name,
        version: '1.0',
        filename: `${uid}.pak`,
        enabled: true,
        installedAt: '',
    } as InstalledMod
}

const installMod = vi.fn()
const identifyModViaNexusContent = vi.fn()
const uninstallMod = vi.fn().mockResolvedValue(undefined)
const moveCrimeBossModTarget = vi.fn()
const discardStagedArchive = vi.fn().mockResolvedValue(undefined)
const reinstallZipEntries = vi.fn().mockResolvedValue(undefined)
const refreshModDetail = vi.fn()
const getCachedModFiles = vi.fn()

async function loadHook() {
    vi.resetModules()
    vi.doMock('../api', () => ({
        api: {
            disableMod,
            enableMod,
            uninstallMod,
            moveCrimeBossModTarget,
            discardStagedArchive,
            onDownloadProgress: vi.fn(() => () => {}),
            installMod,
            identifyModViaNexusContent,
        },
    }))
    vi.doMock('../modCache', () => ({ refreshModDetail, getCachedModFiles }))
    vi.doMock('../components/ZipPickerModal', () => ({ reinstallZipEntries }))
    return (await import('./useModActions')).useModActions
}

describe('useModActions bulk behaviour', () => {
    beforeEach(() => {
        disableMod.mockReset().mockResolvedValue(undefined)
        enableMod.mockReset().mockResolvedValue(undefined)
    })

    it('closes the Crime Boss move and refreshes when the move reports an error', async () => {
        moveCrimeBossModTarget.mockRejectedValue('it could not be switched off again')
        const onRefresh = vi.fn().mockResolvedValue(undefined)
        const useModActions = await loadHook()
        const { result } = renderHook(() => useModActions('C:/game', onRefresh, 'cb'))
        act(() => result.current.requestMoveCrimeBossTarget(mod('a', 'Alpha')))

        await act(() => result.current.confirmMoveCrimeBossTarget())

        expect(result.current.movingCrimeBossTarget).toBeNull()
        expect(onRefresh).toHaveBeenCalledTimes(1)
        expect(result.current.modActionError).toContain('it could not be switched off again')
    })

    // A locked file in the middle of a selection must not decide the fate of the mods after
    // it, and the ones that already succeeded are on disk whatever happens next.
    it('attempts every mod, refreshes once and reports the one that failed', async () => {
        disableMod.mockImplementation(async (uid) => {
            if (uid === 'b') throw new Error('the file is in use')
        })
        const onRefresh = vi.fn().mockResolvedValue(undefined)
        const useModActions = await loadHook()
        const { result } = renderHook(() => useModActions('C:/game', onRefresh, 'pd3'))

        await result.current.handleDisable([mod('a', 'Alpha'), mod('b', 'Beta'), mod('c', 'Gamma')])

        await waitFor(() => expect(result.current.modActionError).not.toBeNull())
        expect(disableMod).toHaveBeenCalledTimes(3)
        expect(onRefresh).toHaveBeenCalledTimes(1)
        expect(result.current.modActionError).toContain('Beta')
        expect(result.current.modActionError).not.toContain('Alpha')
        expect(result.current.loadingMod).toBeNull()
    })

    // The list has to end up showing what is on disk, which is exactly what a caller cannot
    // know after a failure.
    it('refreshes even when every mod fails', async () => {
        disableMod.mockRejectedValue(new Error('the file is in use'))
        const onRefresh = vi.fn().mockResolvedValue(undefined)
        const useModActions = await loadHook()
        const { result } = renderHook(() => useModActions('C:/game', onRefresh, 'pd3'))

        await result.current.handleDisable([mod('a', 'Alpha'), mod('b', 'Beta')])

        await waitFor(() => expect(result.current.modActionError).not.toBeNull())
        expect(onRefresh).toHaveBeenCalledTimes(1)
        expect(result.current.loadingMod).toBeNull()
    })

    it('reports nothing and still refreshes when every mod succeeds', async () => {
        const onRefresh = vi.fn().mockResolvedValue(undefined)
        const useModActions = await loadHook()
        const { result } = renderHook(() => useModActions('C:/game', onRefresh, 'pd3'))

        await result.current.handleEnable([mod('a', 'Alpha'), mod('b', 'Beta')])

        await waitFor(() => expect(result.current.loadingMod).toBeNull())
        expect(enableMod).toHaveBeenCalledTimes(2)
        expect(onRefresh).toHaveBeenCalledTimes(1)
        expect(result.current.modActionError).toBeNull()
    })

    // The refresh runs in the action's own cleanup, so a rejection there used to skip the
    // loading reset and escape as an unhandled rejection, leaving the row spinning for good.
    it('clears the loading state and reports when the refresh fails', async () => {
        const onRefresh = vi.fn().mockRejectedValue(new Error('the list could not be read'))
        const useModActions = await loadHook()
        const { result } = renderHook(() => useModActions('C:/game', onRefresh, 'pd3'))

        await result.current.handleDisable([mod('a', 'Alpha')])

        await waitFor(() => expect(result.current.modActionError).not.toBeNull())
        expect(result.current.loadingMod).toBeNull()
        expect(result.current.modActionError).toContain('the list could not be read')
        expect(onRefresh).toHaveBeenCalledTimes(1)
        expect(disableMod).toHaveBeenCalledTimes(1)
    })

    it('keeps the mod failure when the refresh fails as well', async () => {
        disableMod.mockRejectedValue(new Error('the file is in use'))
        const onRefresh = vi.fn().mockRejectedValue(new Error('the list could not be read'))
        const useModActions = await loadHook()
        const { result } = renderHook(() => useModActions('C:/game', onRefresh, 'pd3'))

        await result.current.handleDisable([mod('a', 'Alpha')])

        await waitFor(() => expect(result.current.modActionError).not.toBeNull())
        expect(result.current.loadingMod).toBeNull()
        expect(result.current.modActionError).toContain('Alpha')
        expect(result.current.modActionError).toContain('the file is in use')
    })

    // A stale message from the previous attempt would read as a fresh failure.
    it('clears a previous failure when the next attempt succeeds', async () => {
        disableMod.mockRejectedValueOnce(new Error('the file is in use'))
        const onRefresh = vi.fn().mockResolvedValue(undefined)
        const useModActions = await loadHook()
        const { result } = renderHook(() => useModActions('C:/game', onRefresh, 'pd3'))

        await result.current.handleDisable([mod('a', 'Alpha')])
        await waitFor(() => expect(result.current.modActionError).not.toBeNull())

        await result.current.handleDisable([mod('a', 'Alpha')])
        await waitFor(() => expect(result.current.modActionError).toBeNull())
    })
})

describe('useModActions reinstall', () => {
    const installed = { ...mod('a', 'Alpha'), remoteId: '7', fileId: 11 }
    const variants = { id: 7, download: null, download_id: null, files_are_versions: false }
    // A file of the mod the new archive no longer ships, so reinstalling removes it.
    const dropped = { ...mod('gone', 'Alpha'), remoteId: '7', fileId: 11 }

    beforeEach(() => {
        installMod.mockReset().mockResolvedValue('installed')
        uninstallMod.mockReset().mockResolvedValue(undefined)
        discardStagedArchive.mockReset().mockResolvedValue(undefined)
        reinstallZipEntries.mockReset().mockResolvedValue(undefined)
        refreshModDetail.mockReset().mockResolvedValue(variants)
    })

    it('reinstalls the file that is installed while the mod still lists it', async () => {
        getCachedModFiles.mockReset().mockResolvedValue([{ id: 12 }, { id: 11 }])
        const useModActions = await loadHook()
        const { result } = renderHook(() =>
            useModActions('C:/game', vi.fn().mockResolvedValue(undefined), 'pd3')
        )

        await result.current.handleReinstall([installed])

        expect(installMod).toHaveBeenCalledWith(7, 'C:/game', 'pd3', 11)
    })

    it('leaves a mod without hosted files to the default install', async () => {
        getCachedModFiles.mockReset().mockResolvedValue([])
        refreshModDetail.mockResolvedValue({
            ...variants,
            download: { id: 976, download_url: null, url: 'https://x.test/a.zip' },
            download_id: 976,
            files_are_versions: true,
        })
        const useModActions = await loadHook()
        const { result } = renderHook(() =>
            useModActions('C:/game', vi.fn().mockResolvedValue(undefined), 'pd3')
        )

        await result.current.handleReinstall([{ ...installed, fileId: undefined }])

        expect(result.current.reinstallChoice).toBeNull()
        expect(installMod).toHaveBeenCalledWith(7, 'C:/game', 'pd3', undefined)
    })

    it('asks which file to install when the installed one is gone and the rest are variants', async () => {
        getCachedModFiles.mockReset().mockResolvedValue([{ id: 13 }, { id: 12 }])
        const useModActions = await loadHook()
        const { result } = renderHook(() =>
            useModActions('C:/game', vi.fn().mockResolvedValue(undefined), 'pd3')
        )

        await result.current.handleReinstall([installed])
        await waitFor(() => expect(result.current.reinstallChoice).not.toBeNull())
        expect(installMod).not.toHaveBeenCalled()

        await result.current.chooseReinstallFile(12)
        expect(installMod).toHaveBeenCalledWith(7, 'C:/game', 'pd3', 12)
    })

    // Health Check collects these to report a whole batch, so each call has to say how it went.
    it('resolves to the failure, or null when it installed or waits on a choice', async () => {
        const useModActions = await loadHook()
        const { result } = renderHook(() =>
            useModActions('C:/game', vi.fn().mockResolvedValue(undefined), 'pd3')
        )

        getCachedModFiles.mockReset().mockResolvedValue([{ id: 11 }])
        expect(await result.current.handleReinstall([installed])).toBeNull()

        installMod.mockRejectedValueOnce('the download failed')
        expect(await result.current.handleReinstall([installed])).toBe('the download failed')

        getCachedModFiles.mockReset().mockResolvedValue([{ id: 13 }, { id: 12 }])
        expect(await result.current.handleReinstall([installed])).toBeNull()
    })

    it.each(['uninstall', 'extract'])(
        'discards the staged archive when automatic reinstall fails during %s',
        async (step) => {
            getCachedModFiles.mockReset().mockResolvedValue([{ id: 11 }])
            installMod.mockResolvedValue({
                needsPicker: {
                    archiveHandle: 'handle',
                    entries: ['a.pak'],
                    entryIds: [0],
                    modId: 7,
                    modName: 'Alpha',
                    fileId: 11,
                    fileType: 'zip',
                    modVersion: '1',
                },
            })
            if (step === 'uninstall') uninstallMod.mockRejectedValueOnce('file locked')
            else reinstallZipEntries.mockRejectedValueOnce('file locked')
            const useModActions = await loadHook()
            const { result } = renderHook(() =>
                useModActions('C:/game', vi.fn().mockResolvedValue(undefined), 'pd3')
            )

            await act(async () => {
                expect(await result.current.handleReinstall([installed, dropped])).toBe(
                    'file locked'
                )
            })
            expect(discardStagedArchive).toHaveBeenCalledWith('handle')
            await waitFor(() => expect(result.current.loadingMod).toBeNull())
            expect(result.current.reinstallError).toBe('file locked')
        }
    )

    it('keeps failed automatic cleanup available for retry before reporting reinstall failure', async () => {
        getCachedModFiles.mockResolvedValue([{ id: 11 }])
        installMod.mockResolvedValue({
            needsPicker: {
                archiveHandle: 'retry-handle',
                entries: ['a.pak'],
                entryIds: [0],
                modId: 7,
                modName: 'Alpha',
                fileId: 11,
                fileType: 'zip',
                modVersion: '1',
            },
        })
        uninstallMod.mockRejectedValueOnce('file locked')
        const useModActions = await loadHook()
        const state = await import('../installState')
        const choices = await import('../installChoices')
        const { InstallChoiceDialog } = await import('../components/InstallChoiceDialog')
        const operation = state.beginInstall({ gameId: 'pd3', source: 'modworkshop', modId: 7 })
        state.updateInstall(operation.id, { phase: 'review', archiveHandle: 'retry-handle' })
        discardStagedArchive.mockImplementation(async (handle: string) =>
            state.finishArchiveInstall(handle)
        )
        discardStagedArchive.mockRejectedValueOnce(new Error('cleanup unavailable'))
        const { result } = renderHook(() =>
            useModActions('C:/game', vi.fn().mockResolvedValue(undefined), 'pd3')
        )
        let reinstall!: Promise<string | null>
        act(() => {
            reinstall = result.current.handleReinstall([installed, dropped])
        })
        await waitFor(() =>
            expect(choices.getPendingInstallChoice()?.cleanupError).toContain('cleanup unavailable')
        )
        expect(state.getArchiveInstall('retry-handle')?.phase).toBe('review')
        render(<InstallChoiceDialog />)
        fireEvent.click(screen.getByText('Try again'))
        await act(async () => {
            expect(await reinstall).toBe('file locked\nError: cleanup unavailable')
        })
        expect(state.getArchiveInstall('retry-handle')).toBeUndefined()
        expect(choices.getPendingInstallChoice()).toBeNull()
        expect(result.current.reinstallError).toBe('file locked\nError: cleanup unavailable')
    })

    // Uninstalling first would give every file a new install id and put them all in one folder.
    it('replaces each archive file in its own folder and removes only what the archive dropped', async () => {
        getCachedModFiles.mockReset().mockResolvedValue([{ id: 12 }])
        installMod.mockResolvedValue({
            needsPicker: {
                archiveHandle: 'handle',
                entries: ['B/Foo.pak', 'A/Foo.pak', 'Bar.pak'],
                entryIds: [0, 1, 2],
                modId: 7,
                modName: 'Alpha',
                fileId: 12,
                fileType: 'zip',
                modVersion: '2',
            },
        })
        const member = (uid: string, filename: string, folderId: string | null, from?: string) => ({
            ...mod(uid, 'Alpha'),
            remoteId: '7',
            fileId: 11,
            filename,
            folderId,
            archiveMember: from,
        })
        const useModActions = await loadHook()
        const { result } = renderHook(() =>
            useModActions('C:/game', vi.fn().mockResolvedValue(undefined), 'pd3')
        )

        await act(async () => {
            expect(
                await result.current.handleReinstall([
                    member('11_Foo_a', '003_Foo.pak', 'left', 'A/Foo.pak'),
                    member('11_Foo_b', '004_Foo.pak', 'right', 'B/Foo.pak'),
                    member('11_Bar', '005_Bar.pak', null),
                    member('11_Gone', '006_Gone.pak', 'left'),
                ])
            ).toBeNull()
        })

        expect(uninstallMod.mock.calls.map((call) => call[0])).toEqual(['11_Gone'])
        const folders = reinstallZipEntries.mock.calls[0]![1] as Map<number, string | null>
        expect([...folders].sort(([a], [b]) => a - b)).toEqual([
            [0, 'right'],
            [1, 'left'],
            [2, null],
        ])
    })
    it('keeps a file the new archive dropped until the others are replaced', async () => {
        getCachedModFiles.mockReset().mockResolvedValue([{ id: 12 }])
        installMod.mockResolvedValue({
            needsPicker: {
                archiveHandle: 'handle',
                entries: ['Foo.pak'],
                entryIds: [0],
                modId: 7,
                modName: 'Alpha',
                fileId: 12,
                fileType: 'zip',
                modVersion: '2',
            },
        })
        reinstallZipEntries.mockRejectedValueOnce('file locked')
        const kept = { ...mod('11_Foo', 'Alpha'), remoteId: '7', fileId: 11, filename: 'Foo.pak' }
        const gone = { ...mod('11_Gone', 'Alpha'), remoteId: '7', fileId: 11 }
        const useModActions = await loadHook()
        const { result } = renderHook(() =>
            useModActions('C:/game', vi.fn().mockResolvedValue(undefined), 'pd3')
        )

        await act(async () => {
            expect(await result.current.handleReinstall([kept, gone])).toBe('file locked')
        })

        expect(uninstallMod).not.toHaveBeenCalled()
    })
})

describe('identifying a mod on Nexus', () => {
    it('asks which mod it is when several match, then links the chosen file', async () => {
        const match = { modId: 7, fileId: 70, name: 'Foo', author: 'Someone' }
        identifyModViaNexusContent
            .mockResolvedValueOnce({ kind: 'ambiguous', matches: [match] })
            .mockResolvedValueOnce({ kind: 'identified', name: 'Foo' })
        const useModActions = await loadHook()
        const { result } = renderHook(() => useModActions('C:/game', vi.fn(), 'pd3'))
        const target = mod('a', 'Alpha')

        await act(() => result.current.handleIdentifyViaNexus(target))
        expect(result.current.nexusChoice).toEqual({ mod: target, matches: [match] })
        expect(result.current.identifyNexusResult).toBeNull()

        await act(() => result.current.handleIdentifyViaNexus(target, 70))
        expect(identifyModViaNexusContent).toHaveBeenLastCalledWith('a', 'C:/game', 'pd3', 70)
        expect(result.current.nexusChoice).toBeNull()
        expect(result.current.identifyNexusResult?.message).toContain('Foo')
    })

    it('reports several matches it has no list for', async () => {
        identifyModViaNexusContent.mockResolvedValueOnce({ kind: 'ambiguous', matches: [] })
        const useModActions = await loadHook()
        const { result } = renderHook(() => useModActions('C:/game', vi.fn(), 'pd3'))

        await act(() => result.current.handleIdentifyViaNexus(mod('a', 'Alpha')))
        expect(result.current.nexusChoice).toBeNull()
        expect(result.current.identifyNexusResult?.kind).toBe('done')
    })
})
