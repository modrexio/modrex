import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { errorMessage } from './error-message.mts'

// Stop hook for Claude Code and Codex. It only reports and never edits, because uncommitted
// changes may belong to the owner.

const RUST_PATHS = ['rust-toolchain.toml', 'apps/desktop/src-tauri', ':(exclude,glob)**/*.md']
const OUTPUT_LIMIT = 6000
// Below the timeout in both hook files, so a slow build is reported instead of killed silently.
const CHECK_TIMEOUT = 240_000

const CHECKS = [
    ['fmt', '--all', '--', '--check', '-l'],
    ['clippy', '--quiet', '--locked', '--workspace', '--all-targets', '--', '-D', 'warnings'],
]

function git(root: string, args: string[]) {
    return execFileSync('git', args, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 })
}

// Names the exact uncommitted Rust state, or null when there is none.
function rustState(root: string) {
    const diff = git(root, ['diff', 'HEAD', '--binary', '--', ...RUST_PATHS])
    const untracked = git(root, [
        'ls-files',
        '--others',
        '--exclude-standard',
        '-z',
        '--',
        ...RUST_PATHS,
    ])
        .split('\0')
        .filter((file) => file !== '')
    if (!diff && untracked.length === 0) return null
    const hash = createHash('sha256')
    hash.update(git(root, ['rev-parse', 'HEAD']))
    hash.update(diff)
    for (const file of untracked) hash.update(file).update(readFileSync(join(root, file)))
    return hash.digest('hex')
}

function failures(root: string) {
    const failed: string[] = []
    for (const args of CHECKS) {
        const result = spawnSync('cargo', args, {
            cwd: join(root, 'apps/desktop/src-tauri'),
            env: { ...process.env, CARGO_BUILD_WARNINGS: 'deny' },
            encoding: 'utf8',
            maxBuffer: 1 << 28,
            timeout: CHECK_TIMEOUT,
        })
        if (result.error) throw result.error
        if (result.status === 0) continue
        const output = result.stdout + result.stderr
        failed.push(`cargo ${args.join(' ')}\n${output.slice(0, OUTPUT_LIMIT)}`)
    }
    return failed
}

function stopDecision(cwd: string, alreadyContinued: boolean) {
    // CLAUDE_PROJECT_DIR and this file stay in the first checkout when an agent moves to a
    // worktree. Only cwd follows it.
    const root = git(cwd, ['rev-parse', '--show-toplevel']).trim()
    const state = rustState(root)
    if (!state) return {}
    const record = resolve(root, git(root, ['rev-parse', '--git-path', 'modrex-rust-check']).trim())
    const previous = existsSync(record) ? readFileSync(record, 'utf8') : ''
    if (previous === `passed ${state}`) return {}

    const failed = failures(root)
    writeFileSync(record, `${failed.length === 0 ? 'passed' : 'failed'} ${state}`)
    if (failed.length === 0) return {}
    // The agent gets one try per state. A failure it left alone goes to the owner, because
    // blocking again would only repeat the turn.
    if (alreadyContinued || previous === `failed ${state}`) {
        return { systemMessage: `Rust checks still fail:\n${failed.join('\n')}` }
    }
    return {
        decision: 'block',
        reason: `The uncommitted Rust changes fail checks that CI runs. Fix what you changed. If the failing code is not yours, leave it and tell the owner.\n\n${failed.join('\n')}`,
    }
}

const input = JSON.parse(readFileSync(0, 'utf8')) as { cwd: string; stop_hook_active: boolean }
try {
    console.log(JSON.stringify(stopDecision(input.cwd, input.stop_hook_active)))
} catch (error) {
    // Both agents need JSON on stdout to show the reason to the owner.
    console.log(
        JSON.stringify({ systemMessage: `Rust checks did not run: ${errorMessage(error)}` })
    )
}
