import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { errorMessage } from './error-message.mts'

const CHANNEL = 'https://static.rust-lang.org/dist/channel-rust-stable.toml'
const PIN_FILE = 'rust-toolchain.toml'
const PIN = /^channel = "(\d+\.\d+\.\d+)"$/m

export type Toolchain = { channel: string; profile: string; components: string[] }

export function pinnedRust(root: string) {
    const text = readFileSync(join(root, PIN_FILE), 'utf8')
    if (!PIN.test(text)) throw new Error(`${PIN_FILE} does not pin an exact version`)
    return (Bun.TOML.parse(text) as { toolchain: Toolchain }).toolchain
}

export async function latestRust(channel = CHANNEL) {
    const response = await fetch(channel, { signal: AbortSignal.timeout(10_000) })
    if (!response.ok) throw new Error(`${channel} answered ${response.status}`)
    const manifest = Bun.TOML.parse(await response.text()) as {
        pkg?: { rust?: { version: string } }
    }
    const version = /^\d+\.\d+\.\d+(?= )/.exec(manifest.pkg?.rust?.version ?? '')?.[0]
    if (!version) throw new Error(`${channel} names no Rust version`)
    return version
}

// Bun release prints this after its own work is done, so a failed lookup is reported in the
// same line instead of stopping a release.
export async function rustReminder(root: string, channel = CHANNEL) {
    try {
        const pinned = pinnedRust(root).channel
        const latest = await latestRust(channel)
        if (Bun.semver.order(latest, pinned) <= 0) return null
        return `Rust ${latest} is out and this repository uses ${pinned}. Run bun rust-update.`
    } catch (error) {
        return `Could not check for a newer Rust: ${errorMessage(error)}`
    }
}

export async function updateRust(
    root: string,
    install: (toolchain: Toolchain) => void,
    channel = CHANNEL
) {
    const pinned = pinnedRust(root)
    const latest = await latestRust(channel)
    if (Bun.semver.order(latest, pinned.channel) <= 0) {
        return `Rust ${pinned.channel} is the latest stable version.`
    }

    install({ ...pinned, channel: latest })
    const path = join(root, PIN_FILE)
    writeFileSync(path, readFileSync(path, 'utf8').replace(PIN, `channel = "${latest}"`))
    return `Moved the Rust pin from ${pinned.channel} to ${latest}.\nNext: have an agent run the rust skill with "update ${pinned.channel} ${latest}".`
}

// The version is named because a bare rustup install follows RUSTUP_TOOLCHAIN and directory
// overrides before the pin.
function rustupInstall({ channel, profile, components }: Toolchain) {
    const options = ['--no-self-update', '--profile', profile, '--component', components.join(',')]
    execFileSync('rustup', ['toolchain', 'install', channel, ...options], { stdio: 'inherit' })
}

if (import.meta.main) {
    try {
        const root = fileURLToPath(new URL('../../../', import.meta.url))
        console.log(await updateRust(root, rustupInstall))
    } catch (error) {
        console.error(`Rust was not updated: ${errorMessage(error)}`)
        process.exit(1)
    }
}
