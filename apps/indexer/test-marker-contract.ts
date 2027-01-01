// The indexer half of the representative-file contract. modrex-main runs the same vectors
// against its own picker (marker_contract_tests.rs), so a change that makes the two disagree
// fails here as well as there, instead of quietly producing hashes no installed copy can match.

import { strict as assert } from 'node:assert'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

import { chooseMarker } from './postgres/marker-archive.js'
import { decodeZipName } from './postgres/zip-names.js'

interface Case {
    name: string
    files: string[]
    expected: string | null
}

const contract = JSON.parse(
    readFileSync(join(import.meta.dirname, 'marker-contract.json'), 'utf8')
) as { cases: Case[] }

assert.ok(contract.cases.length > 0, 'the contract has vectors')

for (const testCase of contract.cases) {
    assert.equal(chooseMarker(testCase.files), testCase.expected, testCase.name)

    // Archives normally wrap their files in one folder named after the mod, which the picker
    // strips before comparing, so the same vectors must resolve to the same relative file.
    const wrapper = 'Some Mod v2/'
    const wrapped = testCase.files.map((path) => wrapper + path)
    const wrappedExpectation = testCase.expected === null ? null : wrapper + testCase.expected
    assert.equal(
        chooseMarker(wrapped),
        wrappedExpectation,
        `${testCase.name} (inside a wrapper folder)`
    )

    // Directory entries are listed by some archives and must never be picked.
    const withDirectories = [...wrapped, wrapper, `${wrapper}anims/`]
    assert.equal(
        chooseMarker(withDirectories),
        wrappedExpectation,
        `${testCase.name} (with directory entries present)`
    )
}

// A macOS archiver's __MACOSX tree beside the real folder, which the desktop never installs
// (classify_archive_dirs). The pick is the file the desktop hashes in the installed folder, even
// when the folder's name sorts after the underscore.
const jacket = 'Jacket Retextured By Ocean aka Mr Chip/units/payday2/characters/shared_textures'
assert.equal(
    chooseMarker([
        'Jacket Retextured By Ocean aka Mr Chip/.DS_Store',
        '__MACOSX/Jacket Retextured By Ocean aka Mr Chip/._.DS_Store',
        `${jacket}/fps_arms_jacket_df.texture`,
        `${jacket}/jacket_body_df.texture`,
        `__MACOSX/${jacket}/._jacket_body_df.texture`,
    ]),
    `${jacket}/fps_arms_jacket_df.texture`,
    'resource forks beside a real folder are never the pick (PD2 mod 16416)'
)
assert.equal(
    chooseMarker([
        'jacket/units/a.texture',
        '__MACOSX/jacket/units/._a.texture',
        '__MACOSX/._jacket',
    ]),
    'jacket/units/a.texture',
    'resource forks never win over a folder that sorts after them'
)

console.log(`marker contract test passed (${contract.cases.length} vectors)`)

// The ZIP name half: the desktop runs the same vectors through its zip crate
// (zip_name_contract_tests.rs). The index takes a trailing slash as a directory.
interface NameCase {
    name: string
    flags: number
    rawHex: string
    extraHex: string
    expected: string
    isDirectory: boolean
}

const names = JSON.parse(
    readFileSync(join(import.meta.dirname, 'zip-name-contract.json'), 'utf8')
) as { cases: NameCase[] }

assert.ok(names.cases.length > 0, 'the zip name contract has vectors')

for (const testCase of names.cases) {
    const { name } = decodeZipName(
        Buffer.from(testCase.rawHex, 'hex'),
        Buffer.from(testCase.extraHex, 'hex')
    )
    assert.equal(name, testCase.expected, testCase.name)
    assert.equal(name.endsWith('/'), testCase.isDirectory, `${testCase.name} (directory)`)
}

console.log(`zip name contract test passed (${names.cases.length} vectors)`)
