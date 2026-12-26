use super::*;
use crate::commands::mods::engine::engine_for_game;
use crate::commands::mods::types::BundleFile;
use std::assert_matches;
use std::fs;
use tempfile::TempDir;

fn record(uid: &str, filename: &str) -> InstalledMod {
    InstalledMod {
        install_id: "first".to_string(),
        uid: uid.to_string(),
        filename: filename.to_string(),
        ..InstalledMod::default()
    }
}

#[test]
fn an_answer_lands_only_on_the_record_it_was_about() {
    let asked = AskedRecord::of(&record("a", "Foo.pak"));
    let mut mods = vec![record("a", "Foo.pak")];
    let outcome = record_content_match(&mut mods, &asked, ContentMatch::None);
    assert_eq!(outcome, NexusContentIdentifyOutcome::NotFound);
    assert!(mods[0].nexus_missed_at.is_some());

    // Replaced by another file under the same uid while the lookup ran.
    let mut mods = vec![record("a", "Bar.pak")];
    let outcome = record_content_match(&mut mods, &asked, ContentMatch::Several(Vec::new()));
    assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);
    assert_eq!(mods[0].nexus_missed_at, None);

    // Identified some other way while the lookup ran.
    let mut mods = vec![InstalledMod {
        remote_id: Some("7".to_string()),
        ..record("a", "Foo.pak")
    }];
    let outcome = record_content_match(&mut mods, &asked, ContentMatch::None);
    assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);
    assert_eq!(mods[0].nexus_missed_at, None);

    // Removed and installed again under the same name while the lookup ran.
    let mut mods = vec![InstalledMod {
        install_id: "second".to_string(),
        ..record("a", "Foo.pak")
    }];
    let outcome = record_content_match(&mut mods, &asked, ContentMatch::None);
    assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);

    // A different file installed over it, which inherits the record's install_id.
    let mut mods = vec![InstalledMod {
        placed_sha256: Some("other".to_string()),
        ..record("a", "Foo.pak")
    }];
    let outcome = record_content_match(&mut mods, &asked, ContentMatch::None);
    assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);

    let outcome = record_content_match(&mut [], &asked, ContentMatch::None);
    assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);
}

#[test]
fn a_match_records_the_exact_upload_and_keeps_the_installation() {
    let asked = AskedRecord::of(&record("a", "Foo.pak"));
    let mut mods = vec![InstalledMod {
        nexus_missed_at: Some("2026-12-15T00:00:00Z".to_string()),
        ..record("a", "Foo.pak")
    }];
    let detail = crate::commands::domain::parse_nexus_detail(serde_json::json!({
        "mod_id": 52, "name": "Foo", "version": "3.0", "author": "Someone", "available": true
    }))
    .unwrap();
    let outcome = record_content_match(
        &mut mods,
        &asked,
        ContentMatch::One {
            mod_id: 52,
            release: Some((900, "2.1".to_string())),
            detail: Box::new(detail),
        },
    );
    assert_eq!(
        outcome,
        NexusContentIdentifyOutcome::Identified {
            name: "Foo".to_string()
        }
    );
    let m = &mods[0];
    assert_eq!((m.uid.as_str(), m.install_id.as_str()), ("a", "first"));
    assert_eq!(m.remote_id.as_deref(), Some("52"));
    assert_eq!(m.file_remote_id.as_deref(), Some("900"));
    assert_eq!(m.file_id, Some(900));
    // The upload's version. The page shows 3.0.
    assert_eq!(m.version, "2.1");
    assert_eq!(m.update_status, UpdateStatus::Known);
    assert_eq!(m.nexus_missed_at, None);
}

fn file(rel: &str, size: u64) -> LocalFile {
    LocalFile {
        key: ContentKey {
            names: vec![last_part(rel).to_string()],
            size,
        },
        rel: rel.to_string(),
        path: PathBuf::from(rel),
    }
}

fn query(files: &[(&str, u64)]) -> ContentQuery {
    ContentQuery::new(files.iter().map(|(rel, size)| file(rel, *size)).collect()).unwrap()
}

fn member(path: &str, size: u64, md5: &str) -> ManifestFile {
    ManifestFile {
        path: path.to_string(),
        size,
        md5: md5.to_string(),
    }
}

fn md5s(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| v.to_string()).collect()
}

fn one(mod_id: u32, file_id: u32) -> Verdict {
    Verdict::One(Upload {
        mod_id,
        file_id,
        exact: true,
    })
}

#[test]
fn files_changed_after_an_install_speak_only_when_nothing_else_does() {
    let q = query(&[
        ("M/settings.json", 900),
        ("M/a.lua", 10),
        ("M/empty.lua", 0),
    ]);
    assert_eq!(q.files, [file("M/a.lua", 10)]);
    let q = query(&[("M/mod.txt", 5)]);
    assert_eq!(q.files, [file("M/mod.txt", 5)]);
}

#[test]
fn candidates_need_most_of_the_searched_files() {
    let hit = |mod_id, file_id| ContentHit { mod_id, file_id };
    let answers = [
        Some(vec![hit(1, 10), hit(2, 20)]),
        Some(vec![hit(1, 10)]),
        Some(vec![hit(1, 10), hit(1, 10), hit(3, 30)]),
    ];
    assert_eq!(candidates(&answers), Some(Uploads::from([(10, 1)])));
    // A search with too many hits says nothing, so the others decide without it.
    assert_eq!(
        candidates(&[None, Some(vec![hit(2, 20)])]),
        Some(Uploads::from([(20, 2)]))
    );
    assert_eq!(candidates(&[None]), None);
    assert_eq!(candidates(&[Some(vec![])]), Some(Uploads::new()));
}

#[test]
fn the_same_name_and_size_is_not_a_match_without_the_same_bytes() {
    let q = query(&[("Foo.pak", 10)]);
    let uploads = Uploads::from([(10, 1)]);
    let manifests = [(10, vec![member("Foo.pak", 10, "AA")])];
    assert_eq!(
        verify(&q, &md5s(&["bb"]), &uploads, &manifests),
        Verdict::None
    );
    assert_eq!(verify(&q, &md5s(&["aa"]), &uploads, &manifests), one(1, 10));
}

#[test]
fn equal_versions_settle_on_the_closest_then_the_newest() {
    let q = query(&[("Foo.pak", 10)]);
    let uploads = Uploads::from([(10, 1), (11, 1), (12, 1)]);
    let pak = member("Foo.pak", 10, "aa");
    let manifests = [
        (10, vec![pak.clone()]),
        (11, vec![pak.clone()]),
        (12, vec![pak, member("Extra.pak", 5, "cc")]),
    ];
    assert_eq!(verify(&q, &md5s(&["aa"]), &uploads, &manifests), one(1, 11));
}

#[test]
fn the_same_files_under_two_mods_are_left_to_the_user() {
    let q = query(&[("Foo/a.lua", 10)]);
    let uploads = Uploads::from([(10, 1), (20, 2)]);
    let same = [
        (10, vec![member("Foo/a.lua", 10, "aa")]),
        (20, vec![member("Foo/a.lua", 10, "aa")]),
    ];
    let both = Verdict::Several(vec![
        Upload {
            mod_id: 1,
            file_id: 10,
            exact: true,
        },
        Upload {
            mod_id: 2,
            file_id: 20,
            exact: true,
        },
    ]);
    assert_eq!(verify(&q, &md5s(&["aa"]), &uploads, &same), both);

    // Only one of them has it in a folder of this name.
    let renamed = [
        (10, vec![member("Bar/a.lua", 10, "aa")]),
        (20, vec![member("mods/Foo/a.lua", 10, "aa")]),
    ];
    assert_eq!(verify(&q, &md5s(&["aa"]), &uploads, &renamed), one(2, 20));
}

#[test]
fn files_shared_between_releases_do_not_tell_the_installed_one() {
    // The installed release is not on Nexus, and only its main file changed.
    let q = query(&[("Foo/main.dll", 30), ("Foo/a.dat", 20), ("Foo/b.dat", 10)]);
    let manifest = vec![
        member("Foo/main.dll", 31, "old"),
        member("Foo/a.dat", 20, "aa"),
        member("Foo/b.dat", 10, "bb"),
    ];
    assert_eq!(
        verify(
            &q,
            &md5s(&["new", "aa", "bb"]),
            &Uploads::from([(10, 1)]),
            &[(10, manifest)]
        ),
        Verdict::One(Upload {
            mod_id: 1,
            file_id: 10,
            exact: false,
        })
    );

    let mut mods = vec![record("a", "Foo.pak")];
    let asked = AskedRecord::of(&mods[0]);
    let detail = crate::commands::domain::parse_nexus_detail(serde_json::json!({
        "mod_id": 1, "name": "Foo", "version": "3.0", "author": "Someone", "available": true
    }))
    .unwrap();
    record_content_match(
        &mut mods,
        &asked,
        ContentMatch::One {
            mod_id: 1,
            release: None,
            detail: Box::new(detail),
        },
    );
    let m = &mods[0];
    assert_eq!(m.remote_id.as_deref(), Some("1"));
    assert_eq!((m.file_id, m.file_remote_id.as_deref()), (None, None));
    assert_eq!(
        (m.version.as_str(), m.update_status),
        ("", UpdateStatus::Unknown)
    );
}

#[test]
fn a_modpack_does_not_compete_with_the_mod_it_includes() {
    let q = query(&[("Foo/a.lua", 10)]);
    let uploads = Uploads::from([(10, 1), (20, 2)]);
    let a = member("Foo/a.lua", 10, "aa");
    let others = |n: u64| (0..n).map(|i| member(&format!("Other/{i}.lua"), i + 1, "cc"));
    let pack: Vec<_> = std::iter::once(a.clone()).chain(others(5)).collect();
    let manifests = [
        // Notes and settings do not make an upload a pack.
        (
            10,
            vec![
                a.clone(),
                member("readme.txt", 5, "dd"),
                member("Foo/config.json", 5, "ee"),
            ],
        ),
        (20, pack.clone()),
    ];
    assert_eq!(verify(&q, &md5s(&["aa"]), &uploads, &manifests), one(1, 10));

    // Two packs are no better than each other, and a pack alone still matches.
    let packs = [(10, pack.clone()), (20, pack.clone())];
    assert_matches!(
        verify(&q, &md5s(&["aa"]), &uploads, &packs),
        Verdict::Several(_)
    );
    assert_eq!(
        verify(&q, &md5s(&["aa"]), &uploads, &packs[1..]),
        one(2, 20)
    );
}

#[test]
fn a_library_shared_with_another_mod_does_not_name_the_folder() {
    let q = query(&[
        ("M/lib1.lua", 90),
        ("M/lib2.lua", 80),
        ("M/own1.lua", 7),
        ("M/own2.lua", 6),
        ("M/own3.lua", 5),
    ]);
    let uploads = Uploads::from([(10, 1)]);
    let manifests = [(
        10,
        vec![
            member("X/lib1.lua", 90, "aa"),
            member("X/lib2.lua", 80, "bb"),
        ],
    )];
    assert_eq!(
        verify(&q, &md5s(&["aa", "bb", "cc"]), &uploads, &manifests),
        Verdict::None
    );
}

fn put(root: &TempDir, rel: &str, bytes: &[u8]) {
    let path = root.path().join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn found(root: &TempDir, game: &str, m: &InstalledMod) -> Option<Vec<LocalFile>> {
    let cfg = engine_for_game(game).unwrap();
    let target = cfg.target_for(m.location.as_deref());
    content_query(root.path().to_str().unwrap(), &[], target, m)
        .unwrap()
        .map(|q| q.files)
}

#[test]
fn a_pak_is_looked_up_with_its_companions_under_every_name_it_may_have_had() {
    let root = TempDir::new().unwrap();
    let dir = "PAYDAY3/Content/Paks/~mods/disabled";
    put(&root, &format!("{dir}/003_Foo.pak.disabled"), b"123");
    put(&root, &format!("{dir}/003_Foo.ucas.disabled"), b"12345");
    let files = found(
        &root,
        "pd3",
        &InstalledMod {
            enabled: false,
            archive_member: Some("inner/Original.pak".to_string()),
            ..record("a", "003_Foo.pak")
        },
    )
    .unwrap();
    let keys: Vec<_> = files.into_iter().map(|f| f.key).collect();
    let names = |ext: &str| {
        ["Foo", "003_Foo", "Original"]
            .map(|stem| format!("{stem}.{ext}"))
            .to_vec()
    };
    assert_eq!(
        keys,
        [
            ContentKey {
                names: names("ucas"),
                size: 5
            },
            ContentKey {
                names: names("pak"),
                size: 3
            },
        ]
    );
}

#[test]
fn a_folder_mod_is_looked_up_by_the_files_inside_it() {
    let root = TempDir::new().unwrap();
    put(&root, "mods/Foo/mod.txt", b"{}");
    put(&root, "mods/Foo/lua/main.lua", b"1234");
    let files = found(&root, "pd2", &record("a", "Foo")).unwrap();
    let rels: Vec<_> = files.iter().map(|f| f.rel.as_str()).collect();
    assert_eq!(rels, ["Foo/lua/main.lua"]);
}

#[test]
fn a_bundle_is_looked_up_by_the_files_it_placed() {
    let root = TempDir::new().unwrap();
    put(&root, "archive/pc/mod/Foo.archive", b"1234");
    let m = InstalledMod {
        enabled: true,
        bundle: Some(vec![BundleFile {
            path: "archive/pc/mod/Foo.archive".to_string(),
            size: 4,
            sha256: String::new(),
        }]),
        ..record("a", "Foo")
    };
    let files = found(&root, "cp2077", &m).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].rel, "archive/pc/mod/Foo.archive");
}

#[test]
fn a_mod_without_files_of_its_own_is_not_looked_up() {
    let root = TempDir::new().unwrap();
    assert_eq!(found(&root, "pd2", &record("a", "Gone")), None);

    put(&root, "mods/Foo/main.lua", b"1234");
    let identified = InstalledMod {
        remote_id: Some("7".to_string()),
        ..record("a", "Foo")
    };
    assert_eq!(found(&root, "pd2", &identified), None);
    // A folder of the same name in mods belongs to some other mod.
    let pack = InstalledMod {
        location: Some("host:14924:assets".to_string()),
        ..record("a", "Foo")
    };
    assert_eq!(found(&root, "pd2", &pack), None);
}
