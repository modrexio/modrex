import { beforeEach, describe, it, expect, vi } from 'vitest'
import type * as ZipPickerMod from './ZipPickerModal'
import type { InstalledMod } from '../../../shared/types'
import type { ZipMultiPakPayload } from './ZipPickerModal'

function makeInstalled(overrides: Partial<InstalledMod> = {}): InstalledMod {
    const id = overrides.id ?? 100
    return {
        uid: 'uid',
        installId: 'uid',
        id,
        // InstalledMod.id is an opaque local key; payload.modId (what
        // computeAutoUpdateSelection actually matches against) is always real, so these
        // fixtures need remoteId set to match, mirroring modId's real value by default.
        remoteId: id >= 0 ? String(id) : undefined,
        name: 'Some Mod',
        version: '1.0',
        filename: 'SomeMod.pak',
        enabled: true,
        installedAt: '',
        ...overrides,
    }
}

function makePayload(overrides: Partial<ZipMultiPakPayload> = {}): ZipMultiPakPayload {
    return {
        archiveHandle: 'handle-abc',
        entries: ['VariantA.pak', 'VariantB.pak', 'VariantC.pak'],
        entryIds: [0, 1, 2],
        modId: 100,
        modName: 'Some Mod',
        fileId: 200,
        fileType: 'zip',
        modVersion: '2.0',
        ...overrides,
    }
}

let mockInstallFromZipEntry: ReturnType<typeof vi.fn>
let mockPrepareArchiveEntries: ReturnType<typeof vi.fn>
let mockLogWarn: ReturnType<typeof vi.fn>
let mockDeleteTempFile: ReturnType<typeof vi.fn>
let mockCreateFolder: ReturnType<typeof vi.fn>
let mod: typeof ZipPickerMod

beforeEach(async () => {
    vi.resetModules()

    mockInstallFromZipEntry = vi.fn().mockResolvedValue(undefined)
    mockPrepareArchiveEntries = vi.fn().mockResolvedValue(undefined)
    mockLogWarn = vi.fn().mockResolvedValue(undefined)
    mockDeleteTempFile = vi.fn().mockResolvedValue(undefined)
    mockCreateFolder = vi.fn()

    vi.doMock('../api', () => ({
        api: {
            installFromZipEntry: mockInstallFromZipEntry,
            prepareArchiveEntries: mockPrepareArchiveEntries,
            discardStagedArchive: mockDeleteTempFile,
            createFolder: mockCreateFolder,
            onDownloadProgress: vi.fn(),
        },
    }))
    vi.doMock('@tauri-apps/plugin-log', () => ({ warn: mockLogWarn }))
    vi.doMock('../archiveEntriesCache', () => ({ setArchiveEntries: vi.fn() }))

    mod = await import('./ZipPickerModal')
})

describe('computeAutoUpdateSelection', () => {
    it('keeps shared Nexus choices distinct when relative variants share a basename', () => {
        const payload = makePayload({
            source: 'nexus',
            sharedPaks: true,
            entries: ['Hard/Payload_P.pak', 'Realistic/Payload_P.pak'],
            entryIds: [0, 1],
        })
        const installed = [
            makeInstalled({
                source: 'nexus',
                uid: 'nexus:100:190:entry:Hard/Payload_P.pak',
                fileId: 190,
                filename: 'Payload_P.pak',
            }),
        ]
        expect(mod.computeAutoUpdateSelection(payload, installed)).toEqual([0])
        expect(
            mod.computeAutoUpdateSelection(payload, [
                { ...installed[0]!, uid: 'nexus:100:190:Payload_P' },
            ])
        ).toBeNull()
        expect(
            mod.computeAutoUpdateSelection(
                { ...payload, entries: ['New/Payload_P.pak'], entryIds: [0] },
                installed
            )
        ).toBeNull()
        expect(
            mod.computeAutoUpdateSelection(
                { ...payload, entries: ['Other_P.pak'], entryIds: [0] },
                installed
            )
        ).toBeNull()
    })
    it('matches an installed Nexus entry by its own source and uid even with a directory filename', () => {
        const installed = [
            makeInstalled({
                uid: 'nexus:100:200:VariantA',
                source: 'nexus',
                fileId: 200,
                filename: 'Some_Mod',
            }),
        ]
        const payload = makePayload({ source: 'nexus', entries: ['VariantA.pak'], entryIds: [0] })
        expect(mod.computeAutoUpdateSelection(payload, installed)).toEqual([])
        expect(
            mod.computeAutoUpdateSelection({ ...payload, source: 'modworkshop' }, installed)
        ).toBeNull()
    })

    it('matches previously-installed file variants by filename across a version bump', () => {
        const installed = [
            makeInstalled({ uid: 'a', filename: '001_VariantA.pak' }),
            makeInstalled({ uid: 'c', filename: '003_VariantC.pak' }),
        ]
        const payload = makePayload()
        const result = mod.computeAutoUpdateSelection(payload, installed)
        expect(result).toEqual([0, 2])
    })

    it('matches entries by the uid when every entry shares one folder name', () => {
        const installed = [
            makeInstalled({ uid: '101909_VariantB', filename: 'Some_Mod' }),
            makeInstalled({ uid: '99907_VariantC', filename: 'Some_Mod' }),
        ]
        const payload = makePayload({
            entries: ['Wrap/VariantA.pak', 'Wrap/VariantB.pak', 'Wrap/VariantC.pak'],
        })
        expect(mod.computeAutoUpdateSelection(payload, installed)).toEqual([1, 2])
    })

    it('asks when an installed variant has no counterpart in the new archive', () => {
        const installed = [
            makeInstalled({ uid: 'a', filename: '001_VariantA.pak' }),
            makeInstalled({ uid: 'r', filename: '004_Retired.pak' }),
        ]
        expect(mod.computeAutoUpdateSelection(makePayload(), installed)).toBeNull()
    })

    it('returns null for a fresh install with no prior entries for this mod id', () => {
        const installed = [makeInstalled({ id: 999, filename: 'Unrelated.pak' })]
        const payload = makePayload()
        expect(mod.computeAutoUpdateSelection(payload, installed)).toBeNull()
    })

    it('returns null when filenames no longer match anything previously installed', () => {
        const installed = [makeInstalled({ filename: '001_TotallyDifferentName.pak' })]
        const payload = makePayload()
        expect(mod.computeAutoUpdateSelection(payload, installed)).toBeNull()
    })

    it('excludes entries already installed under the same fileId from the match set', () => {
        const installed = [
            makeInstalled({
                uid: '200_VariantA',
                fileId: 200,
                filename: 'VariantA.pak',
            }),
            makeInstalled({ uid: 'c', filename: '003_VariantC.pak' }),
        ]
        const payload = makePayload()
        // VariantA is already installed from this exact archive, so it's excluded from the
        // "to install" set returned for an auto-resolve pass, so it is not pending work.
        expect(mod.computeAutoUpdateSelection(payload, installed)).toEqual([2])
    })

    it('returns an empty selection when every entry is already installed', () => {
        const installed = ['VariantA', 'VariantB', 'VariantC'].map((stem) =>
            makeInstalled({ uid: `200_${stem}`, fileId: 200, filename: `${stem}.pak` })
        )
        expect(mod.computeAutoUpdateSelection(makePayload(), installed)).toEqual([])
    })

    it('ignores missing (uninstalled) prior entries', () => {
        const installed = [makeInstalled({ filename: '001_VariantA.pak', missing: true })]
        const payload = makePayload()
        expect(mod.computeAutoUpdateSelection(payload, installed)).toBeNull()
    })
})

describe('installZipPickerEntries', () => {
    it('awaits one preparation for the selected entries before installing any of them', async () => {
        const payload = makePayload({
            entryIds: [4, 7, 10],
            entryTags: ['plugins', 'paks', null],
        })
        let finishPreparation!: () => void
        mockPrepareArchiveEntries.mockReturnValue(
            new Promise<void>((resolve) => {
                finishPreparation = resolve
            })
        )
        const install = mod.installZipPickerEntries(
            payload,
            [2, 0],
            '/game',
            'pd3',
            null,
            async () => {}
        )
        try {
            expect(mockPrepareArchiveEntries).toHaveBeenCalledExactlyOnceWith(
                payload.archiveHandle,
                [
                    { entryId: 10, locationTag: null },
                    { entryId: 4, locationTag: 'plugins' },
                ],
                'pd3',
                undefined
            )
            expect(mockInstallFromZipEntry).not.toHaveBeenCalled()
        } finally {
            finishPreparation()
            await install
        }
        expect(mockInstallFromZipEntry.mock.calls.map((call) => call[1])).toEqual([10, 4])
    })

    it('logs a preparation failure and installs every selected entry', async () => {
        mockPrepareArchiveEntries.mockRejectedValueOnce(new Error('disk full'))
        const payload = makePayload()
        await mod.installZipPickerEntries(payload, [0, 2], '/game', 'pd3', null, async () => {})
        expect(mockLogWarn).toHaveBeenCalledWith(expect.stringContaining('disk full'))
        expect(mockInstallFromZipEntry.mock.calls.map((call) => call[1])).toEqual([0, 2])
        expect(mockDeleteTempFile).toHaveBeenCalledExactlyOnceWith(payload.archiveHandle)
    })

    it('installs chosen shared packages in the selected root without creating author wrapper folders', async () => {
        const payload = makePayload({
            sharedPaks: true,
            entries: ['Hard/Payload_P.pak', 'Realistic/Payload_P.pak'],
            entryIds: [4, 7],
        })
        const installEntry = vi.fn().mockResolvedValue(undefined)
        await mod.installZipPickerEntries(
            payload,
            [1],
            '/game',
            'ron',
            null,
            async () => {},
            undefined,
            installEntry
        )
        expect(installEntry).toHaveBeenCalledExactlyOnceWith(1, null, undefined)
        expect(mockCreateFolder).not.toHaveBeenCalled()
        expect(mockInstallFromZipEntry).not.toHaveBeenCalled()
        expect(mockDeleteTempFile).toHaveBeenCalledExactlyOnceWith(payload.archiveHandle)
    })
    it('installs only the given entries and cleans up the temp file', async () => {
        const payload = makePayload()
        await mod.installZipPickerEntries(payload, [0, 2], '/game', 'pd3', null, async () => {})
        expect(mockInstallFromZipEntry).toHaveBeenCalledTimes(2)
        expect(mockInstallFromZipEntry).toHaveBeenNthCalledWith(
            1,
            payload.archiveHandle,
            payload.entryIds[0],
            payload.modId,
            payload.modName,
            payload.fileId,
            payload.fileType,
            payload.modVersion,
            '/game',
            'pd3',
            null,
            payload.targetTag,
            payload.entryKind
        )
        expect(mockDeleteTempFile).toHaveBeenCalledWith(payload.archiveHandle)
    })

    it('calls onRefreshInstalled after each entry', async () => {
        const payload = makePayload()
        const onRefreshInstalled = vi.fn().mockResolvedValue(undefined)
        await mod.installZipPickerEntries(payload, [0, 2], '/game', 'pd3', null, onRefreshInstalled)
        expect(onRefreshInstalled).toHaveBeenCalledTimes(2)
    })

    it('propagates an install failure without deleting the temp file', async () => {
        mockInstallFromZipEntry.mockRejectedValueOnce(new Error('boom'))
        const payload = makePayload()
        await expect(
            mod.installZipPickerEntries(payload, [0], '/game', 'pd3', null, async () => {})
        ).rejects.toThrow('boom')
        expect(mockDeleteTempFile).not.toHaveBeenCalled()
    })
})

describe('reinstallZipEntries', () => {
    it('prepares only the replacements and reinstalls them in their existing folders', async () => {
        const payload = makePayload({ entryIds: [4, 7, 10] })
        await mod.reinstallZipEntries(
            payload,
            new Map([
                [2, 'right'],
                [0, 'left'],
            ]),
            '/game',
            'pd3',
            async () => {}
        )
        expect(mockPrepareArchiveEntries).toHaveBeenCalledExactlyOnceWith(
            payload.archiveHandle,
            [
                { entryId: 10, locationTag: null },
                { entryId: 4, locationTag: null },
            ],
            'pd3',
            undefined
        )
        expect(mockInstallFromZipEntry.mock.calls.map((call) => [call[1], call[9]])).toEqual([
            [10, 'right'],
            [4, 'left'],
        ])
        expect(mockCreateFolder).not.toHaveBeenCalled()
    })
})
