use super::*;

fn setup_db() -> rusqlite::Connection {
    populate_db(rusqlite::Connection::open_in_memory().unwrap())
}

fn populate_db(conn: rusqlite::Connection) -> rusqlite::Connection {
    conn.execute_batch("
        CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE sources (id INTEGER PRIMARY KEY, game_id INTEGER);
        CREATE TABLE mods (id INTEGER PRIMARY KEY, source_id INTEGER, remote_id INTEGER, name TEXT);
        CREATE TABLE files (id INTEGER PRIMARY KEY, mod_id INTEGER, remote_id INTEGER, sha256 TEXT, version TEXT, entry_name TEXT NOT NULL DEFAULT '');

        INSERT INTO games VALUES (1, 'PAYDAY 3');
        INSERT INTO games VALUES (2, 'PAYDAY 2');
        INSERT INTO sources VALUES (1, 1);
        INSERT INTO sources VALUES (2, 2);
        INSERT INTO mods VALUES (1, 1, 100, 'CSA-39 Assault Rifle');
        INSERT INTO mods VALUES (2, 1, 200, 'Dark Matter Skins');
        INSERT INTO mods VALUES (3, 2, 300, 'Better Crosshair Customizer (+customfov)');
        INSERT INTO files VALUES (1, 1, 500, 'aabbcc', '1.0.0', 'csa39.pak');
        INSERT INTO files VALUES (2, 2, 600, 'ddeeff', '2.0.0', 'DarkMatterSkins/zDarkMatter_AG-9.pak');
        INSERT INTO files VALUES (3, 3, 700, 'ff1122', '1.5.0', '');
        INSERT INTO files VALUES (4, 2, 600, '112233', '2.0.0', 'DarkMatterSkins/zDarkMatter_Bison.pak');
        INSERT INTO files VALUES (5, 2, 600, '445566', '2.0.0', '');
    ").unwrap();
    conn
}

// ── query_sha256 ──────────────────────────────────────────────────────────

#[test]
fn sha256_known_hash_returns_match() {
    let conn = setup_db();
    let result = query_sha256(&conn, "aabbcc", "PAYDAY 3").unwrap();
    assert_eq!(result.mod_remote_id, 100);
    assert_eq!(result.mod_name, "CSA-39 Assault Rifle");
    assert_eq!(result.file_remote_id, 500);
    assert_eq!(result.version, "1.0.0");
}

#[test]
fn sha256_unknown_hash_returns_none() {
    let conn = setup_db();
    assert!(query_sha256(&conn, "000000", "PAYDAY 3").is_none());
}

#[test]
fn sha256_wrong_game_returns_none() {
    let conn = setup_db();
    // "aabbcc" is a PD3 file, so it must not match when querying PD2.
    assert!(query_sha256(&conn, "aabbcc", "PAYDAY 2").is_none());
}

#[test]
fn sha256_pd2_hash_returns_pd2_match() {
    let conn = setup_db();
    let result = query_sha256(&conn, "ff1122", "PAYDAY 2").unwrap();
    assert_eq!(result.mod_remote_id, 300);
}

// ── query_by_name ─────────────────────────────────────────────────────────

#[test]
fn by_name_exact_unique_match_returns_id() {
    let index = IdentificationIndex::from_connection(setup_db());
    assert_eq!(
        index.query_by_name("CSA-39 Assault Rifle", "PAYDAY 3"),
        Some(100)
    );
}

#[test]
fn by_name_partial_unique_match_returns_id() {
    let index = IdentificationIndex::from_connection(setup_db());
    assert_eq!(index.query_by_name("CSA-39", "PAYDAY 3"), Some(100));
}

#[test]
fn by_name_no_match_returns_none() {
    let index = IdentificationIndex::from_connection(setup_db());
    assert!(index.query_by_name("nonexistent mod", "PAYDAY 3").is_none());
}

#[test]
fn by_name_ambiguous_two_matches_returns_none() {
    let index = IdentificationIndex::from_connection(setup_db());
    // Both PD3 mod names contain "a", so the match is ambiguous within PAYDAY 3.
    assert!(index.query_by_name("a", "PAYDAY 3").is_none());
}

#[test]
fn by_name_wrong_game_returns_none() {
    let index = IdentificationIndex::from_connection(setup_db());
    // "Better Crosshair" exists only in PD2, so it must not match when querying PD3.
    assert!(
        index
            .query_by_name("Better Crosshair", "PAYDAY 3")
            .is_none()
    );
}

#[test]
fn by_name_pd2_mod_matches_in_pd2() {
    let index = IdentificationIndex::from_connection(setup_db());
    assert_eq!(
        index.query_by_name("Better Crosshair", "PAYDAY 2"),
        Some(300)
    );
}

#[test]
fn by_name_unique_match_with_multiple_files_returns_id() {
    let index = IdentificationIndex::from_connection(setup_db());
    // "Dark Matter Skins" (remote 200) has three file rows. The files join must not turn a
    // single multi-file mod into a false ambiguity: DISTINCT collapses it back to one match.
    assert_eq!(index.query_by_name("Dark Matter", "PAYDAY 3"), Some(200));
}

#[test]
fn by_name_escapes_like_wildcards() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("
        CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE sources (id INTEGER PRIMARY KEY, game_id INTEGER);
        CREATE TABLE mods (id INTEGER PRIMARY KEY, source_id INTEGER, remote_id INTEGER, name TEXT);
        CREATE TABLE files (id INTEGER PRIMARY KEY, mod_id INTEGER, remote_id INTEGER, sha256 TEXT, version TEXT, entry_name TEXT NOT NULL DEFAULT '');
        INSERT INTO games VALUES (2, 'PAYDAY 2');
        INSERT INTO sources VALUES (2, 2);
        INSERT INTO mods VALUES (1, 2, 111, 'Ammo_Pickup');
        INSERT INTO mods VALUES (2, 2, 222, 'AmmoXPickup');
        INSERT INTO mods VALUES (3, 2, 333, '50% Off');
        INSERT INTO mods VALUES (4, 2, 444, '5000 Off Deluxe');
        INSERT INTO files VALUES (1, 1, 501, 'h1', '1.0', '');
        INSERT INTO files VALUES (2, 2, 502, 'h2', '1.0', '');
        INSERT INTO files VALUES (3, 3, 503, 'h3', '1.0', '');
        INSERT INTO files VALUES (4, 4, 504, 'h4', '1.0', '');
    ").unwrap();
    let index = IdentificationIndex::from_connection(conn);
    // A name carrying a LIKE metacharacter must match literally, not as a wildcard: without
    // escaping, "Ammo_Pickup" also matches "AmmoXPickup" (the _ standing in for any char) and
    // "50% Off" also matches "5000 Off Deluxe", so a real unique mod would read as ambiguous
    // and resolve to nothing.
    assert_eq!(index.query_by_name("Ammo_Pickup", "PAYDAY 2"), Some(111));
    assert_eq!(index.query_by_name("50% Off", "PAYDAY 2"), Some(333));
}

fn word_boundary_db() -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("
        CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE sources (id INTEGER PRIMARY KEY, game_id INTEGER);
        CREATE TABLE mods (id INTEGER PRIMARY KEY, source_id INTEGER, remote_id INTEGER, name TEXT);
        CREATE TABLE files (id INTEGER PRIMARY KEY, mod_id INTEGER, remote_id INTEGER, sha256 TEXT, version TEXT, entry_name TEXT NOT NULL DEFAULT '');
        INSERT INTO games VALUES (2, 'PAYDAY 2');
        INSERT INTO sources VALUES (2, 2);
        INSERT INTO mods VALUES (1, 2, 18504, 'Blue Bodybag Contour');
        INSERT INTO mods VALUES (2, 2, 38390, 'Useful Bots: Future Edition');
        INSERT INTO mods VALUES (3, 2, 39694, 'Show Ammo Pickup Amount in HUD');
        INSERT INTO files VALUES (1, 1, 501, 'h1', '1.0', '');
        INSERT INTO files VALUES (2, 2, 502, 'h2', '1.0', '');
        INSERT INTO files VALUES (3, 3, 503, 'h3', '1.0', '');
    ").unwrap();
    conn
}

#[test]
fn by_name_rejects_a_match_that_starts_inside_a_word() {
    let index = IdentificationIndex::from_connection(word_boundary_db());
    // The real case: a folder named "Bag Contour" (TdlQ's mod, not on ModWorkshop) is the
    // tail of "Blue Bodybag Contour", so LIKE alone hands it a stranger's identity.
    assert_eq!(index.query_by_name("Bag Contour", "PAYDAY 2"), None);
}

#[test]
fn by_name_keeps_partial_matches_that_fall_on_word_boundaries() {
    let index = IdentificationIndex::from_connection(word_boundary_db());
    // Both are real: authors publish under a longer title than the folder they ship.
    assert_eq!(index.query_by_name("Useful Bots", "PAYDAY 2"), Some(38390));
    assert_eq!(
        index.query_by_name("Ammo Pickup Amount in HUD", "PAYDAY 2"),
        Some(39694)
    );
}

#[test]
fn a_name_miss_applies_to_the_exact_name_and_game() {
    let dir = tempfile::tempdir().unwrap();
    let shard = dir.path().join("pd2.db");
    let legacy = dir.path().join("mod-index.db");
    drop(populate_db(rusqlite::Connection::open(&shard).unwrap()));
    let index = open_identification_index_at(&shard, &legacy).unwrap();
    NAME_QUERY_COUNT.set(0);

    assert_eq!(index.query_by_name("Better Crosshair", "PAYDAY 3"), None);
    assert_eq!(index.query_by_name("BETTER CROSSHAIR", "PAYDAY 3"), None);
    assert_eq!(
        index.query_by_name("Better Crosshair", "PAYDAY 2"),
        Some(300)
    );
    assert_eq!(NAME_QUERY_COUNT.get(), 3);
}

#[test]
fn a_changed_snapshot_sha_retries_a_name_miss_with_the_same_file_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let shard = dir.path().join("pd2.db");
    let legacy = dir.path().join("mod-index.db");
    let cache_path = shard.with_extension("json");
    drop(populate_db(rusqlite::Connection::open(&shard).unwrap()));
    std::fs::write(&cache_path, r#"{"sha256":"first"}"#).unwrap();
    NAME_QUERY_COUNT.set(0);

    let index = open_identification_index_at(&shard, &legacy).unwrap();
    assert_eq!(index.query_by_name("Unlisted Mod", "PAYDAY 2"), None);
    assert_eq!(NAME_QUERY_COUNT.get(), 1);
    drop(index);

    std::fs::write(cache_path, r#"{"sha256":"second"}"#).unwrap();
    let index = open_identification_index_at(&shard, &legacy).unwrap();
    assert_eq!(index.query_by_name("Unlisted Mod", "PAYDAY 2"), None);
    assert_eq!(NAME_QUERY_COUNT.get(), 2);
}

#[test]
fn a_database_read_failure_does_not_become_a_name_miss() {
    let dir = tempfile::tempdir().unwrap();
    let shard = dir.path().join("pd2.db");
    let legacy = dir.path().join("mod-index.db");
    let writer = populate_db(rusqlite::Connection::open(&shard).unwrap());
    let index = open_identification_index_at(&shard, &legacy).unwrap();
    index.conn.busy_timeout(std::time::Duration::ZERO).unwrap();

    writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert_eq!(index.query_by_name("Better Crosshair", "PAYDAY 2"), None);
    writer.execute_batch("ROLLBACK").unwrap();

    assert_eq!(
        index.query_by_name("Better Crosshair", "PAYDAY 2"),
        Some(300)
    );
}

// ── query_mod_files ───────────────────────────────────────────────────────

#[test]
fn mod_files_returns_named_entries_in_id_order() {
    let conn = setup_db();
    let result = query_mod_files(&conn, 200, "PAYDAY 3");
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].file_remote_id, 600);
    assert_eq!(result[0].entry_name, "DarkMatterSkins/zDarkMatter_AG-9.pak");
    assert_eq!(
        result[1].entry_name,
        "DarkMatterSkins/zDarkMatter_Bison.pak"
    );
}

#[test]
fn mod_files_excludes_rows_without_entry_name() {
    let conn = setup_db();
    // mod 300's only row predates the entry_name column (empty)
    assert!(query_mod_files(&conn, 300, "PAYDAY 2").is_empty());
}

#[test]
fn mod_files_wrong_game_returns_empty() {
    let conn = setup_db();
    assert!(query_mod_files(&conn, 200, "PAYDAY 2").is_empty());
}

#[test]
fn mod_files_unknown_mod_returns_empty() {
    let conn = setup_db();
    assert!(query_mod_files(&conn, 999, "PAYDAY 3").is_empty());
}

#[test]
fn mod_files_old_schema_without_column_returns_empty() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("
        CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE sources (id INTEGER PRIMARY KEY, game_id INTEGER);
        CREATE TABLE mods (id INTEGER PRIMARY KEY, source_id INTEGER, remote_id INTEGER, name TEXT);
        CREATE TABLE files (id INTEGER PRIMARY KEY, mod_id INTEGER, remote_id INTEGER, sha256 TEXT, version TEXT);
        INSERT INTO games VALUES (1, 'PAYDAY 3');
        INSERT INTO sources VALUES (1, 1);
        INSERT INTO mods VALUES (1, 1, 100, 'CSA-39 Assault Rifle');
        INSERT INTO files VALUES (1, 1, 500, 'aabbcc', '1.0.0');
    ").unwrap();
    assert!(query_mod_files(&conn, 100, "PAYDAY 3").is_empty());
}

// ── query_mod_by_id ────────────────────────────────────────────────────────

#[test]
fn mod_by_id_returns_name_and_current_file() {
    let conn = setup_db();
    let m = query_mod_by_id(&conn, 100, "PAYDAY 3").unwrap();
    assert_eq!(m.mod_remote_id, 100);
    assert_eq!(m.mod_name, "CSA-39 Assault Rifle");
    assert_eq!(m.file_remote_id, 500);
    assert_eq!(m.version, "1.0.0");
}

#[test]
fn mod_by_id_is_scoped_by_game() {
    let conn = setup_db();
    // remote_id 100 is a PD3 mod, so it must miss under PD2.
    assert!(query_mod_by_id(&conn, 100, "PAYDAY 2").is_none());
    assert_eq!(
        query_mod_by_id(&conn, 300, "PAYDAY 2")
            .unwrap()
            .mod_remote_id,
        300
    );
}

#[test]
fn mod_by_id_unknown_returns_none() {
    let conn = setup_db();
    assert!(query_mod_by_id(&conn, 999, "PAYDAY 3").is_none());
}

#[test]
fn mod_by_id_picks_newest_file() {
    // The index is append-only: an updated mod keeps old file rows. The newest (highest
    // file id) must win, so update detection compares against the current version.
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "
        CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE sources (id INTEGER PRIMARY KEY, game_id INTEGER);
        CREATE TABLE mods (id INTEGER PRIMARY KEY, source_id INTEGER, remote_id INTEGER, name TEXT);
        CREATE TABLE files (id INTEGER PRIMARY KEY, mod_id INTEGER, remote_id INTEGER, sha256 TEXT, version TEXT, entry_name TEXT NOT NULL DEFAULT '');
        INSERT INTO games VALUES (2, 'PAYDAY 2');
        INSERT INTO sources VALUES (2, 2);
        INSERT INTO mods VALUES (1, 2, 39694, 'Ammo Pickup Amount in HUD');
        INSERT INTO files VALUES (1, 1, 800, 'old', '1.0.0', 'm/mod.txt');
        INSERT INTO files VALUES (2, 1, 900, 'new', '1.1.0', 'm/mod.txt');
    ",
    )
    .unwrap();
    let m = query_mod_by_id(&conn, 39694, "PAYDAY 2").unwrap();
    assert_eq!(m.file_remote_id, 900);
    assert_eq!(m.version, "1.1.0");
}

#[test]
fn a_hash_shared_by_two_mods_names_neither() {
    // Unreal containers built by the same packager ship an identical, contentless pak.
    // Answering with whichever row came first hands one mod another mod's name.
    let conn = setup_db();
    conn.execute_batch(
        "INSERT INTO files VALUES (6, 1, 501, 'iostorestub', '1.0.0', 'a_P.pak');
         INSERT INTO files VALUES (7, 2, 601, 'iostorestub', '2.0.0', 'b_P.pak');",
    )
    .unwrap();
    assert!(query_sha256(&conn, "iostorestub", "PAYDAY 3").is_none());
}

#[test]
fn several_files_of_one_mod_resolve_to_the_newest() {
    // One mod publishing the same bytes under two downloads is not an ambiguity.
    let conn = setup_db();
    conn.execute_batch(
        "INSERT INTO files VALUES (6, 1, 501, 'sharedbymod', '1.0.0', 'old.pak');
         INSERT INTO files VALUES (7, 1, 502, 'sharedbymod', '2.0.0', 'new.pak');",
    )
    .unwrap();
    let hit = query_sha256(&conn, "sharedbymod", "PAYDAY 3").expect("one mod is not ambiguous");
    assert_eq!(hit.mod_remote_id, 100);
    assert_eq!(hit.file_remote_id, 502);
    assert_eq!(hit.version, "2.0.0");
}

// ── query_file ─────────────────────────────────────────────────────────────

#[test]
fn a_file_id_resolves_to_its_mod_in_this_game_only() {
    let conn = setup_db();
    let hit = query_file(&conn, 600, "PAYDAY 3").unwrap();
    assert_eq!(hit.mod_remote_id, 200);
    assert_eq!(hit.mod_name, "Dark Matter Skins");
    assert_eq!(hit.version, "2.0.0");
    assert!(query_file(&conn, 700, "PAYDAY 3").is_none());
    assert!(query_file(&conn, 12345, "PAYDAY 3").is_none());
}

// ── companion_hashes_for_files ─────────────────────────────────────────────

#[test]
fn companion_hashes_come_from_the_named_files_in_this_game_only() {
    let conn = setup_db();
    conn.execute_batch(
        "INSERT INTO files VALUES (10, 1, 900, 'ucas-a', '1.0', 'Mod/Skin_P.ucas');
         INSERT INTO files VALUES (11, 1, 900, 'utoc-a', '1.0', 'Mod/Skin_P.UTOC');
         INSERT INTO files VALUES (12, 1, 900, 'pak-a', '1.0', 'Mod/Skin_P.pak');
         INSERT INTO files VALUES (13, 1, 901, 'ucas-b', '2.0', 'Skin_P.ucas');
         INSERT INTO files VALUES (14, 3, 900, 'ucas-pd2', '1.0', 'Other.ucas');",
    )
    .unwrap();

    let hashes = companion_hashes_for_files(&conn, &[900], "PAYDAY 3", &["ucas", "utoc"]).unwrap();

    assert_eq!(
        hashes,
        HashSet::from(["ucas-a".to_string(), "utoc-a".to_string()])
    );
    assert!(
        companion_hashes_for_files(&conn, &[42], "PAYDAY 3", &["ucas"])
            .unwrap()
            .is_empty()
    );
}
#[test]
fn the_first_index_check_runs() {
    let check = IndexCheck::default();

    assert!(check.is_due(Instant::now(), false, &[], true));
}

#[test]
fn an_unchanged_path_waits_thirty_minutes_from_index_check_completion() {
    let completed_at = Instant::now();
    let games = ["pd2", "pd3"];
    let check = IndexCheck {
        last_completed: Some((completed_at, vec!["pd3", "pd2"])),
    };

    assert!(!check.is_due(
        completed_at + Duration::from_secs(1799),
        false,
        &games,
        true
    ));
    assert!(check.is_due(
        completed_at + Duration::from_secs(1800),
        false,
        &games,
        true
    ));
}

#[test]
fn a_changed_game_path_checks_the_index_immediately() {
    let completed_at = Instant::now();
    let games = ["pd2"];
    let check = IndexCheck {
        last_completed: Some((completed_at, games.to_vec())),
    };

    assert!(check.is_due(completed_at, true, &games, true));
}

#[test]
fn a_deleted_game_index_needs_an_immediate_check() {
    let completed_at = Instant::now();
    let games = ["pd2"];
    let check = IndexCheck {
        last_completed: Some((completed_at, games.to_vec())),
    };

    assert!(check.is_due(completed_at, false, &games, false));
}

#[test]
fn a_game_that_becomes_eligible_needs_an_immediate_check() {
    let completed_at = Instant::now();
    let mut check = IndexCheck {
        last_completed: Some((completed_at, vec![])),
    };
    let games = ["pd2"];

    assert!(!check.is_due(completed_at, false, &[], true));
    assert!(check.is_due(completed_at, false, &games, true));
    check.last_completed = Some((completed_at, games.to_vec()));
    assert!(check.is_due(completed_at, false, &[], true));
}

#[test]
fn a_rejected_match_that_starts_with_a_multibyte_letter_is_stepped_over() {
    assert!(!matches_at_word_boundary("маска", "Супермаска"));
    assert!(!matches_at_word_boundary("模组", "大模组包"));
    assert!(matches_at_word_boundary("маска", "Супермаска и маска"));
}
