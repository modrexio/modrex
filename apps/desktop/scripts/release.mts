import { execFileSync } from 'node:child_process'
import { readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import {
    CHANGES_DIR,
    collectNotes,
    createGitHub,
    readCoAuthors,
    renderRelease,
} from './changes.mts'
import { errorMessage } from './error-message.mts'
import { rustReminder } from './rust-update.mts'

function fail(message: string): never {
    console.error(message)
    process.exit(1)
}

const repoRoot = fileURLToPath(new URL('../../../', import.meta.url))
const desktopRoot = fileURLToPath(new URL('../', import.meta.url))
const rootPackagePath = fileURLToPath(new URL('../../../package.json', import.meta.url))
const desktopPackagePath = fileURLToPath(new URL('../package.json', import.meta.url))
const tauriConfigPath = fileURLToPath(new URL('../src-tauri/tauri.conf.json', import.meta.url))
const cargoManifestPath = fileURLToPath(new URL('../src-tauri/Cargo.toml', import.meta.url))
const changelogPath = fileURLToPath(new URL('../../../CHANGELOG.md', import.meta.url))

const increment = (['patch', 'minor', 'major'] as const).find((name) => name === process.argv[2])
if (process.argv.length !== 3 || !increment) {
    fail('Usage: bun release patch|minor|major')
}

const git = (...args: string[]) =>
    execFileSync('git', args, { cwd: repoRoot, encoding: 'utf8' }).trim()

const rootPackage = readFileSync(rootPackagePath, 'utf8')
const desktopPackage = readFileSync(desktopPackagePath, 'utf8')
const conf = readFileSync(tauriConfigPath, 'utf8')
const cargo = readFileSync(cargoManifestPath, 'utf8')
// .gitattributes stores CHANGELOG.md with LF, but an editor can leave CRLF in the working tree,
// which Git still reports as clean.
const changelog = readFileSync(changelogPath, 'utf8').replaceAll('\r\n', '\n')

type Versioned = { version: string }

const oldVersion = (JSON.parse(rootPackage) as Versioned).version
const versions = {
    desktop: (JSON.parse(desktopPackage) as Versioned).version,
    tauri: (JSON.parse(conf) as Versioned).version,
    cargo: cargo.match(/^version = "([^"]+)"$/m)?.[1],
}
for (const [name, version] of Object.entries(versions)) {
    if (version !== oldVersion) {
        fail(`Release versions must agree before bumping: root=${oldVersion}, ${name}=${version}`)
    }
}

const parts = oldVersion.match(/^(\d+)\.(\d+)\.(\d+)$/)
if (!parts) fail(`Root version ${oldVersion} is not a plain major.minor.patch version`)
const [major, minor, patch] = parts.slice(1).map(Number) as [number, number, number]
const version = {
    patch: `${major}.${minor}.${patch + 1}`,
    minor: `${major}.${minor + 1}.0`,
    major: `${major + 1}.0.0`,
}[increment]
const tag = `v${version}`

if (git('tag', '--list', tag)) fail(`Release tag ${tag} already exists`)

const status = git('status', '--porcelain=v1', '--untracked-files=no')
if (status) fail(`Tracked files must be clean before creating a desktop release:\n${status}`)

if (/^## Unreleased$/m.test(changelog)) {
    fail(`CHANGELOG.md has an Unreleased section, move its entries into ${CHANGES_DIR}/ files`)
}
// The notes are built before anything is written, so a failed GitHub lookup or an
// unclassified co-author stops the release with nothing to undo.
const notes = (() => {
    try {
        return collectNotes({
            repoRoot,
            github: createGitHub(),
            coAuthors: readCoAuthors(repoRoot),
            unknownCoAuthors: 'fail',
            warn: (warning) => console.warn(`Warning: ${warning}`),
        })
    } catch (error) {
        fail(`Release notes could not be built:\n${errorMessage(error)}`)
    }
})()
if (!notes.entries.length) {
    console.warn(`Warning: ${CHANGES_DIR}/ has no change files, so ${tag} ships with no entries.`)
}
const firstSection = changelog.indexOf('\n## ')
if (firstSection === -1) fail('CHANGELOG.md has no version section to add the new one above')
const releasedChangelog = `${changelog.slice(0, firstSection + 1)}## ${version}\n\n${renderRelease(notes)}\n\n${changelog.slice(firstSection + 1)}`

const releasePaths = [
    'package.json',
    'apps/desktop/package.json',
    'apps/desktop/src-tauri/tauri.conf.json',
    'apps/desktop/src-tauri/Cargo.toml',
    'apps/desktop/src-tauri/Cargo.lock',
    'CHANGELOG.md',
    CHANGES_DIR,
]
// release.yml rejects lightweight tags, so the tag is annotated and carries the release commit's
// message.
const message = `chore(release): ${version}`
const bump = (text: string) => text.replace(`"version": "${oldVersion}"`, `"version": "${version}"`)

try {
    writeFileSync(rootPackagePath, bump(rootPackage))
    writeFileSync(desktopPackagePath, bump(desktopPackage))
    writeFileSync(tauriConfigPath, bump(conf))
    writeFileSync(
        cargoManifestPath,
        cargo.replace(`version = "${oldVersion}"`, `version = "${version}"`)
    )
    writeFileSync(changelogPath, releasedChangelog)
    for (const entry of notes.entries) rmSync(join(repoRoot, entry.change.file))
    execFileSync('cargo', ['update', '--manifest-path', cargoManifestPath, '-p', 'modrex'], {
        stdio: 'inherit',
    })
    execFileSync(process.execPath, ['scripts/check-version.mts'], {
        cwd: desktopRoot,
        stdio: 'inherit',
    })
    execFileSync('git', ['add', '--', ...releasePaths], { cwd: repoRoot, stdio: 'inherit' })
    execFileSync('git', ['commit', '-m', message], { cwd: repoRoot, stdio: 'inherit' })
} catch (error) {
    // The tracked tree was clean before the bump, so restoring from HEAD undoes exactly this
    // release. The pre-commit hook also regenerates and stages the license file.
    execFileSync(
        'git',
        [
            'restore',
            '--staged',
            '--worktree',
            '--',
            ...releasePaths,
            'apps/desktop/THIRD_PARTY_LICENSES.md',
        ],
        { cwd: repoRoot, stdio: 'inherit' }
    )
    fail(
        `Release ${version} stopped before its commit (${errorMessage(error)}).\nThe version bump was undone, so fix the cause and run the release again.`
    )
}

try {
    execFileSync('git', ['tag', '-a', tag, '-m', message], { cwd: repoRoot, stdio: 'inherit' })
} catch (error) {
    fail(
        `The release commit exists but ${tag} was not created (${errorMessage(error)}).\nCreate it with: git tag -a ${tag} -m "${message}"`
    )
}

console.log(`Created ${tag}. Push it with: git push --follow-tags`)
const reminder = await rustReminder(repoRoot)
if (reminder) console.log(reminder)
