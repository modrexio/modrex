export interface Migration {
    version: string
    statements: string[]
}

export const migrations: Migration[] = [
    {
        version: '001_initial',
        statements: [
            `CREATE TABLE games (
                id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
                name TEXT NOT NULL,
                slug TEXT NOT NULL UNIQUE
            )`,
            `CREATE TABLE sources (
                id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
                game_id BIGINT NOT NULL REFERENCES games(id),
                name TEXT NOT NULL,
                base_url TEXT NOT NULL,
                game_ref TEXT NOT NULL,
                UNIQUE(game_id, name)
            )`,
            `CREATE TABLE mods (
                id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
                source_id BIGINT NOT NULL REFERENCES sources(id),
                remote_id BIGINT NOT NULL,
                name TEXT NOT NULL,
                url TEXT NOT NULL,
                UNIQUE(source_id, remote_id)
            )`,
            `CREATE TABLE file_contents (
                sha256 TEXT PRIMARY KEY
            )`,
            `CREATE TABLE files (
                id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
                mod_id BIGINT NOT NULL REFERENCES mods(id),
                sha256 TEXT NOT NULL REFERENCES file_contents(sha256),
                remote_id BIGINT NOT NULL,
                version TEXT NOT NULL,
                indexed_at TEXT NOT NULL,
                entry_name TEXT NOT NULL DEFAULT '',
                UNIQUE(mod_id, sha256)
            )`,
            'CREATE INDEX files_sha256_idx ON files(sha256)',
            `CREATE TABLE metadata (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )`,
            `CREATE TABLE mod_checks (
                source_id BIGINT NOT NULL REFERENCES sources(id),
                remote_id BIGINT NOT NULL,
                updated_at TEXT NOT NULL,
                file_ids JSONB NOT NULL,
                checked_at TEXT NOT NULL,
                PRIMARY KEY(source_id, remote_id)
            )`,
        ],
    },
    {
        version: '002_mod_listings',
        statements: [
            `CREATE TABLE mod_listings (
                source_id BIGINT NOT NULL REFERENCES sources(id),
                remote_id BIGINT NOT NULL,
                name TEXT NOT NULL,
                version TEXT NOT NULL,
                has_download BOOLEAN NOT NULL,
                bumped_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                download_id BIGINT,
                download_type TEXT,
                PRIMARY KEY(source_id, remote_id)
            )`,
            'CREATE INDEX mod_listings_source_bumped_at_idx ON mod_listings(source_id, bumped_at)',
        ],
    },
    {
        // A recorded check means "this listing was processed and yielded these files", so a
        // listing whose pass yielded nothing is skipped until ModWorkshop bumps its updated_at
        // again. Mods that publish their download as an off-site link were all recorded that
        // way before the content processor knew to follow links, so dropping the empty checks
        // is what lets them be picked up. Checks that did yield files are left alone, and a
        // listing that still yields nothing simply records an empty check again.
        version: '003_recheck_empty_listings',
        statements: [`DELETE FROM mod_checks WHERE file_ids = '[]'::jsonb`],
    },
    {
        // An archive with no recognised marker has its representative file chosen by sort
        // order, and two things about that choice changed: the order is a byte comparison
        // rather than JavaScript localeCompare, so it matches modrex-main's picker exactly,
        // and files the OS regenerates (Thumbs.db, desktop.ini, .DS_Store) are not eligible.
        // Rows written under the earlier rules can name a file no installed copy will ever
        // hash, and a recorded check keeps them that way for as long as ModWorkshop leaves the
        // listing alone. Dropping the check re-processes exactly those listings; marker-bearing
        // ones are untouched because their pick is unaffected.
        //
        // Marker games only. PAYDAY 3 and Crime Boss index every content entry in an archive
        // rather than one representative file, so none of their rows came from this rule, and
        // every one of them would otherwise match the name filter and be re-downloaded whole.
        version: '004_recheck_markerless_picks',
        statements: [
            `DELETE FROM mod_checks
             WHERE (source_id, remote_id) IN (
                 SELECT mods.source_id, mods.remote_id
                 FROM mods
                 JOIN files ON files.mod_id = mods.id
                 JOIN sources ON sources.id = mods.source_id
                 JOIN games ON games.id = sources.game_id
                 WHERE games.slug IN ('pd2', 'pdth', 'raid')
                   AND files.entry_name <> ''
                   AND lower(split_part(files.entry_name, '/', -1))
                       NOT IN ('mod.txt', 'main.xml', 'supermod.xml', 'mod.xml', 'base.lua')
             )`,
        ],
    },
    {
        // Reopen verified RAR4 false-negative checks only while they are still
        // settled and the listing remains downloadable.
        version: '005_recheck_rar4_listings',
        statements: [
            `DELETE FROM mod_checks
             WHERE (source_id, remote_id) IN (
                 SELECT mod_checks.source_id, mod_checks.remote_id
                 FROM mod_checks
                 JOIN mod_listings
                     ON mod_listings.source_id = mod_checks.source_id
                    AND mod_listings.remote_id = mod_checks.remote_id
                 JOIN sources ON sources.id = mod_checks.source_id
                 JOIN games ON games.id = sources.game_id
                 WHERE games.slug = 'pd2'
                   AND sources.name = 'modworkshop'
                   AND mod_listings.has_download
                   AND mod_checks.file_ids = '[]'::jsonb
                   AND mod_checks.updated_at = mod_listings.updated_at
                   AND mod_checks.remote_id IN (
                     37, 182, 207, 224, 228, 264, 266, 329, 331, 364, 406, 411,
                     420, 422, 423, 442, 574, 575, 576, 636, 637, 638, 639, 640,
                     644, 645, 646, 649, 651, 652, 653, 654, 655, 659, 665, 666,
                     678, 1287, 1409, 1410, 1518, 12354, 12373, 12379, 12390, 12395, 12397, 12421,
                     12424, 12425, 12429, 12430, 12432, 12456, 12495, 12505, 12523, 12526, 12527, 12528,
                     12532, 12534, 12535, 12536, 12544, 12549, 12552, 12553, 12570, 12571, 12575, 12583,
                     12591, 12598, 12599, 12634, 12636, 12637, 12645, 12648, 12653, 12657, 12676, 12686,
                     12695, 12700, 12719, 12745, 12760, 12782, 12809, 12812, 12814, 12815, 12818, 12820,
                     12828, 12835, 12838, 12862, 12863, 12872, 12873, 12877, 12885, 12889, 12895, 12898,
                     12915, 12918, 12933, 12936, 12939, 12955, 12957, 12963, 12978, 12985, 12987, 12989,
                     12990, 12991, 12998, 13011, 13014, 13020, 13033, 13046, 13051, 13053, 13054, 13068,
                     13074, 13084, 13090, 13095, 13107, 13111, 13114, 13115, 13117, 13121, 13123, 13137,
                     13157, 13162, 13174, 13190, 13195, 13201, 13205, 13213, 13215, 13230, 13234, 13237,
                     13238, 13239, 13268, 13285, 13326, 13350, 13351, 13362, 13397, 13402, 13411, 13430,
                     13459, 13461, 13462, 13475, 13499, 13503, 13514, 13522, 13540, 13547, 13553, 13560,
                     13565, 13570, 13576, 13579, 13593, 13602, 13604, 13605, 13607, 13612, 13621, 13640,
                     13681, 13692, 13700, 13705, 13706, 13707, 13711, 13712, 13713, 13719, 13726, 13727,
                     13728, 13738, 13739, 13750, 13751, 13752, 13756, 13757, 13766, 13767, 13769, 13775,
                     13788, 13789, 13792, 13804
                   )
             )`,
        ],
    },
    {
        version: '006_downloadable_revisions',
        statements: [
            `CREATE TABLE listing_version_pending (
                source_id BIGINT NOT NULL REFERENCES sources(id),
                remote_id BIGINT NOT NULL,
                listing JSONB NOT NULL,
                outcome TEXT NOT NULL CHECK (outcome IN ('missing', 'failed')),
                attempts INTEGER NOT NULL,
                next_retry_at TEXT NOT NULL,
                last_error TEXT,
                first_seen_at TEXT NOT NULL,
                last_attempt_at TEXT NOT NULL,
                PRIMARY KEY(source_id, remote_id)
            )`,
            'CREATE INDEX listing_version_pending_retry_idx ON listing_version_pending(source_id, next_retry_at)',
            `CREATE TABLE mod_reconciliations (
                source_id BIGINT NOT NULL REFERENCES sources(id),
                remote_id BIGINT NOT NULL,
                last_discovered_at TEXT NOT NULL,
                next_reconcile_at TEXT NOT NULL,
                version_deferred_updated_at TEXT,
                PRIMARY KEY(source_id, remote_id)
            )`,
            'CREATE INDEX mod_reconciliations_due_idx ON mod_reconciliations(next_reconcile_at)',
            `CREATE TABLE remote_downloadables (
                id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
                source_id BIGINT NOT NULL REFERENCES sources(id),
                mod_remote_id BIGINT NOT NULL,
                kind TEXT NOT NULL CHECK (kind IN ('file', 'link')),
                remote_id BIGINT NOT NULL,
                metadata_fingerprint TEXT NOT NULL,
                url TEXT NOT NULL,
                object_key TEXT,
                size BIGINT,
                media_type TEXT,
                status TEXT NOT NULL CHECK (status IN ('pending', 'complete', 'empty', 'unusable', 'failed')),
                attempts INTEGER NOT NULL DEFAULT 0,
                retry_at TEXT,
                next_revalidate_at TEXT,
                first_seen_at TEXT NOT NULL,
                last_seen_at TEXT NOT NULL,
                retired_at TEXT,
                last_processed_at TEXT,
                UNIQUE(source_id, mod_remote_id, kind, remote_id)
            )`,
            'CREATE INDEX remote_downloadables_due_idx ON remote_downloadables(status, retry_at, next_revalidate_at)',
            `CREATE TABLE downloadable_observations (
                id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
                downloadable_id BIGINT NOT NULL REFERENCES remote_downloadables(id),
                metadata_fingerprint TEXT NOT NULL,
                content_fingerprint TEXT NOT NULL,
                version TEXT NOT NULL,
                outcome TEXT NOT NULL CHECK (outcome IN ('complete', 'empty', 'unusable')),
                observed_at TEXT NOT NULL,
                error TEXT,
                UNIQUE(downloadable_id, metadata_fingerprint, content_fingerprint, version, outcome)
            )`,
            `CREATE TABLE downloadable_entries (
                observation_id BIGINT NOT NULL REFERENCES downloadable_observations(id),
                sha256 TEXT NOT NULL REFERENCES file_contents(sha256),
                entry_name TEXT NOT NULL,
                PRIMARY KEY(observation_id, sha256, entry_name)
            )`,
        ],
    },
    {
        // Additive only. Rows observed before this migration keep NULL resource metadata, a NULL
        // hosted filename and a NULL extraction policy, which read as "not collected under a
        // policy that records resources", never as a value.
        version: '007_unreal_resource_entries',
        statements: [
            'ALTER TABLE remote_downloadables ADD COLUMN source_filename TEXT',
            'ALTER TABLE downloadable_observations ADD COLUMN source_filename TEXT',
            'ALTER TABLE downloadable_observations ADD COLUMN extraction_policy TEXT',
            `ALTER TABLE downloadable_entries
                ADD COLUMN resource_kind TEXT CHECK (resource_kind IN ('movie', 'config'))`,
            'ALTER TABLE downloadable_entries ADD COLUMN byte_length BIGINT CHECK (byte_length >= 0)',
            'ALTER TABLE downloadable_entries ADD COLUMN detected_format TEXT',
            `ALTER TABLE downloadable_entries ADD COLUMN validation_status TEXT
                CHECK (validation_status IN ('valid', 'unsupported', 'invalid'))`,
            `ALTER TABLE downloadable_entries ADD CONSTRAINT downloadable_entries_resource_metadata
                CHECK (
                    (resource_kind IS NULL AND byte_length IS NULL
                        AND detected_format IS NULL AND validation_status IS NULL)
                    OR (resource_kind IS NOT NULL AND byte_length IS NOT NULL
                        AND detected_format IS NOT NULL AND validation_status IS NOT NULL)
                )`,
        ],
    },
    {
        // A settled hosted file is re-extracted only when its listing is selected. This makes a
        // PAYDAY 3 or Crime Boss listing due while a current hosted file has no observation under
        // the resource policy. LEAST keeps overdue listings ahead, and a file observed under the
        // policy no longer qualifies, so rerunning the statement is harmless.
        version: '008_reopen_unreal_resources',
        statements: [
            `UPDATE mod_reconciliations
             SET next_reconcile_at = LEAST(
                 next_reconcile_at,
                 to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')
             )
             WHERE (source_id, remote_id) IN (
                 SELECT downloadable.source_id, downloadable.mod_remote_id
                 FROM remote_downloadables downloadable
                 JOIN sources ON sources.id = downloadable.source_id
                 JOIN games ON games.id = sources.game_id
                 WHERE games.slug IN ('pd3', 'cb')
                   AND sources.name = 'modworkshop'
                   AND downloadable.kind = 'file'
                   AND downloadable.retired_at IS NULL
                   AND NOT EXISTS (
                       SELECT 1 FROM downloadable_observations observation
                       WHERE observation.downloadable_id = downloadable.id
                         AND observation.extraction_policy = 'unreal-content-v1-resources-v1'
                   )
             )`,
        ],
    },
    {
        // Recognition needs only the resource kind and byte length, and the desktop validates
        // bytes before installing. Every entry row and its history stay in place.
        version: '009_compact_resource_entries',
        statements: [
            'ALTER TABLE downloadable_entries DROP CONSTRAINT downloadable_entries_resource_metadata',
            'ALTER TABLE downloadable_entries DROP COLUMN detected_format',
            'ALTER TABLE downloadable_entries DROP COLUMN validation_status',
            `ALTER TABLE downloadable_entries ADD CONSTRAINT downloadable_entries_resource_kind_length
                CHECK ((resource_kind IS NULL) = (byte_length IS NULL))`,
        ],
    },
    {
        // Zip names were read as UTF-8 with replacement characters and kept their backslashes,
        // while the desktop decodes them like its zip crate (zip-names.ts). A backslash hid a
        // marker inside its folder, so the wrong file was hashed. Only the settled downloads with
        // such a stored name go back to pending, which makes their listings due. The extraction
        // policies stay unchanged, since a new policy would reopen every download in the catalog.
        version: '010_reopen_zip_names',
        statements: [
            `UPDATE remote_downloadables AS downloadable
             SET status = 'pending'
             FROM mods
             JOIN sources ON sources.id = mods.source_id
             WHERE sources.name = 'modworkshop'
               AND downloadable.source_id = mods.source_id
               AND downloadable.mod_remote_id = mods.remote_id
               AND downloadable.retired_at IS NULL
               AND downloadable.status IN ('complete', 'empty', 'unusable')
               AND EXISTS (
                   SELECT 1 FROM files
                   WHERE files.mod_id = mods.id
                     AND files.remote_id = CASE downloadable.kind
                         WHEN 'file' THEN downloadable.remote_id ELSE -downloadable.remote_id END
                     AND (strpos(files.entry_name, chr(92)) > 0
                         OR strpos(files.entry_name, chr(65533)) > 0)
               )`,
        ],
    },
    {
        // A .pdmod's replacements were ordered with localeCompare, which puts team_health_145
        // before team_health, while the desktop identifies the file that sorts first by bytes.
        // Every settled .pdmod download goes back to pending so its pick is taken again, and the
        // hash it stored before stays as history. Routing matches extractEntries.
        version: '011_reopen_pdmod_picks',
        statements: [
            `UPDATE remote_downloadables AS downloadable
             SET status = 'pending'
             FROM sources
             WHERE sources.id = downloadable.source_id
               AND sources.name = 'modworkshop'
               AND downloadable.retired_at IS NULL
               AND downloadable.status = 'complete'
               AND (lower(downloadable.media_type) = 'pdmod'
                   OR lower(split_part(split_part(downloadable.url, '?', 1), '#', 1)) LIKE '%.pdmod')`,
        ],
    },
]
