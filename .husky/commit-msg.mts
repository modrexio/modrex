// Port of "commitlint --edit <file>" from @commitlint/cli 21.3.0 with the rules of
// @commitlint/config-conventional 21.3.0. It reproduces the upstream parsing, default ignores,
// rule checks, report text, colors and exit codes exactly, so the commit-msg hook accepts and
// rejects the same messages. Each section names the upstream module it mirrors. Keep quirks
// such as raw lines still holding comment lines: they decide real outcomes.

import { readdir, readFile, stat } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'

const HELP_URL = 'https://github.com/conventional-changelog/commitlint/#what-is-commitlint'
const TYPES = [
    'build',
    'chore',
    'ci',
    'docs',
    'feat',
    'fix',
    'perf',
    'refactor',
    'revert',
    'style',
    'test',
]
const SCISSOR = '------------------------ >8 ------------------------'

// conventional-changelog-conventionalcommits 10.4.0 parser options, as compiled by
// conventional-commits-parser 7.1.2. The unicode pair is the retry @commitlint/parse makes for
// headers with non-ASCII text that got no type from the ASCII pair.
const HEADER = /^(\w*)(?:\((.*)\))?!?: (.*)$/
const BREAKING_HEADER = /^(\w*)(?:\((.*)\))?!: (.*)$/
const UNICODE_HEADER = /^([\p{L}\p{M}\p{N}_]*)(?:\((.*)\))?!?: (.*)$/u
const UNICODE_BREAKING_HEADER = /^([\p{L}\p{M}\p{N}_]*)(?:\((.*)\))?!: (.*)$/u
const NOTE = /^(?:\*\s+)?(BREAKING CHANGE|BREAKING-CHANGE):\s*(.*)/i
const FOOTER_TOKEN = /^(?:BREAKING CHANGE|[\w-]+)(?::\s+|\s+(?:#)).+/i

interface Commit {
    header: string | null
    body: string | null
    footer: string | null
    type: string | null
    subject: string | null
}

interface Problem {
    level: 1 | 2
    name: string
    message: string
}

// @commitlint/is-ignored defaults.

const IGNORED = [
    /^((Merge pull request)|(Merge (.*?) into (.*?)|(Merge branch (.*?)))(?:\r?\n|$))/,
    /^(Merge tag (.*?))(?:\r?\n|$)/,
    /^(R|r)evert (.*)/,
    /^(R|r)eapply (.*)/,
    /^(amend|fixup|squash)!/,
    /^(Merged (.*?)(in|into) (.*)|Merged PR (.*): (.*))/,
    /^Merge remote-tracking branch(\s*)(.*)/,
    /^Automatic merge(.*)/,
    /^Auto-merged (.*?) into (.*)/,
]

// semver 7.8.6 valid(), strict mode: its FULL regex, length cap and safe integer bounds.
const SEMVER =
    /^v?(0|[1-9]\d{0,256})\.(0|[1-9]\d{0,256})\.(0|[1-9]\d{0,256})(?:-((?:\d{0,256}[a-zA-Z-][a-zA-Z0-9-]{0,250}|0|[1-9]\d{0,256})(?:\.(?:\d{0,256}[a-zA-Z-][a-zA-Z0-9-]{0,250}|0|[1-9]\d{0,256}))*))?(?:\+([a-zA-Z0-9-]{1,250}(?:\.[a-zA-Z0-9-]{1,250})*))?$/

function isSemverHeader(message: string): boolean {
    const stripped = message
        .split('\n')[0]!
        .replace(/^chore(\([^)]+\))?:/, '')
        .replace(/\[(skip|ci)(-|\s)(ci|skip)\]/i, '')
        .replace(/\((skip|ci)(-|\s)(ci|skip)\)/i, '')
        .trim()
    if (stripped.length > 256) return false
    const match = stripped.match(SEMVER)
    if (!match) return false
    return match.slice(1, 4).every((part) => +part <= Number.MAX_SAFE_INTEGER)
}

function isIgnored(message: string): boolean {
    return IGNORED.some((pattern) => pattern.test(message)) || isSemverHeader(message)
}

// conventional-commits-parser 7.1.2 CommitParser, reduced to the fields the rules read.

function trimNewLines(input: string): string {
    const first = input.search(/[^\r\n]/)
    if (first === -1) return ''
    let last = input.length - 1
    while (input[last] === '\r' || input[last] === '\n') last--
    return input.substring(first, last + 1)
}

function appendLine(src: string | null, line: string): string {
    return src ? `${src}\n${line}` : line
}

function matchHeader(header: string | null, breaking: RegExp, plain: RegExp) {
    if (header === null) return { type: null, subject: null }
    const match = header.match(breaking) ?? header.match(plain)
    return { type: match?.[1] || null, subject: match?.[3] || null }
}

function parseCommit(message: string, commentChar: string): Commit {
    const rawLines = trimNewLines(message).split(/\r?\n/)
    const scissor = rawLines.indexOf(`${commentChar} ${SCISSOR}`)
    const lines = (scissor === -1 ? rawLines : rawLines.slice(0, scissor)).filter(
        (line) => !line.startsWith(commentChar) && !/^\s*gpg:/.test(line)
    )

    const header = lines[0] || null
    let { type, subject } = matchHeader(header, BREAKING_HEADER, HEADER)
    if (type === null && /\P{ASCII}/u.test(header ?? '')) {
        const widened = matchHeader(header, UNICODE_BREAKING_HEADER, UNICODE_HEADER)
        if (widened.type !== null) ({ type, subject } = widened)
    }

    let index = 1
    let body: string | null = null
    let footer: string | null = null

    const parseNotes = (): boolean => {
        if (index >= lines.length || !NOTE.test(lines[index]!)) return false
        footer = appendLine(footer, lines[index++]!)
        while (index < lines.length) {
            if (parseNotes()) return true
            const isFooterToken = FOOTER_TOKEN.test(lines[index]!)
            footer = appendLine(footer, lines[index++]!)
            if (isFooterToken) break
        }
        return true
    }

    const parseBodyAndFooter = (isBody: boolean): boolean => {
        if (index >= lines.length) return isBody
        const isStillBody = isBody && !FOOTER_TOKEN.test(lines[index]!)
        if (isStillBody) body = appendLine(body, lines[index++]!)
        else footer = appendLine(footer, lines[index++]!)
        return isStillBody
    }

    let isBody = true
    while (index < lines.length) {
        if (parseNotes()) isBody = false
        if (!parseBodyAndFooter(isBody)) isBody = false
    }

    body &&= trimNewLines(body)
    footer &&= trimNewLines(footer)
    return { header, body, footer, type, subject }
}

// @commitlint/ensure case checks, with the es-toolkit 1.52.0 compat helpers they call.

const DEBURR = new Map([
    ['Æ', 'Ae'],
    ['Ð', 'D'],
    ['Ø', 'O'],
    ['Þ', 'Th'],
    ['ß', 'ss'],
    ['æ', 'ae'],
    ['ð', 'd'],
    ['ø', 'o'],
    ['þ', 'th'],
    ['Đ', 'D'],
    ['đ', 'd'],
    ['Ħ', 'H'],
    ['ħ', 'h'],
    ['ı', 'i'],
    ['Ĳ', 'IJ'],
    ['ĳ', 'ij'],
    ['ĸ', 'k'],
    ['Ŀ', 'L'],
    ['ŀ', 'l'],
    ['Ł', 'L'],
    ['ł', 'l'],
    ['ŉ', "'n"],
    ['Ŋ', 'N'],
    ['ŋ', 'n'],
    ['Œ', 'Oe'],
    ['œ', 'oe'],
    ['Ŧ', 'T'],
    ['ŧ', 't'],
    ['ſ', 's'],
])

function deburr(str: string): string {
    const nfd = str.normalize('NFD')
    let result = ''
    for (const char of nfd.split('')) {
        const isMark =
            (char >= '\u0300' && char <= '\u036f') ||
            (char >= '\u20d0' && char <= '\u20ff') ||
            (char >= '\ufe20' && char <= '\ufe2f')
        if (!isMark) result += DEBURR.get(char) ?? char
    }
    return result
}

const NON_CHAR_LATIN = '\\x00-\\x2f\\x3a-\\x40\\x5b-\\x60\\x7b-\\xbf\\xd7\\xf7'
const MISC = '(?:[\\p{Lm}\\p{Lo}]\\p{M}*)'
const CONTR_LOWER = "(?:['’](?:d|ll|m|re|s|t|ve))?"
const CONTR_UPPER = "(?:['’](?:D|LL|M|RE|S|T|VE))?"
const BREAK = `[\\p{Z}\\p{P}${NON_CHAR_LATIN}]`
const MISC_UPPER = `(?:\\p{Lu}|${MISC})`
const MISC_LOWER = `(?:\\p{Ll}|${MISC})`
const WORD = new RegExp(
    [
        `\\p{Lu}?\\p{Ll}+${CONTR_LOWER}(?=${BREAK}|\\p{Lu}|$)`,
        `${MISC_UPPER}+${CONTR_UPPER}(?=${BREAK}|\\p{Lu}${MISC_LOWER}|$)`,
        `\\p{Lu}?${MISC_LOWER}+${CONTR_LOWER}`,
        `\\p{Lu}+${CONTR_UPPER}`,
        '\\d*(?:1ST|2ND|3RD|(?![123])\\dTH)(?=\\b|[a-z_])',
        '\\d*(?:1st|2nd|3rd|(?![123])\\dth)(?=\\b|[A-Z_])',
        '\\d+',
        '\\p{Emoji_Presentation}',
        '\\p{Extended_Pictographic}',
    ].join('|'),
    'gu'
)

// Both case helpers deburr and drop apostrophes first, and startCase also trims after that.
function normalizeForCase(str: string): string {
    return deburr(str).replace(/['\u2019]/g, '')
}

function words(str: string): string[] {
    return (str.match(WORD) ?? []).filter((word) => word !== '')
}

function upperFirst(str: string): string {
    return str.substring(0, 1).toUpperCase() + str.substring(1)
}

function camelCase(str: string): string {
    const [first, ...rest] = words(normalizeForCase(str))
    if (first === undefined) return ''
    return (
        first.toLowerCase() +
        rest.map((word) => word.charAt(0).toUpperCase() + word.slice(1).toLowerCase()).join('')
    )
}

function startCase(str: string): string {
    return words(normalizeForCase(str).trim())
        .map((word) =>
            word === word.toUpperCase()
                ? word
                : word[0]!.toUpperCase() + word.slice(1).toLowerCase()
        )
        .join(' ')
}

const TO_CASE = {
    'sentence-case': upperFirst,
    'start-case': startCase,
    'pascal-case': (input: string) => upperFirst(camelCase(input)),
    'upper-case': (input: string) => input.toUpperCase(),
    'lower-case': (input: string) => input.toLowerCase(),
}

function ensureCase(raw: string, target: keyof typeof TO_CASE): boolean {
    const input = raw
        .replace(/`.*?`|".*?"|(?<![\p{L}\p{M}\p{N}])'.*?'(?![\p{L}\p{M}\p{N}])/gu, '')
        .trim()
    const transformed = TO_CASE[target](input)
    if (transformed === '' || /^\d/.test(transformed)) return true
    return transformed === input
}

// @commitlint/rules, in the order config-conventional declares them.

function maxLineLength(value: string, max: number): boolean {
    return value
        .split(/\r?\n/)
        .every(
            (line) =>
                line.length <= max ||
                /\bhttps?:\/\/\S+/.test(line) ||
                /^[\w-]+:\s.*<[^<>\s@]+@[^<>\s@]+>\s*$/.test(line)
        )
}

function lintCommit(parsed: Commit, raw: string): { errors: Problem[]; warnings: Problem[] } {
    const { header, body, footer, type, subject } = parsed
    const rawLines = raw.split(/(?:\r?\n)/)
    const subjectCases = (
        ['sentence-case', 'start-case', 'pascal-case', 'upper-case'] as const
    ).filter((target) => subject !== null && ensureCase(subject, target))
    const checks: [1 | 2, string, boolean, string][] = [
        [1, 'body-leading-blank', !body || rawLines[1] === '', 'body must have leading blank line'],
        [
            2,
            'body-max-line-length',
            !body || maxLineLength(body, 100),
            "body's lines must not be longer than 100 characters",
        ],
        [
            1,
            'footer-leading-blank',
            !footer ||
                rawLines.slice(rawLines.indexOf(footer.split(/(?:\r?\n)/)[0]!) - 1)[0] === '',
            'footer must have leading blank line',
        ],
        [
            2,
            'footer-max-line-length',
            !footer || maxLineLength(footer, 100),
            "footer's lines must not be longer than 100 characters",
        ],
        [
            2,
            'header-breaking-change',
            !header || !/^BREAKING[ -]CHANGE:/.test(header),
            'header must not start with BREAKING CHANGE; mark breaking changes with ! after the type or a BREAKING CHANGE footer',
        ],
        [
            2,
            'header-max-length',
            header !== null && header.length <= 100,
            `header must not be longer than 100 characters, current length is ${header?.length}`,
        ],
        [2, 'header-trim', ...headerTrim(header)],
        [
            2,
            'subject-case',
            subject === null ||
                !/^[\p{Ll}\p{Lu}\p{Lt}]/iu.test(subject.trimStart()) ||
                subjectCases.length === 0,
            `subject must not be ${subjectCases.join(', ')}`,
        ],
        [2, 'subject-empty', !!subject, 'subject may not be empty'],
        [2, 'subject-full-stop', !hasFullStop(header), 'subject may not end with full stop'],
        [2, 'type-case', !type || ensureCase(type, 'lower-case'), 'type must be lower-case'],
        [2, 'type-empty', !!type, 'type may not be empty'],
        [
            2,
            'type-enum',
            !type || TYPES.includes(type),
            `type must be one of [${TYPES.join(', ')}]`,
        ],
    ]
    const failed = checks
        .filter(([, , valid]) => !valid)
        .map(([level, name, , message]): Problem => ({ level, name, message }))
    return {
        errors: failed.filter((p) => p.level === 2),
        warnings: failed.filter((p) => p.level === 1),
    }
}

function headerTrim(header: string | null): [boolean, string] {
    if (!header) return [true, '']
    const starts = header.length > header.trimStart().length
    const ends = header.length > header.trimEnd().length
    if (starts && ends) return [false, 'header must not be surrounded by whitespace']
    if (starts) return [false, 'header must not start with whitespace']
    if (ends) return [false, 'header must not end with whitespace']
    return [true, '']
}

function hasFullStop(header: string | null): boolean {
    if (header === null) return false
    const colonIndex = header.indexOf(':')
    if (colonIndex > 0 && colonIndex === header.length - 1) return false
    return header.endsWith('.') && !header.endsWith('...')
}

// @commitlint/format with picocolors 1.1.1.

const { env, argv } = process
const colorEnabled =
    !(!!env.NO_COLOR || argv.includes('--no-color')) &&
    (!!env.FORCE_COLOR ||
        argv.includes('--color') ||
        process.platform === 'win32' ||
        (process.stdout.isTTY && env.TERM !== 'dumb') ||
        !!env.CI)

function paint(open: string, close: string, replace = open) {
    return (text: string): string => {
        if (!colorEnabled) return text
        let index = text.indexOf(close, open.length)
        if (index === -1) return open + text + close
        let result = ''
        let cursor = 0
        while (index !== -1) {
            result += text.substring(cursor, index) + replace
            cursor = index + close.length
            index = text.indexOf(close, cursor)
        }
        return open + result + text.substring(cursor) + close
    }
}

const bold = paint('\x1b[1m', '\x1b[22m', '\x1b[22m\x1b[1m')
const gray = paint('\x1b[90m', '\x1b[39m')
const SIGNS = { 1: paint('\x1b[33m', '\x1b[39m')('⚠'), 2: paint('\x1b[31m', '\x1b[39m')('✖') }

function formatReport(input: string, errors: Problem[], warnings: Problem[]): string {
    const problems = [...errors, ...warnings]
    if (problems.length === 0) return ''
    return [
        input ? `${gray('⧗')}   --- input ---\n${bold(input)}` : '',
        ...problems.map((p) => `${SIGNS[p.level]}   ${p.message} ${gray(`[${p.name}]`)}`),
        '',
        bold(
            `${errors.length > 0 ? SIGNS[2] : SIGNS[1]}   found ${errors.length} problems, ${warnings.length} warnings`
        ),
        `ⓘ   Get help: ${HELP_URL}`,
        '',
    ].join('\n')
}

// @commitlint/lint input display: the message without comment lines or anything below the
// scissors line.
function displayInput(message: string, commentChar: string): string {
    const lines = message.split(/(?<=\n)/)
    const cut = lines.findIndex((line) => line.startsWith(`${commentChar} ${SCISSOR}`))
    return (cut === -1 ? lines : lines.slice(0, cut))
        .filter((line) => !line.startsWith(commentChar))
        .join('')
        .trimEnd()
}

// @commitlint/cli getGitCommentString: the last of core.commentChar and core.commentString wins,
// and auto means the default.
function gitCommentChar(): string {
    const result = Bun.spawnSync(['git', 'config', '--get-regexp', '^core\\.comment(char|string)$'])
    if (result.exitCode !== null && result.exitCode > 1) {
        console.warn(
            'Could not determine core.commentChar/core.commentString git configuration',
            result.stderr.toString()
        )
        return '#'
    }
    const value = result.stdout
        .toString()
        .split('\n')
        .filter(Boolean)
        .pop()
        ?.replace(/^\S+ ?/, '')
    return !value || value.toLowerCase() === 'auto' ? '#' : value
}

// @commitlint/top-level and @commitlint/read: the path resolves against the nearest directory
// holding a .git entry, as escalade finds it.
async function findGitRoot(cwd: string): Promise<string | undefined> {
    let dir = resolve('.', cwd)
    if (!(await stat(dir)).isDirectory()) dir = dirname(dir)
    while (true) {
        if ((await readdir(dir)).includes('.git')) return dir
        const parent = dirname(dir)
        if (parent === dir) return undefined
        dir = parent
    }
}

async function readMessage(edit: string): Promise<string> {
    const cwd = process.cwd()
    const top = await findGitRoot(cwd)
    if (top === undefined) throw new TypeError(`Could not find git root from ${cwd}`)
    const editFilePath = resolve(top, edit)
    try {
        return `${(await readFile(editFilePath)).toString('utf-8')}\n`
    } catch (err) {
        if ((err as NodeJS.ErrnoException).code !== 'ENOENT') throw err
        throw new Error(
            `No commit message file found at ${editFilePath}. Check that the path passed to --edit exists and is readable.`
        )
    }
}

async function main(edit: string): Promise<number> {
    let message: string
    try {
        message = await readMessage(edit)
    } catch (err) {
        console.error((err instanceof Error && err.message ? err.message : String(err)).trim())
        return 1
    }
    const commentChar = gitCommentChar()
    if (message.trim() === '' || isIgnored(message.trimEnd())) return 0

    const parsed = parseCommit(message, commentChar)
    if (parsed.header === null && parsed.body === null && parsed.footer === null) return 0

    const { errors, warnings } = lintCommit(parsed, message)
    const output = formatReport(displayInput(message, commentChar), errors, warnings)
    if (output !== '') console.log(output)
    return errors.length > 0 ? 1 : 0
}

process.exitCode = await main(process.argv[2]!)
