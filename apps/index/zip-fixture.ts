import { crc32 } from 'node:zlib'

export interface ZipRecord {
    name: Buffer
    extra?: Buffer
    flags?: number
    data: Buffer
}

// Assembles a stored ZIP record by record. adm-zip rewrites names on the way in, and the tests
// need the raw bytes old Windows tools wrote: code page names, backslashes, repeated names. The
// extra field goes in the central directory only, where both the zip crate and the index read it.
export function storedZip(records: ZipRecord[]): Buffer {
    const parts: Buffer[] = []
    const central: Buffer[] = []
    let offset = 0
    for (const { name, extra = Buffer.alloc(0), flags = 0, data } of records) {
        const crc = crc32(data)
        const local = Buffer.alloc(30)
        local.writeUInt32LE(0x04034b50, 0)
        local.writeUInt16LE(20, 4)
        local.writeUInt16LE(flags, 6)
        local.writeUInt32LE(crc, 14)
        local.writeUInt32LE(data.length, 18)
        local.writeUInt32LE(data.length, 22)
        local.writeUInt16LE(name.length, 26)
        const header = Buffer.alloc(46)
        header.writeUInt32LE(0x02014b50, 0)
        header.writeUInt16LE(20, 4)
        header.writeUInt16LE(20, 6)
        header.writeUInt16LE(flags, 8)
        header.writeUInt32LE(crc, 16)
        header.writeUInt32LE(data.length, 20)
        header.writeUInt32LE(data.length, 24)
        header.writeUInt16LE(name.length, 28)
        header.writeUInt16LE(extra.length, 30)
        header.writeUInt32LE(offset, 42)
        parts.push(local, name, data)
        central.push(header, name, extra)
        offset += local.length + name.length + data.length
    }
    const directory = Buffer.concat(central)
    const end = Buffer.alloc(22)
    end.writeUInt32LE(0x06054b50, 0)
    end.writeUInt16LE(records.length, 8)
    end.writeUInt16LE(records.length, 10)
    end.writeUInt32LE(directory.length, 12)
    end.writeUInt32LE(offset, 16)
    return Buffer.concat([...parts, directory, end])
}

// An Info-ZIP Unicode Path field (0x7075): version 1, the CRC32 of the stored name, the UTF-8 name.
export function unicodePathField(storedName: Buffer, name: string): Buffer {
    const text = Buffer.from(name, 'utf8')
    const field = Buffer.alloc(9)
    field.writeUInt16LE(0x7075, 0)
    field.writeUInt16LE(5 + text.length, 2)
    field.writeUInt8(1, 4)
    field.writeUInt32LE(crc32(storedName), 5)
    return Buffer.concat([field, text])
}
