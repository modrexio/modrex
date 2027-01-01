import { strict as assert } from 'node:assert'
import { createHash } from 'node:crypto'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { PGlite } from '@electric-sql/pglite'
import { GAMES } from '@modrex/games'
import { Database as Sqlite } from 'bun:sqlite'
import { bootstrapCatalog } from './postgres/bootstrap.js'
import {
    verifyModWorkshopSources,
    type CatalogGames,
    type ModWorkshopSource,
} from './postgres/catalog.js'
import type { Database, Statement } from './postgres/database.js'
import { syncGameListings } from './postgres/listing-sync.js'
import { ModWorkshop, parseFile, parseVersions, type Fetcher } from './postgres/modworkshop.js'
import { migrations } from './postgres/schema.js'
import {
    MARKER_EXTRACTION_POLICY,
    UNREAL_EXTRACTION_POLICY,
    deferDownloadable,
    finishDiscovery,
    needsProcessing,
    recordHostedVersion,
    registerDownloadable,
    retireMissingDownloadables,
    settleDownloadable,
    type DownloadableInput,
    type Listing,
} from './postgres/downloadable-state.js'
import { refreshContentVersions, selectContentListings } from './postgres/content-selection.js'
import {
    writeSnapshot,
    type ResourceRow,
    type SnapshotRow,
    type SnapshotSource,
} from './postgres/snapshot.js'
import { compareResourceRows, resourceRowsQuery } from './postgres/snapshot-delta.js'

const productionMigrationChecksums = new Map([
    ['001_initial', '40465f9f3018532f3caee2e76581d86ed4d9584639c44436a5dacbdc8e107b09'],
    ['002_mod_listings', 'c48042b9591611ad4ea1e4b3f7a2eb7fad07daba00a747597f56900132594879'],
    [
        '003_recheck_empty_listings',
        '066964471edae2dba12504729785a0e3ebaf13306881859e91cae88dda8311d2',
    ],
    [
        '004_recheck_markerless_picks',
        '0376948ad49c89fdfdd6db19a70da83b59b50bc63cc1f18acb1f02159d441873',
    ],
    [
        '005_recheck_rar4_listings',
        '20314514fa28194a54407d51ee7ff3e8a9a1b464d9ba95e04aecb9f5788fc38c',
    ],
])

for (const migration of migrations.slice(0, 5)) {
    const checksum = createHash('sha256').update(migration.statements.join('\n')).digest('hex')
    assert.equal(
        checksum,
        productionMigrationChecksums.get(migration.version),
        `${migration.version} must remain byte-compatible with its production checksum`
    )
}

function database(pg: PGlite): Database {
    return {
        query: async <T>(text: string, values: unknown[] = []) =>
            (await pg.query<T>(text, values)).rows,
        async transaction(statements: Statement[]) {
            await pg.transaction(async (tx) => {
                for (const statement of statements) await tx.query(statement.text, statement.values)
            })
        },
    }
}

async function catalog(): Promise<{ pg: PGlite; db: Database }> {
    const pg = new PGlite('memory://')
    for (const migration of migrations) {
        for (const statement of migration.statements) await pg.exec(statement)
    }
    await pg.exec(`
        INSERT INTO games (name, slug) VALUES ('PAYDAY 2', 'pd2');
        INSERT INTO sources (game_id, name, base_url, game_ref)
        SELECT id, 'modworkshop', 'https://modworkshop.net', '1' FROM games;
    `)
    return { pg, db: database(pg) }
}

{
    const pg = new PGlite('memory://')
    for (const migration of migrations) {
        for (const statement of migration.statements) await pg.exec(statement)
    }
    const db = database(pg)
    const nexusOnlyGame = { name: 'Nexus Only', nexusDomain: 'nexusonly' }
    const games: CatalogGames = { ...GAMES, nexus_only: nexusOnlyGame }
    await bootstrapCatalog(db, games)
    await bootstrapCatalog(db, games)

    const storedGames = await db.query<{ slug: string; name: string }>(
        'SELECT slug, name FROM games ORDER BY slug'
    )
    assert.deepEqual(
        storedGames,
        Object.entries(games)
            .map(([slug, game]) => ({ slug, name: game.name }))
            .sort((left, right) => left.slug.localeCompare(right.slug)),
        'bootstrap preserves every declared game without duplicate rows'
    )

    const rows = await db.query<ModWorkshopSource>(`
        SELECT games.slug, games.name, sources.game_ref
        FROM games
        JOIN sources ON sources.game_id = games.id
        WHERE sources.name = 'modworkshop'
        ORDER BY games.slug
    `)
    verifyModWorkshopSources(rows, games)
    const legacyBindings = { cb: '857', pd2: '1', pd3: '853', pdth: '2', raid: '543' }
    assert.deepEqual(
        Object.fromEntries(
            rows
                .filter((row) => Object.hasOwn(legacyBindings, row.slug))
                .map((row) => [row.slug, row.game_ref])
        ),
        legacyBindings,
        'the existing ModWorkshop bindings remain unchanged'
    )
    assert.deepEqual(
        await db.query<{ base_url: string }>(
            'SELECT DISTINCT base_url FROM sources WHERE name = $1',
            ['modworkshop']
        ),
        [{ base_url: 'https://api.modworkshop.net' }]
    )
    for (const [slug, game] of Object.entries(games)) {
        if (game.workshopId !== undefined) continue
        assert.deepEqual(
            await db.query<{ name: string }>(
                `SELECT sources.name FROM sources JOIN games ON games.id = sources.game_id
                 WHERE games.slug = $1`,
                [slug]
            ),
            [],
            `${slug} has no fabricated index source`
        )
        assert.deepEqual(await selectContentListings(db, slug, 10, new Date()), [])
    }
    assert.throws(() => verifyModWorkshopSources(rows.slice(1), games), /Expected/)
    assert.throws(
        () =>
            verifyModWorkshopSources(
                [{ ...rows[0]!, name: 'Wrong name' }, ...rows.slice(1)],
                games
            ),
        /name does not match/
    )
    assert.throws(
        () =>
            verifyModWorkshopSources(
                [{ ...rows[0]!, game_ref: 'undefined' }, ...rows.slice(1)],
                games
            ),
        /ModWorkshop ID does not match/
    )
    assert.throws(
        () =>
            verifyModWorkshopSources(
                [{ ...rows[0]!, slug: 'nexus_only' }, ...rows.slice(1)],
                games
            ),
        /Missing cb ModWorkshop source/
    )
    assert.throws(
        () => verifyModWorkshopSources([rows[1]!, ...rows.slice(1)], games),
        /Missing cb ModWorkshop source/
    )
    verifyModWorkshopSources([], { nexus_only: games.nexus_only! })

    await pg.exec(`
        INSERT INTO sources (game_id, name, base_url, game_ref)
        SELECT id, 'modworkshop', 'https://api.modworkshop.net', 'undefined'
        FROM games WHERE slug = 'nexus_only';
    `)
    const pollutedRows = await db.query<ModWorkshopSource>(`
        SELECT games.slug, games.name, sources.game_ref
        FROM games
        JOIN sources ON sources.game_id = games.id
        WHERE sources.name = 'modworkshop'
    `)
    assert.throws(() => verifyModWorkshopSources(pollutedRows, games), /Expected/)
    await pg.close()
}

function response(body: unknown, status = 200): Response {
    return new Response(JSON.stringify(body), {
        status,
        headers: { 'content-type': 'application/json' },
    })
}

function listing(id: number) {
    return {
        id,
        name: `Mod ${id}`,
        has_download: true,
        bumped_at: '2026-09-20T12:00:00.000Z',
        updated_at: '2026-09-20T12:00:00.000Z',
        download_id: null,
        download_type: null,
    }
}

assert.deepEqual([...parseVersions([], [1])], [[1, { status: 'missing' }]])
assert.deepEqual([...parseVersions({ 1: '' }, [1])], [[1, { status: 'known', version: '' }]])
assert.throws(() => parseVersions({ 2: 'unexpected' }, [1]))
assert.deepEqual(
    parseFile({ id: 1, file: '', size: 1, type: 'zip', version: '', download_url: '' }),
    { id: 1, name: '', file: '', size: 1, type: 'zip', version: '', download_url: '' }
)

{
    const batches: number[][] = []
    const api = new ModWorkshop(
        'https://api.test',
        async (request) => {
            const ids = new URL(String(request)).searchParams.getAll('mod_ids[]').map(Number)
            batches.push(ids)
            return response(Object.fromEntries(ids.map((id) => [id, `opaque-${id}`])))
        },
        async () => {},
        () => 0
    )
    assert.equal((await api.versions([])).size, 0)
    const versions = await api.versions([
        ...Array.from({ length: 101 }, (_, index) => index + 1),
        1,
    ])
    assert.deepEqual(
        batches.map((batch) => batch.length),
        [100, 1]
    )
    assert.equal(versions.get(101)?.status, 'known')
}

{
    let requests = 0
    const api = new ModWorkshop(
        'https://api.test',
        async (request) => {
            requests++
            const ids = new URL(String(request)).searchParams.getAll('mod_ids[]').map(Number)
            if (ids.includes(101)) return response({}, 503)
            return response(Object.fromEntries(ids.map((id) => [id, 'known'])))
        },
        async () => {},
        () => 0
    )
    const versions = await api.versions(Array.from({ length: 101 }, (_, index) => index + 1))
    assert.equal(versions.get(1)?.status, 'known')
    assert.equal(versions.get(101)?.status, 'failed')
    assert.equal(requests, 5, 'the failed chunk retries without discarding the successful chunk')
}

{
    const { pg, db } = await catalog()
    const fetcher: Fetcher = async (request) => {
        const url = new URL(String(request))
        if (url.pathname === '/games/1/mods')
            return response({
                data: [listing(1), listing(2)],
                meta: { current_page: 1, last_page: 1 },
            })
        return response({ 1: '', 2: 'release train' })
    }
    const api = new ModWorkshop(
        'https://api.test',
        fetcher,
        async () => {},
        () => 0
    )
    const at = new Date('2026-09-20T12:05:00.000Z')
    const result = await syncGameListings(db, api, 'pd2', 1, at)
    assert.deepEqual({ stored: result.stored, pending: result.pending }, { stored: 2, pending: 0 })
    const stored = await pg.query<{ remote_id: string; version: string }>(
        'SELECT remote_id::TEXT, version FROM mod_listings ORDER BY remote_id'
    )
    assert.deepEqual(stored.rows, [
        { remote_id: '1', version: '' },
        { remote_id: '2', version: 'release train' },
    ])
    assert.equal(api.counts.requests, 2, 'one listing page plus one version batch')
    await pg.close()
}

{
    const { pg, db } = await catalog()
    const source = (await pg.query<{ id: string }>('SELECT id::TEXT FROM sources')).rows[0]!.id
    const at = new Date('2026-09-20T13:00:00.000Z')
    await pg.query(
        `INSERT INTO mod_listings (source_id, remote_id, name, version, has_download,
            bumped_at, updated_at, download_id, download_type)
         VALUES ($1,41,'Interrupted','v',TRUE,$2,$2,NULL,NULL)`,
        [source, at.toISOString()]
    )
    const listingRow: Listing = {
        source_id: source,
        remote_id: '41',
        name: 'Interrupted',
        version: 'v',
        updated_at: at.toISOString(),
    }
    await finishDiscovery(db, listingRow, [], true, at)
    await registerDownloadable(
        db,
        listingRow,
        {
            policy: MARKER_EXTRACTION_POLICY,
            kind: 'file',
            remoteId: 410,
            url: 'https://storage.test/interrupted.zip',
            version: 'v',
            objectKey: 'interrupted.zip',
            size: 10,
            mediaType: 'zip',
            sourceFilename: null,
        },
        at
    )
    assert.equal(
        (await selectContentListings(db, 'pd2', 1, at))[0]!.remote_id,
        '41',
        'a crash after registration leaves pending downloadable work immediately selectable'
    )
    await pg.close()
}

{
    const { pg, db } = await catalog()
    const source = (await pg.query<{ id: string }>('SELECT id::TEXT FROM sources')).rows[0]!.id
    await pg.query(
        `INSERT INTO mod_listings (source_id, remote_id, name, version, has_download,
            bumped_at, updated_at, download_id, download_type)
         VALUES ($1,40,'No download yet','v',FALSE,$2,$2,NULL,NULL)`,
        [source, '2026-09-20T12:00:00.000Z']
    )
    const selected = await selectContentListings(db, 'pd2', 1, new Date('2026-09-20T13:00:00.000Z'))
    assert.equal(
        selected[0]!.remote_id,
        '40',
        'a listing with no download still receives bounded discovery'
    )
    await finishDiscovery(db, selected[0]!, [], true, new Date('2026-09-20T13:00:00.000Z'))
    assert.equal(
        (
            await pg.query<{ has_download: boolean }>(
                'SELECT has_download FROM mod_listings WHERE remote_id=40'
            )
        ).rows[0]!.has_download,
        true,
        'file and link discovery can recover a listing that gained its first download without a bump'
    )
    await pg.close()
}

{
    const { pg, db } = await catalog()
    const source = (await pg.query<{ id: string }>('SELECT id::TEXT FROM sources')).rows[0]!.id
    await pg.query(
        `INSERT INTO mod_listings (source_id, remote_id, name, version, has_download,
            bumped_at, updated_at, download_id, download_type)
         VALUES ($1,1,'One','stale',TRUE,$2,$2,NULL,NULL),
                ($1,2,'Two','kept',TRUE,$2,$2,NULL,NULL),
                ($1,3,'Three','also-kept',TRUE,$2,$2,NULL,NULL)`,
        [source, '2026-09-20T12:00:00.000Z']
    )
    await pg.query(
        `INSERT INTO mod_checks (source_id, remote_id, updated_at, file_ids, checked_at)
         VALUES ($1,2,'2026-09-19T12:00:00.000Z','[]','2026-09-19T13:00:00.000Z')`,
        [source]
    )
    await pg.query(
        `INSERT INTO mod_reconciliations (
            source_id, remote_id, last_discovered_at, next_reconcile_at
         ) VALUES ($1,2,'2026-09-19T13:00:00.000Z','2026-09-26T13:00:00.000Z')`,
        [source]
    )
    const api = new ModWorkshop(
        'https://api.test',
        async (request) => {
            const ids = new URL(String(request)).searchParams.getAll('mod_ids[]').map(Number)
            assert.deepEqual(ids, [1, 2, 3])
            return response({ 1: '', 3: 'not semver' })
        },
        async () => {},
        () => 0
    )
    const listings = await db.query<Listing>(
        `SELECT source_id::TEXT, remote_id::TEXT, name, version, updated_at
         FROM mod_listings ORDER BY remote_id`
    )
    const refreshed = await refreshContentVersions(
        db,
        api,
        listings,
        new Date('2026-09-20T13:00:00.000Z')
    )
    assert.deepEqual(
        {
            updated: refreshed.updated,
            missing: refreshed.missing,
            failed: refreshed.failed,
            processable: refreshed.processable.map((listing) => listing.remote_id),
        },
        { updated: 2, missing: 1, failed: 0, processable: ['1', '3'] }
    )
    assert.deepEqual(
        (
            await pg.query<{ remote_id: string; version: string }>(
                'SELECT remote_id::TEXT, version FROM mod_listings ORDER BY remote_id'
            )
        ).rows,
        [
            { remote_id: '1', version: '' },
            { remote_id: '2', version: 'kept' },
            { remote_id: '3', version: 'not semver' },
        ],
        'bounded content reconciliation refreshes authoritative versions without fabricating missing values'
    )
    assert.equal(
        (
            await pg.query<{ next_reconcile_at: string }>(
                'SELECT next_reconcile_at FROM mod_reconciliations WHERE remote_id=2'
            )
        ).rows[0]!.next_reconcile_at,
        '2026-09-27T13:00:00.000Z',
        'content with an omitted authoritative version is deferred instead of mislabeled'
    )
    assert.equal(
        (await selectContentListings(db, 'pd2', 10, new Date('2026-09-20T14:00:00.000Z'))).some(
            (listing) => listing.remote_id === '2'
        ),
        false,
        'a changed listing with a deferred version check does not retry every refresh'
    )
    await pg.close()
}

{
    // A checked listing with a pending download whose version ModWorkshop omits. It waits out the
    // deferral like a changed listing does, then comes back, and an empty version processes it.
    const { pg, db } = await catalog()
    const source = (await pg.query<{ id: string }>('SELECT id::TEXT FROM sources')).rows[0]!.id
    const checkedAt = '2026-09-20T12:00:00.000Z'
    for (const statement of [
        `INSERT INTO mod_listings (source_id, remote_id, name, version, has_download,
            bumped_at, updated_at, download_id, download_type)
         VALUES ($1,7,'Hidden','1',TRUE,$2,$2,NULL,NULL), ($1,8,'Public','1',TRUE,$2,$2,NULL,NULL)`,
        `INSERT INTO mod_checks (source_id, remote_id, updated_at, file_ids, checked_at)
         VALUES ($1,7,$2,'[]',$2), ($1,8,$2,'[]',$2)`,
        `INSERT INTO mod_reconciliations (source_id, remote_id, last_discovered_at, next_reconcile_at)
         VALUES ($1,7,$2,'2026-12-01T00:00:00.000Z'), ($1,8,$2,'2026-12-01T00:00:00.000Z')`,
        `INSERT INTO remote_downloadables (source_id, mod_remote_id, kind, remote_id,
            metadata_fingerprint, url, status, first_seen_at, last_seen_at)
         VALUES ($1,7,'file',70,'f','https://storage.test/70.zip','pending',$2,$2),
                ($1,8,'file',80,'f','https://storage.test/80.zip','pending',$2,$2)`,
    ])
        await pg.query(statement, [source, checkedAt])
    const versionsAnswer = (body: unknown) =>
        new ModWorkshop(
            'https://api.test',
            async () => response(body),
            async () => {},
            () => 0
        )
    const hidden = (
        await db.query<Listing>(
            `SELECT source_id::TEXT, remote_id::TEXT, name, version, updated_at
             FROM mod_listings WHERE remote_id=7`
        )
    )[0]!
    const deferredAt = new Date('2026-09-20T13:00:00.000Z')
    assert.equal(
        (await refreshContentVersions(db, versionsAnswer([]), [hidden], deferredAt)).missing,
        1
    )
    const selected = async (at: string) =>
        (await selectContentListings(db, 'pd2', 10, new Date(at))).map(
            (listing) => listing.remote_id
        )
    assert.deepEqual(
        await selected('2026-09-20T13:30:00.000Z'),
        ['8'],
        'a pending download does not reselect a listing whose version lookup is deferred'
    )
    assert.deepEqual(
        (await selected('2026-09-27T13:01:00.000Z')).sort(),
        ['7', '8'],
        'the listing comes back when its deferral ends'
    )
    const recovered = await refreshContentVersions(
        db,
        versionsAnswer({ 7: '' }),
        [hidden],
        new Date('2026-09-27T13:01:00.000Z')
    )
    assert.deepEqual(
        recovered.processable.map((listing) => listing.remote_id),
        ['7'],
        'an explicit empty version is a version, so the listing is processed'
    )
    await pg.close()
}

{
    const { pg, db } = await catalog()
    let versions = 0
    const fetcher: Fetcher = async (request) => {
        const url = new URL(String(request))
        if (url.pathname.includes('/games/'))
            return response({
                data: [listing(3), listing(3)],
                meta: { current_page: 1, last_page: 1 },
            })
        versions++
        return response(versions === 1 ? [] : { 3: 'recovered' })
    }
    const api = new ModWorkshop(
        'https://api.test',
        fetcher,
        async () => {},
        () => 0
    )
    await syncGameListings(db, api, 'pd2', 1, new Date('2026-09-20T12:00:00.000Z'))
    assert.equal((await pg.query('SELECT * FROM mod_listings')).rows.length, 0)
    assert.equal((await pg.query('SELECT * FROM listing_version_pending')).rows.length, 1)
    await syncGameListings(db, api, 'pd2', 1, new Date('2026-09-20T12:00:30.000Z'))
    assert.equal(
        (await pg.query<{ attempts: number }>('SELECT attempts FROM listing_version_pending'))
            .rows[0]!.attempts,
        1,
        'the listing overlap does not bypass a scheduled version retry'
    )
    assert.equal(versions, 1, 'no version request is made before the retry is due')
    await pg.exec("UPDATE listing_version_pending SET next_retry_at = '2026-09-20T12:01:00.000Z'")
    await syncGameListings(db, api, 'pd2', 1, new Date('2026-09-20T12:02:00.000Z'))
    assert.equal((await pg.query('SELECT * FROM listing_version_pending')).rows.length, 0)
    assert.equal(
        (await pg.query("SELECT * FROM mod_listings WHERE version = 'recovered'")).rows.length,
        1
    )
    await pg.close()
}

{
    const { pg, db } = await catalog()
    await pg.exec(`INSERT INTO file_contents (sha256) VALUES ('historical');
        INSERT INTO mods (source_id, remote_id, name, url) SELECT id, 99, 'History', 'u' FROM sources;
        INSERT INTO files (mod_id, sha256, remote_id, version, indexed_at, entry_name)
        SELECT id, 'historical', 9, 'old', '2020-01-01', 'mod.txt' FROM mods;`)
    const before = await pg.query('SELECT * FROM files')
    let transactions = 0
    const bad: Database = {
        ...db,
        async transaction(statements) {
            transactions++
            if (transactions === 2) throw new Error('simulated checkpoint failure')
            await pg.transaction(async (tx) => {
                for (const statement of statements) await tx.query(statement.text, statement.values)
            })
        },
    }
    const api = new ModWorkshop(
        'https://api.test',
        async (request) => {
            const url = new URL(String(request))
            return url.pathname.includes('/games/')
                ? response({ data: [listing(4)], meta: { current_page: 1, last_page: 1 } })
                : response({ 4: 'new' })
        },
        async () => {},
        () => 0
    )
    await assert.rejects(syncGameListings(bad, api, 'pd2', 1), /simulated checkpoint failure/)
    assert.equal(
        (await pg.query('SELECT * FROM mod_listings')).rows.length,
        1,
        'completed pages remain durable when the final checkpoint write fails'
    )
    assert.equal(
        (await pg.query("SELECT * FROM metadata WHERE key='listings_last_run_at:pd2'")).rows.length,
        0,
        'the checkpoint never advances past a failed run'
    )
    assert.deepEqual(
        (await pg.query('SELECT * FROM files')).rows,
        before.rows,
        'historical identification rows survive recovery'
    )
    await syncGameListings(db, api, 'pd2', 1)
    assert.equal(
        (await pg.query('SELECT * FROM mod_listings')).rows.length,
        1,
        'replaying the committed page is idempotent'
    )
    await pg.close()
}

{
    const pg = new PGlite('memory://')
    for (const migration of migrations.slice(0, 5)) {
        for (const statement of migration.statements) await pg.exec(statement)
    }
    const db = database(pg)
    await pg.exec(`
        INSERT INTO games (name, slug) VALUES ('PAYDAY 2', 'pd2');
        INSERT INTO sources (game_id, name, base_url, game_ref)
            SELECT id, 'modworkshop', 'https://modworkshop.net', '1' FROM games;
        INSERT INTO mod_listings (
            source_id, remote_id, name, version, has_download, bumped_at, updated_at,
            download_id, download_type
        ) SELECT id, 1, 'Existing', 'old', TRUE,
            '2026-09-18T15:00:00.000Z', '2026-09-18T15:00:00.000Z', 10, 'file'
          FROM sources;
        INSERT INTO mod_listings (
            source_id, remote_id, name, version, has_download, bumped_at, updated_at,
            download_id, download_type
        ) SELECT id, 2, 'Partially refreshed', 'partial', TRUE,
            '2026-09-19T14:00:00.000Z', '2026-09-19T14:00:00.000Z', 20, 'file'
          FROM sources;
        INSERT INTO metadata (key, value)
            VALUES ('listings_last_run_at:pd2', '2026-09-18T15:00:17.000Z');
        INSERT INTO mods (source_id, remote_id, name, url)
            SELECT id, 1, 'Existing', 'https://modworkshop.net/mod/1' FROM sources;
        INSERT INTO file_contents (sha256) VALUES ('historical-hash');
        INSERT INTO files (mod_id, sha256, remote_id, version, indexed_at, entry_name)
            SELECT id, 'historical-hash', 10, 'old', '2026-09-18T15:00:00.000Z', 'mod.txt'
            FROM mods;
        INSERT INTO mod_checks (source_id, remote_id, updated_at, file_ids, checked_at)
            SELECT id, 1, '2026-09-18T15:00:00.000Z', '[10]', '2026-09-18T15:00:00.000Z'
            FROM sources;
    `)
    const before = await pg.query('SELECT * FROM files')
    await assert.rejects(
        pg.transaction(async (tx) => {
            await tx.exec(migrations[5]!.statements[0]!)
            await tx.exec(migrations[5]!.statements[1]!)
            throw new Error('simulated migration interruption')
        }),
        /simulated migration interruption/
    )
    assert.equal(
        (
            await pg.query<{ name: string }>(
                "SELECT table_name AS name FROM information_schema.tables WHERE table_name='listing_version_pending'"
            )
        ).rows.length,
        0,
        'an interrupted migration leaves none of its schema behind'
    )
    await db.transaction(
        migrations[5]!.statements.map((text) => ({
            text,
            values: [],
        }))
    )
    for (const migration of migrations.slice(6))
        await db.transaction(migration.statements.map((text) => ({ text, values: [] })))

    let failAfterFirstPage = true
    const fetcher: Fetcher = async (request) => {
        const url = new URL(String(request))
        if (url.pathname === '/games/1/mods') {
            const page = Number(url.searchParams.get('page'))
            if (page === 2 && failAfterFirstPage) throw new Error('simulated interrupted refresh')
            return response({
                data:
                    page === 1
                        ? [
                              {
                                  ...listing(2),
                                  bumped_at: '2026-09-20T14:00:00.000Z',
                                  updated_at: '2026-09-20T14:00:00.000Z',
                              },
                          ]
                        : [
                              {
                                  ...listing(1),
                                  bumped_at: '2026-09-19T14:00:00.000Z',
                                  updated_at: '2026-09-19T14:00:00.000Z',
                              },
                          ],
                meta: { current_page: page, last_page: 2 },
            })
        }
        const ids = url.searchParams.getAll('mod_ids[]').map(Number)
        return response(Object.fromEntries(ids.map((id) => [id, id === 1 ? 'current' : 'new'])))
    }
    const api = new ModWorkshop(
        'https://api.test',
        fetcher,
        async () => {},
        () => 0
    )
    const recoveredAt = new Date('2026-09-20T15:00:00.000Z')
    await assert.rejects(
        syncGameListings(db, api, 'pd2', 1, recoveredAt),
        /simulated interrupted refresh/
    )
    assert.equal(
        (await pg.query("SELECT * FROM mod_listings WHERE remote_id=2 AND version='partial'")).rows
            .length,
        1,
        'an interrupted refresh leaves an earlier partial row recoverable'
    )
    assert.equal(
        (
            await pg.query<{ value: string }>(
                "SELECT value FROM metadata WHERE key='listings_last_run_at:pd2'"
            )
        ).rows[0]!.value,
        '2026-09-18T15:00:17.000Z',
        'an interrupted run leaves the production checkpoint at its last success'
    )

    failAfterFirstPage = false
    await syncGameListings(db, api, 'pd2', 1, recoveredAt)
    assert.deepEqual(
        (
            await pg.query<{ remote_id: string; version: string }>(
                'SELECT remote_id::TEXT, version FROM mod_listings ORDER BY remote_id'
            )
        ).rows,
        [
            { remote_id: '1', version: 'current' },
            { remote_id: '2', version: 'new' },
        ],
        'the next normal run recovers both outage days without a checkpoint rewind'
    )
    assert.equal(
        (
            await pg.query<{ value: string }>(
                "SELECT value FROM metadata WHERE key='listings_last_run_at:pd2'"
            )
        ).rows[0]!.value,
        recoveredAt.toISOString()
    )
    assert.deepEqual(
        (await pg.query('SELECT * FROM files')).rows,
        before.rows,
        'the additive migration and listing recovery preserve historical hashes'
    )
    const recovered = (await selectContentListings(db, 'pd2', 1, recoveredAt))[0]!
    assert.equal(
        recovered.remote_id,
        '2',
        'a newly recovered listing immediately enters bounded content processing'
    )
    const downloadable = await registerDownloadable(
        db,
        recovered,
        {
            policy: MARKER_EXTRACTION_POLICY,
            kind: 'file',
            remoteId: 20,
            url: 'https://storage.test/new.zip',
            version: 'new',
            objectKey: 'new-object.zip',
            size: 100,
            mediaType: 'zip',
            sourceFilename: null,
        },
        recoveredAt
    )
    await settleDownloadable(
        db,
        recovered,
        downloadable,
        'complete',
        [{ sha256: 'recovered-hash', entryName: 'mod.txt' }],
        recoveredAt
    )
    await finishDiscovery(db, recovered, [20], true, recoveredAt)

    const rows = (
        await pg.query<SnapshotRow>(`SELECT mods.id::TEXT AS mod_id,
            mods.remote_id::TEXT AS mod_remote_id, mods.name AS mod_name, mods.url AS mod_url,
            files.id::TEXT AS file_id, files.sha256 AS file_sha256,
            files.remote_id::TEXT AS file_remote_id, files.version AS file_version,
            files.indexed_at AS file_indexed_at, files.entry_name AS file_entry_name
          FROM files JOIN mods ON mods.id=files.mod_id ORDER BY files.id`)
    ).rows
    const source = (
        await pg.query<SnapshotSource>(`SELECT games.id::TEXT AS game_id, games.name AS game_name,
            games.slug AS game_slug, sources.id::TEXT AS source_id, sources.name AS source_name,
            sources.base_url AS source_base_url, sources.game_ref AS source_game_ref
          FROM sources JOIN games ON games.id=sources.game_id`)
    ).rows[0]!
    const output = mkdtempSync(join(tmpdir(), 'modrex-recovery-'))
    try {
        const snapshot = writeSnapshot(join(output, 'pd2.db'), 'pd2', source, rows, [])
        const sqlite = new Sqlite(snapshot, { readonly: true })
        try {
            assert.deepEqual(
                sqlite
                    .prepare('SELECT sha256 FROM files ORDER BY id')
                    .values()
                    .map(([value]) => value),
                ['historical-hash', 'recovered-hash'],
                'the first complete export after recovery contains old and newly reconciled hashes'
            )
        } finally {
            sqlite.close(true)
        }
    } finally {
        rmSync(output, { recursive: true, force: true })
    }
    await pg.close()
}

{
    const { pg, db } = await catalog()
    const source = (await pg.query<{ id: string }>('SELECT id::TEXT FROM sources')).rows[0]!.id
    const mod: Listing = {
        source_id: source,
        remote_id: '10',
        name: 'History',
        version: 'current',
        updated_at: '2026-09-20T12:00:00.000Z',
    }
    const file: DownloadableInput = {
        policy: MARKER_EXTRACTION_POLICY,
        kind: 'file',
        remoteId: 100,
        url: 'https://storage.test/a',
        version: 'one',
        objectKey: 'object-a.zip',
        size: 100,
        mediaType: 'zip',
        sourceFilename: 'History.zip',
    }
    const at = new Date('2026-09-20T12:00:00.000Z')
    const first = await registerDownloadable(db, mod, file, at)
    assert.equal(needsProcessing(first, at), true)
    assert.equal(
        first.metadata_fingerprint,
        createHash('sha256')
            .update(
                JSON.stringify({
                    policy: 'markers-v4-content-v1',
                    kind: 'file',
                    remoteId: 100,
                    objectKey: 'object-a.zip',
                    size: 100,
                    mediaType: 'zip',
                })
            )
            .digest('hex'),
        'the marker fingerprint is unchanged, so no settled Diesel download is reopened'
    )
    assert.equal(
        (await registerDownloadable(db, mod, { ...file, sourceFilename: 'Renamed.zip' }, at))
            .metadata_fingerprint,
        first.metadata_fingerprint,
        'a hosted filename never reopens a marker-game download'
    )
    await settleDownloadable(
        db,
        mod,
        first,
        'complete',
        [{ sha256: 'same-marker', entryName: 'mod.txt' }],
        at
    )

    const metadataOnly = await registerDownloadable(
        db,
        mod,
        { ...file, version: 'two', sourceFilename: 'Renamed.zip' },
        at
    )
    assert.equal(
        needsProcessing(metadataOnly, at),
        false,
        'version metadata alone does not redownload bytes'
    )
    await recordHostedVersion(db, mod, metadataOnly, at)
    assert.equal(
        (await pg.query("SELECT * FROM downloadable_observations WHERE version IN ('one', 'two')"))
            .rows.length,
        2,
        'a metadata-only release keeps the proven hash relationship without extraction'
    )
    assert.deepEqual(
        (
            await pg.query(
                "SELECT source_filename FROM downloadable_observations WHERE version = 'two'"
            )
        ).rows,
        [{ source_filename: 'Renamed.zip' }],
        'a copied release records the hosted filename it was observed under'
    )
    const alreadyObserved = await registerDownloadable(db, mod, { ...file, version: 'two' }, at)
    assert.equal(alreadyObserved.version_observed, true)
    await recordHostedVersion(db, mod, alreadyObserved, at)
    assert.equal(
        (await pg.query('SELECT * FROM downloadable_observations')).rows.length,
        2,
        'an already observed release costs no additional history row'
    )
    const replacementInput = { ...file, objectKey: 'object-b.zip' }
    const replacement = await registerDownloadable(db, mod, replacementInput, at)
    assert.equal(
        needsProcessing(replacement, at),
        true,
        'same file ID with a new storage object is a new revision'
    )
    assert.equal(
        replacement.has_entries,
        false,
        'a new revision does not inherit older revision entries'
    )
    await settleDownloadable(
        db,
        mod,
        replacement,
        'complete',
        [{ sha256: 'same-marker', entryName: 'mod.txt' }],
        at
    )
    assert.equal(
        (await pg.query('SELECT * FROM files')).rows.length,
        1,
        'legacy hash identity stays deduplicated'
    )
    assert.equal(
        (await pg.query('SELECT * FROM downloadable_observations')).rows.length,
        3,
        'remote revisions and release labels retain observations when their marker hash is identical'
    )
    await retireMissingDownloadables(db, mod, 'file', [], at)
    assert.equal(
        (await pg.query('SELECT * FROM remote_downloadables WHERE retired_at IS NOT NULL')).rows
            .length,
        1,
        'removed upstream downloads are retired without deleting their history'
    )
    await registerDownloadable(db, mod, replacementInput, at)
    assert.equal(
        (await pg.query('SELECT * FROM remote_downloadables WHERE retired_at IS NULL')).rows.length,
        1,
        'a reappearing ID becomes current again'
    )

    const empty = await registerDownloadable(
        db,
        mod,
        { ...file, remoteId: 101, objectKey: 'empty.zip' },
        at
    )
    await settleDownloadable(db, mod, empty, 'empty', [], at)
    const emptyAgain = await registerDownloadable(
        db,
        mod,
        { ...file, remoteId: 101, objectKey: 'empty.zip' },
        at
    )
    assert.equal(needsProcessing(emptyAgain, at), false, 'successful empty is a settled result')

    const duplicated = await registerDownloadable(
        db,
        mod,
        { ...file, remoteId: 103, objectKey: 'duplicated.zip' },
        at
    )
    await settleDownloadable(
        db,
        mod,
        duplicated,
        'complete',
        [
            { sha256: 'shared-content', entryName: 'a/mod.txt' },
            { sha256: 'shared-content', entryName: 'b/mod.txt' },
        ],
        at
    )
    assert.deepEqual(
        (
            await pg.query<{ entry_name: string }>(
                "SELECT entry_name FROM files WHERE sha256='shared-content'"
            )
        ).rows,
        [{ entry_name: 'a/mod.txt' }],
        'one archive shipping the same content under two names stores one files row'
    )
    assert.equal(
        (await pg.query("SELECT * FROM downloadable_entries WHERE sha256='shared-content'")).rows
            .length,
        2,
        'the observation keeps every entry name'
    )

    const sibling = await registerDownloadable(
        db,
        mod,
        { ...file, remoteId: 102, objectKey: 'failed.zip' },
        at
    )
    await deferDownloadable(db, sibling, at, 'temporary host failure')
    const completedAgain = await registerDownloadable(db, mod, replacementInput, at)
    assert.equal(
        needsProcessing(completedAgain, at),
        false,
        'a failed sibling does not reopen successful files'
    )
    assert.equal(
        needsProcessing(
            await registerDownloadable(
                db,
                mod,
                { ...file, remoteId: 102, objectKey: 'failed.zip' },
                at
            ),
            at
        ),
        false,
        'retry waits for its due time'
    )

    const link = await registerDownloadable(
        db,
        mod,
        {
            policy: MARKER_EXTRACTION_POLICY,
            kind: 'link',
            remoteId: 5,
            url: 'https://mutable.test/archive.zip',
            version: null,
            objectKey: null,
            size: null,
            mediaType: null,
            sourceFilename: null,
        },
        at
    )
    await settleDownloadable(
        db,
        mod,
        link,
        'complete',
        [{ sha256: 'link-marker', entryName: 'mod.txt' }],
        at
    )
    const versionChangedAt = new Date('2026-09-20T12:01:00.000Z')
    const versionedLink = await registerDownloadable(
        db,
        mod,
        { ...link.input, version: 'release-two' },
        versionChangedAt
    )
    assert.equal(
        needsProcessing(versionedLink, versionChangedAt),
        true,
        'an explicit external-link version change is a new revision'
    )
    await settleDownloadable(
        db,
        mod,
        versionedLink,
        'complete',
        [{ sha256: 'link-marker', entryName: 'mod.txt' }],
        versionChangedAt
    )
    const weekLater = new Date('2026-09-27T12:01:00.000Z')
    const updatedLink = await registerDownloadable(db, mod, versionedLink.input, weekLater)
    assert.equal(
        needsProcessing(updatedLink, weekLater),
        true,
        'mutable links are revalidated on a bounded schedule'
    )
    await settleDownloadable(
        db,
        mod,
        updatedLink,
        'complete',
        [{ sha256: 'link-marker', entryName: 'mod.txt' }],
        weekLater
    )
    assert.equal(
        (
            await pg.query(
                "SELECT * FROM downloadable_observations WHERE version IN ('current', 'release-two')"
            )
        ).rows.length,
        2,
        'the same marker hash can remain associated with multiple advertised releases'
    )
    const movedLink = await registerDownloadable(
        db,
        mod,
        { ...updatedLink.input, url: 'https://mutable.test/replaced.zip' },
        weekLater
    )
    assert.equal(
        needsProcessing(movedLink, weekLater),
        true,
        'an external URL change is a new revision'
    )

    await finishDiscovery(db, mod, [100, -5], true, at)
    assert.equal((await pg.query('SELECT * FROM mod_reconciliations')).rows.length, 1)
    await pg.close()
}

{
    const { pg, db } = await catalog()
    const source = (await pg.query<{ id: string }>('SELECT id::TEXT FROM sources')).rows[0]!.id
    for (let id = 1; id <= 12; id++) {
        await pg.query(
            `INSERT INTO mod_listings (source_id, remote_id, name, version, has_download,
                bumped_at, updated_at, download_id, download_type)
             VALUES ($1,$2,$3,'v',TRUE,$4,$4,NULL,NULL)`,
            [source, id, `Mod ${id}`, `2026-09-20T12:${String(id).padStart(2, '0')}:00.000Z`]
        )
        if (id >= 9)
            await pg.query(
                `INSERT INTO mod_checks (source_id, remote_id, updated_at, file_ids, checked_at)
             VALUES ($1,$2,$3,'[]','2026-09-19')`,
                [source, id, `2026-09-20T12:${String(id).padStart(2, '0')}:00.000Z`]
            )
    }
    const selected = await selectContentListings(db, 'pd2', 8, new Date('2026-09-20T13:00:00.000Z'))
    assert.equal(selected.length, 8)
    assert.equal(
        selected.filter((row) => Number(row.remote_id) >= 9).length,
        2,
        'one quarter of each ordinary run is reserved for bounded reconciliation'
    )
    assert.deepEqual(
        selected.slice(2).map((row) => Number(row.remote_id)),
        [8, 7, 6, 5, 4, 3],
        'fresh discoveries fill the remaining budget newest first'
    )
    const one = await selectContentListings(db, 'pd2', 1, new Date('2026-09-20T13:00:00.000Z'))
    assert.equal(
        Number(one[0]!.remote_id) >= 9,
        true,
        'small manual runs still reserve one slot for overdue reconciliation'
    )
    await pg.close()
}

async function unrealCatalog(appliedMigrations: number): Promise<{ pg: PGlite; db: Database }> {
    const pg = new PGlite('memory://')
    for (const migration of migrations.slice(0, appliedMigrations)) {
        for (const statement of migration.statements) await pg.exec(statement)
    }
    await pg.exec(`
        INSERT INTO games (name, slug) VALUES
            ('PAYDAY 3', 'pd3'), ('Crime Boss: Rockay City', 'cb'), ('PAYDAY 2', 'pd2');
        INSERT INTO sources (game_id, name, base_url, game_ref)
        SELECT id, 'modworkshop', 'https://modworkshop.net', id::TEXT FROM games ORDER BY games.id;
    `)
    return { pg, db: database(pg) }
}

function unrealListing(sourceId: string, remoteId: string, name: string, at: Date): Listing {
    return {
        source_id: sourceId,
        remote_id: remoteId,
        name,
        version: '1',
        updated_at: at.toISOString(),
    }
}

function hostedInput(remoteId: number, sourceFilename: string): DownloadableInput {
    return {
        policy: UNREAL_EXTRACTION_POLICY,
        kind: 'file',
        remoteId,
        url: `https://storage.test/object-${remoteId}?filename=${encodeURIComponent(sourceFilename)}`,
        version: '1',
        objectKey: `object-${remoteId}`,
        size: 1587,
        mediaType: 'rar',
        sourceFilename,
    }
}

const blankMovie = { kind: 'movie', byteLength: 64 } as const

{
    const { pg, db } = await unrealCatalog(migrations.length)
    const at = new Date('2026-09-21T12:00:00.000Z')
    const listing = unrealListing('1', '46831', 'Small UI', at)
    const input = { ...hostedInput(89501, 'Engine.ini'), mediaType: 'ini' }
    const state = await registerDownloadable(db, listing, input, at)
    await settleDownloadable(
        db,
        listing,
        state,
        'complete',
        [
            {
                sha256: 'preset',
                entryName: 'Engine.ini',
                resource: { kind: 'config', byteLength: 20 },
            },
        ],
        at
    )
    assert.equal(needsProcessing(await registerDownloadable(db, listing, input, at), at), false)
    assert.equal(
        needsProcessing(
            await registerDownloadable(
                db,
                listing,
                {
                    ...input,
                    sourceFilename: 'Other.ini',
                },
                at
            ),
            at
        ),
        true,
        'a loose resource rename changes the observed entry name'
    )
    await pg.close()
}

{
    const { pg, db } = await unrealCatalog(migrations.length)
    const at = new Date('2026-09-21T12:00:00.000Z')
    const pack = unrealListing('1', '43903', 'PAYDAY 3 Skip Startup', at)
    const packInput = hostedInput(67497, 'Skip Startup.rar')
    const packState = await registerDownloadable(db, pack, packInput, at)
    await settleDownloadable(
        db,
        pack,
        packState,
        'complete',
        [
            ...['StartUp_Unreal.bk2', 'StartUp_DeepSilver.bk2', 'StartUp_SBZ.bk2'].map((name) => ({
                sha256: 'blank-movie',
                entryName: `PAYDAY3/Content/Movies/${name}`,
                resource: blankMovie,
            })),
            { sha256: 'pack-pak', entryName: 'PAYDAY3/Content/Paks/~mods/Pack_P.pak' },
        ],
        at
    )
    assert.deepEqual(
        (await pg.query('SELECT sha256, entry_name FROM files')).rows,
        [{ sha256: 'pack-pak', entry_name: 'PAYDAY3/Content/Paks/~mods/Pack_P.pak' }],
        'movies stay out of the compatibility files projection'
    )
    assert.deepEqual(
        (
            await pg.query<{ entry_name: string }>(
                `SELECT entry_name FROM downloadable_entries
                 WHERE sha256='blank-movie' AND resource_kind='movie' AND byte_length=64
                 ORDER BY entry_name`
            )
        ).rows.map((row) => row.entry_name),
        [
            'PAYDAY3/Content/Movies/StartUp_DeepSilver.bk2',
            'PAYDAY3/Content/Movies/StartUp_SBZ.bk2',
            'PAYDAY3/Content/Movies/StartUp_Unreal.bk2',
        ],
        'one hash under three slot names keeps three observation entries'
    )
    assert.deepEqual(
        (await pg.query(`SELECT source_filename, extraction_policy FROM downloadable_observations`))
            .rows,
        [{ source_filename: 'Skip Startup.rar', extraction_policy: UNREAL_EXTRACTION_POLICY }]
    )
    assert.equal(
        (await pg.query("SELECT * FROM file_contents WHERE sha256='blank-movie'")).rows.length,
        1,
        'resource hashes satisfy the shared file_contents foreign key'
    )

    assert.equal(
        needsProcessing(await registerDownloadable(db, pack, packInput, at), at),
        false,
        'an unchanged Unreal download is settled'
    )
    assert.equal(
        needsProcessing(
            await registerDownloadable(
                db,
                pack,
                { ...packInput, sourceFilename: 'Skip Startup v2.rar' },
                at
            ),
            at
        ),
        false,
        'an archive label change reuses its observed content'
    )
    const restored = await registerDownloadable(db, pack, packInput, at)
    await settleDownloadable(
        db,
        pack,
        restored,
        'complete',
        [
            ...['StartUp_Unreal.bk2', 'StartUp_DeepSilver.bk2', 'StartUp_SBZ.bk2'].map((name) => ({
                sha256: 'blank-movie',
                entryName: `PAYDAY3/Content/Movies/${name}`,
                resource: blankMovie,
            })),
            { sha256: 'pack-pak', entryName: 'PAYDAY3/Content/Paks/~mods/Pack_P.pak' },
        ],
        at
    )

    const nextRelease = await registerDownloadable(db, pack, { ...packInput, version: '2' }, at)
    assert.equal(needsProcessing(nextRelease, at), false)
    await recordHostedVersion(db, pack, nextRelease, at)
    assert.equal(
        (
            await pg.query(
                `SELECT entry.* FROM downloadable_entries entry
                 JOIN downloadable_observations observation ON observation.id=entry.observation_id
                 WHERE observation.version='2' AND entry.resource_kind='movie'
                   AND entry.byte_length=64
                   AND observation.source_filename='Skip Startup.rar'
                   AND observation.extraction_policy=$1`,
                [UNREAL_EXTRACTION_POLICY]
            )
        ).rows.length,
        3,
        'a metadata-only release copies resource metadata with its entries'
    )

    const preset = unrealListing('1', '46831', 'Small UI', at)
    const presetState = await registerDownloadable(
        db,
        preset,
        hostedInput(7001, 'Small UI.zip'),
        at
    )
    await settleDownloadable(
        db,
        preset,
        presetState,
        'complete',
        ['6', '7', '8', '9'].map((scale) => ({
            sha256: `engine-${scale}`,
            entryName: `${scale}/Engine.ini`,
            resource: { kind: 'config', byteLength: 66 } as const,
        })),
        at
    )
    assert.deepEqual(
        (
            await pg.query<{ supported_mods: string }>(
                `SELECT COUNT(DISTINCT mods.id)::TEXT AS supported_mods
                 FROM mods JOIN files ON files.mod_id = mods.id`
            )
        ).rows,
        [{ supported_mods: '1' }],
        'the published supportedMods statistic keeps counting mods with files'
    )
    assert.equal(
        (await pg.query('SELECT * FROM mods WHERE remote_id=46831')).rows.length,
        1,
        'a resource-only project still has its metadata row'
    )

    const fileRows = (
        await pg.query<SnapshotRow>(`SELECT mods.id::TEXT AS mod_id,
            mods.remote_id::TEXT AS mod_remote_id, mods.name AS mod_name, mods.url AS mod_url,
            files.id::TEXT AS file_id, files.sha256 AS file_sha256,
            files.remote_id::TEXT AS file_remote_id, files.version AS file_version,
            files.indexed_at AS file_indexed_at, files.entry_name AS file_entry_name
          FROM files JOIN mods ON mods.id=files.mod_id ORDER BY files.id`)
    ).rows
    await retireMissingDownloadables(db, pack, 'file', [], at)
    assert.equal(
        (await pg.query("SELECT * FROM downloadable_entries WHERE sha256='blank-movie'")).rows
            .length,
        6,
        'retiring a download keeps every release and slot name in Postgres'
    )
    const resources = (await pg.query<ResourceRow>(resourceRowsQuery, ['pd3'])).rows.sort(
        compareResourceRows
    )
    assert.deepEqual(
        resources.map((row) => [row.mod_remote_id, row.sha256, row.resource_kind, row.byte_length]),
        [
            ['43903', 'blank-movie', 'movie', '64'],
            ['46831', 'engine-6', 'config', '66'],
            ['46831', 'engine-7', 'config', '66'],
            ['46831', 'engine-8', 'config', '66'],
            ['46831', 'engine-9', 'config', '66'],
        ],
        'a retired download stays recognisable as one identity per project and hash'
    )
    assert.equal(
        (await pg.query<ResourceRow>(resourceRowsQuery, ['cb'])).rows.length,
        0,
        'resource rows stay within their game'
    )
    const source = (
        await pg.query<SnapshotSource>(`SELECT games.id::TEXT AS game_id, games.name AS game_name,
            games.slug AS game_slug, sources.id::TEXT AS source_id, sources.name AS source_name,
            sources.base_url AS source_base_url, sources.game_ref AS source_game_ref
          FROM sources JOIN games ON games.id=sources.game_id WHERE games.slug='pd3'`)
    ).rows[0]!
    const output = mkdtempSync(join(tmpdir(), 'modrex-resources-'))
    try {
        const snapshot = writeSnapshot(join(output, 'pd3.db'), 'pd3', source, fileRows, resources)
        const sqlite = new Sqlite(snapshot, { readonly: true })
        try {
            assert.deepEqual(sqlite.query('PRAGMA foreign_key_check').all(), [])
            assert.deepEqual(
                sqlite
                    .prepare(
                        `SELECT m.remote_id, r.resource_kind, r.byte_length FROM resource_entries r
                         JOIN mods m ON m.id = r.mod_id JOIN sources s ON s.id = m.source_id
                         JOIN games g ON g.id = s.game_id
                         WHERE r.sha256 = ? AND g.name = ?`
                    )
                    .values('blank-movie', 'PAYDAY 3'),
                [[43903, 'movie', 64]],
                'repeated names and releases export as one identity'
            )
            assert.deepEqual(
                sqlite
                    .prepare(
                        `SELECT m.remote_id, m.name, f.remote_id, f.version FROM files f
                         JOIN mods m ON m.id = f.mod_id JOIN sources s ON s.id = m.source_id
                         JOIN games g ON g.id = s.game_id
                         WHERE f.sha256 = ? AND g.name = ? ORDER BY f.id DESC`
                    )
                    .values('pack-pak', 'PAYDAY 3'),
                [[43903, 'PAYDAY 3 Skip Startup', 67497, '1']],
                'the existing desktop hash query reads the new shard unchanged'
            )
            assert.deepEqual(
                sqlite
                    .prepare(
                        `SELECT DISTINCT m.remote_id FROM mods m JOIN files f ON f.mod_id = m.id
                         WHERE m.name LIKE '%Small UI%'`
                    )
                    .all(),
                [],
                'a resource-only project is not an ordinary name match'
            )
        } finally {
            sqlite.close(true)
        }
    } finally {
        rmSync(output, { recursive: true, force: true })
    }
    await pg.close()
}

{
    // PAYDAY 3 and Crime Boss rows settled under the marker policy string, as existing
    // production rows are until they are processed again.
    const { pg, db } = await unrealCatalog(7)
    const settledAt = new Date('2099-01-01T00:00:00.000Z')
    const listings = [
        unrealListing('1', '10', 'PAYDAY 3 settled', settledAt),
        unrealListing('1', '11', 'PAYDAY 3 overdue', settledAt),
        unrealListing('2', '20', 'Crime Boss settled', settledAt),
        unrealListing('2', '21', 'Crime Boss retired', settledAt),
        unrealListing('3', '30', 'PAYDAY 2 settled', settledAt),
    ]
    for (const [index, listing] of listings.entries()) {
        await pg.query(
            `INSERT INTO mod_listings (source_id, remote_id, name, version, has_download,
                bumped_at, updated_at, download_id, download_type)
             VALUES ($1,$2,$3,'1',TRUE,$4,$4,NULL,NULL)`,
            [listing.source_id, listing.remote_id, listing.name, listing.updated_at]
        )
        const state = await registerDownloadable(
            db,
            listing,
            { ...hostedInput(500 + index, 'Old.zip'), policy: MARKER_EXTRACTION_POLICY },
            settledAt
        )
        await settleDownloadable(db, listing, state, 'empty', [], settledAt)
        await finishDiscovery(db, listing, [], true, settledAt)
    }
    await pg.exec(`
        UPDATE mod_reconciliations SET next_reconcile_at='2000-01-01T00:00:00.000Z' WHERE remote_id=11;
        UPDATE remote_downloadables SET retired_at='2098-01-01T00:00:00.000Z' WHERE mod_remote_id=21;
    `)
    const reconcileAt = async () =>
        Object.fromEntries(
            (
                await pg.query<{ remote_id: string; next_reconcile_at: string }>(
                    'SELECT remote_id::TEXT, next_reconcile_at FROM mod_reconciliations'
                )
            ).rows.map((row) => [row.remote_id, row.next_reconcile_at])
        )
    const before = await reconcileAt()
    const observationsBefore = (await pg.query('SELECT * FROM downloadable_observations')).rows

    assert.equal(migrations[7]!.version, '008_reopen_unreal_resources')
    assert.ok(
        migrations[7]!.statements[0]!.includes(`'${UNREAL_EXTRACTION_POLICY}'`),
        'the reopening migration names the current Unreal policy'
    )
    for (const statement of migrations[7]!.statements) await pg.exec(statement)
    const reopened = await reconcileAt()
    const migratedAt = new Date().toISOString()
    assert.ok(reopened['10']! <= migratedAt, 'a settled PAYDAY 3 listing is due')
    assert.ok(reopened['20']! <= migratedAt, 'a settled Crime Boss listing is due')
    assert.equal(reopened['11'], before['11'], 'an overdue listing keeps its earlier turn')
    assert.equal(reopened['21'], before['21'], 'a retired download does not reopen its listing')
    assert.equal(reopened['30'], before['30'], 'marker games are untouched')
    assert.deepEqual(
        (await pg.query('SELECT * FROM downloadable_observations')).rows,
        observationsBefore,
        'reopening deletes and rewrites no observation'
    )
    const selected = await selectContentListings(db, 'pd3', 10, new Date('2099-01-01T01:00:00Z'))
    assert.deepEqual(selected.map((listing) => listing.remote_id).sort(), ['10', '11'])

    const processedAt = new Date('2099-01-01T01:00:00.000Z')
    const upgraded = await registerDownloadable(
        db,
        listings[0]!,
        hostedInput(500, 'Old.zip'),
        processedAt
    )
    assert.equal(
        needsProcessing(upgraded, processedAt),
        true,
        'a download settled under the old policy is extracted again'
    )
    await settleDownloadable(db, listings[0]!, upgraded, 'empty', [], processedAt)
    await finishDiscovery(db, listings[0]!, [], true, processedAt)
    for (const statement of migrations[7]!.statements) await pg.exec(statement)
    assert.equal(
        (await reconcileAt())['10'],
        '2099-01-08T01:00:00.000Z',
        'rerunning the reopening statement leaves work observed under the new policy alone'
    )
    assert.equal(
        needsProcessing(
            await registerDownloadable(db, listings[0]!, hostedInput(500, 'Old.zip'), processedAt),
            processedAt
        ),
        false,
        'the reopened download is not reopened again'
    )
    await pg.close()
}

{
    // Entries written under migration 007 carry Bink and INI verdicts. Compaction drops those
    // columns and keeps every entry, observation and name.
    const { pg, db } = await unrealCatalog(8)
    await pg.exec(`
        INSERT INTO mods (source_id, remote_id, name, url) VALUES (1, 1, 'Intro', 'u');
        INSERT INTO file_contents (sha256) VALUES ('movie'), ('pak');
        INSERT INTO remote_downloadables (
            id, source_id, mod_remote_id, kind, remote_id, metadata_fingerprint, url, status,
            first_seen_at, last_seen_at, retired_at
        ) OVERRIDING SYSTEM VALUE VALUES (1, 1, 1, 'file', 1, 'm', 'u', 'complete', 't', 't', 't');
        INSERT INTO downloadable_observations (
            id, downloadable_id, metadata_fingerprint, content_fingerprint, version, outcome,
            observed_at, source_filename, extraction_policy
        ) OVERRIDING SYSTEM VALUE VALUES
            (1, 1, 'm', 'c', '1', 'complete', 't', 'Intro.zip', '${UNREAL_EXTRACTION_POLICY}'),
            (2, 1, 'm', 'c', '2', 'complete', 't', 'Intro.zip', '${UNREAL_EXTRACTION_POLICY}');
        INSERT INTO downloadable_entries (
            observation_id, sha256, entry_name, resource_kind, byte_length, detected_format,
            validation_status
        ) VALUES
            (1, 'movie', 'Movies/A.bk2', 'movie', 64, 'bink1', 'valid'),
            (1, 'movie', 'Movies/B.bk2', 'movie', 64, 'bink1', 'valid'),
            (1, 'pak', 'Paks/Mod_P.pak', NULL, NULL, NULL, NULL),
            (2, 'movie', 'Movies/A.bk2', 'movie', 64, 'unrecognized', 'invalid');
    `)
    const entries = async () =>
        (
            await pg.query(
                `SELECT observation_id::TEXT, sha256, entry_name, resource_kind, byte_length::TEXT
                 FROM downloadable_entries ORDER BY observation_id, entry_name`
            )
        ).rows
    const observations = async () =>
        (await pg.query('SELECT * FROM downloadable_observations ORDER BY id')).rows
    const entriesBefore = await entries()
    const observationsBefore = await observations()
    assert.equal(entriesBefore.length, 4)

    assert.equal(migrations[8]!.version, '009_compact_resource_entries')
    await db.transaction(migrations[8]!.statements.map((text) => ({ text, values: [] })))
    assert.deepEqual(await entries(), entriesBefore, 'compaction keeps every entry and release')
    assert.deepEqual(
        await observations(),
        observationsBefore,
        'source filenames and extraction policies are untouched'
    )
    await assert.rejects(
        pg.query('SELECT detected_format FROM downloadable_entries'),
        /column "detected_format" does not exist/
    )
    await assert.rejects(
        pg.query('SELECT validation_status FROM downloadable_entries'),
        /column "validation_status" does not exist/
    )
    await assert.rejects(
        pg.exec(`INSERT INTO downloadable_entries (observation_id, sha256, entry_name, resource_kind)
                 VALUES (1, 'movie', 'Movies/C.bk2', 'movie')`),
        /downloadable_entries_resource_kind_length/,
        'a resource needs its byte length'
    )
    await assert.rejects(
        pg.exec(`INSERT INTO downloadable_entries (observation_id, sha256, entry_name, byte_length)
                 VALUES (1, 'pak', 'Paks/Other.pak', 3)`),
        /downloadable_entries_resource_kind_length/,
        'a byte length belongs to a resource'
    )
    assert.deepEqual(
        (await pg.query<ResourceRow>(resourceRowsQuery, ['pd3'])).rows.map((row) => [
            row.sha256,
            row.resource_kind,
            row.byte_length,
        ]),
        [['movie', 'movie', '64']],
        'rows migrated from 007 export as one retired, historical identity'
    )
    await pg.close()
}

{
    // Zip names stored with a backslash or a replacement character. Migration 010 sends only those
    // settled downloads back to pending, and only a download's own re-extraction corrects its name.
    const { pg, db } = await unrealCatalog(9)
    const settledAt = new Date('2099-01-01T00:00:00.000Z')
    const markerInput = (kind: 'file' | 'link', remoteId: number): DownloadableInput => ({
        policy: MARKER_EXTRACTION_POLICY,
        kind,
        remoteId,
        url: `https://storage.test/${kind}-${remoteId}.zip`,
        version: kind === 'file' ? '1' : null,
        objectKey: kind === 'file' ? `object-${remoteId}` : null,
        size: null,
        mediaType: kind === 'file' ? 'zip' : null,
        sourceFilename: null,
    })
    const settled = [
        ['40', 'file', 1, 'vrplus\\CHANGELOG.md'],
        ['41', 'link', 2, 'BigLobby3-master\\LICENSE'],
        ['42', 'file', 3, 'Patl\uFFFDyor/mod.txt'],
        ['43', 'file', 4, 'Clean/mod.txt'],
        ['44', 'file', 5, 'Retired\\mod.txt'],
        ['45', 'file', 6, 'Failing\\mod.txt'],
    ] as const
    const listings = new Map<string, Listing>()
    for (const [remoteId, kind, downloadId, entryName] of settled) {
        const listing = unrealListing('3', remoteId, `Mod ${remoteId}`, settledAt)
        listings.set(remoteId, listing)
        await pg.query(
            `INSERT INTO mod_listings (source_id, remote_id, name, version, has_download,
                bumped_at, updated_at, download_id, download_type)
             VALUES ($1,$2,$3,'1',TRUE,$4,$4,NULL,NULL)`,
            [listing.source_id, listing.remote_id, listing.name, listing.updated_at]
        )
        const state = await registerDownloadable(
            db,
            listing,
            markerInput(kind, downloadId),
            settledAt
        )
        await settleDownloadable(
            db,
            listing,
            state,
            'complete',
            [{ sha256: `old-${downloadId}`, entryName }],
            settledAt
        )
        await finishDiscovery(db, listing, [], true, settledAt)
    }
    await pg.exec(`
        UPDATE remote_downloadables SET retired_at='2099-01-01T00:00:00.000Z' WHERE remote_id=5;
        UPDATE remote_downloadables SET status='failed', attempts=1,
            retry_at='2099-02-01T00:00:00.000Z' WHERE remote_id=6;
    `)
    const observationsBefore = (await pg.query('SELECT * FROM downloadable_observations')).rows

    assert.equal(migrations[9]!.version, '010_reopen_zip_names')
    for (const statement of migrations[9]!.statements) await pg.exec(statement)
    assert.deepEqual(
        Object.fromEntries(
            (
                await pg.query<{ remote_id: string; status: string }>(
                    'SELECT remote_id::TEXT, status FROM remote_downloadables'
                )
            ).rows.map((row) => [row.remote_id, row.status])
        ),
        { 1: 'pending', 2: 'pending', 3: 'pending', 4: 'complete', 5: 'complete', 6: 'failed' },
        'only settled, active downloads with a flagged name reopen, links matched by signed id'
    )
    assert.deepEqual(
        (await pg.query('SELECT * FROM downloadable_observations')).rows,
        observationsBefore,
        'reopening deletes and rewrites no observation'
    )
    const processedAt = new Date('2099-01-01T01:00:00.000Z')
    assert.deepEqual(
        (await selectContentListings(db, 'pd2', 10, processedAt))
            .map((listing) => listing.remote_id)
            .sort(),
        ['40', '41', '42'],
        'a reopened download makes its listing due'
    )

    const resettle = async (
        remoteId: string,
        downloadId: number,
        entryName: string,
        sha256: string
    ) => {
        const listing = listings.get(remoteId)!
        const state = await registerDownloadable(
            db,
            listing,
            markerInput('file', downloadId),
            processedAt
        )
        await settleDownloadable(
            db,
            listing,
            state,
            'complete',
            [{ sha256, entryName }],
            processedAt
        )
    }
    const files = async () =>
        (
            await pg.query<{ remote_id: string; sha256: string; entry_name: string }>(
                'SELECT remote_id::TEXT, sha256, entry_name FROM files ORDER BY sha256'
            )
        ).rows.map((row) => [row.remote_id, row.sha256, row.entry_name])
    await resettle('42', 7, 'Other/mod.txt', 'old-3')
    await resettle('43', 4, 'Renamed/mod.txt', 'old-4')
    await resettle('40', 1, 'vrplus/mod.txt', 'marker-1')
    assert.deepEqual(
        await files(),
        [
            ['1', 'marker-1', 'vrplus/mod.txt'],
            ['1', 'old-1', 'vrplus\\CHANGELOG.md'],
            ['-2', 'old-2', 'BigLobby3-master\\LICENSE'],
            ['3', 'old-3', 'Patl\uFFFDyor/mod.txt'],
            ['4', 'old-4', 'Clean/mod.txt'],
            ['5', 'old-5', 'Retired\\mod.txt'],
            ['6', 'old-6', 'Failing\\mod.txt'],
        ],
        'another download and a clean name never overwrite a stored name, and old hashes stay'
    )
    await resettle('42', 3, 'Patl\u0131yor/mod.txt', 'old-3')
    assert.deepEqual(
        (await files())[3],
        ['3', 'old-3', 'Patl\u0131yor/mod.txt'],
        'the same download corrects its own flagged name'
    )
    await pg.close()
}

{
    // A .pdmod pick taken in locale order. Migration 011 sends every settled .pdmod download,
    // named by media type or by URL, back to pending and leaves everything else alone.
    const { pg, db } = await unrealCatalog(10)
    const settledAt = new Date('2099-01-01T00:00:00.000Z')
    const settled = [
        ['50', 1, 'pdmod', 'https://storage.test/file-1.pdmod', 'complete'],
        ['51', 2, null, 'https://storage.test/Mod.PDMOD?token=1', 'complete'],
        ['52', 3, 'zip', 'https://storage.test/file-3.zip', 'complete'],
        ['53', 4, 'pdmod', 'https://storage.test/file-4.pdmod', 'empty'],
        ['54', 5, 'pdmod', 'https://storage.test/file-5.pdmod', 'complete'],
    ] as const
    for (const [remoteId, downloadId, mediaType, url, status] of settled) {
        const listing = unrealListing('3', remoteId, `Mod ${remoteId}`, settledAt)
        await pg.query(
            `INSERT INTO mod_listings (source_id, remote_id, name, version, has_download,
                bumped_at, updated_at, download_id, download_type)
             VALUES ($1,$2,$3,'1',TRUE,$4,$4,NULL,NULL)`,
            [listing.source_id, listing.remote_id, listing.name, listing.updated_at]
        )
        const state = await registerDownloadable(
            db,
            listing,
            {
                policy: MARKER_EXTRACTION_POLICY,
                kind: 'file',
                remoteId: downloadId,
                url,
                version: '1',
                objectKey: `object-${downloadId}`,
                size: 1024,
                mediaType,
                sourceFilename: null,
            },
            settledAt
        )
        const entries =
            status === 'complete'
                ? [
                      {
                          sha256: `old-${downloadId}`,
                          entryName: 'guis/textures/team_health_145.texture',
                      },
                  ]
                : []
        await settleDownloadable(db, listing, state, status, entries, settledAt)
        await finishDiscovery(db, listing, [], true, settledAt)
    }
    await pg.exec(
        "UPDATE remote_downloadables SET retired_at='2099-01-01T00:00:00.000Z' WHERE remote_id=5"
    )
    const observationsBefore = (await pg.query('SELECT * FROM downloadable_observations')).rows

    assert.equal(migrations[10]!.version, '011_reopen_pdmod_picks')
    for (const statement of migrations[10]!.statements) await pg.exec(statement)
    assert.deepEqual(
        Object.fromEntries(
            (
                await pg.query<{ remote_id: string; status: string }>(
                    'SELECT remote_id::TEXT, status FROM remote_downloadables'
                )
            ).rows.map((row) => [row.remote_id, row.status])
        ),
        { 1: 'pending', 2: 'pending', 3: 'complete', 4: 'empty', 5: 'complete' },
        'only settled, active .pdmod downloads reopen, by media type or by URL'
    )
    assert.deepEqual(
        (await pg.query('SELECT * FROM downloadable_observations')).rows,
        observationsBefore,
        'reopening deletes and rewrites no observation'
    )
    assert.deepEqual(
        (await selectContentListings(db, 'pd2', 10, new Date('2099-01-01T01:00:00.000Z')))
            .map((listing) => listing.remote_id)
            .sort(),
        ['50', '51'],
        'a reopened .pdmod download makes its listing due'
    )
    await pg.close()
}

console.log('Postgres metadata architecture tests passed')
