import AdmZip from 'adm-zip'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
    existsSync,
    lstatSync,
    mkdtempSync,
    readdirSync,
    readFileSync,
    rmSync,
    writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { crc32, inflateRawSync } from 'node:zlib'

import { UnusableDownloadError } from './marker-archive.js'
import { classifyResource, isResourceName, type ResourceMetadata } from './unreal-resource.js'
import { decodeZipName } from './zip-names.js'

export interface ContentEntry {
    sha256: string
    entryName: string
    // Set for movie and config resources, which never enter the compatibility files projection.
    resource?: ResourceMetadata
}

// A loose download has no entry path of its own. A loose pak is named by its storage object,
// while a loose resource takes the hosted filename, since the storage object name says nothing
// about which movie or config slot it fills.
export interface LooseDownloadNames {
    objectName: string
    sourceFilename: string | null
    advertisedKind?: 'movie' | 'config'
}

const contentExtensions = ['.pak', '.ucas', '.utoc', '.lua']
const resourceArchiveLimit = 1024 * 1024 * 1024
const resourceEntryLimit = 128

function resourceLimit(name: string, kind?: 'movie' | 'config'): number {
    return kind === 'config' || name.toLowerCase().endsWith('.ini')
        ? 1024 * 1024
        : 512 * 1024 * 1024
}

function checkResourceSize(
    name: string,
    size: number,
    total: number,
    kind?: 'movie' | 'config'
): number {
    if (
        !Number.isSafeInteger(size) ||
        size < 0 ||
        size > resourceLimit(name, kind) ||
        total + size > resourceArchiveLimit
    )
        throw new UnusableDownloadError(`Resource ${name} exceeds the extraction limit`)
    return total + size
}

function isUnsafeResourcePath(name: string): boolean {
    return /^[\\/]|^[a-z]:/i.test(name) || name.split(/[\\/]/).includes('..')
}

function resourceMembers(archive: string, errors: string[]): { name: string; size: number }[] {
    let listing: string
    try {
        listing = execFileSync('7z', ['l', '-slt', '-ba', archive], {
            encoding: 'utf8',
            maxBuffer: 16 * 1024 * 1024,
        })
    } catch (error) {
        errors.push(`Resource archive could not be listed: ${error}`)
        return []
    }
    const members: { name: string; size: number }[] = []
    let resourceCount = 0
    let total = 0
    for (const block of listing.split(/\r?\n\r?\n/)) {
        const fields = new Map(
            block.split(/\r?\n/).map((line) => {
                const separator = line.indexOf(' = ')
                return [line.slice(0, separator), line.slice(separator + 3)]
            })
        )
        const name = fields.get('Path')
        if (!name || !isResourceName(name) || fields.get('Folder') === '+') continue
        resourceCount++
        if (resourceCount > resourceEntryLimit)
            throw new UnusableDownloadError(
                `Archive contains more than ${resourceEntryLimit} resource entries`
            )
        try {
            if (
                isUnsafeResourcePath(name) ||
                fields.get('Symbolic Link') ||
                fields.get('Hard Link') ||
                /(?:^|\s)l[rwx-]{9}/.test(fields.get('Attributes') ?? '')
            )
                throw new UnusableDownloadError(`Resource ${name} has an unsafe archive path`)
            const size = Number(fields.get('Size'))
            total = checkResourceSize(name, size, total)
            members.push({ name, size })
        } catch (error) {
            if (!(error instanceof UnusableDownloadError)) throw error
            errors.push(error.message)
        }
    }
    return members
}

function matchesContentExtension(name: string): boolean {
    const lower = name.toLowerCase()
    return contentExtensions.some((extension) => lower.endsWith(extension))
}

function isCollected(name: string): boolean {
    return matchesContentExtension(name) || isResourceName(name)
}

function detectFormat(buffer: Buffer): 'zip' | '7z' | 'rar' | 'pak' {
    if (
        buffer.length >= 4 &&
        buffer[0] === 0x50 &&
        buffer[1] === 0x4b &&
        buffer[2] === 0x03 &&
        buffer[3] === 0x04
    ) {
        return 'zip'
    }
    if (
        buffer.length >= 6 &&
        buffer[0] === 0x37 &&
        buffer[1] === 0x7a &&
        buffer[2] === 0xbc &&
        buffer[3] === 0xaf &&
        buffer[4] === 0x27 &&
        buffer[5] === 0x1c
    ) {
        return '7z'
    }
    if (
        buffer.length >= 6 &&
        buffer[0] === 0x52 &&
        buffer[1] === 0x61 &&
        buffer[2] === 0x72 &&
        buffer[3] === 0x21 &&
        buffer[4] === 0x1a &&
        buffer[5] === 0x07
    ) {
        return 'rar'
    }
    return 'pak'
}

function hashContent(content: Buffer): string {
    return createHash('sha256').update(content).digest('hex')
}

function contentEntry(
    entryName: string,
    content: Buffer,
    advertisedKind?: 'movie' | 'config'
): ContentEntry {
    const name = entryName.replace(/\\/g, '/')
    const resource = classifyResource(name, content, advertisedKind)
    const entry = { sha256: hashContent(content), entryName: resource ? name : entryName }
    return resource ? { ...entry, resource } : entry
}

function finishExtraction(entries: ContentEntry[], errors: string[]): ContentEntry[] {
    if (errors.length && !entries.length) throw new UnusableDownloadError(errors.join('\n'))
    for (const error of errors) console.warn(`Resource not indexed: ${error}`)
    return entries
}

function extract7zResource(
    archive: string,
    name: string,
    size: number,
    remaining: number
): ContentEntry {
    if (remaining <= 0) throw new UnusableDownloadError('Resource extraction exceeded one minute')
    let bytes: Buffer
    try {
        bytes = execFileSync('7z', ['e', '-so', '-spd', archive, name], {
            timeout: remaining,
            maxBuffer: resourceLimit(name) + 1,
            stdio: ['ignore', 'pipe', 'pipe'],
        })
    } catch (error) {
        throw new UnusableDownloadError(`Resource ${name} could not be extracted: ${error}`)
    }
    if (bytes.length !== size)
        throw new UnusableDownloadError(`Resource ${name} has an inconsistent extracted size`)
    return contentEntry(name, bytes)
}

function extractWith7z(buffer: Buffer, extension: '.7z' | '.rar'): ContentEntry[] {
    const temporaryDirectory = mkdtempSync(join(tmpdir(), 'modrex-idx-'))
    try {
        const archive = join(temporaryDirectory, `archive${extension}`)
        const outputDirectory = join(temporaryDirectory, 'out')
        writeFileSync(archive, buffer)
        // RAR wildcard extraction differs from 7z, so its package entries are filtered here.
        const masks =
            extension === '.7z' ? contentExtensions.map((item) => `*${item}`).concat('-r') : []
        run7z(
            ['x', archive, `-o${outputDirectory}`, ...masks, '-x!*.bk2', '-x!*.ini', '-ssc-', '-y'],
            extension
        )
        // 7z creates no output directory when nothing was extracted.
        const names = existsSync(outputDirectory)
            ? (readdirSync(outputDirectory, { recursive: true }) as string[])
            : []
        const contents = names
            .filter((entryName) => {
                return (
                    matchesContentExtension(entryName) &&
                    lstatSync(join(outputDirectory, entryName)).isFile()
                )
            })
            .map((entryName) =>
                contentEntry(
                    entryName.replace(/\\/g, '/'),
                    readFileSync(join(outputDirectory, entryName))
                )
            )
        const errors: string[] = []
        const started = Date.now()
        const members = resourceMembers(archive, errors)
        for (const { name, size } of members) {
            try {
                contents.push(
                    extract7zResource(archive, name, size, 60_000 - (Date.now() - started))
                )
            } catch (error) {
                if (!(error instanceof UnusableDownloadError)) throw error
                errors.push(error.message)
            }
        }
        return finishExtraction(contents, errors)
    } finally {
        rmSync(temporaryDirectory, { recursive: true, force: true })
    }
}

// An archive this runner cannot open has not been shown to hold nothing, so it settles as
// unusable with the reason rather than as a successful empty extraction.
function run7z(args: string[], extension: '.7z' | '.rar'): void {
    try {
        execFileSync('7z', args, { stdio: 'ignore' })
    } catch (error) {
        throw new UnusableDownloadError(`7z could not extract ${extension} archive: ${error}`)
    }
}

function readZipEntry(entry: AdmZip.IZipEntry, name: string): Buffer {
    try {
        if (!isResourceName(name)) return entry.getData()
        if ((entry.header.flags & 1) !== 0) throw new Error('Encrypted resource entry')
        const compressed = entry.getCompressedData()
        let data: Buffer
        switch (entry.header.method) {
            case 0:
                data = compressed
                break
            case 8:
                data = inflateRawSync(compressed, {
                    maxOutputLength: resourceLimit(name),
                })
                break
            default:
                throw new Error('Unsupported resource compression method')
        }
        if (crc32(data) !== entry.header.crc) throw new Error('Resource CRC does not match')
        if (data.length !== entry.header.size) throw new Error('Inconsistent extracted size')
        return data
    } catch (error) {
        throw new UnusableDownloadError(`zip entry ${name} could not be read: ${error}`)
    }
}

// adm-zip keys entries by a decoded name, and its default UTF-8 decoding turns every invalid
// byte into one replacement character, so distinct names can collide and fail the archive.
// Latin-1 maps each byte to one character and back, which makes its keys the stored bytes.
const byteKeys = {
    encode: (name: string) => Buffer.from(name, 'latin1'),
    decode: (bytes: Buffer | Uint8Array) => Buffer.from(bytes).toString('latin1'),
}

function extractZip(buffer: Buffer): ContentEntry[] {
    let archived: AdmZip.IZipEntry[]
    try {
        archived = new AdmZip(buffer, { decoder: byteKeys }).getEntries()
    } catch (error) {
        throw new UnusableDownloadError(`zip archive could not be read: ${error}`)
    }
    const entries = archived
        .filter((entry) => !entry.isDirectory)
        .map((entry) => ({ entry, name: decodeZipName(entry.rawEntryName, entry.extra).name }))
    if (entries.filter(({ name }) => isResourceName(name)).length > resourceEntryLimit)
        throw new UnusableDownloadError(
            `Archive contains more than ${resourceEntryLimit} resource entries`
        )
    let resourceBytes = 0
    const contents: ContentEntry[] = []
    const errors: string[] = []
    for (const { entry, name } of entries.filter(({ name }) => isCollected(name))) {
        const resource = isResourceName(name)
        try {
            if (resource) {
                if (isUnsafeResourcePath(name))
                    throw new UnusableDownloadError(`Resource ${name} has an unsafe archive path`)
                resourceBytes = checkResourceSize(name, entry.header.size, resourceBytes)
            }
            contents.push(contentEntry(name, readZipEntry(entry, name)))
        } catch (error) {
            if (!resource || !(error instanceof UnusableDownloadError)) throw error
            errors.push(error.message)
        }
    }
    return finishExtraction(contents, errors)
}

export function extractContentEntries(buffer: Buffer, names: LooseDownloadNames): ContentEntry[] {
    const format = detectFormat(buffer)
    if (format === 'zip') return extractZip(buffer)
    if (format === '7z') return extractWith7z(buffer, '.7z')
    if (format === 'rar') return extractWith7z(buffer, '.rar')

    const looseName =
        names.sourceFilename && isResourceName(names.sourceFilename)
            ? names.sourceFilename
            : names.objectName
    if (isResourceName(looseName) || names.advertisedKind) {
        checkResourceSize(looseName, buffer.length, 0, names.advertisedKind)
        return [contentEntry(looseName, buffer, names.advertisedKind)]
    }
    return [{ sha256: hashContent(buffer), entryName: names.objectName }]
}
