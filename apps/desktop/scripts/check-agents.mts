import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { join, posix } from 'node:path'
import { fileURLToPath } from 'node:url'

// Keeps the agent instructions loadable and tied to the code they describe. It cannot tell
// whether a sentence is true, only that the names, files and adapters it relies on exist.

// Codex reads AGENTS.md files from the root down and drops everything past this many bytes.
const CHAIN_LIMIT = 32768

const SOURCE_FILE = /^[\w./@-]+\.(rs|ts|tsx|mts|mjs|astro)$/
const CODE_NAME = /^(?=.{6,}$)(?=.*(_|[a-z][A-Z]))[A-Za-z_]\w*$/

function git(root: string, args: string[]) {
    return execFileSync('git', args, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 })
}

// A Windows checkout may hold CRLF, which would change both sizes and exact comparisons.
function read(root: string, file: string) {
    return readFileSync(join(root, file), 'utf8').replaceAll('\r\n', '\n')
}

function isAgentsFile(file: string) {
    return posix.basename(file) === 'AGENTS.md'
}

function chainSizes(sizes: Map<string, number>) {
    const chains = new Map<string, number>()
    for (const file of sizes.keys()) {
        const dir = posix.dirname(file)
        let total = 0
        for (const [other, size] of sizes) {
            const scope = posix.dirname(other)
            if (scope === '.' || scope === dir || dir.startsWith(`${scope}/`)) total += size
        }
        chains.set(file, total)
    }
    return chains
}

function sizesAt(root: string, revision: string) {
    const sizes = new Map<string, number>()
    for (const line of git(root, ['ls-tree', '-r', '-l', '--full-tree', revision]).split('\n')) {
        const [meta, file] = line.split('\t')
        if (file && isAgentsFile(file)) sizes.set(file, Number(meta.trim().split(/\s+/)[3]))
    }
    return sizes
}

// A chain already over the limit may shrink but not grow, so cleanup can land in small steps.
export function checkSizes(root: string, agents: string[], base: string): string[] {
    const before = chainSizes(sizesAt(root, base))
    const now = chainSizes(
        new Map(agents.map((file) => [file, Buffer.byteLength(read(root, file))]))
    )
    const problems: string[] = []
    for (const [file, size] of now) {
        const allowed = Math.max(CHAIN_LIMIT, before.get(file) ?? 0)
        if (size > allowed) {
            problems.push(
                `${file}: this file and its parents hold ${size} bytes, over the ${allowed} allowed. Shorten one of them.`
            )
        }
    }
    return problems
}

function codeSpans(text: string) {
    const spans: { line: number; span: string }[] = []
    let fenced = false
    for (const [index, line] of text.split('\n').entries()) {
        if (line.trimStart().startsWith('```')) fenced = !fenced
        if (fenced) continue
        for (const [, span] of line.matchAll(/`([^`]+)`/g)) spans.push({ line: index + 1, span })
    }
    return spans
}

// Prose, data lists and this check's own fixtures are left out, or a stale name would be kept
// alive by a file that only mentions it.
const CODE_FILE = /\.(rs|tsx?|mts|mjs|astro|mdx|css|html|toml|json|ya?ml|sql|sh|ps1|nsi)$/
const FIXTURES = 'apps/desktop/scripts/check-agents.test.mts'

function namesInCode(root: string, tracked: string[]) {
    const names = new Set<string>()
    for (const file of tracked) {
        if (!CODE_FILE.test(file) || file === FIXTURES) continue
        for (const [name] of read(root, file).matchAll(/[A-Za-z_]\w*/g)) names.add(name)
    }
    return names
}

export function checkNames(root: string, agents: string[], tracked: string[]): string[] {
    const problems: string[] = []
    const mentions: { at: string; name: string }[] = []
    for (const file of agents) {
        for (const { line, span } of codeSpans(read(root, file))) {
            const at = `${file}:${line}`
            const [path, ...members] = span.split('::')
            const isFile = SOURCE_FILE.test(path)
            if (isFile && !tracked.some((entry) => `/${entry}`.endsWith(`/${path}`))) {
                problems.push(`${at}: no tracked file matches ${path}`)
            }
            const symbol = isFile ? members.join('::') : span
            if (!/^[\w.:]+(\(.*\))?$/.test(symbol)) continue
            for (const name of symbol.replace(/\(.*$/, '').split(/::|\./)) {
                if (CODE_NAME.test(name)) mentions.push({ at, name })
            }
        }
    }
    const existing = namesInCode(root, tracked)
    for (const { at, name } of mentions) {
        if (existing.has(name)) continue
        problems.push(
            `${at}: ${name} is not in the code. Fix the text, or drop the backticks if it is an outside name.`
        )
    }
    return problems
}

export function checkLinks(root: string, files: string[], tracked: string[]): string[] {
    const problems: string[] = []
    for (const file of files) {
        for (const [, target] of read(root, file).matchAll(/\]\(([^)#\s]+)[^)]*\)/g)) {
            if (/^[a-z]+:/.test(target)) continue
            const path = posix.join(posix.dirname(file), target).replace(/\/$/, '')
            if (tracked.some((entry) => entry === path || entry.startsWith(`${path}/`))) continue
            problems.push(`${file}: link to ${target} has no tracked file behind it`)
        }
        // Agents are sent to topic files by name, so a dead path silently loses the rules in it.
        for (const { line, span } of codeSpans(read(root, file))) {
            if (!/^\.agents\/[\w./-]+\.md$/.test(span) || tracked.includes(span)) continue
            problems.push(`${file}:${line}: ${span} does not exist`)
        }
    }
    return problems
}

function skillHeader(text: string) {
    const yaml = /^---\n([\s\S]*?)\n---\n/.exec(text)?.[1]
    if (!yaml) return null
    try {
        return Bun.YAML.parse(yaml) as { name?: string; description?: string } | null
    } catch {
        // The caller reports a header that does not parse like one that is missing.
        return null
    }
}

export function checkAdapters(root: string, agents: string[], tracked: string[]): string[] {
    const problems: string[] = []
    if (!agents.includes('AGENTS.md')) problems.push('AGENTS.md: the shared root rules are missing')
    for (const file of agents) {
        const adapter = posix.join(posix.dirname(file), 'CLAUDE.md')
        if (!tracked.includes(adapter) || read(root, adapter) !== '@AGENTS.md\n') {
            problems.push(`${adapter}: must exist and hold only @AGENTS.md`)
        }
    }
    for (const file of tracked) {
        if (posix.basename(file) !== 'CLAUDE.md') continue
        if (!agents.includes(posix.join(posix.dirname(file), 'AGENTS.md'))) {
            problems.push(`${file}: has no AGENTS.md beside it`)
        }
    }

    const commands = new Set(tracked.filter((file) => file.startsWith('.claude/commands/')))
    for (const file of tracked) {
        const skill = /^\.agents\/skills\/([^/]+)\/SKILL\.md$/.exec(file)?.[1]
        if (!skill) continue
        const command = `.claude/commands/${skill}.md`
        const hasCommand = commands.delete(command)
        const header = skillHeader(read(root, file))
        if (header?.name !== skill || !header.description) {
            problems.push(`${file}: needs valid frontmatter with its folder name and a description`)
            continue
        }
        const expected = `${header.description}\n\nLoad and follow the full instructions from ${file} with argument: $ARGUMENTS\n`
        if (!hasCommand || read(root, command) !== expected) {
            problems.push(`${command}: must hold exactly:\n${expected}`)
        }
    }
    for (const command of commands) problems.push(`${command}: has no skill in .agents/skills`)

    for (const file of tracked) {
        if (file !== '.claude/settings.json' && !file.startsWith('.claude/rules/')) continue
        for (const [path] of read(root, file).matchAll(/\.(claude|agents)\/[\w./-]+\.\w+/g)) {
            if (!tracked.includes(path)) problems.push(`${file}: ${path} does not exist`)
        }
    }
    return problems
}

if (import.meta.main) {
    const root = fileURLToPath(new URL('../../../', import.meta.url))
    const tracked = git(root, ['ls-files', '-z'])
        .split('\0')
        .filter((file) => file !== '' && existsSync(join(root, file)))
    const agents = tracked.filter(isAgentsFile)
    const shared = tracked.filter((file) => /^\.agents\/.+\.md$/.test(file))
    const rules = shared.filter((file) => file.startsWith('.agents/rules/'))
    const base = process.env.AGENTS_BASE || git(root, ['merge-base', 'HEAD', 'origin/main']).trim()

    const problems = [
        ...checkSizes(root, agents, base),
        ...checkNames(root, [...agents, ...rules], tracked),
        ...checkLinks(root, [...agents, ...shared], tracked),
        ...checkAdapters(root, agents, tracked),
    ]
    if (problems.length > 0) {
        console.error('Agent instruction check failed:')
        for (const problem of problems) console.error(`  ${problem}`)
        process.exit(1)
    }
    const over = [
        ...chainSizes(new Map(agents.map((file) => [file, Buffer.byteLength(read(root, file))]))),
    ].filter(([, size]) => size > CHAIN_LIMIT)
    console.log(
        `Agent instructions OK (${agents.length} files, ${over.length} chains still over ${CHAIN_LIMIT} bytes).`
    )
}
