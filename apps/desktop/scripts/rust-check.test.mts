import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import {
    chmodSync,
    existsSync,
    mkdirSync,
    mkdtempSync,
    readFileSync,
    rmSync,
    writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test, { type TestContext } from 'node:test'
import { fileURLToPath } from 'node:url'

const HOOK = fileURLToPath(new URL('./rust-check.mts', import.meta.url))
const PATHS = 'rust-toolchain.toml apps/desktop/src-tauri :(exclude,glob)**/*.md'

// Stand-in tools. Git answers from files in the checkout it runs in and rejects any other
// question. Cargo logs each call and fails while a file named broken exists.
const GIT = `#!/bin/sh
case "$*" in
    "rev-parse --show-toplevel") echo "$PWD" ;;
    "rev-parse HEAD") cat head ;;
    "rev-parse --git-path modrex-rust-check") echo record ;;
    "diff HEAD --binary -- ${PATHS}") cat diff ;;
    "ls-files --others --exclude-standard -z -- ${PATHS}") cat untracked ;;
    *) echo "unexpected git $*" >&2; exit 1 ;;
esac
`
const CARGO = `#!/bin/sh
echo "$CARGO_BUILD_WARNINGS $*" >> ../../../log
[ ! -e ../../../broken ] || { echo "error: $1 is unhappy"; exit 101; }
`
const BOTH = [
    'deny fmt --all -- --check -l',
    'deny clippy --quiet --locked --workspace --all-targets -- -D warnings',
]

// The hook runs from the real checkout and is pointed at this one by cwd, as in a worktree.
function checkout(t: TestContext) {
    const root = mkdtempSync(join(tmpdir(), 'modrex-rust-check-'))
    t.after(() => rmSync(root, { recursive: true, force: true }))
    const write = (file: string, text: string) => writeFileSync(join(root, file), text)
    mkdirSync(join(root, 'apps/desktop/src-tauri'), { recursive: true })
    mkdirSync(join(root, 'bin'))
    write('head', 'one\n')
    write('diff', '')
    write('untracked', '')
    write('bin/git', GIT)
    write('bin/cargo', CARGO)
    for (const tool of ['git', 'cargo']) chmodSync(join(root, 'bin', tool), 0o755)

    const stop = (active = false) => {
        const log = join(root, 'log')
        rmSync(log, { force: true })
        const result = spawnSync(process.execPath, [HOOK], {
            cwd: tmpdir(),
            input: JSON.stringify({ cwd: root, stop_hook_active: active }),
            env: { ...process.env, PATH: `${join(root, 'bin')}:/usr/bin:/bin` },
            encoding: 'utf8',
        })
        assert.equal(result.status, 0, result.stderr)
        return {
            answer: JSON.parse(result.stdout) as Record<string, string>,
            ran: existsSync(log) ? readFileSync(log, 'utf8').trim().split('\n') : [],
        }
    }
    return { root, write, stop }
}

// Windows cannot start the shell scripts that stand in for git and cargo.
const unixOnly = { skip: process.platform === 'win32' }

test('a turn without Rust changes never starts cargo', unixOnly, (t) => {
    assert.deepEqual(checkout(t).stop(), { answer: {}, ran: [] })
})

test('each passing state is checked once', unixOnly, (t) => {
    const { write, stop } = checkout(t)
    write('diff', '+fn b() {}\n')
    assert.deepEqual(stop(), { answer: {}, ran: BOTH })
    assert.deepEqual(stop(), { answer: {}, ran: [] })
    write('diff', '+fn c() {}\n')
    assert.deepEqual(stop().ran, BOTH)
    write('head', 'two\n')
    assert.deepEqual(stop().ran, BOTH)
})

test('the contents of a new file count, not only its name', unixOnly, (t) => {
    const { write, stop } = checkout(t)
    write('untracked', 'new.rs\0')
    write('new.rs', 'fn n() {}\n')
    assert.deepEqual(stop().ran, BOTH)
    assert.deepEqual(stop().ran, [])
    write('new.rs', 'fn m() {}\n')
    assert.deepEqual(stop().ran, BOTH)
})

test('a failure goes to the agent once and to the owner while it lasts', unixOnly, (t) => {
    const { root, write, stop } = checkout(t)
    write('broken', '')
    write('diff', '+fn b() {}\n')
    const first = stop().answer
    assert.equal(first.decision, 'block')
    assert.match(first.reason!, /error: fmt is unhappy[\s\S]*error: clippy is unhappy/)
    for (const active of [true, false]) {
        const { answer } = stop(active)
        assert.equal(answer.decision, undefined)
        assert.match(answer.systemMessage!, /still fail/)
    }
    // The cause can sit outside the diff, such as a full disk, so the same diff may pass later.
    rmSync(join(root, 'broken'))
    assert.deepEqual(stop(), { answer: {}, ran: BOTH })
    assert.deepEqual(stop(), { answer: {}, ran: [] })
})

test('a tool that cannot start is reported and never recorded', unixOnly, (t) => {
    const { root, write, stop } = checkout(t)
    write('diff', '+fn b() {}\n')
    write('bin/cargo', '#!/no/such/interpreter\n')
    const { answer } = stop()
    assert.equal(answer.decision, undefined)
    assert.match(answer.systemMessage!, /did not run/)
    assert.equal(existsSync(join(root, 'record')), false)
})
