import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test, { type TestContext } from 'node:test'
import { checkAdapters, checkLinks, checkNames, checkSizes } from './check-agents.mts'

function write(root: string, files: Record<string, string>) {
    for (const [file, text] of Object.entries(files)) {
        mkdirSync(dirname(join(root, file)), { recursive: true })
        writeFileSync(join(root, file), text)
    }
    return Object.keys(files)
}

function tempRoot(t: TestContext) {
    const root = mkdtempSync(join(tmpdir(), 'modrex-agents-'))
    t.after(() => rmSync(root, { recursive: true, force: true }))
    return root
}

function commitAll(root: string) {
    const git = (...args: string[]) => execFileSync('git', args, { cwd: root, encoding: 'utf8' })
    git('init', '-q')
    git('add', '-A')
    git(
        '-c',
        'user.name=t',
        '-c',
        'user.email=t@t.test',
        'commit',
        '-q',
        '--no-gpg-sign',
        '-m',
        'base'
    )
}

test('a chain within the limit may grow up to it', (t) => {
    const root = tempRoot(t)
    const agents = write(root, { 'AGENTS.md': 'a'.repeat(100), 'app/AGENTS.md': 'b'.repeat(100) })
    commitAll(root)
    write(root, { 'app/AGENTS.md': 'b'.repeat(32768 - 100) })
    assert.deepEqual(checkSizes(root, agents, 'HEAD'), [])
    write(root, { 'app/AGENTS.md': 'b'.repeat(32768 - 99) })
    assert.match(checkSizes(root, agents, 'HEAD').join(), /^app\/AGENTS\.md: .* 32769 bytes/)
})

test('a chain already over the limit may shrink but not grow, through a parent either', (t) => {
    const root = tempRoot(t)
    const agents = write(root, { 'AGENTS.md': 'a'.repeat(100), 'app/AGENTS.md': 'b'.repeat(40000) })
    commitAll(root)
    write(root, { 'app/AGENTS.md': 'b'.repeat(39999) })
    assert.deepEqual(checkSizes(root, agents, 'HEAD'), [])
    write(root, { 'AGENTS.md': 'a'.repeat(102) })
    assert.match(checkSizes(root, agents, 'HEAD').join(), /^app\/AGENTS\.md: .* 40101 bytes/)
})

test('a sibling directory sharing a name prefix is not a parent', (t) => {
    const root = tempRoot(t)
    const agents = write(root, {
        'app/AGENTS.md': 'a'.repeat(20000),
        'app-two/AGENTS.md': 'b'.repeat(20000),
    })
    commitAll(root)
    assert.deepEqual(checkSizes(root, agents, 'HEAD'), [])
})

test('names and source files in backticks must exist, outside prose and fences', (t) => {
    const root = tempRoot(t)
    const tracked = write(root, {
        'src/engine.rs': 'fn read_state() {}',
        'tests/export_reference.rs': '',
        'assets.txt': 'gone_function',
        'notes.md': 'gone_function',
        'AGENTS.md': [
            '`read_state` and `engine.rs::read_state()` and `export_reference.rs` are fine.',
            '`bun run build`, `Outdated` and `state.json` are not code names.',
            '```',
            '`fenced_example`',
            '```',
            '`gone_function` and `State::lostMethod(x)` and `gone.rs` are stale.',
            '`src/engine.rs::missing_function` is stale too.',
        ].join('\n'),
    })
    const problems = checkNames(root, ['AGENTS.md'], tracked)
    assert.equal(problems.length, 4)
    for (const name of [':6: gone_function', ':6: lostMethod', 'gone.rs', ':7: missing_function']) {
        assert.ok(problems.some((problem) => problem.includes(name)))
    }
})

test('links resolve from the file that holds them, case included', (t) => {
    const root = tempRoot(t)
    const tracked = write(root, {
        'docs/Guide.md': '',
        'app/AGENTS.md':
            '[a](../docs/Guide.md#part) [b](../docs/) [c](https://a.test/x) [d](../docs/guide.md)',
    })
    assert.deepEqual(checkLinks(root, ['app/AGENTS.md'], tracked), [
        'app/AGENTS.md: link to ../docs/guide.md has no tracked file behind it',
    ])
})

test('a topic file named in backticks must exist', (t) => {
    const root = tempRoot(t)
    const tracked = write(root, {
        'AGENTS.md':
            'Read `.agents/rules/games.md`.\nRead `.agents/rules/gone.md`.\nSee `.agents/skills/<name>/SKILL.md`.',
        '.agents/rules/games.md': '',
    })
    assert.deepEqual(checkLinks(root, ['AGENTS.md'], tracked), [
        'AGENTS.md:2: .agents/rules/gone.md does not exist',
    ])
})

const adapters = {
    'AGENTS.md': 'rules',
    'CLAUDE.md': '@AGENTS.md\n',
    '.agents/skills/tidy/SKILL.md': '---\nname: tidy\ndescription: Tidy up.\n---\n\n# tidy\n',
    '.claude/commands/tidy.md':
        'Tidy up.\n\nLoad and follow the full instructions from .agents/skills/tidy/SKILL.md with argument: $ARGUMENTS\n',
    '.claude/hooks/format.mjs': '',
    '.claude/settings.json':
        '{"command": "bun \\"$CLAUDE_PROJECT_DIR/.claude/hooks/format.mjs\\""}',
}

test('adapters that match the shared files pass', (t) => {
    const root = tempRoot(t)
    assert.deepEqual(checkAdapters(root, ['AGENTS.md'], write(root, adapters)), [])
})

test('losing the root rules is reported even when their import goes too', (t) => {
    const root = tempRoot(t)
    const tracked = write(root, adapters).filter((file) => !/^(AGENTS|CLAUDE)\.md$/.test(file))
    assert.deepEqual(checkAdapters(root, [], tracked), [
        'AGENTS.md: the shared root rules are missing',
    ])
})

test('each way an adapter can drift is reported', (t) => {
    const cases: [string, Record<string, string>, RegExp][] = [
        ['extra text in CLAUDE.md', { 'CLAUDE.md': '@AGENTS.md\nmore\n' }, /^CLAUDE\.md: must/],
        ['no import beside a nested file', { 'app/AGENTS.md': 'x' }, /^app\/CLAUDE\.md: must/],
        ['import with nothing to import', { 'lib/CLAUDE.md': '@AGENTS.md\n' }, /^lib\/CLAUDE\.md/],
        ['reworded command', { '.claude/commands/tidy.md': 'Tidy.\n' }, /tidy\.md: must hold/],
        [
            'command without a skill',
            { '.claude/commands/old.md': 'Old.\n' },
            /old\.md: has no skill/,
        ],
        [
            'frontmatter that does not parse',
            {
                '.agents/skills/tidy/SKILL.md':
                    '---\nname: tidy\ndescription: Use when: tidying.\n---\n',
                '.claude/commands/tidy.md': '',
            },
            /SKILL\.md: needs valid frontmatter/,
        ],
        ['missing hook', { '.claude/settings.json': '".claude/hooks/gone.mjs"' }, /gone\.mjs does/],
        [
            'missing rule',
            { '.claude/rules/a.md': 'Read `.agents/rules/a.md`.' },
            /rules\/a\.md does/,
        ],
    ]
    for (const [name, change, expected] of cases) {
        const root = tempRoot(t)
        const tracked = write(root, { ...adapters, ...change })
        const agents = tracked.filter((file) => file.endsWith('AGENTS.md'))
        const problems = checkAdapters(root, agents, tracked)
        assert.equal(problems.length, 1, name)
        assert.match(problems[0], expected, name)
    }
})
