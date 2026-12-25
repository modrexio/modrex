import { afterEach, describe, expect, test } from 'bun:test'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { latestRust, pinnedRust, rustReminder, type Toolchain, updateRust } from './rust-update.mts'

const cleanups: (() => unknown)[] = []
afterEach(() => {
    for (const cleanup of cleanups.splice(0)) cleanup()
})

const toolchain = (version: string) =>
    `[toolchain]\nchannel = "${version}"\nprofile = "minimal"\ncomponents = ["clippy", "rustfmt"]\n`

function repo(version: string) {
    const root = mkdtempSync(join(tmpdir(), 'modrex-rust-'))
    cleanups.push(() => rmSync(root, { recursive: true, force: true }))
    writeFileSync(join(root, 'rust-toolchain.toml'), toolchain(version))
    return root
}

function channel(body: string, status = 200) {
    const server = Bun.serve({ port: 0, fetch: () => new Response(body, { status }) })
    cleanups.push(() => server.stop(true))
    return server.url.href
}

// The real file lists every package with its own version, and rust is not the first.
const stable = (version: string) =>
    `manifest-version = "2"\n\n[pkg.cargo]\nversion = "0.99.0 (aaa 2026-01-01)"\n\n[pkg.rust]\nversion = "${version} (4fe83d837 2026-12-22)"\n`

const pinFile = (root: string) => readFileSync(join(root, 'rust-toolchain.toml'), 'utf8')

describe('latestRust', () => {
    test('reads the compiler version and not another package', async () => {
        const manifest = stable('1.101.0')
        expect(await latestRust(channel(manifest))).toBe('1.101.0')
        expect(await latestRust(channel(manifest.replaceAll('\n', '\r\n')))).toBe('1.101.0')
    })

    test('refuses a file without one', async () => {
        await expect(latestRust(channel('[pkg]\n'))).rejects.toThrow('names no Rust version')
    })
})

describe('rustReminder', () => {
    test('is silent when the pin is current', async () => {
        expect(await rustReminder(repo('1.101.0'), channel(stable('1.101.0')))).toBeNull()
    })

    test('compares versions as numbers', async () => {
        expect(await rustReminder(repo('1.99.1'), channel(stable('1.101.0')))).toBe(
            'Rust 1.101.0 is out and this repository uses 1.99.1. Run bun rust-update.'
        )
        expect(await rustReminder(repo('1.101.0'), channel(stable('1.99.1')))).toBeNull()
    })

    test('reports a failed lookup instead of throwing', async () => {
        expect(await rustReminder(repo('1.101.0'), channel('', 503))).toContain(
            'Could not check for a newer Rust'
        )
    })
})

describe('updateRust', () => {
    test('installs the named version first and then moves only the version', async () => {
        const root = repo('1.100.1')
        const installed: Toolchain[] = []
        const install = (toolchain: Toolchain) => {
            expect(pinnedRust(root).channel).toBe('1.100.1')
            installed.push(toolchain)
        }
        await updateRust(root, install, channel(stable('1.101.0')))
        expect(installed).toEqual([
            { channel: '1.101.0', profile: 'minimal', components: ['clippy', 'rustfmt'] },
        ])
        expect(pinFile(root)).toBe(toolchain('1.101.0'))
    })

    test('leaves the pin alone when the install fails', async () => {
        const root = repo('1.100.1')
        const install = () => {
            throw new Error('no network')
        }
        await expect(updateRust(root, install, channel(stable('1.101.0')))).rejects.toThrow(
            'no network'
        )
        expect(pinFile(root)).toBe(toolchain('1.100.1'))
    })

    test('does nothing when the pin is current', async () => {
        const root = repo('1.101.0')
        const install = () => {
            throw new Error('must not run')
        }
        expect(await updateRust(root, install, channel(stable('1.101.0')))).toContain('latest')
    })
})
