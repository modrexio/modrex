import { readFileSync, existsSync } from 'fs'
import { dirname, join } from 'path'
import { spawnSync } from 'child_process'

// PostToolUse hook: format the file Claude just wrote with bun fmt, so pre-commit format checks
// never fail on agent edits. It runs from apps/site for site files, because only there are
// Prettier and its Astro plugin installed, and from the root bunfig.toml for everything else.
// Files outside a configured directory are skipped. The edit is already on disk, so exit 2 does
// not undo it. It is the only exit code whose stderr reaches Claude.

const configs = ['.prettierrc.json', 'bunfig.toml']

const input = JSON.parse(readFileSync(0, 'utf8'))
const file = input.tool_input?.file_path
if (!file || !existsSync(file)) process.exit(0)

let root = dirname(file)
while (!configs.some((config) => existsSync(join(root, config)))) {
    const parent = dirname(root)
    if (parent === root) process.exit(0)
    root = parent
}

const args = ['fmt', '--no-script', '--no-error-on-unmatched-pattern', file]
const result = spawnSync('bun', args, { cwd: root, encoding: 'utf8' })
if (result.status === 0) process.exit(0)

console.error(`Unable to format ${file}:`)
console.error(result.error?.message ?? result.stdout + result.stderr)
process.exit(2)
