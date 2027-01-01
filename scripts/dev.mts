import { basename, dirname } from 'node:path'
import { stdin, stdout } from 'node:process'

// Each dev server gets its own log here because bun run mixes them into one stream.

const bun = [process.execPath, '--no-orphans', 'run']

// Redirected output and AI agents have no screen to switch, so they get the plain mixed log.
if (!stdin.isTTY || !stdout.isTTY) {
    const all = [...bun, '--parallel', '--filter', './apps/*', 'dev', 'dev:*']
    process.exit(await Bun.spawn(all, { stdio: ['ignore', 'inherit', 'inherit'] }).exited)
}

type Server = {
    name: string
    cwd: string
    script: string
    log: string
    child?: Bun.Subprocess
    exit?: string | number
}

const servers: Server[] = []
for (const path of [...new Bun.Glob('apps/*/package.json').scanSync()].sort()) {
    const cwd = dirname(path)
    const { scripts = {} } = await Bun.file(path).json()
    for (const script of Object.keys(scripts)) {
        const [command, name = basename(cwd)] = script.split(':')
        if (command === 'dev') servers.push({ name, cwd, script, log: '' })
    }
}
if (!servers.length) throw new Error('No app in apps/ has a dev script')

const KEEP = 200_000
// Keeps colors and drops every other control sequence, so no server can move the cursor.
const CONTROL =
    /(\x1b\[[\d;:]*m)|\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b.?|[\x00-\x08\x0b-\x1f\x7f]/g

const style = (codes: string) => (text: string) => `\x1b[${codes}m${text}\x1b[0m`
// From the 256 color palette, since older versions of Terminal on macOS have no true color.
const accent = style('38;5;208')
const dim = style('38;5;245')
const bold = style('1')
const selected = style('1;38;5;208')
const green = style('32')
const red = style('31')

let shown = 0
let scrolled = 0
let total = 0
let height = 1
let view: string[] = []
let notice = ''
let stale = true
let clickable: { row: number; from: number; to: number; run: () => void }[] = []

function start(server: Server) {
    server.exit = undefined
    const child = Bun.spawn([...bun, '--silent', server.script], {
        cwd: server.cwd,
        stdio: ['ignore', 'pipe', 'pipe'],
        env: { FORCE_COLOR: '1', ...process.env },
        onExit(child, code, signal) {
            // A restarted server reports its old process late.
            if (server.child !== child) return
            server.exit = signal ?? code ?? 'unknown'
            stale = true
        },
    })
    server.child = child
    for (const stream of [child.stdout, child.stderr]) {
        void (async () => {
            for await (const text of stream.pipeThrough(new TextDecoderStream())) {
                server.log += text
                if (server.log.length > KEEP) {
                    const recent = server.log.slice(-KEEP / 2)
                    server.log = recent.slice(recent.indexOf('\n') + 1)
                }
                stale = true
            }
        })()
    }
}

async function restart(server: Server) {
    const old = server.child
    server.child = undefined
    old?.kill()
    await old?.exited
    server.log = ''
    start(server)
}

function show(index: number) {
    shown = (index + servers.length) % servers.length
    scrolled = 0
    total = 0
}

// The terminal cannot select one pane, so copying goes through its clipboard sequence. Terminal on
// macOS ignores that sequence.
function copy() {
    const text = Bun.stripANSI(view.join('\n')).trim()
    if (process.platform === 'darwin') Bun.spawn(['pbcopy'], { stdin: Buffer.from(text) })
    else stdout.write(`\x1b]52;c;${Buffer.from(text).toString('base64')}\x07`)
    notice = 'copied'
}

function findUrl({ log }: Server) {
    return Bun.stripANSI(log).match(/https?:\/\/localhost:\d+/)?.[0]
}

function open(url?: string) {
    if (!url) return
    const openers: Partial<Record<NodeJS.Platform, string[]>> = {
        win32: ['cmd', '/c', 'start', url],
        darwin: ['open', url],
    }
    const opener = openers[process.platform] ?? ['xdg-open', url]
    if (!Bun.which(opener[0]!)) {
        notice = `${opener[0]} is not installed`
        return
    }
    Bun.spawn(opener, { stdio: ['ignore', 'ignore', 'ignore'] })
}

function press(key: string) {
    const server = servers[shown]!
    notice = ''
    if (key === 'q' || key === '\x03') process.exit()
    if (key === 'r' && server.child) void restart(server)
    if (key === 'c') server.log = ''
    if (key === 'y') copy()
    if (key === 'o') open(findUrl(server))
    if (key === '\t' || key === '\x1b[B') show(shown + 1)
    if (key === '\x1b[Z' || key === '\x1b[A') show(shown - 1)
    if (servers[Number(key) - 1]) show(Number(key) - 1)
    if (key === '\x1b[5~') scrolled += height
    if (key === '\x1b[6~') scrolled -= height
    // Terminals disagree on what End sends.
    if (['\x1b[F', '\x1bOF', '\x1b[4~'].includes(key)) scrolled = 0
}

function click(event: string) {
    if (event.endsWith('m')) return
    const [button, column, row] = event.slice(3, -1).split(';').map(Number)
    if (button === 64) scrolled += 3
    if (button === 65) scrolled -= 3
    if (button !== 0) return
    const target = clickable.find(
        (area) => area.row === row && column! > area.from && column! <= area.to
    )
    target?.run()
}

function icon({ exit }: Server) {
    if (exit === undefined) return green('●')
    return exit === 0 ? dim('○') : red('×')
}

function sidebar(nameWidth: number) {
    return servers.map((server, i) => {
        const name = nameWidth ? ` ${server.name.padEnd(nameWidth)}` : ''
        const color = i === shown ? selected : server.exit ? red : dim
        const number = i === shown && !nameWidth ? selected : dim
        return ` ${icon(server)}${color(name)} ${number(String(i + 1))} `
    })
}

function footer(server: Server, width: number, offset: number) {
    const url = findUrl(server)
    let state = url ? accent(url) : dim('running')
    if (server.exit === 0) state = dim('stopped')
    else if (server.exit !== undefined) state = red(`exited with ${server.exit}`)
    if (scrolled) state += dim(`  ${scrolled} newer lines below`)
    if (notice) state += `  ${green(notice)}`

    const hints = [
        ['\x1b[B', '↑↓', 'switch'],
        ['y', 'y', 'copy'],
        ['c', 'c', 'clear'],
        ...(url ? [['o', 'o', 'open']] : []),
        ['r', 'r', server.exit === undefined ? 'restart' : 'start'],
        ['q', 'q', 'quit'],
    ].map(([key, label, action]) => ({ key: key!, text: `${label} ${dim(action!)}` }))
    const space = () =>
        width -
        offset -
        1 -
        Bun.stringWidth(state) -
        Bun.stringWidth(hints.map((h) => h.text).join('   '))
    while (hints.length > 1 && space() < 4) hints.shift()

    const gap = Math.max(1, space() - 1)
    let column = offset + 1 + Bun.stringWidth(state) + gap
    for (const { key, text } of hints) {
        const to = column + Bun.stringWidth(text)
        clickable.push({ row: stdout.rows, from: column, to, run: () => press(key) })
        column = to + 3
    }
    return ` ${state}${' '.repeat(gap)}${hints.map((h) => h.text).join('   ')}`
}

function draw() {
    if (!stale) return
    stale = false
    const width = stdout.columns
    const server = servers[shown]!

    const nameWidth = width < 70 ? 0 : Math.max(...servers.map(({ name }) => name.length))
    const side = sidebar(nameWidth)
    const sideWidth = Bun.stringWidth(side[0]!)
    const blank = ' '.repeat(sideWidth)
    clickable = side.map((_, i) => ({ row: i + 2, from: 0, to: sideWidth, run: () => show(i) }))

    // A carriage return means the line was redrawn, as cargo's progress bar does.
    const current = server.log.split('\n').map((line) => line.split('\r').findLast(Boolean))
    const text = current.join('\n').replace(CONTROL, '$1').replaceAll('\t', '    ').trimEnd()
    const wrap = { hard: true, trim: false }
    const lines = Bun.wrapAnsi(text, Math.max(1, width - sideWidth - 3), wrap).split('\n')
    height = Math.max(1, stdout.rows - 3)
    // New output must not move the lines someone scrolled up to read.
    if (scrolled && total) scrolled += lines.length - total
    total = lines.length
    scrolled = Math.max(0, Math.min(scrolled, total - height))
    const end = total - scrolled
    view = lines.slice(Math.max(0, end - height), end)

    const line = dim('│')
    const body = Array.from(
        { length: height },
        (_, i) => `${side[i] ?? blank}${line} ${view[i] ?? ''}`
    )
    const rule = dim(`${'─'.repeat(sideWidth)}┴${'─'.repeat(Math.max(0, width - sideWidth - 1))}`)
    const title = nameWidth ? '' : ` ${bold(server.name)}`
    const screen = [
        `${blank}${line}`,
        ...body,
        rule,
        title + footer(server, width, Bun.stringWidth(title)),
    ]
    const rows = screen
        .slice(-stdout.rows)
        .map((row) => `${Bun.sliceAnsi(row, 0, width)}\x1b[0m\x1b[K`)
    // Synchronized output shows each frame whole, which avoids flicker.
    stdout.write(`\x1b[?2026h\x1b[H${rows.join('\r\n')}\x1b[?2026l`)
}

process.on('exit', () => stdout.write('\x1b[?1000l\x1b[?1006l\x1b[?25h\x1b[?1049l'))
for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => process.exit())
stdout.write('\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h')
stdout.on('resize', () => (stale = true))
stdin.setRawMode(true)

const KEYS = /\x1b\[<\d+;\d+;\d+[Mm]|\x1b\[[\d;]*[A-Za-z~]|\x1bO[A-Z]|[^]/g
const UNFINISHED = /\x1b(?:O|\[[<\d;]*)?$/
let pending = ''

// One chunk can hold several keys or end in the middle of one.
stdin.on('data', (data) => {
    stale = true
    const input = pending + data.toString()
    pending = input.match(UNFINISHED)?.[0] ?? ''
    for (const [key] of input.slice(0, input.length - pending.length).matchAll(KEYS)) {
        if (key.startsWith('\x1b[<')) click(key)
        else press(key)
    }
})
setInterval(draw, 50)
for (const server of servers) start(server)
