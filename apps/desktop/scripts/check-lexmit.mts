import { readFileSync } from 'fs'

// The status bot installs the lexmit version pinned in apps/desktop/package.json but runs the
// workflow at the tag in translation-status.yml, so both must name the same version.

const WORKFLOW = '.github/workflows/translation-status.yml'
const DEPENDENCY = /"@shulha\/lexmit": "([^"]+)"/
const TAG = /^\s*uses:\s*ShulhaOleh\/lexmit\/\.github\/workflows\/translation-status\.yml@v(\S+)/m

function fail(message: string): never {
    console.error(`lexmit check failed: ${message}`)
    process.exit(1)
}

// Paths are shown from the repository root, and this script runs from apps/desktop.
function read(path: string, pattern: RegExp, what: string) {
    const version = readFileSync(`../../${path}`, 'utf8').match(pattern)?.[1]
    if (!version) fail(`could not find ${what} in ${path}`)
    return version
}

const dependency = read('apps/desktop/package.json', DEPENDENCY, '@shulha/lexmit')
const tag = read(WORKFLOW, TAG, 'the lexmit workflow tag')

if (dependency !== tag) {
    fail(
        `apps/desktop/package.json pins @shulha/lexmit ${dependency}, but ` +
            `${WORKFLOW} calls v${tag}. Set both to the same version.`
    )
}

console.log(`lexmit check passed: the dependency and the workflow tag both use ${tag}`)
