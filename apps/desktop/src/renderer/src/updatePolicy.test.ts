import { expect, it } from 'vitest'
import type { InstalledMod, Mod, ModFile, ModSummary } from '../../shared/types'
import type { VersionState } from './modVersions'
import type { NexusFileCheck } from './api'
import { isNoNewerVersion, updatableMods, resolveUpdateTarget } from './updatePolicy'

const installed: InstalledMod = {
    id: 1,
    uid: 'one',
    installId: 'one',
    name: 'Mod',
    remoteId: '1',
    version: 'first',
    filename: 'a',
    enabled: true,
    installedAt: '',
    fileId: 10,
}

const noSummaries = new Map<number, ModSummary>()
const noNexus = new Map<number, NexusFileCheck[]>()

it('requires a fresh, explicit remote version and a comparable installed version', () => {
    for (const state of [
        { status: 'pending' },
        { status: 'unversioned' },
        { status: 'missing' },
        { status: 'failed', error: 'offline' },
        { status: 'stale', previous: { status: 'known', version: 'different' } },
        { status: 'known', version: 'first' },
    ] as VersionState[]) {
        expect(updatableMods([installed], new Map([[1, state]]), noSummaries, noNexus)).toEqual([])
    }
    const versions = new Map<number, VersionState>([
        [1, { status: 'known', version: 'anything the author writes' }],
    ])
    expect(updatableMods([installed], versions, noSummaries, noNexus)).toEqual([installed])
    expect(
        updatableMods(
            [{ ...installed, version: '', updateStatus: 'outdated' }],
            versions,
            noSummaries,
            noNexus
        )
    ).toHaveLength(1)
    expect(
        updatableMods(
            [{ ...installed, version: 'anything the author writes', updateStatus: 'outdated' }],
            versions,
            noSummaries,
            noNexus
        )
    ).toHaveLength(1)
    expect(
        updatableMods([{ ...installed, missing: true }, installed], versions, noSummaries, noNexus)
    ).toEqual([installed])
})

it('does not use a Browse version as an installed observation', () => {
    const summaries = new Map([[1, { display_version: '3.11' } as ModSummary]])
    expect(updatableMods([installed], new Map(), summaries, noNexus)).toEqual([])
})

it('uses version fallback for an unknown successor and accepts same-version replacements', () => {
    const nexus = { ...installed, source: 'nexus', fileRemoteId: '10', fileId: undefined }
    const versions = new Map<number, VersionState>([[1, { status: 'known', version: 'second' }]])
    const checks = (update: NexusFileCheck['update']) => new Map([[1, [{ fileId: 10, update }]]])
    const same = new Map<number, VersionState>([[1, { status: 'known', version: nexus.version }]])
    expect(updatableMods([nexus], same, noSummaries, checks({ status: 'unknown' }))).toEqual([])
    expect(updatableMods([nexus], versions, noSummaries, checks({ status: 'unknown' }))).toEqual([
        nexus,
    ])
    expect(
        updatableMods(
            [nexus],
            same,
            noSummaries,
            checks({ status: 'replaced', fileId: 11, version: nexus.version })
        )
    ).toEqual([nexus])
})

function file(id: number): ModFile {
    return { id, download_url: `https://storage.test/${id}` } as ModFile
}

const detail = {
    id: 1,
    version: 'second',
    download: { id: 10, download_url: 'https://storage.test/10', url: null },
    download_id: null,
    files_are_versions: true,
} as Mod

it('installs without asking when the new file is unambiguous', () => {
    const newest = { ...detail, download: { ...detail.download!, id: 11 } }
    const files = [file(11), file(10)]
    expect(resolveUpdateTarget([installed], detail, files).status).toBe('install')
    expect(resolveUpdateTarget([installed], newest, files).status).toBe('install')
    expect(
        resolveUpdateTarget([installed], { ...newest, files_are_versions: false }, [file(11)])
            .status
    ).toBe('install')
    expect(
        resolveUpdateTarget(
            [{ ...installed, updateStatus: 'outdated' }],
            {
                ...detail,
                version: 'first',
            },
            files
        ).status
    ).toBe('install')
})

it('asks which file to install when the other files can be variants', () => {
    const files = [file(12), file(11), file(10)]
    const variants = { ...detail, download: null, files_are_versions: false }
    const pinned = { ...detail, download: { ...detail.download!, id: 12 }, download_id: 12 }
    expect(resolveUpdateTarget([installed], variants, files).status).toBe('choose')
    expect(resolveUpdateTarget([installed], pinned, files).status).toBe('choose')
    expect(resolveUpdateTarget([installed], pinned, [file(12), file(11)]).status).toBe('install')
    expect(
        resolveUpdateTarget(
            [
                { ...installed, updateStatus: 'outdated' },
                { ...installed, fileId: 12 },
            ],
            { ...pinned, version: 'first' },
            files
        ).status
    ).toBe('choose')
    expect(
        resolveUpdateTarget(
            [
                { ...installed, updateStatus: 'outdated' },
                { ...installed, fileId: 12 },
            ],
            { ...pinned, version: 'first' },
            [file(12), file(11)]
        ).status
    ).toBe('install')
    expect(
        resolveUpdateTarget([{ ...installed, fileId: undefined }], pinned, [file(12), file(11)])
            .status
    ).toBe('choose')
    expect(
        resolveUpdateTarget([installed, { ...installed, fileId: 11 }], detail, files).status
    ).toBe('install')
})

it('marks downloads Modrex cannot install as unavailable', () => {
    const files = [file(10)]
    const link = { ...detail.download!, download_url: null, url: 'https://x.test' }
    for (const mod of [
        { ...detail, disable_mod_managers: true },
        { ...detail, download: link },
    ]) {
        expect(resolveUpdateTarget([installed], mod, files).status).toBe('unavailable')
    }
    expect(resolveUpdateTarget([installed], { ...detail, download: null }, []).status).toBe(
        'unavailable'
    )
})

it('does not offer updates for mods Modrex cannot download', () => {
    const versions = new Map<number, VersionState>([[1, { status: 'known', version: 'new' }]])
    for (const summary of [
        { download_type: 'link', disable_mod_managers: false },
        { download_type: 'file', disable_mod_managers: true },
    ]) {
        const summaries = new Map([[1, summary as ModSummary]])
        expect(updatableMods([installed], versions, summaries, noNexus)).toEqual([])
    }
})

it('orders only plain dotted versions', () => {
    expect(isNoNewerVersion('2.0.0', '2.1.0')).toBe(true)
    expect(isNoNewerVersion('v2.0', '2.0.1')).toBe(true)
    expect(isNoNewerVersion('1.9', '1.10')).toBe(true)
    expect(isNoNewerVersion('2.1', '2.1.0')).toBe(true)
    expect(isNoNewerVersion('V2.1.0', '2.1')).toBe(true)
    expect(isNoNewerVersion('2.1.0', '2.0.0')).toBe(false)
    expect(isNoNewerVersion('1.10', '1.9')).toBe(false)
    for (const [candidate, current] of [
        ['2.1.0-beta.2', '2.1.0'],
        ['1.0', 'Version 1.2'],
        ['r445', 'r446'],
        ['1.2a', '1.3'],
        ['2026-10-19', '2026-10-20'],
        ['1,0', '1,1'],
        ['', '1.0'],
    ]) {
        expect(isNoNewerVersion(candidate!, current!)).toBe(false)
    }
})

it('does not offer a page version at or below the installed one', () => {
    const current = { ...installed, version: '2.1.0' }
    const older = new Map<number, VersionState>([[1, { status: 'known', version: '2.0.0' }]])
    expect(updatableMods([current], older, noSummaries, noNexus)).toEqual([])
    expect(
        updatableMods([current, { ...current, version: '1.0' }], older, noSummaries, noNexus)
    ).toEqual([])
    const padded = new Map<number, VersionState>([[1, { status: 'known', version: '2.1' }]])
    expect(updatableMods([current], padded, noSummaries, noNexus)).toEqual([])
    const newer = new Map<number, VersionState>([[1, { status: 'known', version: '2.2.0' }]])
    expect(updatableMods([current], newer, noSummaries, noNexus)).toEqual([current])
    const unordered = new Map<number, VersionState>([[1, { status: 'known', version: '2.0b' }]])
    expect(updatableMods([current], unordered, noSummaries, noNexus)).toEqual([current])
    expect(
        updatableMods([{ ...current, updateStatus: 'outdated' }], older, noSummaries, noNexus)
    ).toHaveLength(1)
    expect(resolveUpdateTarget([current], { ...detail, version: '2.0.0' }, [file(10)]).status).toBe(
        'unchanged'
    )
})

it('skips mods whose installed version is already current', () => {
    expect(
        resolveUpdateTarget([installed], { ...detail, version: 'first' }, [file(10)]).status
    ).toBe('unchanged')
    expect(resolveUpdateTarget([installed], { ...detail, version: '' }, [file(10)]).status).toBe(
        'unchanged'
    )
})

it('skips a replacement that is already installed and a file Nexus lists as current', () => {
    const nexus = { ...installed, source: 'nexus', fileRemoteId: '10', fileId: undefined }
    const newer = { ...nexus, uid: 'two', fileRemoteId: '11', version: 'second' }
    const versions = new Map<number, VersionState>([[1, { status: 'known', version: 'second' }]])
    const replaced = new Map([
        [
            1,
            [
                {
                    fileId: 10,
                    update: { status: 'replaced' as const, fileId: 11, version: 'second' },
                },
            ],
        ],
    ])
    expect(updatableMods([nexus, newer], versions, noSummaries, replaced)).toEqual([])
    // A page newer than both files updates the installed replacement, not the old file.
    const third = new Map<number, VersionState>([[1, { status: 'known', version: 'third' }]])
    expect(updatableMods([nexus, newer], third, noSummaries, replaced)).toEqual([newer])
    expect(updatableMods([nexus], versions, noSummaries, replaced)).toEqual([nexus])
    const current = new Map([[1, [{ fileId: 10, update: { status: 'current' as const } }]]])
    expect(updatableMods([nexus], versions, noSummaries, current)).toEqual([])
})
