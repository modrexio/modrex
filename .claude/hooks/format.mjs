import { readFileSync, existsSync } from 'fs'
import { dirname, join } from 'path'
import { execSync } from 'child_process'

// PostToolUse hook: format the file Claude just wrote with bun fmt, so pre-commit format checks
// never fail on agent edits. It runs from apps/site for site files, because only there are
// Prettier and its Astro plugin installed, and from the root bunfig.toml for everything else.
// Files outside a configured directory are skipped. Edits can leave incomplete syntax, so a
// formatter failure is reported and never blocks the edit.

const bunFmt = (file) => `bun fmt --no-script --no-error-on-unmatched-pattern "${file}"`
const formatters = [
    ['.prettierrc.json', bunFmt],
    ['bunfig.toml', bunFmt],
]

const input = JSON.parse(readFileSync(0, 'utf8'))
const file = input.tool_input?.file_path
if (!file || !existsSync(file)) process.exit(0)

let dir = dirname(file)
let match = null
for (;;) {
    const found = formatters.find(([config]) => existsSync(join(dir, config)))
    if (found) {
        match = { root: dir, command: found[1](file) }
        break
    }
    const parent = dirname(dir)
    if (parent === dir) break
    dir = parent
}
if (!match) process.exit(0)

try {
    execSync(match.command, { cwd: match.root, stdio: 'ignore' })
} catch (error) {
    console.error(`Unable to format ${file}:`, error)
    process.exit(0)
}
