import { readFileSync, writeFileSync, readdirSync, statSync, unlinkSync } from 'fs'
import { execSync } from 'child_process'
import { join, resolve } from 'path'
import { fileURLToPath } from 'url'
import { errorMessage } from './error-message.mts'

const __dirname = fileURLToPath(new URL('.', import.meta.url))
const rootDir = resolve(__dirname, '..')

function mitLicense(copyright: string) {
    return `MIT License

${copyright}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`
}

// These npm packages ship no license text. Each one here is copied from the LICENSE file in the
// repository of that package.
const unshippedLicenses: Record<string, string> = {
    '@tauri-apps/plugin-log': mitLicense('Copyright (c) 2017 - Present Tauri Apps Contributors'),
    overlayscrollbars: mitLicense('Copyright (c) 2022 Rene Haas'),
}

function findLicenseText(pkgPath: string) {
    const match = readdirSync(pkgPath).find((f) => /^licen[sc]e(-mit)?(\.txt|\.md)?$/i.test(f))
    if (!match) return null

    const licensePath = join(pkgPath, match)
    return statSync(licensePath).isFile() ? readFileSync(licensePath, 'utf-8').trim() : null
}

// Each version sits at the same index as its install path.
type LicensedPackage = { name: string; versions: string[]; license: string; paths: string[] }

function listPackages(command: string) {
    const json = execSync(command, { cwd: rootDir }).toString()
    // The shape bun pm licenses --json prints: packages grouped by license.
    return Object.values(JSON.parse(json) as Record<string, LicensedPackage[]>).flat()
}

// Tailwind is a dev dependency, but its base styles are compiled into the shipped CSS.
const npmPackages = [
    ...listPackages('bun pm licenses --filter @modrex/desktop --prod --json'),
    ...listPackages('bun pm licenses --filter @modrex/desktop --dev --json').filter(
        (pkg) => pkg.name === 'tailwindcss'
    ),
]

const npmLines: string[] = []
const missing: string[] = []

for (const pkg of npmPackages) {
    for (const [i, version] of pkg.versions.entries()) {
        const text = findLicenseText(pkg.paths[i]!) ?? unshippedLicenses[pkg.name]
        if (!text) {
            missing.push(`${pkg.name} ${version} (${pkg.license})`)
            continue
        }
        npmLines.push(
            `### ${pkg.name} ${version}`,
            '',
            `**License:** ${pkg.license}`,
            '',
            '```',
            text,
            '```',
            '',
            '---',
            ''
        )
    }
}

if (missing.length > 0) {
    console.error('No license text found, THIRD_PARTY_LICENSES.md left unchanged:')
    for (const entry of missing) console.error(`  ${entry}`)
    console.error("Add the text from the package's repository to unshippedLicenses.")
    process.exit(1)
}

// The pre-commit hook stages whatever this writes, so a missing tool must stop the
// commit rather than produce a file with the Rust section gone.
const rustTmp = join(rootDir, 'src-tauri', '_rust-licenses.tmp.md')
let rustLines: string[] = []
try {
    execSync(`cargo about generate about.hbs -o "${rustTmp}"`, {
        cwd: join(rootDir, 'src-tauri'),
        stdio: 'pipe',
    })
    rustLines = readFileSync(rustTmp, 'utf-8').split('\n')
    unlinkSync(rustTmp)
} catch (e) {
    console.error('cargo-about failed, THIRD_PARTY_LICENSES.md left unchanged:', errorMessage(e))
    console.error('Install it with: cargo install cargo-about --features=cli')
    process.exit(1)
}

const header = [
    '# Third-Party Licenses',
    '',
    'This file lists all third-party dependencies bundled in Modrex and their license terms.',
    'Regenerate with `bun generate-licenses`.',
    '',
    '---',
    '',
    '## JavaScript / TypeScript Dependencies',
    '',
]

const rustHeader = ['## Rust / C Dependencies', '']

// Reference implementations whose code/data is embedded but not managed by a package manager.
const referenceHeader = ['## Reference Implementations', '']
const referenceLines = [
    '### PDModExtractor (HW12Dev)',
    '',
    '**Repository:** https://github.com/HW12Dev/PDModExtractor  ',
    '**License:** MIT  ',
    '**Used for:** The `.pdmod` extraction algorithm in `src-tauri/src/commands/mods/pdmod.rs` and the',
    'bundled asset hashlist (`pdmod_hashlist.txt`) are both derived from this project. The Bob Jenkins',
    'lookup8 hash function is a Rust port of `src/hash.cpp`; the extraction logic mirrors `src/main.cpp`.',
    '',
    '```',
    mitLicense('Copyright (c) HW12Dev'),
    '```',
    '',
]

const output = [
    ...header,
    ...npmLines,
    ...rustHeader,
    ...rustLines,
    ...referenceHeader,
    ...referenceLines,
].join('\n')
writeFileSync(join(rootDir, 'THIRD_PARTY_LICENSES.md'), output)
console.log('Written THIRD_PARTY_LICENSES.md')
