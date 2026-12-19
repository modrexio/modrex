import { Database } from 'bun:sqlite'

const APP_DB = 'C:/Users/oleh/AppData/Roaming/Modrex/mod-index.db'
const query = process.argv[2]
if (!query) {
    console.log('Usage: bun lookup-mod.mts <mod name or remote_id>')
    process.exit(1)
}

const db = new Database(APP_DB, { readonly: true })
db.run('PRAGMA busy_timeout = 5000')

type ModRow = { id: number; name: string; remote_id: number }

const isId = /^\d+$/.test(query)
const mods = isId
    ? db.prepare<ModRow, [number]>('SELECT * FROM mods WHERE remote_id = ?').all(Number(query))
    : db.prepare<ModRow, [string]>('SELECT * FROM mods WHERE name LIKE ?').all(`%${query}%`)

if (mods.length === 0) {
    console.log('Not found in index.')
} else {
    for (const mod of mods) {
        const files = db
            .prepare<{ sha256: string; remote_id: number; version: string }, [number]>(
                'SELECT sha256, remote_id, version FROM files WHERE mod_id = ?'
            )
            .all(mod.id)
        console.log(`\n"${mod.name}" (remote_id=${mod.remote_id})`)
        console.log(`  ${files.length} pak hash(es) indexed:`)
        files.forEach((f) =>
            console.log(`    sha256=${f.sha256.slice(0, 16)}… file_id=${f.remote_id} v${f.version}`)
        )
    }
}

db.close(true)
