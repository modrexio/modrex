use super::engine::{ModMetadata, ModUnit, ScanTarget};
use super::*;
use crate::commands::mod_index::{
    IdentificationIndex, NAME_QUERY_COUNT, open_identification_index_at,
};
use crate::commands::mods::identity::IdentityConfidence;
use std::assert_matches;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::{NamedTempFile, TempDir};

pub(super) fn make_zip(entries: &[(&str, &[u8])]) -> NamedTempFile {
    let f = NamedTempFile::new().unwrap();
    let mut zip = ::zip::ZipWriter::new(File::create(f.path()).unwrap());
    let opts = ::zip::write::SimpleFileOptions::default();
    for (name, data) in entries {
        zip.start_file(*name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
    f
}

fn stream_archive(format: zip::ArchiveFormat, members: &[(&str, &[u8])]) -> NamedTempFile {
    use std::io::Cursor;
    let file = NamedTempFile::new().unwrap();
    match format {
        zip::ArchiveFormat::SevenZip => {
            use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};
            let mut writer = ArchiveWriter::create(file.path()).unwrap();
            let entries = members
                .iter()
                .map(|(name, _)| {
                    let mut entry = ArchiveEntry::new();
                    entry.name = (*name).to_string();
                    entry.has_stream = true;
                    entry
                })
                .collect();
            let readers = members
                .iter()
                .map(|(_, bytes)| SourceReader::new(Cursor::new(*bytes)))
                .collect();
            writer.push_archive_entries(entries, readers).unwrap();
            writer.finish().unwrap();
        }
        zip::ArchiveFormat::TarGz | zip::ArchiveFormat::TarXz => {
            let mut builder = tar::Builder::new(Vec::new());
            for (name, bytes) in members {
                let mut header = tar::Header::new_gnu();
                header.set_size(bytes.len() as u64);
                header.set_mode(0o644);
                builder.append_data(&mut header, name, *bytes).unwrap();
            }
            let tar = builder.into_inner().unwrap();
            let output = File::create(file.path()).unwrap();
            if format == zip::ArchiveFormat::TarGz {
                let mut output = flate2::write::GzEncoder::new(output, flate2::Compression::fast());
                output.write_all(&tar).unwrap();
                output.finish().unwrap();
            } else {
                let mut output = xz2::write::XzEncoder::new(output, 1);
                output.write_all(&tar).unwrap();
                output.finish().unwrap();
            }
        }
        _ => unreachable!("the fixture uses a compressed stream"),
    }
    file
}

async fn archive_picker_install(
    game: &TempDir,
    cfg: &ModEngineConfig,
    entry: staging_tokens::StagedEntry,
    staged: PathBuf,
    plan: cleanup::CleanupPlan,
) -> serde_json::Value {
    let target = cfg.primary();
    let game_path = game.path().to_str().unwrap();
    let state_path = get_state_path(game_path, cfg);
    let (stem, filename) = entry_names(&entry.display_name);
    let hash = staged_content_sha256(target, &staged).await.unwrap();
    let install_name = decisions::install_filename_for_zip_entry(cfg, &stem, &filename);
    let record = InstalledMod {
        name: stem.clone(),
        filename: install_name.clone(),
        sha256: Some(hash),
        archive_member: Some(entry.display_name.clone()),
        ..decisions::archive_entry_identity(
            target,
            42,
            7,
            &entry.display_name,
            &stem,
            &install_name,
        )
    };
    let result = install_mod_from_path(
        game_path,
        &state_path,
        record,
        &staged,
        Some("picked".into()),
        cfg,
        target,
    );
    cleanup::run_sync(&plan);
    result.unwrap();
    let state = read_state(&state_path).unwrap();
    let installed = state.mods.last().unwrap();
    assert!(Uuid::parse_str(&installed.install_id).is_ok());
    assert!(chrono::DateTime::parse_from_rfc3339(&installed.installed_at).is_ok());
    assert_eq!(installed.uid, format!("7_{stem}"));
    assert_eq!(installed.remote_id.as_deref(), Some("42"));
    assert_eq!(installed.file_id, Some(7));
    assert_eq!(installed.folder_id.as_deref(), Some("picked"));
    assert_eq!(
        installed.archive_member.as_deref(),
        Some(entry.display_name.as_str())
    );
    let mut record = serde_json::to_value(installed).unwrap();
    let fields = record.as_object_mut().unwrap();
    fields.remove("installedAt");
    fields.remove("installId");
    record
}

fn archive_picker_game(cfg: &ModEngineConfig) -> TempDir {
    let game = TempDir::new().unwrap();
    let state_path = get_state_path(game.path().to_str().unwrap(), cfg);
    fs::create_dir_all(state_path.parent().unwrap()).unwrap();
    save_state(
        &state_path,
        &ModsState {
            mods: Vec::new(),
            folders: vec![ModFolder {
                id: "picked".into(),
                disk_name: "Chosen".into(),
                display_name: "Chosen".into(),
                priority: 1,
                parent_id: None,
            }],
        },
    )
    .unwrap();
    game
}

fn archive_picker_register(
    archive: &Path,
    entries: Vec<staging_tokens::StagedEntry>,
) -> (StagingRegistry, String, NamedTempFile) {
    let staged = NamedTempFile::new().unwrap();
    fs::copy(archive, staged.path()).unwrap();
    let registry = StagingRegistry::new();
    let handle = registry
        .register(
            staging_tokens::StagedArchiveKind::MultiEntry,
            staged.path(),
            cleanup::CleanupPlan::RemoveOwnedFile(staged.path().to_path_buf()),
            entries,
        )
        .unwrap();
    (registry, handle, staged)
}

fn archive_picker_selection(indices: &[u32]) -> Vec<PrepareArchiveEntry> {
    indices
        .iter()
        .map(|&index| PrepareArchiveEntry {
            entry_id: staging_tokens::ArchiveEntryId(index),
            location_tag: None,
        })
        .collect()
}

async fn archive_picker_run(
    archive: &Path,
    cfg: &ModEngineConfig,
    entries: Vec<staging_tokens::StagedEntry>,
    prepared: bool,
) -> (TempDir, Vec<serde_json::Value>) {
    let indices: Vec<_> = (0..entries.len() as u32).collect();
    let (registry, handle, _staged) = archive_picker_register(archive, entries);
    if prepared {
        prepare_staged_archive(
            &registry,
            &handle,
            &archive_picker_selection(&indices),
            cfg,
            false,
        )
        .unwrap();
        assert!(registry.prepared_cache(&handle).is_some());
    }
    let game = archive_picker_game(cfg);
    let mut records = Vec::new();
    for index in indices {
        let (entry, staged, plan) = stage_registered_entry(
            &registry,
            &handle,
            staging_tokens::StagedArchiveKind::MultiEntry,
            staging_tokens::ArchiveEntryId(index),
            cfg,
            cfg.primary(),
            false,
        )
        .unwrap();
        records.push(archive_picker_install(&game, cfg, entry, staged, plan).await);
    }
    cleanup::run(&registry.finalize(&handle).unwrap()).await;
    (game, records)
}

fn archive_picker_archives(members: &[(&str, &[u8])]) -> Vec<NamedTempFile> {
    [
        zip::ArchiveFormat::SevenZip,
        zip::ArchiveFormat::TarGz,
        zip::ArchiveFormat::TarXz,
    ]
    .into_iter()
    .map(|format| stream_archive(format, members))
    .collect()
}

#[tokio::test]
async fn archive_picker_installs_streamed_paks_and_sidecars_into_the_selected_folder() {
    for archive in archive_picker_archives(&[
        ("variants/Alpha.pak", b"alpha"),
        ("variants/Alpha.UCAS", b"alpha bulk"),
        ("unselected/Beta.utoc", b"wrong toc"),
        ("variants/Beta.pak", b"beta"),
        ("variants/Beta.utoc", b"beta toc"),
        ("variants/notes.txt", b"unselected"),
    ]) {
        for game_id in ["pd3", "cb"] {
            let cfg = engine_for_game(game_id).unwrap();
            let entries: Vec<_> = ["variants/Alpha.pak", "variants/Beta.pak"]
                .iter()
                .map(|name| zip::staged_entry_for_test(archive.path(), name))
                .collect();
            let (legacy, legacy_records) =
                archive_picker_run(archive.path(), cfg, entries.clone(), false).await;
            let (prepared, prepared_records) =
                archive_picker_run(archive.path(), cfg, entries, true).await;
            assert_eq!(legacy_records, prepared_records);
            for game in [legacy, prepared] {
                let base =
                    engine::mods_dir(game.path().to_str().unwrap(), cfg.primary()).join("Chosen");
                for (stem, pak, extension, sidecar, priority) in [
                    (
                        "Alpha",
                        b"alpha".as_slice(),
                        "ucas",
                        b"alpha bulk".as_slice(),
                        1,
                    ),
                    (
                        "Beta",
                        b"beta".as_slice(),
                        "utoc",
                        b"beta toc".as_slice(),
                        2,
                    ),
                ] {
                    let installed = if game_id == "cb" {
                        base.join(stem)
                            .join(format!("Content/Paks/WindowsNoEditor/{stem}.pak"))
                    } else {
                        base.join(format!("{priority:03}_{stem}.pak"))
                    };
                    assert_eq!(fs::read(&installed).unwrap(), pak);
                    assert_eq!(
                        fs::read(installed.with_extension(extension)).unwrap(),
                        sidecar
                    );
                    assert_eq!(
                        fs::read_dir(installed.parent().unwrap()).unwrap().count(),
                        if game_id == "cb" { 2 } else { 4 }
                    );
                    let record = &prepared_records[priority - 1];
                    assert_eq!(record["sha256"], compute_sha256(&installed).await.unwrap());
                    assert_eq!(record["priority"], priority);
                }
            }
        }
    }
}

#[tokio::test]
async fn archive_picker_installs_each_streamed_directory_with_its_own_subtree() {
    for archive in archive_picker_archives(&[
        ("Pack/Alpha/mod.txt", b"alpha marker"),
        ("Pack/Alpha/hooks/start.lua", b"alpha hook"),
        ("Pack/Beta/mod.txt", b"beta marker"),
        ("Pack/Beta/hooks/start.lua", b"beta hook"),
        ("Pack/BetaExtra/README.txt", b"unselected"),
    ]) {
        let cfg = engine_for_game("pd2").unwrap();
        let entries = ["Alpha", "Beta"]
            .into_iter()
            .map(|stem| {
                let prefix = format!("Pack/{stem}");
                staging_tokens::StagedEntry {
                    display_name: prefix.clone(),
                    source: staging_tokens::StagedEntrySource::Directory { prefix },
                }
            })
            .collect::<Vec<_>>();
        let (legacy, legacy_records) =
            archive_picker_run(archive.path(), cfg, entries.clone(), false).await;
        let (prepared, prepared_records) =
            archive_picker_run(archive.path(), cfg, entries, true).await;
        assert_eq!(legacy_records, prepared_records);
        for game in [legacy, prepared] {
            let base =
                engine::mods_dir(game.path().to_str().unwrap(), cfg.primary()).join("Chosen");
            for (index, (stem, marker, hook)) in [
                (
                    "Alpha",
                    b"alpha marker".as_slice(),
                    b"alpha hook".as_slice(),
                ),
                ("Beta", b"beta marker".as_slice(), b"beta hook".as_slice()),
            ]
            .into_iter()
            .enumerate()
            {
                let installed = base.join(stem);
                assert_eq!(fs::read(installed.join("mod.txt")).unwrap(), marker);
                assert_eq!(fs::read(installed.join("hooks/start.lua")).unwrap(), hook);
                assert_eq!(fs::read_dir(&installed).unwrap().count(), 2);
                assert_eq!(
                    prepared_records[index]["sha256"],
                    compute_sha256(&installed.join("mod.txt")).await.unwrap()
                );
            }
            assert_eq!(fs::read_dir(base).unwrap().count(), 2);
        }
    }
}

#[tokio::test]
async fn archive_picker_prepares_only_the_selected_entries_in_one_decode_and_discards_them() {
    use staging_tokens::{ArchiveEntryId, StagedArchiveKind};
    for format in [
        zip::ArchiveFormat::SevenZip,
        zip::ArchiveFormat::TarGz,
        zip::ArchiveFormat::TarXz,
    ] {
        let archive = stream_archive(
            format,
            &[
                ("First.pak", b"first"),
                ("First.utoc", b"first toc"),
                ("Other.pak", b"other"),
                ("Last.pak", b"last"),
            ],
        );
        let entries = ["First.pak", "Other.pak", "Last.pak"]
            .into_iter()
            .map(|name| zip::staged_entry_for_test(archive.path(), name))
            .collect();
        let cfg = engine_for_game("pd3").unwrap();
        let target = cfg.primary();
        let (registry, handle, archive_copy) = archive_picker_register(archive.path(), entries);
        zip::prepare::DECODE_PASSES.with(|count| count.set(0));
        zip::prepare::TEST_SPACE.with(|space| space.replace(Some((32, 1, PathBuf::new()))));
        prepare_staged_archive(
            &registry,
            &handle,
            &archive_picker_selection(&[0, 2]),
            cfg,
            false,
        )
        .unwrap();
        zip::prepare::TEST_SPACE.with(|space| space.take());
        assert_eq!(zip::prepare::DECODE_PASSES.with(|count| count.get()), 1);
        let cache = registry.prepared_cache(&handle).unwrap();
        let slot = |id| zip::prepare::cache_slot(&cache, ArchiveEntryId(id), cfg, target, false);
        assert_eq!(fs::read(slot(0).join("entry.utoc")).unwrap(), b"first toc");
        assert_eq!(fs::read(slot(2).join("entry.pak")).unwrap(), b"last");
        assert!(!slot(1).exists());
        let game = archive_picker_game(cfg);
        let (entry, staged, plan) = stage_registered_entry(
            &registry,
            &handle,
            StagedArchiveKind::MultiEntry,
            ArchiveEntryId(1),
            cfg,
            target,
            false,
        )
        .unwrap();
        assert_matches!(
            plan,
            cleanup::CleanupPlan::RemoveOwnedFileWithSidecars { .. }
        );
        assert_eq!(fs::read(&staged).unwrap(), b"other");
        archive_picker_install(&game, cfg, entry, staged, plan).await;
        let (_, staged, plan) = stage_registered_entry(
            &registry,
            &handle,
            StagedArchiveKind::MultiEntry,
            ArchiveEntryId(0),
            cfg,
            target,
            false,
        )
        .unwrap();
        assert!(!slot(0).exists());
        cleanup::run(&registry.finalize(&handle).unwrap()).await;
        assert!(!archive_copy.path().exists());
        assert!(!cache.exists());
        assert_eq!(fs::read(staged).unwrap(), b"first");
        cleanup::run_sync(&plan);
    }
}

#[tokio::test]
async fn archive_picker_discards_partial_preparation_when_the_install_copy_would_not_fit() {
    use staging_tokens::{ArchiveEntryId, StagedArchiveKind};

    let archive = stream_archive(
        zip::ArchiveFormat::SevenZip,
        &[
            ("First.pak", b"first"),
            ("First.utoc", b"first toc"),
            ("Second.pak", b"last"),
        ],
    );
    let entries = ["First.pak", "Second.pak"]
        .into_iter()
        .map(|name| zip::staged_entry_for_test(archive.path(), name))
        .collect();
    let (registry, handle, _staged_archive) = archive_picker_register(archive.path(), entries);
    let cfg = engine_for_game("pd3").unwrap();
    let target = cfg.primary();
    zip::prepare::TEST_SPACE.with(|space| space.replace(Some((31, 1, PathBuf::new()))));
    let preparation = prepare_staged_archive(
        &registry,
        &handle,
        &archive_picker_selection(&[0, 1]),
        cfg,
        false,
    );
    let (_, _, cache) = zip::prepare::TEST_SPACE.with(|space| space.take().unwrap());
    let cache_removed = !cache.as_os_str().is_empty()
        && !cache.exists()
        && registry.prepared_cache(&handle).is_none();
    let game = archive_picker_game(cfg);
    let base = engine::mods_dir(game.path().to_str().unwrap(), target).join("Chosen");
    let mut used_per_entry_extraction = true;
    for (id, bytes) in [(0, b"first".as_slice()), (1, b"last".as_slice())] {
        let (entry, staged, plan) = stage_registered_entry(
            &registry,
            &handle,
            StagedArchiveKind::MultiEntry,
            ArchiveEntryId(id),
            cfg,
            target,
            false,
        )
        .unwrap();
        used_per_entry_extraction &= matches!(
            plan,
            cleanup::CleanupPlan::RemoveOwnedFileWithSidecars { .. }
        );
        let installed = archive_picker_install(&game, cfg, entry, staged, plan).await;
        let path = base.join(installed["filename"].as_str().unwrap());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    cleanup::run_sync(&registry.finalize(&handle).unwrap());
    assert!(
        preparation
            .unwrap_err()
            .contains("insufficient temporary disk space")
    );
    assert!(cache_removed);
    assert!(used_per_entry_extraction);
}

#[test]
fn archive_picker_leaves_plugin_entries_unprepared() {
    let archive = stream_archive(
        zip::ArchiveFormat::TarGz,
        &[
            ("Thin/Thin.uplugin", b"{}"),
            ("Thin/Content/Paks/Windows/Thin_P.pak", b"thin"),
            ("Wide/Wide.uplugin", b"{}"),
            ("Wide/Content/Paks/Windows/Wide_P.pak", b"wide"),
        ],
    );
    let cfg = engine_for_game("pd3").unwrap();
    let registry = StagingRegistry::new();
    let Err(ResolveError::Prompt(prompt)) =
        resolve_archive_download(archive.path().to_path_buf(), cfg, &registry)
    else {
        panic!("expected a picker");
    };
    let InstallPrompt::ZipMultiPak(payload) = *prompt else {
        panic!("expected a picker");
    };
    assert_eq!(payload.target_tag.as_deref(), Some("plugins"));
    assert_eq!(payload.entries, ["Thin", "Wide"]);
    let entries: Vec<_> = payload
        .entry_ids
        .iter()
        .map(|&entry_id| PrepareArchiveEntry {
            entry_id,
            location_tag: payload.target_tag.clone(),
        })
        .collect();
    let handle = &payload.archive_handle;

    zip::prepare::TEST_SPACE.with(|space| space.replace(Some((18, 1, PathBuf::new()))));
    let preparation = prepare_staged_archive(&registry, handle, &entries, cfg, false);
    zip::prepare::TEST_SPACE.with(|space| space.take());
    preparation.unwrap();
    let prepared_cache = registry.prepared_cache(handle);
    cleanup::run_sync(&registry.finalize(handle).unwrap());
    assert!(prepared_cache.is_none(), "plugin entries were prepared");
}

#[test]
fn archive_picker_counts_each_tiny_file_in_a_directory_as_one_block() {
    use staging_tokens::{StagedEntry, StagedEntrySource};

    let archive = stream_archive(
        zip::ArchiveFormat::TarGz,
        &[
            ("Tiny/mod.txt", b"a"),
            ("Tiny/b.lua", b"b"),
            ("Tiny/c.lua", b"c"),
            ("Empty/mod.txt", b""),
        ],
    );
    let cfg = engine_for_game("pd2").unwrap();
    let block_size = 4096;
    for (blocks, fits) in [(6, true), (5, false)] {
        let entries = ["Tiny", "Empty"]
            .into_iter()
            .map(|name| StagedEntry {
                display_name: name.into(),
                source: StagedEntrySource::Directory {
                    prefix: name.into(),
                },
            })
            .collect();
        let (registry, handle, _staged) = archive_picker_register(archive.path(), entries);
        zip::prepare::TEST_SPACE
            .with(|space| space.replace(Some((blocks * block_size, block_size, PathBuf::new()))));
        let preparation = prepare_staged_archive(
            &registry,
            &handle,
            &archive_picker_selection(&[0, 1]),
            cfg,
            false,
        );
        zip::prepare::TEST_SPACE.with(|space| space.take());
        let cached = registry.prepared_cache(&handle).is_some();
        cleanup::run_sync(&registry.finalize(&handle).unwrap());
        if fits {
            preparation.unwrap();
        } else {
            assert!(
                preparation
                    .unwrap_err()
                    .contains("insufficient temporary disk space")
            );
        }
        assert_eq!(cached, fits);
    }
}

#[test]
fn archive_picker_preparation_refuses_traversal_and_preserves_directory_extraction() {
    use staging_tokens::{StagedEntry, StagedEntrySource};
    let archive = stream_archive(
        zip::ArchiveFormat::SevenZip,
        &[
            ("Alpha/mod.txt", b"valid"),
            ("Alpha/../outside.lua", b"traversal"),
            ("Beta/mod.txt", b"another"),
        ],
    );
    let entries = ["Alpha", "Beta"]
        .into_iter()
        .map(|name| StagedEntry {
            display_name: name.into(),
            source: StagedEntrySource::Directory {
                prefix: name.into(),
            },
        })
        .collect();
    let (registry, handle, staged) = archive_picker_register(archive.path(), entries);
    let cfg = engine_for_game("pd2").unwrap();
    let error = prepare_staged_archive(
        &registry,
        &handle,
        &archive_picker_selection(&[0, 1]),
        cfg,
        false,
    )
    .unwrap_err();
    assert!(
        error.contains("archive entry escapes extraction directory"),
        "{error}"
    );
    assert!(registry.prepared_cache(&handle).is_none());
    let output = TempDir::new().unwrap();
    let dest = output.path().join("Alpha");
    zip::extract_dir_entry(staged.path(), "Alpha", &dest).unwrap();
    assert_eq!(fs::read(dest.join("mod.txt")).unwrap(), b"valid");
    assert!(!output.path().join("outside.lua").exists());
    cleanup::run_sync(&registry.finalize(&handle).unwrap());
}

#[test]
fn archive_picker_leaves_zip_entries_on_the_original_extractor() {
    let archive = make_zip(&[("First.pak", b"first"), ("Second.pak", b"second")]);
    let entries = ["First.pak", "Second.pak"]
        .into_iter()
        .map(|name| zip::staged_entry_for_test(archive.path(), name))
        .collect();
    let (registry, handle, _staged) = archive_picker_register(archive.path(), entries);
    let cfg = engine_for_game("pd3").unwrap();
    zip::prepare::DECODE_PASSES.with(|count| count.set(0));
    prepare_staged_archive(
        &registry,
        &handle,
        &archive_picker_selection(&[0, 1]),
        cfg,
        false,
    )
    .unwrap();
    assert_eq!(zip::prepare::DECODE_PASSES.with(|count| count.get()), 0);
    assert!(registry.prepared_cache(&handle).is_none());
    cleanup::run_sync(&registry.finalize(&handle).unwrap());
}

#[test]
fn unsupported_user_configs_keep_the_ordinary_pak_install_path() {
    for name in ["Input.ini", "GameUserSettings.ini"] {
        let archive = make_zip(&[("Payload.pak", b"package"), (name, b"[S]\nA=1\n")]);
        let registry = staging_tokens::StagingRegistry::new();
        let staged = resolve_archive_download(
            archive.path().into(),
            engine_for_game("pd3").unwrap(),
            &registry,
        )
        .unwrap();
        assert_eq!(fs::read(&staged.root).unwrap(), b"package");
        cleanup::run_sync(&staged.cleanup);
    }
}

#[test]
fn mixed_resources_keep_an_uppercase_pak_available_for_explicit_selection() {
    let archive = make_zip(&[("Payload.PAK", b"pak"), ("Engine.ini", b"[S]\nA=1\n")]);
    let registry = staging_tokens::StagingRegistry::new();
    let Err(ResolveError::Resources(found)) = resolve_archive_download(
        archive.path().into(),
        engine_for_game("pd3").unwrap(),
        &registry,
    ) else {
        panic!("mixed resource archive must require a review");
    };
    assert_eq!(found.members.len(), 1);
    assert_eq!(found.members[0], (Some(1), "Engine.ini".into()));
    let picker = found.pak_picker.unwrap();
    assert_eq!(picker.entries, ["Payload.PAK"]);
    assert_eq!(picker.entry_ids.len(), 1);
    cleanup::run_sync(&registry.finalize(&picker.archive_handle).unwrap());
}

#[test]
fn resource_extraction_charges_a_shared_budget_across_entries() {
    let archive = make_zip(&[("First.ini", b"123456"), ("Second.ini", b"abcdef")]);
    let temp = TempDir::new().unwrap();
    let mut budget = 10;
    zip::extract_entry_at_budget(
        archive.path(),
        0,
        &temp.path().join("First.ini"),
        &mut budget,
    )
    .unwrap();
    assert!(
        zip::extract_entry_at_budget(
            archive.path(),
            1,
            &temp.path().join("Second.ini"),
            &mut budget
        )
        .is_err()
    );
    assert_eq!(fs::read(temp.path().join("First.ini")).unwrap(), b"123456");
}

#[test]
fn loose_resources_are_refused_for_diesel_and_bak2_is_not_a_movie_alias() {
    let temp = TempDir::new().unwrap();
    for (game, name) in [
        ("pd2", "Intro.bk2"),
        ("pd2", "Engine.ini"),
        ("pd3", "Intro.bak2"),
    ] {
        let path = temp.path().join(name);
        fs::write(&path, b"untouched source").unwrap();
        let registry = staging_tokens::StagingRegistry::new();
        assert_matches!(
            resolve_archive_download(path.clone(), engine_for_game(game).unwrap(), &registry),
            Err(ResolveError::Failure(_))
        );
        assert_eq!(fs::read(path).unwrap(), b"untouched source");
    }
}

// ── detect_archive / is_zip ───────────────────────────────────────────────────

#[test]
fn is_zip_detects_zip_magic() {
    let zip = make_zip(&[("mod.pak", b"fake pak content")]);
    assert_eq!(detect_archive(zip.path()), Some(ArchiveFormat::Zip));
    assert!(is_zip(zip.path()));
}

#[test]
fn is_zip_rejects_non_zip() {
    let mut f = NamedTempFile::new().unwrap();
    f.write_all(b"\xC1\x83\x2A\x9E").unwrap();
    assert_eq!(detect_archive(f.path()), None);
    assert!(!is_zip(f.path()));
}

#[test]
fn is_zip_rejects_empty_file() {
    let f = NamedTempFile::new().unwrap();
    assert_eq!(detect_archive(f.path()), None);
}

// ── compute_md5 ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn compute_md5_matches_known_digest() {
    let mut f = NamedTempFile::new().unwrap();
    f.write_all(b"hello world").unwrap();
    let digest = compute_md5(f.path()).await.unwrap();
    assert_eq!(digest, "5eb63bbbe01eeed093cb22bb8f5acdc3");
}

// ── recover_dropped_mod_stem ───────────────────────────────────────────────

#[test]
fn recover_dropped_mod_stem_pulls_the_real_pak_name_out_of_a_zip_wrapper() {
    // Mirrors a real Nexus website download: the outer zip is named after Nexus's own
    // download-manager scheme, but the single pak entry inside carries the real name.
    let zip = make_zip(&[("abkarino_RinoHud_P.pak", b"pak bytes")]);
    let stem = recover_dropped_mod_stem(
        staged::NameSource::FromModDisplayName,
        Path::new("irrelevant-for-this-branch"),
        Some(zip.path()),
        "abkarino_RinoHud_P 52 1.8 2026-07-02T19-49Z 9QzrVe4KC",
        Some("pak"),
    );
    assert_eq!(stem, "abkarino_RinoHud_P");
}

#[test]
fn recover_dropped_mod_stem_uses_the_directory_unit_tmp_name() {
    let stem = recover_dropped_mod_stem(
        staged::NameSource::FromArchive,
        Path::new("/tmp/modrex-mod-abc123/Welrod"),
        None,
        "fallback should not be used",
        Some("pak"),
    );
    assert_eq!(stem, "Welrod");
}

#[test]
fn recover_dropped_mod_stem_falls_back_for_a_bare_loose_pak() {
    // No zip wrapper: the dropped file's own OS filename already is the real pak name.
    let stem = recover_dropped_mod_stem(
        staged::NameSource::FromModDisplayName,
        Path::new("irrelevant-for-this-branch"),
        None,
        "Foo",
        Some("pak"),
    );
    assert_eq!(stem, "Foo");
}

#[test]
fn recover_dropped_mod_stem_falls_back_when_the_archive_has_more_than_one_pak() {
    let zip = make_zip(&[("A.pak", b"a"), ("B.pak", b"b")]);
    let stem = recover_dropped_mod_stem(
        staged::NameSource::FromModDisplayName,
        Path::new("irrelevant-for-this-branch"),
        Some(zip.path()),
        "fallback",
        Some("pak"),
    );
    assert_eq!(stem, "fallback");
}

#[test]
fn recover_dropped_mod_stem_reads_the_zip_entry_for_crime_boss_despite_being_directory_unit() {
    // Crime Boss is Directory-unit but its tmp is an opaque synthesized skeleton root with
    // no usable name of its own - it must take the same zip-entry path as File-unit games,
    // not the plain Directory-unit tmp.file_name() shortcut.
    let zip = make_zip(&[("SomeMod-WindowsNoEditor.pak", b"pak bytes")]);
    let stem = recover_dropped_mod_stem(
        staged::NameSource::FromModDisplayName,
        Path::new("/tmp/modrex-cb-mod-abc123"),
        Some(zip.path()),
        "fallback should not be used",
        Some("pak"),
    );
    assert_eq!(stem, "SomeMod-WindowsNoEditor");
}

// ── apply_nexus_archive_identity ────────────────────────────────────────────

fn sample_nexus_match() -> crate::commands::nexus::NexusHashMatch {
    crate::commands::nexus::NexusHashMatch {
        mod_id: 52,
        file_id: 222,
        name: "wire name Modrex never uses here".to_string(),
        version: "wire version Modrex never uses here".to_string(),
        file_name: "abkarino_RinoHud_P.pak".to_string(),
        file_size: 1363148,
    }
}

fn sample_nexus_detail() -> crate::commands::domain::ModDetail {
    crate::commands::domain::ModDetail {
        id: 52,
        name: "RinoHud".to_string(),
        desc: String::new(),
        short_desc: String::new(),
        legacy_markup: false,
        adult_content: Some(false),
        thumbnail_blurred_url: None,
        version: "1.8".to_string(),
        downloads: 0,
        likes: 0,
        views: 0,
        published_at: String::new(),
        bumped_at: String::new(),
        category_id: 0,
        has_download: true,
        disable_mod_managers: None,
        download_type: None,
        thumbnail: Some(crate::commands::domain::ModThumbnail {
            file: "https://example.com/thumb.png".to_string(),
            has_thumb: None,
        }),
        download: None,
        download_id: None,
        files_are_versions: None,
        user: crate::commands::domain::ModUser {
            id: None,
            name: "abkarino".to_string(),
            donation_url: None,
            avatar: None,
            avatar_has_thumb: None,
        },
        changelog: None,
        instructions: None,
        license: None,
        repo_url: None,
        donation: None,
        banner: None,
        images: vec![],
        dependencies: vec![],
        instructs_template: None,
        tags: vec![],
        members: vec![],
        nexus_requirements: vec![],
    }
}

#[test]
fn apply_nexus_archive_identity_overwrites_the_generic_identity() {
    let mut entry = InstalledMod {
        uid: "RinoHud".to_string(),
        id: -12345,
        name: "abkarino_RinoHud_P 52 1.8 2026-07-02T19-49Z 9QzrVe4KC".to_string(),
        version: String::new(),
        update_status: UpdateStatus::Unknown,
        filename: "003_abkarino_RinoHud_P.pak".to_string(),
        enabled: true,
        installed_at: "2024-01-01T00:00:00Z".to_string(),
        sha256: Some("deadbeef".to_string()),
        ..InstalledMod::default()
    };

    apply_nexus_archive_identity(
        &mut entry,
        &sample_nexus_match(),
        &sample_nexus_detail(),
        "1.8",
    );

    assert_eq!(entry.uid, "nexus:52:222");
    assert_eq!(entry.name, "RinoHud");
    assert_eq!(entry.version, "1.8");
    assert_eq!(entry.update_status, UpdateStatus::Known);
    assert_eq!(entry.source, "nexus");
    assert_eq!(entry.remote_id.as_deref(), Some("52"));
    assert_eq!(entry.file_remote_id.as_deref(), Some("222"));
    assert_eq!(entry.author.as_deref(), Some("abkarino"));
    assert_eq!(
        entry.thumbnail_url.as_deref(),
        Some("https://example.com/thumb.png")
    );
    assert_eq!(entry.file_id, Some(222));
    // filename and sha256 are install-path decisions, not identity - untouched.
    assert_eq!(entry.filename, "003_abkarino_RinoHud_P.pak");
    assert_eq!(entry.sha256.as_deref(), Some("deadbeef"));
}

#[test]
fn nexus_archive_identity_uses_the_matched_files_upload_version() {
    let mut entry = InstalledMod::default();
    let detail = sample_nexus_detail();
    let file = serde_json::json!({ "mod_version": "1.2", "version": "part-4" });
    let version = crate::commands::domain::nexus_installed_file_version(&file, &detail.version);

    apply_nexus_archive_identity(&mut entry, &sample_nexus_match(), &detail, &version);

    assert_eq!(entry.version, "1.2");
    assert_ne!(entry.version, detail.version);
    assert_eq!(entry.file_remote_id.as_deref(), Some("222"));
    assert_eq!(entry.update_status, UpdateStatus::Known);
}

// ── list_pak_entries (zip path) ───────────────────────────────────────────────

#[test]
fn list_pak_entries_finds_pak_files() {
    let zip = make_zip(&[
        ("readme.txt", b"hello"),
        ("weapons_default.pak", b"pak content"),
        ("weapons_alt.pak", b"pak content 2"),
    ]);
    let mut entries = list_unit_entries(zip.path(), "pak").unwrap();
    entries.sort();
    assert_eq!(entries, vec!["weapons_alt.pak", "weapons_default.pak"]);
}

// ── has_ue4ss_loader_signature ────────────────────────────────────────────────

#[test]
fn loader_signature_detects_top_level_settings_ini() {
    let zip = make_zip(&[
        ("dwmapi.dll", b"proxy"),
        ("UE4SS.dll", b"engine"),
        ("UE4SS-settings.ini", b"[General]"),
        ("Mods/mods.txt", b"SomeMod : 1"),
        (
            "Mods/SomeMod/Scripts/main.lua",
            b"-- bundled framework sub-mod",
        ),
    ]);
    assert!(has_ue4ss_loader_signature(zip.path()));
}

#[test]
fn loader_signature_detects_an_older_lowercase_dll() {
    let zip = make_zip(&[
        ("ue4ss.dll", b"dll"),
        ("UE4SS-settings.ini", b"[General]"),
        ("Mods/BPModLoaderMod/Scripts/main.lua", b"-- bundled"),
    ]);
    assert!(has_ue4ss_loader_signature(zip.path()));
}

#[test]
fn loader_signature_absent_for_a_standalone_lua_submod() {
    // A single Lua sub-mod a user downloads separately: no top-level DLL/ini, just the
    // mod's own folder, so it must not be misclassified as the full loader package.
    let zip = make_zip(&[("CoolMod/Scripts/main.lua", b"-- a real sub-mod")]);
    assert!(!has_ue4ss_loader_signature(zip.path()));
}

#[test]
fn loader_signature_needs_the_engine_dll_not_just_an_ini() {
    // A sub-mod could bundle a settings file of its own; only the loader ships UE4SS.dll.
    let zip = make_zip(&[("CoolMod/Config/UE4SS-settings.ini", b"not the real one")]);
    assert!(!has_ue4ss_loader_signature(zip.path()));
}

#[test]
fn loader_signature_detects_the_ue5_wrapped_layout() {
    // The UE5 rebuild wraps everything in a folder named after the build and puts the engine
    // and its settings under UE4SS/, with only the proxy DLL beside them.
    let zip = make_zip(&[
        ("PD3-UE5-UE4SS-exp/dwmapi.dll", b"proxy"),
        ("PD3-UE5-UE4SS-exp/UE4SS/UE4SS.dll", b"engine"),
        ("PD3-UE5-UE4SS-exp/UE4SS/UE4SS-settings.ini", b"[General]"),
        ("PD3-UE5-UE4SS-exp/UE4SS/Mods/mods.txt", b"AllowModsMod : 1"),
        (
            "PD3-UE5-UE4SS-exp/UE4SS/Mods/Keybinds/Scripts/main.lua",
            b"-- bundled framework sub-mod",
        ),
    ]);
    assert!(has_ue4ss_loader_signature(zip.path()));
}

// ── extract_loader_package ─────────────────────────────────────────────────────

#[test]
fn loader_package_drops_the_wrapper_directory() {
    // The proxy DLL has to land directly beside the game executable, not a level below it.
    let zip = make_zip(&[
        ("PD3-UE5-UE4SS-exp/dwmapi.dll", b"proxy"),
        ("PD3-UE5-UE4SS-exp/UE4SS/UE4SS.dll", b"engine"),
        ("PD3-UE5-UE4SS-exp/UE4SS/Mods/mods.txt", b"AllowModsMod : 1"),
    ]);
    let dest = TempDir::new().unwrap();
    extract_loader_package(zip.path(), dest.path()).unwrap();
    assert_eq!(fs::read(dest.path().join("dwmapi.dll")).unwrap(), b"proxy");
    assert_eq!(
        fs::read(dest.path().join("UE4SS/UE4SS.dll")).unwrap(),
        b"engine"
    );
    assert!(!dest.path().join("PD3-UE5-UE4SS-exp").exists());
}

#[test]
fn loader_package_leaves_a_flat_archive_alone() {
    let zip = make_zip(&[
        ("xinput1_3.dll", b"proxy"),
        ("UE4SS.dll", b"engine"),
        ("Mods/mods.txt", b"SomeMod : 1"),
    ]);
    let dest = TempDir::new().unwrap();
    extract_loader_package(zip.path(), dest.path()).unwrap();
    assert_eq!(
        fs::read(dest.path().join("xinput1_3.dll")).unwrap(),
        b"proxy"
    );
    assert_eq!(
        fs::read(dest.path().join("Mods/mods.txt")).unwrap(),
        b"SomeMod : 1"
    );
}

#[test]
fn loader_package_keeps_several_top_level_directories() {
    // Two roots cannot be unwrapped without deciding which one to drop, so neither is.
    let zip = make_zip(&[("Win64/UE4SS.dll", b"a"), ("WinGDK/UE4SS.dll", b"b")]);
    let dest = TempDir::new().unwrap();
    extract_loader_package(zip.path(), dest.path()).unwrap();
    assert!(dest.path().join("Win64/UE4SS.dll").is_file());
    assert!(dest.path().join("WinGDK/UE4SS.dll").is_file());
}

#[test]
fn loader_package_rejects_path_traversal_through_a_wrapper() {
    let zip = make_zip(&[
        ("Wrapper/ok.dll", b"fine"),
        ("Wrapper/../../evil.dll", b"escape attempt"),
    ]);
    let dest = TempDir::new().unwrap();
    extract_loader_package(zip.path(), dest.path()).unwrap();
    assert!(dest.path().join("ok.dll").is_file());
    assert!(!dest.path().parent().unwrap().join("evil.dll").exists());
}

// ── extract_archive_flat ───────────────────────────────────────────────────────

#[test]
fn extract_archive_flat_preserves_internal_structure() {
    let zip = make_zip(&[
        ("dwmapi.dll", b"proxy"),
        ("UE4SS-settings.ini", b"[General]"),
        ("Mods/CoolMod/Scripts/main.lua", b"-- lua"),
    ]);
    let dest = TempDir::new().unwrap();
    extract_archive_flat(zip.path(), dest.path()).unwrap();
    assert_eq!(fs::read(dest.path().join("dwmapi.dll")).unwrap(), b"proxy");
    assert_eq!(
        fs::read(dest.path().join("UE4SS-settings.ini")).unwrap(),
        b"[General]"
    );
    assert_eq!(
        fs::read(dest.path().join("Mods/CoolMod/Scripts/main.lua")).unwrap(),
        b"-- lua"
    );
}

#[test]
fn extract_archive_flat_rejects_path_traversal() {
    let zip = make_zip(&[("../../evil.dll", b"escape attempt")]);
    let dest = TempDir::new().unwrap();
    extract_archive_flat(zip.path(), dest.path()).unwrap();
    assert!(
        !dest
            .path()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("evil.dll")
            .exists()
    );
}

// ── resolve_archive_download: standalone UE4SS sub-mod fallback ──────────────

#[test]
fn crimeboss_standalone_submod_resolves_to_ue4ss_mods_target() {
    let zip = make_zip(&[("CoolMod/Scripts/main.lua", b"-- a real sub-mod")]);
    let cfg = engine_for_game("cb").unwrap();

    let staged =
        resolve_archive_download(zip.path().to_path_buf(), cfg, &StagingRegistry::new()).unwrap();
    let (extracted, location_tag) = (staged.root.clone(), staged.target_tag.clone());
    assert_eq!(location_tag.as_deref(), Some("ue4ss_mods"));
    assert_eq!(extracted.file_name().unwrap(), "CoolMod");
    assert_eq!(
        fs::read(extracted.join("Scripts").join("main.lua")).unwrap(),
        b"-- a real sub-mod"
    );
}

#[test]
fn pd3_standalone_submod_resolves_to_ue4ss_mods_target() {
    // PD3's primary unit is File (paks), so the fallback must still find the secondary
    // Directory target even though it isn't primary.
    let zip = make_zip(&[("CoolMod/Scripts/main.lua", b"-- a real sub-mod")]);
    let cfg = engine_for_game("pd3").unwrap();

    let staged =
        resolve_archive_download(zip.path().to_path_buf(), cfg, &StagingRegistry::new()).unwrap();
    let (extracted, location_tag) = (staged.root.clone(), staged.target_tag.clone());
    assert_eq!(location_tag.as_deref(), Some("ue4ss_mods"));
    assert_eq!(extracted.file_name().unwrap(), "CoolMod");
}

#[test]
fn genuinely_unplaceable_archive_errors_on_pd3() {
    // PD3 has no marker-less Directory target to fall back to (only ue4ss_mods, which requires
    // Scripts/main.lua), so a flat archive with nothing installable still hard-errors.
    let zip = make_zip(&[("readme.txt", b"nothing installable here")]);
    let cfg = engine_for_game("pd3").unwrap();
    let err = resolve_archive_download(zip.path().to_path_buf(), cfg, &StagingRegistry::new())
        .unwrap_err();
    assert_matches!(err, ResolveError::Failure(ref m) if m.contains("no .pak files inside"), "{err:?}");
}

#[test]
fn flat_crime_boss_archive_surfaces_confirm_sentinel_not_dead_end() {
    // Crime Boss's primary mods target blanket-accepts any directory, so a flat archive (no
    // enclosing folder at all) is not classifiable but is not necessarily garbage, so surface a
    // confirm dialog instead of deleting the download outright.
    let zip = make_zip(&[("readme.txt", b"nothing installable here")]);
    let cfg = engine_for_game("cb").unwrap();
    let zip_path = zip.path().to_path_buf();
    let err = resolve_archive_download(zip_path.clone(), cfg, &StagingRegistry::new()).unwrap_err();
    assert_matches!(&err, ResolveError::Prompt(p) if matches!(**p, InstallPrompt::CbFlatArchive(_)), "{err:?}");
    assert!(
        zip_path.exists(),
        "the source archive must survive so the user can confirm install"
    );
}

#[test]
fn list_pak_entries_empty_when_no_paks() {
    let zip = make_zip(&[("readme.txt", b"hello"), ("data.bin", b"data")]);
    let entries = list_unit_entries(zip.path(), "pak").unwrap();
    assert!(entries.is_empty());
}

#[test]
fn list_pak_entries_handles_nested_paths() {
    let zip = make_zip(&[("Real Weapon Names/weapons_default.pak", b"content")]);
    let entries = list_unit_entries(zip.path(), "pak").unwrap();
    assert_eq!(entries, vec!["Real Weapon Names/weapons_default.pak"]);
}

// ── extraction budget (decompression bomb guard) ──────────────────────────────
//
// The enforcement (copy_capped) and the policy (extract_budget) are tested separately
// rather than through a real bomb fixture: tripping the live budget needs a 2 GiB write,
// which is not something a unit test can build.

#[test]
fn copy_capped_passes_content_that_fits() {
    let content = b"a normal pak file";
    let mut budget = 1024u64;
    let mut out = Vec::new();
    copy_capped(&mut &content[..], &mut out, &mut budget).unwrap();
    assert_eq!(out, content);
    assert_eq!(budget, 1024 - content.len() as u64);
}

#[test]
fn copy_capped_spends_budget_across_entries() {
    let mut budget = 10u64;
    let mut out = Vec::new();
    copy_capped(&mut &b"12345"[..], &mut out, &mut budget).unwrap();
    copy_capped(&mut &b"12345"[..], &mut out, &mut budget).unwrap();
    assert_eq!(budget, 0);
    // The third entry has nothing left to spend, so the archive is refused here rather
    // than after the disk has filled.
    assert!(copy_capped(&mut &b"1"[..], &mut out, &mut budget).is_err());
}

#[test]
fn copy_capped_rejects_entry_larger_than_budget() {
    let mut budget = 4u64;
    let mut out = Vec::new();
    let err = copy_capped(&mut &b"far too long"[..], &mut out, &mut budget).unwrap_err();
    assert!(err.contains("refusing to extract"), "{err}");
    // Bounded: the write stops one byte past the budget instead of running to completion.
    assert_eq!(out.len(), 5);
}

#[test]
fn copy_capped_accepts_entry_exactly_at_budget() {
    let mut budget = 5u64;
    let mut out = Vec::new();
    copy_capped(&mut &b"12345"[..], &mut out, &mut budget).unwrap();
    assert_eq!(budget, 0);
}

#[test]
fn extract_budget_never_drops_below_the_floor() {
    // A tiny archive of very compressible content must still be allowed to expand.
    let zip = make_zip(&[("mod.pak", b"x")]);
    assert_eq!(extract_budget(zip.path()), MIN_EXTRACT_BUDGET);
}

#[test]
fn extract_budget_scales_past_the_floor_for_large_archives() {
    // 200x a 100 MB download is 20 GB, well above the floor: a big real mod is not
    // squeezed into the same allowance as a small one.
    let big = 100 * 1024 * 1024u64;
    let f = NamedTempFile::new().unwrap();
    f.as_file().set_len(big).unwrap();
    let budget = extract_budget(f.path());
    assert!(budget > MIN_EXTRACT_BUDGET);
    assert_eq!(budget, big * 200);
}

#[test]
fn extract_budget_survives_a_missing_archive() {
    // metadata() fails rather than returning 0; the floor is what must come back.
    assert_eq!(
        extract_budget(Path::new("no-such-archive.zip")),
        MIN_EXTRACT_BUDGET
    );
}

// ── extract_entry (zip path) ──────────────────────────────────────────────────

#[test]
fn extract_zip_entry_writes_correct_bytes() {
    let content = b"this is a pak file";
    let zip = make_zip(&[("my_mod.pak", content)]);
    let dest = NamedTempFile::new().unwrap();
    extract_entry(zip.path(), "my_mod.pak", dest.path()).unwrap();
    let written = std::fs::read(dest.path()).unwrap();
    assert_eq!(written, content);
}

#[test]
fn extract_zip_entry_errors_on_missing_entry() {
    let zip = make_zip(&[("other.pak", b"content")]);
    let dest = NamedTempFile::new().unwrap();
    let result = extract_entry(zip.path(), "nonexistent.pak", dest.path());
    assert!(result.is_err());
}

#[test]
fn extract_zip_entry_handles_nested_path() {
    let content = b"nested pak content";
    let zip = make_zip(&[("Real Weapon Names/weapons_default.pak", content)]);
    let dest = NamedTempFile::new().unwrap();
    extract_entry(
        zip.path(),
        "Real Weapon Names/weapons_default.pak",
        dest.path(),
    )
    .unwrap();
    let written = std::fs::read(dest.path()).unwrap();
    assert_eq!(written, content);
}

// ── extract_entry_with_sidecars (IoStore .ucas/.utoc) ────────────────────────

#[test]
fn extract_entry_with_sidecars_pulls_in_ucas_and_utoc() {
    let zip = make_zip(&[
        ("TestMod.pak", b"pak bytes"),
        ("TestMod.ucas", b"ucas bytes"),
        ("TestMod.utoc", b"utoc bytes"),
        ("readme.txt", b"ignore me"),
    ]);
    let dest = NamedTempFile::new().unwrap();
    super::zip::extract_staged_entry_with_sidecars(
        zip.path(),
        &super::zip::staged_entry_for_test(zip.path(), "TestMod.pak"),
        dest.path(),
        &["ucas", "utoc"],
    )
    .unwrap();
    assert_eq!(fs::read(dest.path()).unwrap(), b"pak bytes");
    assert_eq!(
        fs::read(dest.path().with_extension("ucas")).unwrap(),
        b"ucas bytes"
    );
    assert_eq!(
        fs::read(dest.path().with_extension("utoc")).unwrap(),
        b"utoc bytes"
    );
}

#[test]
fn extract_entry_with_sidecars_ok_when_no_sidecars_present() {
    let zip = make_zip(&[("TestMod.pak", b"pak only")]);
    let dest = NamedTempFile::new().unwrap();
    super::zip::extract_staged_entry_with_sidecars(
        zip.path(),
        &super::zip::staged_entry_for_test(zip.path(), "TestMod.pak"),
        dest.path(),
        &["ucas", "utoc"],
    )
    .unwrap();
    assert_eq!(fs::read(dest.path()).unwrap(), b"pak only");
    assert!(!dest.path().with_extension("ucas").exists());
    assert!(!dest.path().with_extension("utoc").exists());
}

#[test]
fn extract_entry_with_sidecars_matches_nested_path_siblings_only() {
    let zip = make_zip(&[
        (
            "Mod/Content/Paks/WindowsNoEditor/Mod-WindowsNoEditor.pak",
            b"pak",
        ),
        (
            "Mod/Content/Paks/WindowsNoEditor/Mod-WindowsNoEditor.ucas",
            b"right ucas",
        ),
        ("OtherFolder/Mod-WindowsNoEditor.ucas", b"wrong ucas"),
    ]);
    let dest = NamedTempFile::new().unwrap();
    super::zip::extract_staged_entry_with_sidecars(
        zip.path(),
        &super::zip::staged_entry_for_test(
            zip.path(),
            "Mod/Content/Paks/WindowsNoEditor/Mod-WindowsNoEditor.pak",
        ),
        dest.path(),
        &["ucas", "utoc"],
    )
    .unwrap();
    assert_eq!(
        fs::read(dest.path().with_extension("ucas")).unwrap(),
        b"right ucas"
    );
}

// ── strip_priority_prefix ─────────────────────────────────────────────────

#[test]
fn strip_prefix_no_prefix() {
    assert_eq!(strip_priority_prefix("foo.pak"), "foo.pak");
}

#[test]
fn strip_prefix_single_digit() {
    assert_eq!(strip_priority_prefix("1_foo.pak"), "foo.pak");
}

#[test]
fn strip_prefix_multi_digit() {
    assert_eq!(strip_priority_prefix("012_foo.pak"), "foo.pak");
}

#[test]
fn strip_prefix_digits_without_underscore() {
    assert_eq!(strip_priority_prefix("123foo.pak"), "123foo.pak");
}

#[test]
fn strip_prefix_empty() {
    assert_eq!(strip_priority_prefix(""), "");
}

// ── apply_priority_prefix ─────────────────────────────────────────────────

#[test]
fn apply_prefix_unprefixed() {
    assert_eq!(apply_priority_prefix("foo.pak", 3), "003_foo.pak");
}

#[test]
fn apply_prefix_already_prefixed() {
    assert_eq!(apply_priority_prefix("012_foo.pak", 3), "003_foo.pak");
}

// ── published_names ───────────────────────────────────────────────────────

#[test]
fn published_names_undo_what_modrex_adds_to_a_file_name() {
    assert_eq!(
        published_names("003_Foo.pak.disabled", ".disabled", true),
        ["Foo.pak", "003_Foo.pak"]
    );
    assert_eq!(published_names("Foo.pak", ".disabled", true), ["Foo.pak"]);
    // Without priority prefixes the number can only be the author's own.
    assert_eq!(
        published_names("000_Foo.archive", ".disabled", false),
        ["000_Foo.archive"]
    );
}

// ── pak_filename ──────────────────────────────────────────────────────────

#[test]
fn pak_filename_spaces_become_underscores() {
    assert_eq!(unit_filename("My Mod", "pak"), "My_Mod.pak");
}

#[test]
fn pak_filename_consecutive_spaces_collapse() {
    assert_eq!(unit_filename("My  Mod", "pak"), "My_Mod.pak");
}

#[test]
fn pak_filename_leading_trailing_stripped() {
    assert_eq!(unit_filename("  My Mod  ", "pak"), "My_Mod.pak");
}

#[test]
fn pak_filename_allowed_chars_preserved() {
    assert_eq!(
        unit_filename("CSA-39_Assault.Rifle", "pak"),
        "CSA-39_Assault.Rifle.pak"
    );
}

#[test]
fn pak_filename_special_chars_removed() {
    // trailing separator from '>' is trimmed by trim_matches('_')
    assert_eq!(
        unit_filename("Mod: \"Test\" <v1>", "pak"),
        "Mod_Test_v1.pak"
    );
}

// ── hash_filename ─────────────────────────────────────────────────────────

#[test]
fn hash_filename_is_deterministic() {
    assert_eq!(hash_filename("foo.pak"), hash_filename("foo.pak"));
}

#[test]
fn hash_filename_is_negative() {
    let h = hash_filename("foo.pak");
    assert!(h < 0);
}

#[test]
fn hash_filename_different_inputs_differ() {
    assert_ne!(hash_filename("foo.pak"), hash_filename("bar.pak"));
}

#[test]
fn hash_filename_empty_returns_minus_one() {
    assert_eq!(hash_filename(""), -1);
}

// ── make_uid ──────────────────────────────────────────────────────────────

#[test]
fn make_uid_with_file_id() {
    assert_eq!(make_uid(Some(42), "003_foo.pak"), "42");
}

#[test]
fn make_uid_without_file_id_prefixed() {
    assert_eq!(make_uid(None, "003_foo.pak"), "foo.pak");
}

#[test]
fn make_uid_without_file_id_unprefixed() {
    assert_eq!(make_uid(None, "foo.pak"), "foo.pak");
}

#[test]
fn install_file_id_reads_both_modworkshop_uid_shapes_and_nothing_else() {
    assert_eq!(install_file_id("102527"), Some(102527));
    assert_eq!(install_file_id("102627_Loader-ZF_P"), Some(102627));
    assert_eq!(install_file_id("nexus:197:842"), None);
    assert_eq!(install_file_id("Foo_P.pak"), None);
    assert_eq!(install_file_id("+5"), None);
    assert_eq!(install_file_id("0"), None);
    assert_eq!(install_file_id(""), None);
}

/// A package installed from a Nexus resource review keeps the Nexus uid scheme, so the
/// ModWorkshop archive-entry logic never reads it as one of its own file ids.
#[test]
fn nexus_review_package_uids_never_read_as_modworkshop_file_ids() {
    let (stem, filename) = entry_names("Wrapper/Skip_P.pak");
    assert_eq!((stem.as_str(), filename.as_str()), ("Skip_P", "Skip_P.pak"));
    let uid = nexus_entry_uid(197, 842, &stem);
    assert_eq!(uid, "nexus:197:842:Skip_P");
    assert_eq!(install_file_id(&uid), None);
}

// ── get_folder_path ───────────────────────────────────────────────────────

fn folder(id: &str, disk_name: &str, parent_id: Option<&str>) -> ModFolder {
    ModFolder {
        id: id.to_string(),
        disk_name: disk_name.to_string(),
        display_name: disk_name.to_string(),
        priority: 1,
        parent_id: parent_id.map(str::to_string),
    }
}

#[test]
fn folder_path_none_id() {
    assert_eq!(get_folder_path(&[], None), None);
}

#[test]
fn folder_path_id_not_in_list() {
    assert_eq!(get_folder_path(&[], Some("missing")), None);
}

#[test]
fn folder_path_root_folder() {
    let folders = vec![folder("a", "001_weapons", None)];
    assert_eq!(
        get_folder_path(&folders, Some("a")),
        Some("001_weapons".to_string())
    );
}

#[test]
fn folder_path_one_level_nested() {
    let folders = vec![
        folder("a", "001_weapons", None),
        folder("b", "002_rifles", Some("a")),
    ];
    assert_eq!(
        get_folder_path(&folders, Some("b")),
        Some("001_weapons/002_rifles".to_string())
    );
}

#[test]
fn folder_path_two_levels_nested() {
    let folders = vec![
        folder("a", "001_weapons", None),
        folder("b", "002_rifles", Some("a")),
        folder("c", "003_ak47", Some("b")),
    ];
    assert_eq!(
        get_folder_path(&folders, Some("c")),
        Some("001_weapons/002_rifles/003_ak47".to_string())
    );
}

// ── read_state ────────────────────────────────────────────────────────────

#[test]
fn read_state_missing_file_returns_default() {
    let path = std::path::Path::new("/nonexistent/path/.pd3mm.json");
    let state = read_state(path).unwrap();
    assert!(state.mods.is_empty());
    assert!(state.folders.is_empty());
}

// A default state here would be indistinguishable from an empty one, and the next save
// would write that emptiness over the file the user still has.
#[test]
fn read_state_invalid_json_is_an_error_rather_than_a_default() {
    let mut f = NamedTempFile::new().unwrap();
    write!(f, "not valid json").unwrap();
    assert_matches!(
        read_state(f.path()),
        Err(super::state::StateLoadError::Invalid(_))
    );
}

#[test]
fn read_state_valid_json_round_trips() {
    let json = r#"{
        "folders": [],
        "mods": [{
            "uid": "42",
            "id": 100,
            "name": "Test Mod",
            "version": "1.0",
            "filename": "001_Test_Mod.pak",
            "enabled": true,
            "installedAt": "2024-01-01T00:00:00Z"
        }]
    }"#;
    let mut f = NamedTempFile::new().unwrap();
    write!(f, "{}", json).unwrap();
    let state = read_state(f.path()).unwrap();
    assert_eq!(state.mods.len(), 1);
    assert_eq!(state.mods[0].uid, "42");
    assert_eq!(state.mods[0].name, "Test Mod");
    assert!(state.mods[0].enabled);
}

#[test]
fn read_state_missing_uid_synthesized_from_file_id() {
    let json = r#"{
        "folders": [],
        "mods": [{
            "id": 100,
            "name": "Test Mod",
            "version": "1.0",
            "filename": "001_Test_Mod.pak",
            "enabled": true,
            "installedAt": "2024-01-01T00:00:00Z",
            "fileId": 55
        }]
    }"#;
    let mut f = NamedTempFile::new().unwrap();
    write!(f, "{}", json).unwrap();
    let state = read_state(f.path()).unwrap();
    assert_eq!(state.mods[0].uid, "55");
}

#[test]
fn read_state_missing_uid_and_file_id_uses_stripped_filename() {
    let json = r#"{
        "folders": [],
        "mods": [{
            "id": 100,
            "name": "Test Mod",
            "version": "1.0",
            "filename": "001_Test_Mod.pak",
            "enabled": true,
            "installedAt": "2024-01-01T00:00:00Z"
        }]
    }"#;
    let mut f = NamedTempFile::new().unwrap();
    write!(f, "{}", json).unwrap();
    let state = read_state(f.path()).unwrap();
    assert_eq!(state.mods[0].uid, "Test_Mod.pak");
}

#[test]
fn read_state_missing_parent_id_defaults_to_none() {
    let json = r#"{
        "folders": [{
            "id": "f1",
            "diskName": "001_weapons",
            "displayName": "weapons",
            "priority": 1
        }],
        "mods": []
    }"#;
    let mut f = NamedTempFile::new().unwrap();
    write!(f, "{}", json).unwrap();
    let state = read_state(f.path()).unwrap();
    assert_eq!(state.folders[0].parent_id, None);
}

// ── InstalledMod.location field ───────────────────────────────────────────

#[test]
fn read_state_location_field_round_trips() {
    let json = r#"{
        "folders": [],
        "mods": [{
            "uid": "99",
            "id": 1,
            "name": "BeardLib Mod",
            "version": "1.0",
            "filename": "some_mod",
            "enabled": true,
            "installedAt": "2024-01-01T00:00:00Z",
            "location": "mod_overrides"
        }]
    }"#;
    let mut f = NamedTempFile::new().unwrap();
    write!(f, "{}", json).unwrap();
    let state = read_state(f.path()).unwrap();
    assert_eq!(state.mods[0].location.as_deref(), Some("mod_overrides"));
}

#[test]
fn read_state_missing_location_is_none() {
    let json = r#"{
        "folders": [],
        "mods": [{
            "uid": "42",
            "id": 100,
            "name": "Test Mod",
            "version": "1.0",
            "filename": "001_Test_Mod.pak",
            "enabled": true,
            "installedAt": "2024-01-01T00:00:00Z"
        }]
    }"#;
    let mut f = NamedTempFile::new().unwrap();
    write!(f, "{}", json).unwrap();
    let state = read_state(f.path()).unwrap();
    assert_eq!(state.mods[0].location, None);
}

// ── InstalledMod.nexus_missed_at field ───────────────────────────────

#[test]
fn read_state_without_nexus_missed_at_still_deserializes() {
    let json = r#"{
        "folders": [],
        "mods": [{
            "uid": "42",
            "id": 100,
            "name": "Test Mod",
            "version": "1.0",
            "filename": "001_Test_Mod.pak",
            "enabled": true,
            "installedAt": "2024-01-01T00:00:00Z"
        }]
    }"#;
    let mut f = NamedTempFile::new().unwrap();
    write!(f, "{}", json).unwrap();
    let state = read_state(f.path()).unwrap();
    assert_eq!(state.mods[0].nexus_missed_at, None);
}

#[test]
fn nexus_missed_at_survives_a_save_and_read_round_trip() {
    let temp = TempDir::new().unwrap();
    let state_path = temp.path().join(".modrex.json");
    let mods = vec![InstalledMod {
        uid: "1".to_string(),
        id: -1,
        name: "Unidentified".to_string(),
        filename: "Unidentified".to_string(),
        installed_at: "2024-01-01T00:00:00Z".to_string(),
        nexus_missed_at: Some("2026-12-15T00:00:00Z".to_string()),
        ..InstalledMod::default()
    }];
    save_state(
        &state_path,
        &ModsState {
            mods,
            folders: vec![],
        },
    )
    .unwrap();

    let state = read_state(&state_path).unwrap();
    assert_eq!(
        state.mods[0].nexus_missed_at.as_deref(),
        Some("2026-12-15T00:00:00Z")
    );
}

#[test]
fn uninstall_mod_keeps_empty_folder() {
    let temp = TempDir::new().unwrap();
    let game = temp.path().to_str().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let state_path = get_state_path(game, cfg);
    let folders = vec![folder("f1", "001_KeepMe", None)];
    let folder_rel = get_folder_path(&folders, Some("f1")).unwrap();
    let filename = "001_Test_Mod.pak";

    let folder_dir = mods_base(game, cfg.primary()).join(&folder_rel);
    fs::create_dir_all(&folder_dir).unwrap();
    fs::write(folder_dir.join(filename), b"pak").unwrap();
    save_state(
        &state_path,
        &ModsState {
            folders: folders.clone(),
            mods: vec![InstalledMod {
                uid: "mod1".to_string(),
                id: 1,
                name: "Test Mod".to_string(),
                version: "1.0".to_string(),
                filename: filename.to_string(),
                enabled: true,
                installed_at: "2024-01-01T00:00:00Z".to_string(),
                folder_id: Some("f1".to_string()),
                priority: Some(1),
                ..InstalledMod::default()
            }],
        },
    )
    .unwrap();

    uninstall_mod_op(game, &state_path, "mod1", cfg).unwrap();

    let state = read_state(&state_path).unwrap();
    assert!(state.mods.is_empty());
    assert_eq!(state.folders.len(), 1);
    assert_eq!(state.folders[0].id, "f1");
    assert!(folder_dir.exists());
}

#[test]
fn create_folder_reuses_existing_same_name_sibling() {
    let temp = TempDir::new().unwrap();
    let game = temp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let state_path = get_state_path(game, cfg);

    let first = create_folder_op(game, &state_path, "ImprovedRogue", None, cfg).unwrap();
    let second = create_folder_op(game, &state_path, "ImprovedRogue", None, cfg).unwrap();

    assert_eq!(first.id, second.id);
    let state = read_state(&state_path).unwrap();
    assert_eq!(state.folders.len(), 1);
}

// ── PD2 multi-target engine ───────────────────────────────────────────────

#[test]
fn pd2_engine_has_two_targets() {
    let cfg = engine_for_game("pd2").unwrap();
    assert_eq!(cfg.targets.len(), 2);
    assert_eq!(cfg.targets[0].tag, "mods");
    assert_eq!(cfg.targets[1].tag, "mod_overrides");
}

// ── RAID single blanket-accept engine ─────────────────────────────────────
// RAID's loader reads both BLT script mods and asset packs from one mods/<name>/ folder
// (assets/mod_overrides was removed), so the engine is a single blanket-accept target that
// excludes only BLT infrastructure dirs. See the raid game package.

#[test]
fn raid_engine_has_single_blanket_mods_target() {
    let cfg = engine_for_game("raid").unwrap();
    assert_eq!(cfg.targets.len(), 1);
    assert_eq!(cfg.targets[0].tag, "mods");
    // Blanket-accept: no markers, so every non-infra folder in mods/ is a user mod.
    match &cfg.targets[0].unit {
        super::engine::ModUnit::Directory {
            entry_markers,
            scan_markers,
            excluded_names,
            ..
        } => {
            assert!(entry_markers.is_empty());
            assert!(scan_markers.is_empty());
            for infra in crate::game_package::DIESEL_INFRA_FOLDERS {
                assert!(excluded_names.contains(infra), "missing exclusion: {infra}");
            }
        }
        _ => panic!("RAID mods target must be a Directory unit"),
    }
}

#[test]
fn raid_classify_script_and_asset_mods_all_route_to_mods() {
    // A BLT script mod (supermod.xml), a legacy RaidBLT mod (mod.xml), and a marker-less asset
    // pack (soundbanks/) all install into the one mods target (primary tag, location None).
    let names: Vec<String> = [
        "WolfgangHUD/supermod.xml",
        "CarryStacker/mod.xml",
        "CODWW2Soundpack/soundbanks/weapon_thompson.bnk",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let dirs = classify_archive_dirs(&names, engine_for_game("raid").unwrap());
    assert_eq!(dirs.len(), 3);
    assert_eq!(tag_of(&dirs, "WolfgangHUD"), Some(&None));
    assert_eq!(tag_of(&dirs, "CarryStacker"), Some(&None));
    assert_eq!(tag_of(&dirs, "CODWW2Soundpack"), Some(&None));
}

// ── classify_archive_dirs ────────────────────────────────────────────────

fn classify(names: &[&str]) -> Vec<(String, Option<String>)> {
    let owned: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    classify_archive_dirs(&owned, engine_for_game("pd2").unwrap())
}

fn tag_of<'a>(v: &'a [(String, Option<String>)], dir: &str) -> Option<&'a Option<String>> {
    v.iter().find(|(d, _)| d == dir).map(|(_, t)| t)
}

#[test]
fn classify_single_beardlib_mod_routes_to_primary() {
    let dirs = classify(&["MyMod/main.xml", "MyMod/assets/x.texture"]);
    assert_eq!(dirs, vec![("MyMod".to_string(), None)]);
}

#[test]
fn classify_single_blt_mod_routes_to_primary() {
    let dirs = classify(&["MyMod/mod.txt", "MyMod/lua/x.lua"]);
    assert_eq!(dirs, vec![("MyMod".to_string(), None)]);
}

#[test]
fn classify_single_override_mod_routes_to_overrides() {
    let dirs = classify(&["MyOverride/guis/x.texture"]);
    assert_eq!(
        dirs,
        vec![("MyOverride".to_string(), Some("mod_overrides".to_string()))]
    );
}

#[test]
fn classify_multiple_overrides_all_secondary() {
    let dirs = classify(&["OverrideA/guis/a.texture", "OverrideB/units/b.unit"]);
    assert_eq!(
        tag_of(&dirs, "OverrideA"),
        Some(&Some("mod_overrides".into()))
    );
    assert_eq!(
        tag_of(&dirs, "OverrideB"),
        Some(&Some("mod_overrides".into()))
    );
}

#[test]
fn classify_skips_macos_resource_forks_beside_an_override() {
    // ModWorkshop PD2 mod 17758, file 3150, as zipped on macOS.
    let dirs = classify(&[
        "MGS3 Time Window Mod/soundbanks/streamed/music/.DS_Store",
        "__MACOSX/MGS3 Time Window Mod/soundbanks/streamed/music/._.DS_Store",
        "MGS3 Time Window Mod/soundbanks/streamed/music/47223761.stream",
        "__MACOSX/MGS3 Time Window Mod/soundbanks/streamed/music/._47223761.stream",
        "__MACOSX/MGS3 Time Window Mod/._soundbanks",
        "__MACOSX/._MGS3 Time Window Mod",
    ]);
    assert_eq!(
        dirs,
        vec![(
            "MGS3 Time Window Mod".to_string(),
            Some("mod_overrides".to_string())
        )]
    );
}

#[test]
fn classify_skips_macos_resource_forks_beside_a_marker_mod() {
    let dirs = classify(&[
        "MyMod/mod.txt",
        "MyMod/lua/x.lua",
        "__MACOSX/MyMod/._mod.txt",
        "__MACOSX/MyMod/lua/._x.lua",
        "__MACOSX/._MyMod",
    ]);
    assert_eq!(dirs, vec![("MyMod".to_string(), None)]);
}

#[test]
fn classify_keeps_a_folder_that_only_resembles_resource_forks() {
    let dirs = classify(&["__MACOSX_textures/guis/x.texture"]);
    assert_eq!(
        dirs,
        vec![(
            "__MACOSX_textures".to_string(),
            Some("mod_overrides".to_string())
        )]
    );
}

#[test]
fn classify_mixed_modpack_routes_each_dir_to_its_target() {
    // RAMP-shaped: a wrapper with a "mods" folder and an "overrides" folder; the overrides
    // folder mixes BeardLib mods (they have main.xml, so they go to mods/) and asset-only dirs.
    let dirs = classify(&[
        "Pack/mods folder/BeardlibMod/main.xml",
        "Pack/mods folder/BltMod/mod.txt",
        "Pack/overrides folder/BeardlibOverride/main.xml",
        "Pack/overrides folder/AssetMod/guis/x.texture",
        "Pack/overrides folder/AssetMod2/units/y.unit",
    ]);
    // Marker dirs go to primary (mods), regardless of which folder they were packaged in.
    assert_eq!(tag_of(&dirs, "Pack/mods folder/BeardlibMod"), Some(&None));
    assert_eq!(tag_of(&dirs, "Pack/mods folder/BltMod"), Some(&None));
    assert_eq!(
        tag_of(&dirs, "Pack/overrides folder/BeardlibOverride"),
        Some(&None)
    );
    // Marker-less sibling dirs go to overrides.
    assert_eq!(
        tag_of(&dirs, "Pack/overrides folder/AssetMod"),
        Some(&Some("mod_overrides".into()))
    );
    assert_eq!(
        tag_of(&dirs, "Pack/overrides folder/AssetMod2"),
        Some(&Some("mod_overrides".into()))
    );
}

#[test]
fn classify_excludes_wrapper_and_nested_paths() {
    let dirs = classify(&[
        "Pack/mods folder/BltMod/mod.txt",
        "Pack/overrides folder/AssetMod/guis/x.texture",
    ]);
    // The wrapper and the destination folders (ancestors of mod dirs) are never installed.
    assert_eq!(tag_of(&dirs, "Pack"), None);
    assert_eq!(tag_of(&dirs, "Pack/mods folder"), None);
    assert_eq!(tag_of(&dirs, "Pack/overrides folder"), None);
    // Nested content under an override mod is not a separate mod.
    assert_eq!(tag_of(&dirs, "Pack/overrides folder/AssetMod/guis"), None);
    assert_eq!(dirs.len(), 2);
}

#[test]
fn classify_empty_archive_is_empty() {
    assert!(classify(&["readme.txt"]).is_empty());
}

#[test]
fn classify_unwraps_inner_mod_overrides_segment() {
    // HQ-Inventory-Icons shape: an override mod re-wrapped inside its own
    // assets/mod_overrides/<name>, sitting next to an inner BLT mod with a marker.
    let dirs = classify(&[
        "Pack/overrides folder/HQ/assets/mod_overrides/HQ/guis/x.texture",
        "Pack/overrides folder/HQ/mods/HQ/mod.txt",
    ]);
    // The asset half installs un-nested (the dir inside the segment, not the outer wrapper).
    assert_eq!(
        tag_of(&dirs, "Pack/overrides folder/HQ/assets/mod_overrides/HQ"),
        Some(&Some("mod_overrides".into()))
    );
    // The inner BLT mod still routes to mods/.
    assert_eq!(
        tag_of(&dirs, "Pack/overrides folder/HQ/mods/HQ"),
        Some(&None)
    );
    // The outer wrapper is never installed directly (would double-nest).
    assert_eq!(tag_of(&dirs, "Pack/overrides folder/HQ"), None);
    assert_eq!(dirs.len(), 2);
}

#[test]
fn classify_mixes_bare_and_wrapped_overrides() {
    let dirs = classify(&[
        "Pack/mods folder/BltMod/mod.txt",
        "Pack/overrides folder/Bare/units/x.unit",
        "Pack/overrides folder/Wrapped/assets/mod_overrides/Wrapped/guis/y.texture",
    ]);
    assert_eq!(tag_of(&dirs, "Pack/mods folder/BltMod"), Some(&None));
    assert_eq!(
        tag_of(&dirs, "Pack/overrides folder/Bare"),
        Some(&Some("mod_overrides".into()))
    );
    assert_eq!(
        tag_of(
            &dirs,
            "Pack/overrides folder/Wrapped/assets/mod_overrides/Wrapped"
        ),
        Some(&Some("mod_overrides".into()))
    );
    assert_eq!(tag_of(&dirs, "Pack/overrides folder/Wrapped"), None);
    assert_eq!(dirs.len(), 3);
}

#[test]
fn classify_ignores_beardlib_internal_overrides() {
    // A BeardLib mod (has main.xml) that carries its own assets/mod_overrides internally must
    // stay a single mods/ mod, because its internals are not separate override mods.
    let dirs = classify(&[
        "Pack/mods folder/BeardMod/main.xml",
        "Pack/mods folder/BeardMod/assets/mod_overrides/Internal/x.texture",
    ]);
    assert_eq!(dirs, vec![("Pack/mods folder/BeardMod".to_string(), None)]);
}

// ── ue4ss_mods target ──────────────────────────────────────────────────────

#[test]
fn classify_ue4ss_submod_routes_to_ue4ss_mods_tag() {
    // Scripts/main.lua is a nested marker, so classification must resolve to the mod's own
    // folder (Mods/CoolMod), not the Scripts/ subfolder the marker actually lives in.
    let names = vec!["Mods/CoolMod/Scripts/main.lua".to_string()];
    let dirs = classify_archive_dirs(&names, engine_for_game("cb").unwrap());
    assert_eq!(
        dirs,
        vec![("Mods/CoolMod".to_string(), Some("ue4ss_mods".to_string()))]
    );
}

#[test]
fn target_for_ue4ss_mods_resolves_on_both_games() {
    for game_id in ["cb", "pd3"] {
        let cfg = engine_for_game(game_id).unwrap();
        let target = cfg.target_for(Some("ue4ss_mods"));
        assert_eq!(target.tag, "ue4ss_mods");
        assert!(target.is_directory_unit());
    }
}

#[tokio::test]
async fn find_untracked_paks_excludes_bundled_ue4ss_submods() {
    let tmp = TempDir::new().unwrap();
    let mods_dir = tmp
        .path()
        .join("CrimeBoss")
        .join("Binaries")
        .join("Win64")
        .join("Mods");
    let make_lua_mod = |name: &str| {
        let dir = mods_dir.join(name).join("Scripts");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.lua"), b"-- mod").unwrap();
    };
    make_lua_mod("ActorDumperMod"); // bundled framework internal, must be excluded
    make_lua_mod("CoolMod"); // a genuine user sub-mod, must be reported

    let cfg = engine_for_game("cb").unwrap();
    let results = find_untracked_paks(tmp.path().to_str().unwrap(), &HashSet::new(), cfg).await;
    let ue4ss_results: Vec<_> = results
        .iter()
        .filter(|(_, _, loc)| loc.as_deref() == Some("ue4ss_mods"))
        .collect();

    assert_eq!(ue4ss_results.len(), 1);
    assert_eq!(ue4ss_results[0].0, "CoolMod");
}

#[test]
fn reconcile_state_purges_already_tracked_bundled_ue4ss_submods() {
    // Simulates state.json entries collected by an earlier ambient scan, before excluded_names
    // existed. The marker file is still genuinely on disk, so the scan_markers-presence check
    // alone would never catch these; only the excluded_names check does.
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);

    let mods_dir = tmp
        .path()
        .join("CrimeBoss")
        .join("Binaries")
        .join("Win64")
        .join("Mods");
    for name in ["ActorDumperMod", "CoolMod"] {
        let dir = mods_dir.join(name).join("Scripts");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.lua"), b"-- mod").unwrap();
    }

    let stale_entry = |filename: &str| InstalledMod {
        uid: filename.to_string(),
        id: -1,
        name: filename.to_string(),
        filename: filename.to_string(),
        enabled: true,
        location: Some("ue4ss_mods".to_string()),
        ..InstalledMod::default()
    };
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![stale_entry("ActorDumperMod"), stale_entry("CoolMod")],
        },
    )
    .unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    let names: Vec<&str> = state.mods.iter().map(|m| m.filename.as_str()).collect();
    assert_eq!(names, vec!["CoolMod"]);
}

#[test]
fn reconcile_state_recovers_source_identity_from_uid() {
    // Entries written before remote_id existed carry their identity only in the
    // uid ({source}:{mod_id}:{file_id}); reconcile parses it back and persists.
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let sp = get_state_path(game, cfg);

    let nexus_entry = InstalledMod {
        uid: "nexus:123:456".to_string(),
        id: -123,
        name: "Nexus Mod".to_string(),
        filename: "nexus_mod.pak".to_string(),
        enabled: true,
        source: "nexus".to_string(),
        file_id: Some(456),
        ..InstalledMod::default()
    };
    let workshop_entry = InstalledMod {
        uid: "789".to_string(),
        id: 42,
        name: "Workshop Mod".to_string(),
        filename: "workshop_mod.pak".to_string(),
        enabled: true,
        file_id: Some(789),
        ..InstalledMod::default()
    };
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![nexus_entry, workshop_entry],
        },
    )
    .unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    let nexus = state.mods.iter().find(|m| m.source == "nexus").unwrap();
    assert_eq!(nexus.remote_id.as_deref(), Some("123"));
    assert_eq!(nexus.file_remote_id.as_deref(), Some("456"));
    // The workshop entry's old id (42) WAS its real modworkshop id, before id became
    // opaque for every source, so reconcile backfills remote_id from it directly (no
    // SHA256/name re-derivation) and only then re-derives id as the opaque local key.
    let workshop = state.mods.iter().find(|m| m.uid == "789").unwrap();
    assert_eq!(workshop.remote_id.as_deref(), Some("42"));
    assert_eq!(workshop.file_remote_id, None);

    // Persisted, so the parse never needs to run for these entries again.
    let saved = read_state(&sp).unwrap();
    let nexus = saved.mods.iter().find(|m| m.source == "nexus").unwrap();
    assert_eq!(nexus.remote_id.as_deref(), Some("123"));
    assert_eq!(nexus.file_remote_id.as_deref(), Some("456"));
}

#[test]
fn reconcile_state_drops_placeholder_catalog_links_from_dropped_archives() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let sp = get_state_path(game, cfg);

    // The shape a two-folder archive named mods.zip was recorded with.
    let dropped = |folder: &str, stem: &str| InstalledMod {
        uid: format!("-3357105_{stem}"),
        name: "mods".to_string(),
        filename: folder.to_string(),
        enabled: true,
        file_id: Some(-3357105),
        ..InstalledMod::from_catalog(
            "modworkshop",
            "-3357105".to_string(),
            IdentityEvidence::InstallProvenance,
        )
    };
    let catalog = InstalledMod {
        uid: "61234".to_string(),
        name: "VanillaHUD Plus".to_string(),
        filename: "VanillaHUD Plus".to_string(),
        enabled: true,
        file_id: Some(61234),
        ..InstalledMod::from_catalog(
            "modworkshop",
            "25629".to_string(),
            IdentityEvidence::InstallProvenance,
        )
    };
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![
                dropped("Biglobby-3-1.0.1", "Biglobby-3-1.0"),
                dropped("PAYDAY2Versus", "PAYDAY2Versus"),
                catalog,
            ],
        },
    )
    .unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    for folder in ["Biglobby-3-1.0.1", "PAYDAY2Versus"] {
        let m = state.mods.iter().find(|m| m.filename == folder).unwrap();
        assert_eq!(m.remote_id, None);
        assert!(m.identity.is_none());
        assert_eq!(m.name, folder);
        assert_eq!(m.id, hash_filename(folder));
        assert_eq!(m.file_id, Some(-3357105));
        assert_eq!(m.update_status, UpdateStatus::Unknown);
    }
    let catalog = state.mods.iter().find(|m| m.uid == "61234").unwrap();
    assert_eq!(catalog.remote_id.as_deref(), Some("25629"));
    assert!(catalog.identity.is_some());
}

#[test]
fn reconcile_state_never_reads_a_local_package_uid_as_a_catalog_link() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let sp = get_state_path(game, cfg);

    let fresh = InstalledMod {
        uid: "local:-123:entry:Hard/Payload_P.pak".to_string(),
        id: hash_filename("Payload_P.pak"),
        name: "Pack".to_string(),
        filename: "Payload_P.pak".to_string(),
        enabled: true,
        source: "local".to_string(),
        ..InstalledMod::default()
    };
    let read_back = InstalledMod {
        uid: "local:-123:entry:Soft/Payload_S.pak".to_string(),
        name: "Pack".to_string(),
        filename: "Payload_S.pak".to_string(),
        enabled: true,
        file_remote_id: Some("entry:Soft/Payload_S.pak".to_string()),
        ..InstalledMod::from_catalog(
            "local",
            "-123".to_string(),
            IdentityEvidence::CatalogReference,
        )
    };
    let zero = InstalledMod {
        uid: "zero.pak".to_string(),
        id: 0,
        name: "Zero".to_string(),
        filename: "zero.pak".to_string(),
        enabled: true,
        ..InstalledMod::default()
    };
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![fresh, read_back, zero],
        },
    )
    .unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    for m in &state.mods {
        assert_eq!(m.remote_id, None, "{}", m.uid);
        assert!(m.identity.is_none(), "{}", m.uid);
    }
    let read_back = state
        .mods
        .iter()
        .find(|m| m.filename == "Payload_S.pak")
        .unwrap();
    assert_eq!(read_back.id, hash_filename("Payload_S.pak"));
    assert_eq!(read_back.file_remote_id, None);
    assert_eq!(read_back.source, "local");
}

#[test]
fn reconcile_state_leaves_unparsable_source_uid_alone() {
    // A non-modworkshop entry whose uid does not carry the {source}:{mod}:{file}
    // shape stays unmigrated rather than gaining a guessed identity.
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let sp = get_state_path(game, cfg);

    let entry = InstalledMod {
        uid: "odd-uid".to_string(),
        id: -7,
        name: "Odd".to_string(),
        filename: "odd.pak".to_string(),
        enabled: true,
        source: "nexus".to_string(),
        ..InstalledMod::default()
    };
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![entry],
        },
    )
    .unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    assert_eq!(state.mods[0].remote_id, None);
    assert_eq!(state.mods[0].file_remote_id, None);
}

#[test]
fn reconcile_state_backfills_remote_id_for_a_legacy_modworkshop_entry_without_touching_version() {
    // Reproduces the upgrade path for every existing user: a modworkshop mod installed
    // before remote_id existed for that source has a real positive id and no remote_id at
    // all. Without the backfill, upgrade_negative_ids (identify.rs) can't tell that apart
    // from "genuinely never identified" and would run its fuzzy SHA256/name fallback on
    // it: the name-match branch specifically wipes the version and marks it Outdated,
    // which must not happen here since this entry was already correctly identified.
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let sp = get_state_path(game, cfg);

    let legacy = InstalledMod {
        uid: "100088".to_string(),
        id: 58065,
        name: "Alternative RinoHUD Icons".to_string(),
        version: "1.2.1".to_string(),
        filename: "alt_rinohud.pak".to_string(),
        enabled: true,
        file_id: Some(100088),
        sha256: Some("nomatchhere".to_string()),
        ..InstalledMod::default()
    };
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![legacy],
        },
    )
    .unwrap();

    let mut state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    let expected_id = crate::commands::sources::source_native_local_id("modworkshop", "58065");
    assert_eq!(state.mods[0].remote_id.as_deref(), Some("58065"));
    assert_eq!(state.mods[0].id, expected_id);
    assert_eq!(
        state.mods[0].version, "1.2.1",
        "backfill must not touch version"
    );
    assert_eq!(state.mods[0].update_status, UpdateStatus::Known);

    // The scenario that motivated this: an empty index (or a genuine SHA256/name miss)
    // must not retroactively "re-identify" an already-identified entry.
    let conn = setup_identify_index();
    let changed = super::identify::upgrade_negative_ids_with_index(
        &conn,
        "",
        engine_for_game("pd3").unwrap(),
        &[],
        &mut state.mods,
    );
    assert!(!changed);
    assert_eq!(state.mods[0].version, "1.2.1");
    assert_eq!(state.mods[0].update_status, UpdateStatus::Known);
}

#[test]
fn reconcile_state_repairs_a_source_native_id_wrongly_promoted_to_modworkshop() {
    // Reproduces a real corrupted save: an older, unguarded upgrade_negative_ids let a
    // Nexus-installed mod's id drift to a modworkshop id (an exact SHA256 match against a
    // cross-posted file), while source and remote_id stayed "nexus" and "52". The sign of id is
    // what a Nexus mod's card badge and its own per-source update check both rely on, so a
    // stuck-positive id needs an active repair, not just a guard against new occurrences.
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let sp = get_state_path(game, cfg);

    let expected_id = crate::commands::sources::source_native_local_id("nexus", "52");
    let corrupted = InstalledMod {
        uid: "nexus:52:640".to_string(),
        id: 55809,
        name: "RinoHud".to_string(),
        filename: "rinohud.pak".to_string(),
        enabled: true,
        source: "nexus".to_string(),
        remote_id: Some("52".to_string()),
        file_remote_id: Some("640".to_string()),
        file_id: Some(640),
        ..InstalledMod::default()
    };
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![corrupted],
        },
    )
    .unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    assert_eq!(state.mods[0].id, expected_id);
    assert_eq!(state.mods[0].name, "RinoHud", "only id is repaired");

    // Persisted, so the repair never needs to run again for this entry.
    let saved = read_state(&sp).unwrap();
    assert_eq!(saved.mods[0].id, expected_id);
}

#[test]
fn reconcile_state_leaves_a_correct_source_native_id_alone() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let sp = get_state_path(game, cfg);

    let expected_id = crate::commands::sources::source_native_local_id("nexus", "52");
    let entry = InstalledMod {
        uid: "nexus:52:640".to_string(),
        id: expected_id,
        name: "RinoHud".to_string(),
        filename: "rinohud.pak".to_string(),
        enabled: true,
        source: "nexus".to_string(),
        remote_id: Some("52".to_string()),
        file_remote_id: Some("640".to_string()),
        ..InstalledMod::default()
    };
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![entry],
        },
    )
    .unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    assert_eq!(state.mods[0].id, expected_id);
}

// Upgrading unidentified mods.

fn setup_identify_index() -> IdentificationIndex {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "
        CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE sources (id INTEGER PRIMARY KEY, game_id INTEGER);
        CREATE TABLE mods (id INTEGER PRIMARY KEY, source_id INTEGER, remote_id INTEGER, name TEXT);
        CREATE TABLE files (id INTEGER PRIMARY KEY, mod_id INTEGER, remote_id INTEGER, sha256 TEXT, version TEXT, entry_name TEXT NOT NULL DEFAULT '');

        INSERT INTO games VALUES (1, 'PAYDAY 3');
        INSERT INTO sources VALUES (1, 1);
        INSERT INTO mods VALUES (1, 1, 55809, 'Alternative RinoHUD Icons');
        INSERT INTO files VALUES (1, 1, 640, 'crosspostedsha', '1.2.2', '');
        ",
    )
    .unwrap();
    IdentificationIndex::from_connection(conn)
}

#[test]
fn upgrade_negative_ids_never_promotes_a_source_native_entry_even_on_an_exact_sha256_hit() {
    // A Nexus-installed file that happens to byte-match a modworkshop file (a real
    // cross-post) must not have its id reassigned to that modworkshop mod's id, since the
    // corruption this reproduces: same sha256, entry ends up positive while source and
    // remote_id still say "nexus", desyncing its card badge and its own update check.
    let conn = setup_identify_index();
    let mut mods = vec![InstalledMod {
        uid: "nexus:52:640".to_string(),
        id: -52,
        name: "RinoHud".to_string(),
        filename: "rinohud.pak".to_string(),
        enabled: true,
        source: "nexus".to_string(),
        remote_id: Some("52".to_string()),
        file_remote_id: Some("640".to_string()),
        sha256: Some("crosspostedsha".to_string()),
        ..InstalledMod::default()
    }];
    let changed = super::identify::upgrade_negative_ids_with_index(
        &conn,
        "",
        engine_for_game("pd3").unwrap(),
        &[],
        &mut mods,
    );
    assert!(!changed);
    assert_eq!(mods[0].id, -52);
    assert_eq!(mods[0].name, "RinoHud");
}

#[test]
fn upgrade_negative_ids_still_upgrades_a_genuinely_unidentified_entry_by_sha256() {
    let conn = setup_identify_index();
    let mut mods = vec![InstalledMod {
        uid: "rinohud.pak".to_string(),
        id: -1,
        name: "some_local_pak".to_string(),
        filename: "rinohud.pak".to_string(),
        enabled: true,
        sha256: Some("crosspostedsha".to_string()),
        ..InstalledMod::default()
    }];
    let changed = super::identify::upgrade_negative_ids_with_index(
        &conn,
        "",
        engine_for_game("pd3").unwrap(),
        &[],
        &mut mods,
    );
    assert!(changed);
    assert_eq!(mods[0].remote_id.as_deref(), Some("55809"));
    assert_eq!(
        mods[0].id,
        crate::commands::sources::source_native_local_id("modworkshop", "55809")
    );
    assert_eq!(mods[0].name, "Alternative RinoHUD Icons");
    let identity = mods[0].identity.as_ref().unwrap();
    assert_eq!(identity.namespace, "modworkshop");
    assert_eq!(identity.key, "55809");
    assert_eq!(identity.evidence, IdentityEvidence::CatalogHash);
}

#[test]
fn upgrade_negative_ids_records_a_name_match_as_a_name_match() {
    // The same operation that establishes the reference records how it found it: a title
    // match is not a confirmed file, and nothing downstream may read it as one. The mod
    // already knew what it was locally, and the catalog reference now takes over the key.
    let conn = setup_identify_index();
    let mut mods = vec![InstalledMod {
        uid: "alternative_rinohud_icons.pak".to_string(),
        id: -1,
        name: "Alternative RinoHUD Icons".to_string(),
        filename: "alternative_rinohud_icons.pak".to_string(),
        enabled: true,
        sha256: Some("no-longer-the-current-file".to_string()),
        identity: Some(super::identity::ModIdentity::new(
            "updates.hoppip.at",
            "rinohud-icons",
            IdentityEvidence::UpdaterNamespace,
        )),
        ..InstalledMod::default()
    }];

    let changed = super::identify::upgrade_negative_ids_with_index(
        &conn,
        "",
        engine_for_game("pd3").unwrap(),
        &[],
        &mut mods,
    );

    assert!(changed);
    let identity = mods[0].identity.as_ref().unwrap();
    assert_eq!(identity.namespace, "modworkshop");
    assert_eq!(identity.key, "55809");
    assert_eq!(identity.evidence, IdentityEvidence::CatalogName);
    assert_eq!(identity.confidence, IdentityConfidence::Strong);
}

#[test]
fn a_tracked_mod_can_be_identified_by_its_declared_name() {
    let game = TempDir::new().unwrap();
    let folder = "PD2-DiscordRichPresence-main";
    make_mod_dir(
        game.path(),
        None,
        folder,
        "mod.txt",
        r#"{"name":"Discord Rich Presence"}"#,
    );
    let conn = make_index();
    conn.conn
        .execute_batch(
            "INSERT INTO mods VALUES (1, 2, 55704, 'Discord Rich Presence');
         INSERT INTO files VALUES (1, 1, 2629, 'currentsha', '1.16', 'x/mod.txt');",
        )
        .unwrap();
    let mut mods = [InstalledMod {
        uid: folder.to_string(),
        id: -1,
        name: folder.to_string(),
        filename: folder.to_string(),
        enabled: true,
        sha256: Some("installedsha".to_string()),
        ..InstalledMod::default()
    }];

    let changed = upgrade_negative_ids_with_index(
        &conn,
        game.path().to_str().unwrap(),
        engine_for_game("pd2").unwrap(),
        &[],
        &mut mods,
    );

    assert!(changed);
    assert_eq!(mods[0].remote_id.as_deref(), Some("55704"));
    assert_eq!(mods[0].update_status, UpdateStatus::Outdated);
    assert_eq!(
        mods[0].identity.as_ref().unwrap().evidence,
        IdentityEvidence::CatalogName
    );
}

#[test]
fn an_install_records_its_own_provenance() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let sp = get_state_path(game, cfg);
    let src = tmp.path().join("staged").join("Celer");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("mod.txt"), b"{\"name\":\"Celer\"}").unwrap();

    // The record install_mod builds once the ModWorkshop id is known.
    let mod_data = InstalledMod {
        uid: "700".into(),
        name: "Celer".into(),
        version: "55".into(),
        filename: "Celer".into(),
        enabled: true,
        file_id: Some(700),
        ..InstalledMod::from_catalog(
            "modworkshop",
            "25629".into(),
            IdentityEvidence::InstallProvenance,
        )
    };

    install_mod_from_path(game, &sp, mod_data, &src, None, cfg, cfg.primary()).unwrap();

    let saved = read_state(&sp).unwrap().mods.into_iter().next().unwrap();
    assert_eq!(saved.source, "modworkshop");
    assert_eq!(saved.remote_id.as_deref(), Some("25629"));
    assert_eq!(
        saved.id,
        crate::commands::sources::source_native_local_id("modworkshop", "25629")
    );
    let identity = saved.identity.unwrap();
    assert_eq!(identity.namespace, "modworkshop");
    assert_eq!(identity.key, "25629");
    assert_eq!(identity.evidence, IdentityEvidence::InstallProvenance);
    assert_eq!(identity.confidence, IdentityConfidence::Exact);
}

#[test]
fn reinstalling_a_superblt_folder_mod_drops_files_the_new_version_removed() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let sp = get_state_path(game, cfg);
    let record = InstalledMod {
        uid: "700".into(),
        name: "Celer".into(),
        filename: "Celer".into(),
        enabled: true,
        file_id: Some(700),
        ..InstalledMod::default()
    };

    let old = tmp.path().join("old").join("Celer");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("mod.txt"), b"{}").unwrap();
    fs::write(old.join("removed.lua"), b"").unwrap();
    install_mod_from_path(game, &sp, record.clone(), &old, None, cfg, cfg.primary()).unwrap();

    let new = tmp.path().join("new").join("Celer");
    fs::create_dir_all(&new).unwrap();
    fs::write(new.join("mod.txt"), b"{}").unwrap();
    install_mod_from_path(game, &sp, record, &new, None, cfg, cfg.primary()).unwrap();

    let installed = active_mod_path(game, "Celer", None, cfg.primary());
    assert!(installed.join("mod.txt").exists());
    assert!(!installed.join("removed.lua").exists());
}

#[test]
fn regroup_by_name_suffix_skips_entries_with_source_identity() {
    let base_id = crate::commands::sources::source_native_local_id("modworkshop", "100");
    let base = InstalledMod {
        uid: "100".to_string(),
        id: base_id,
        remote_id: Some("100".to_string()),
        name: "Cool Mod".to_string(),
        filename: "cool_mod.pak".to_string(),
        enabled: true,
        ..InstalledMod::default()
    };
    let unidentified = InstalledMod {
        uid: "cool_mod_2".to_string(),
        id: -5,
        name: "Cool Mod 456".to_string(),
        filename: "cool_mod_2.pak".to_string(),
        enabled: true,
        ..InstalledMod::default()
    };
    let sourced = InstalledMod {
        uid: "nexus:9:9".to_string(),
        id: -9,
        name: "Cool Mod 789".to_string(),
        filename: "cool_mod_3.pak".to_string(),
        enabled: true,
        source: "nexus".to_string(),
        remote_id: Some("9".to_string()),
        file_remote_id: Some("9".to_string()),
        ..InstalledMod::default()
    };

    let mut mods = vec![base, unidentified, sourced];
    super::identify::regroup_negative_ids_by_name_suffix(&mut mods);

    assert_eq!(mods[1].id, base_id);
    assert_eq!(mods[2].id, -9);
}

// ── host-mod pack detection ───────────────────────────────────────────────

fn detect_host(names: &[&str]) -> Option<super::host_mods::HostPackMatch> {
    let owned: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    super::host_mods::detect_host_pack(&owned)
}

#[test]
fn detect_menu_background_pack() {
    let m = detect_host(&[
        "Nijigaku Original Ten/standard.png",
        "Nijigaku Original Ten/loading.png",
        "Nijigaku Original Ten/briefing.png",
        "Nijigaku Original Ten/crimenet.png",
        "Nijigaku Original Ten/endscreen.png",
        "Nijigaku Original Ten/loot.png",
    ])
    .expect("should detect a Menu Backgrounds set");
    assert_eq!(m.host.host_mod_id, 17160);
    assert_eq!(m.dirs, vec!["Nijigaku Original Ten".to_string()]);
}

#[test]
fn detect_menu_background_pack_with_wrapper() {
    let m = detect_host(&[
        "Pack/My Set/standard.png",
        "Pack/My Set/crimenet.png",
        "Pack/My Set/briefing.png",
    ])
    .expect("wrapped set should still be detected");
    assert_eq!(m.dirs, vec!["Pack/My Set".to_string()]);
}

#[test]
fn detect_multiple_background_sets() {
    let m = detect_host(&[
        "SetA/standard.png",
        "SetA/crimenet.png",
        "SetA/briefing.png",
        "SetB/standard.dds",
        "SetB/loading.dds",
        "SetB/endscreen.dds",
    ])
    .expect("two sets");
    assert_eq!(m.dirs, vec!["SetA".to_string(), "SetB".to_string()]);
}

#[test]
fn detect_rejects_below_min_matches() {
    assert!(detect_host(&["My Set/standard.png", "My Set/crimenet.png"]).is_none());
}

#[test]
fn detect_rejects_real_override_mod() {
    assert!(
        detect_host(&[
            "Cool Texture Mod/guis/textures/pd2/x.texture",
            "Cool Texture Mod/units/y.unit",
        ])
        .is_none()
    );
}

#[test]
fn detect_rejects_mod_with_marker() {
    // Has a marker, so it is a real mod even though it carries background-named images.
    assert!(
        detect_host(&[
            "Some Mod/mod.txt",
            "Some Mod/standard.png",
            "Some Mod/crimenet.png",
            "Some Mod/briefing.png",
        ])
        .is_none()
    );
}

#[test]
fn detect_ignores_non_image_signature_files() {
    // Right names, wrong (non-image) extensions, so not a background set.
    assert!(detect_host(&["Set/standard.lua", "Set/crimenet.txt", "Set/briefing.json",]).is_none());
}

// ── is_unplaceable_pack ───────────────────────────────────────────────────

fn unplaceable(names: &[&str]) -> bool {
    is_unplaceable_pack(
        &names.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        &[],
    )
}

#[test]
fn unplaceable_flags_loose_media_pack() {
    // A background set: a folder of loose images, no nesting, no marker.
    assert!(unplaceable(&[
        "Nijigaku Original Ten/standard.png",
        "Nijigaku Original Ten/loot.png"
    ]));
}

#[test]
fn unplaceable_allows_real_override() {
    // Files nested under a category dir, so a placeable asset-override mod.
    assert!(!unplaceable(&["3D weapon rails/units/x.unit"]));
}

#[test]
fn unplaceable_allows_marker_mod() {
    assert!(!unplaceable(&["Some Mod/mod.txt", "Some Mod/standard.png"]));
}

// ── host-pack install / tracking ──────────────────────────────────────────

#[test]
fn parse_host_location_roundtrip() {
    use super::host_mods::parse_host_location;
    assert_eq!(
        parse_host_location("host:17160:Assets"),
        Some((17160, "Assets".to_string()))
    );
    assert_eq!(parse_host_location("mod_overrides"), None);
    assert_eq!(parse_host_location("host:abc:Assets"), None);
}

/// A game dir with Menu Backgrounds (id 17160) installed at mods/Menu Backgrounds, plus a zip
/// holding one background set. Returns (tempdir, state_path, zip).
fn host_fixture() -> (TempDir, std::path::PathBuf, NamedTempFile) {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path();
    let cfg = engine_for_game("pd2").unwrap();
    let host_dir = game.join("mods").join("Menu Backgrounds");
    fs::create_dir_all(&host_dir).unwrap();
    fs::write(host_dir.join("main.xml"), b"").unwrap();
    let sp = get_state_path(game.to_str().unwrap(), cfg);
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![InstalledMod {
                uid: "Menu Backgrounds".into(),
                id: 17160,
                remote_id: Some("17160".into()),
                name: "Menu Backgrounds".into(),
                filename: "Menu Backgrounds".into(),
                enabled: true,
                ..InstalledMod::default()
            }],
        },
    )
    .unwrap();
    let zip = make_zip(&[
        ("My Set/standard.png", b"a"),
        ("My Set/crimenet.png", b"b"),
        ("My Set/briefing.png", b"c"),
    ]);
    (tmp, sp, zip)
}

fn bg_mod_data() -> InstalledMod {
    InstalledMod {
        id: 57135,
        remote_id: Some("57135".into()),
        name: "BG Mod".into(),
        version: "1".into(),
        file_id: Some(999),
        location: Some("host:17160:Assets".into()),
        ..InstalledMod::default()
    }
}

#[test]
fn install_host_pack_op_places_set_and_records() {
    let (tmp, sp, zip) = host_fixture();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    install_host_pack_op(game, &sp, zip.path(), "My Set", bg_mod_data(), cfg).unwrap();

    // Files land un-nested under the host's Assets folder.
    assert!(
        tmp.path()
            .join("mods/Menu Backgrounds/Assets/My Set/standard.png")
            .exists()
    );
    // Recorded with a host location.
    let rec = read_state(&sp)
        .unwrap()
        .mods
        .into_iter()
        .find(|m| m.name == "BG Mod")
        .expect("recorded");
    assert_eq!(rec.location.as_deref(), Some("host:17160:Assets"));
    assert_eq!(rec.filename, "My Set");
}

#[test]
fn install_host_pack_op_errors_when_host_missing() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let sp = get_state_path(game, cfg);
    let zip = make_zip(&[("My Set/standard.png", b"a")]);
    let err =
        install_host_pack_op(game, &sp, zip.path(), "My Set", bg_mod_data(), cfg).unwrap_err();
    assert!(err.starts_with("HOST_MOD_MISSING:"), "{err}");
}

#[test]
fn reconcile_keeps_installed_host_pack() {
    let (tmp, sp, zip) = host_fixture();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    install_host_pack_op(game, &sp, zip.path(), "My Set", bg_mod_data(), cfg).unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    let rec = state.mods.iter().find(|m| m.name == "BG Mod").unwrap();
    assert_eq!(
        rec.missing, None,
        "installed host pack must not read as missing"
    );
}

#[test]
fn uninstall_removes_host_pack() {
    let (tmp, sp, zip) = host_fixture();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    install_host_pack_op(game, &sp, zip.path(), "My Set", bg_mod_data(), cfg).unwrap();

    uninstall_mod_op(game, &sp, "999_My Set", cfg).unwrap();

    assert!(
        !tmp.path()
            .join("mods/Menu Backgrounds/Assets/My Set")
            .exists()
    );
    assert!(read_state(&sp).unwrap().mods.iter().all(|m| m.id != 57135));
}

fn host_only_entry() -> InstalledMod {
    InstalledMod {
        uid: "Menu Backgrounds".into(),
        id: 17160,
        name: "Menu Backgrounds".into(),
        filename: "Menu Backgrounds".into(),
        enabled: true,
        ..InstalledMod::default()
    }
}

#[test]
fn discovers_untracked_host_packs_excluding_bundled() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path();
    let cfg = engine_for_game("pd2").unwrap();
    let assets = game.join("mods/Menu Backgrounds/Assets");
    fs::create_dir_all(game.join("mods/Menu Backgrounds")).unwrap();
    fs::write(game.join("mods/Menu Backgrounds/main.xml"), b"").unwrap();
    fs::create_dir_all(assets.join("The Diamond")).unwrap(); // host's bundled default
    fs::create_dir_all(assets.join("astolfo bg")).unwrap(); // user pack, active
    fs::create_dir_all(game.join("mods/disabled/host-17160/old set")).unwrap(); // user pack, disabled

    let found = find_untracked_host_packs(game.to_str().unwrap(), cfg, &[host_only_entry()], &[]);
    let names: Vec<&str> = found.iter().map(|(_, _, n, _, _)| n.as_str()).collect();
    assert!(names.contains(&"astolfo bg"));
    assert!(names.contains(&"old set"));
    assert!(
        !names.contains(&"The Diamond"),
        "bundled default must be excluded"
    );
    assert!(
        found
            .iter()
            .find(|(_, _, n, _, _)| n == "astolfo bg")
            .unwrap()
            .3
    ); // active means enabled
    assert!(
        !found
            .iter()
            .find(|(_, _, n, _, _)| n == "old set")
            .unwrap()
            .3
    ); // disabled
}

#[test]
fn skips_already_tracked_host_packs() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path();
    let cfg = engine_for_game("pd2").unwrap();
    let assets = game.join("mods/Menu Backgrounds/Assets");
    fs::create_dir_all(game.join("mods/Menu Backgrounds")).unwrap();
    fs::write(game.join("mods/Menu Backgrounds/main.xml"), b"").unwrap();
    fs::create_dir_all(assets.join("astolfo bg")).unwrap();

    let tracked = InstalledMod {
        uid: "98785_astolfo bg".into(),
        id: 39800,
        filename: "astolfo bg".into(),
        enabled: true,
        location: Some("host:17160:Assets".into()),
        ..InstalledMod::default()
    };
    let found = find_untracked_host_packs(
        game.to_str().unwrap(),
        cfg,
        &[host_only_entry(), tracked],
        &[],
    );
    assert!(
        found.is_empty(),
        "an already-tracked set must not be rediscovered"
    );
}

#[test]
fn no_host_packs_when_host_absent() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    assert!(find_untracked_host_packs(tmp.path().to_str().unwrap(), cfg, &[], &[]).is_empty());
}

#[test]
fn disable_then_enable_host_pack_moves_files() {
    let (tmp, sp, zip) = host_fixture();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    install_host_pack_op(game, &sp, zip.path(), "My Set", bg_mod_data(), cfg).unwrap();
    let active = tmp.path().join("mods/Menu Backgrounds/Assets/My Set");
    let disabled = tmp.path().join("mods/disabled/host-17160/My Set");
    assert!(active.exists() && !disabled.exists());

    disable_mod_op(game, &sp, "999_My Set", cfg, None).unwrap();
    assert!(
        !active.exists() && disabled.exists(),
        "disable moves the set out of the host"
    );
    assert!(
        !read_state(&sp)
            .unwrap()
            .mods
            .iter()
            .find(|m| m.name == "BG Mod")
            .unwrap()
            .enabled
    );

    enable_mod_op(game, &sp, "999_My Set", cfg, None).unwrap();
    assert!(
        active.exists() && !disabled.exists(),
        "enable moves the set back into the host"
    );
    assert!(
        read_state(&sp)
            .unwrap()
            .mods
            .iter()
            .find(|m| m.name == "BG Mod")
            .unwrap()
            .enabled
    );
}

#[test]
fn reconcile_keeps_disabled_host_pack() {
    let (tmp, sp, zip) = host_fixture();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    install_host_pack_op(game, &sp, zip.path(), "My Set", bg_mod_data(), cfg).unwrap();
    disable_mod_op(game, &sp, "999_My Set", cfg, None).unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    let rec = state.mods.iter().find(|m| m.name == "BG Mod").unwrap();
    assert_eq!(
        rec.missing, None,
        "a disabled host pack must not read as missing"
    );
}

#[test]
fn uninstall_removes_disabled_host_pack() {
    let (tmp, sp, zip) = host_fixture();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    install_host_pack_op(game, &sp, zip.path(), "My Set", bg_mod_data(), cfg).unwrap();
    disable_mod_op(game, &sp, "999_My Set", cfg, None).unwrap();

    uninstall_mod_op(game, &sp, "999_My Set", cfg).unwrap();

    assert!(!tmp.path().join("mods/disabled/host-17160/My Set").exists());
    assert!(read_state(&sp).unwrap().mods.iter().all(|m| m.id != 57135));
}

#[test]
fn classify_pure_wrapped_override_pack() {
    // No markers anywhere, override content wrapped in a destination segment.
    let dirs = classify(&[
        "Pack/assets/mod_overrides/Foo/guis/a.texture",
        "Pack/assets/mod_overrides/Bar/units/b.unit",
    ]);
    assert_eq!(
        tag_of(&dirs, "Pack/assets/mod_overrides/Foo"),
        Some(&Some("mod_overrides".into()))
    );
    assert_eq!(
        tag_of(&dirs, "Pack/assets/mod_overrides/Bar"),
        Some(&Some("mod_overrides".into()))
    );
    assert_eq!(tag_of(&dirs, "Pack"), None);
    assert_eq!(dirs.len(), 2);
}

// ── find_untracked_paks multi-target ─────────────────────────────────────

fn make_dir_mod(parent: &std::path::Path, name: &str, marker: &str) {
    let dir = parent.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(marker), b"").unwrap();
}

#[tokio::test]
async fn find_untracked_paks_primary_has_no_location() {
    let tmp = TempDir::new().unwrap();
    let mods_dir = tmp.path().join("mods");
    fs::create_dir_all(&mods_dir).unwrap();
    make_dir_mod(&mods_dir, "my_blt_mod", "mod.txt");

    let cfg = engine_for_game("pd2").unwrap();
    let results = find_untracked_paks(tmp.path().to_str().unwrap(), &HashSet::new(), cfg).await;

    assert_eq!(results.len(), 1);
    let (rel, enabled, location) = &results[0];
    assert_eq!(rel, "my_blt_mod");
    assert!(*enabled);
    assert_eq!(*location, None);
}

#[tokio::test]
async fn a_recursive_target_scans_a_mod_named_disabled_because_it_disables_elsewhere() {
    let tmp = TempDir::new().unwrap();
    let scripts = tmp.path().join("r6").join("scripts");
    make_dir_mod(&scripts, "disabled", "a.reds");
    make_dir_mod(
        &tmp.path().join("r6").join("scripts.disabled"),
        "Off",
        "b.reds",
    );

    let cfg = engine_for_game("cp2077").unwrap();
    let mut results = find_untracked_paks(tmp.path().to_str().unwrap(), &HashSet::new(), cfg).await;
    results.sort();

    let tag = Some("redscript_mods".to_string());
    assert_eq!(
        results,
        vec![
            ("Off".to_string(), false, tag.clone()),
            ("disabled".to_string(), true, tag),
        ]
    );
}

#[tokio::test]
async fn find_untracked_paks_secondary_has_location_tag() {
    let tmp = TempDir::new().unwrap();
    let mo_dir = tmp.path().join("assets").join("mod_overrides");
    fs::create_dir_all(&mo_dir).unwrap();
    make_dir_mod(&mo_dir, "my_beardlib_mod", "main.xml");

    let cfg = engine_for_game("pd2").unwrap();
    let results = find_untracked_paks(tmp.path().to_str().unwrap(), &HashSet::new(), cfg).await;

    assert_eq!(results.len(), 1);
    let (rel, enabled, location) = &results[0];
    assert_eq!(rel, "my_beardlib_mod");
    assert!(*enabled);
    assert_eq!(location.as_deref(), Some("mod_overrides"));
}

#[tokio::test]
async fn find_untracked_paks_known_filter_isolates_by_target() {
    let tmp = TempDir::new().unwrap();
    let mods_dir = tmp.path().join("mods");
    let mo_dir = tmp.path().join("assets").join("mod_overrides");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::create_dir_all(&mo_dir).unwrap();
    make_dir_mod(&mods_dir, "shared_name", "mod.txt");
    make_dir_mod(&mo_dir, "shared_name", "main.xml");

    let cfg = engine_for_game("pd2").unwrap();
    // Mark the primary-target entry as known; secondary entry must still be reported.
    let known: HashSet<String> = [":shared_name".to_string()].into();
    let results = find_untracked_paks(tmp.path().to_str().unwrap(), &known, cfg).await;

    assert_eq!(results.len(), 1);
    let (rel, _, location) = &results[0];
    assert_eq!(rel, "shared_name");
    assert_eq!(location.as_deref(), Some("mod_overrides"));
}

#[tokio::test]
async fn find_untracked_paks_skips_target_when_backup_exists() {
    let tmp = TempDir::new().unwrap();
    let mods_dir = tmp.path().join("mods");
    let mods_bak = tmp.path().join("mods.bak");
    let mo_dir = tmp.path().join("assets").join("mod_overrides");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::create_dir_all(&mods_bak).unwrap();
    fs::create_dir_all(&mo_dir).unwrap();
    make_dir_mod(&mods_dir, "blt_mod", "mod.txt");
    make_dir_mod(&mo_dir, "beardlib_mod", "main.xml");

    let cfg = engine_for_game("pd2").unwrap();
    let results = find_untracked_paks(tmp.path().to_str().unwrap(), &HashSet::new(), cfg).await;

    // Primary skipped (backup exists), only secondary returned.
    assert_eq!(results.len(), 1);
    let (rel, _, location) = &results[0];
    assert_eq!(rel, "beardlib_mod");
    assert_eq!(location.as_deref(), Some("mod_overrides"));
}

#[tokio::test]
async fn find_untracked_paks_skips_blt_basemod() {
    let tmp = TempDir::new().unwrap();
    let mods_dir = tmp.path().join("mods");
    fs::create_dir_all(&mods_dir).unwrap();
    make_dir_mod(&mods_dir, "base", "mod.txt");
    make_dir_mod(&mods_dir, "my_blt_mod", "mod.txt");

    let cfg = engine_for_game("pd2").unwrap();
    let results = find_untracked_paks(tmp.path().to_str().unwrap(), &HashSet::new(), cfg).await;

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0, "my_blt_mod");
}

#[tokio::test]
async fn find_untracked_paks_keeps_base_in_secondary_target() {
    let tmp = TempDir::new().unwrap();
    let mo_dir = tmp.path().join("assets").join("mod_overrides");
    fs::create_dir_all(mo_dir.join("base")).unwrap();

    let cfg = engine_for_game("pd2").unwrap();
    let results = find_untracked_paks(tmp.path().to_str().unwrap(), &HashSet::new(), cfg).await;

    assert_eq!(results.len(), 1);
    let (rel, _, location) = &results[0];
    assert_eq!(rel, "base");
    assert_eq!(location.as_deref(), Some("mod_overrides"));
}

// ── safe_dest (Zip-Slip guard) ────────────────────────────────────────────

#[test]
fn safe_dest_allows_normal_nested_path() {
    let dest = std::path::Path::new("/tmp/out");
    assert_eq!(
        safe_dest(dest, "sub/file.pak"),
        Some(std::path::PathBuf::from("/tmp/out/sub/file.pak"))
    );
}

#[test]
fn safe_dest_allows_current_dir_segments() {
    let dest = std::path::Path::new("/tmp/out");
    assert_eq!(
        safe_dest(dest, "./file.pak"),
        Some(std::path::PathBuf::from("/tmp/out/./file.pak"))
    );
}

#[test]
fn safe_dest_rejects_parent_traversal() {
    let dest = std::path::Path::new("/tmp/out");
    assert_eq!(safe_dest(dest, "../escape.pak"), None);
    assert_eq!(safe_dest(dest, "sub/../../escape.pak"), None);
}

#[test]
fn safe_dest_rejects_absolute_path() {
    let dest = std::path::Path::new("/tmp/out");
    assert_eq!(safe_dest(dest, "/etc/passwd"), None);
}

#[test]
fn safe_dest_rejects_windows_drive_paths() {
    let dest = std::path::Path::new("/tmp/out");
    for relative in [
        "C:/escape.pak",
        "c:/escape.pak",
        "Z:escape.pak",
        "z:",
        r"C:\escape.pak",
    ] {
        assert_eq!(safe_dest(dest, relative), None, "{relative}");
    }
}

#[cfg(unix)]
#[test]
fn safe_dest_allows_unix_colon_names() {
    let dest = std::path::Path::new("/tmp/out");
    for relative in ["version:two.pak", "nested/C:file.pak", "./file.pak"] {
        assert_eq!(
            safe_dest(dest, relative),
            Some(dest.join(relative)),
            "{relative}"
        );
    }
}

// ── extract_dir_entry Zip-Slip behavior ───────────────────────────────────

#[test]
fn extract_dir_entry_drops_traversal_entries() {
    // An archive whose mod directory smuggles a ../ entry must not write outside dest.
    let zip = make_zip(&[
        ("mymod/main.xml", b"safe"),
        ("mymod/../escape.pak", b"malicious"),
    ]);
    let out = TempDir::new().unwrap();
    let dest = out.path().join("extracted");
    super::zip::extract_dir_entry(zip.path(), "mymod", &dest).unwrap();

    assert_eq!(fs::read(dest.join("main.xml")).unwrap(), b"safe");
    // The traversal target (sibling of dest) must never be created.
    assert!(!out.path().join("escape.pak").exists());
}

// ── embedded_modworkshop_id (BeardLib / RAID BLT marker files) ────────────────

fn dir_with_marker(name: &str, content: &str) -> TempDir {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join(name), content).unwrap();
    tmp
}

fn dir_with_main_xml(content: &str) -> TempDir {
    dir_with_marker("main.xml", content)
}

#[test]
fn embedded_id_reads_standard_assetupdates() {
    let d = dir_with_main_xml(
        r#"<mod name="x"><AssetUpdates id="19169" version="1.859" provider="modworkshop"/></mod>"#,
    );
    assert_eq!(
        embedded_modworkshop_id(d.path()),
        Some((19169, Some("1.859".to_string())))
    );
}

#[test]
fn embedded_id_is_attribute_order_independent() {
    let d = dir_with_main_xml(r#"<AssetUpdates provider="modworkshop" id="51099"/>"#);
    assert_eq!(embedded_modworkshop_id(d.path()), Some((51099, None)));
}

#[test]
fn embedded_id_defaults_provider_to_modworkshop() {
    let d = dir_with_main_xml(r#"<AssetUpdates id="123" version="2"/>"#);
    assert_eq!(
        embedded_modworkshop_id(d.path()),
        Some((123, Some("2".to_string())))
    );
}

#[test]
fn embedded_id_rejects_other_providers() {
    let d = dir_with_main_xml(r#"<AssetUpdates id="5" provider="github"/>"#);
    assert_eq!(embedded_modworkshop_id(d.path()), None);
}

#[test]
fn embedded_id_none_without_assetupdates() {
    let d = dir_with_main_xml(r#"<mod name="gray_cowl" author="HedyL"></mod>"#);
    assert_eq!(embedded_modworkshop_id(d.path()), None);
}

#[test]
fn embedded_id_none_without_main_xml() {
    let tmp = TempDir::new().unwrap();
    assert_eq!(embedded_modworkshop_id(tmp.path()), None);
}

#[test]
fn embedded_id_rejects_non_numeric_id() {
    let d = dir_with_main_xml(r#"<AssetUpdates id="abc" provider="modworkshop"/>"#);
    assert_eq!(embedded_modworkshop_id(d.path()), None);
}

#[test]
fn embedded_id_ignores_substring_attribute_names() {
    // someid="7" must not be mistaken for id.
    let d = dir_with_main_xml(r#"<AssetUpdates someid="7" id="42" provider="modworkshop"/>"#);
    assert_eq!(embedded_modworkshop_id(d.path()), Some((42, None)));
}

#[test]
fn embedded_id_reads_raid_supermod_update_with_root_version() {
    // Real RAID-SuperBLT shape (WolfgangHUD): identifier on the update element inside an
    // updates wrapper, version on the multi-line root mod element.
    let d = dir_with_marker(
        "supermod.xml",
        "<mod name=\"WolfgangHUD\"\n\tauthor=\"BangL\"\n\tversion=\"2.36.0\">\n\t<updates>\n\t\t<update provider=\"modworkshop\" identifier=\"24551\"/>\n\t</updates>\n</mod>",
    );
    assert_eq!(
        embedded_modworkshop_id(d.path()),
        Some((24551, Some("2.36.0".to_string())))
    );
}

#[test]
fn embedded_id_supermod_skips_non_modworkshop_updates() {
    let d = dir_with_marker(
        "supermod.xml",
        r#"<mod name="x"><updates><update provider="github" identifier="1"/><update provider="modworkshop" identifier="7"/></updates></mod>"#,
    );
    assert_eq!(embedded_modworkshop_id(d.path()), Some((7, None)));
}

#[test]
fn embedded_id_reads_legacy_raidblt_auto_updates() {
    // Real legacy RaidBLT shape (Carry Stacker): auto_updates element in mod.xml.
    let d = dir_with_marker(
        "mod.xml",
        r#"<table name="Carry Stacker"><auto_updates provider="modworkshop" id="25166" version="2" important="true"/></table>"#,
    );
    assert_eq!(
        embedded_modworkshop_id(d.path()),
        Some((25166, Some("2".to_string())))
    );
}

// ── identify_untracked (hash, then embedded-id, then name) ───────────────────────

fn make_index() -> IdentificationIndex {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE sources (id INTEGER PRIMARY KEY, game_id INTEGER);
         CREATE TABLE mods (id INTEGER PRIMARY KEY, source_id INTEGER, remote_id INTEGER, name TEXT);
         CREATE TABLE files (id INTEGER PRIMARY KEY, mod_id INTEGER, remote_id INTEGER, sha256 TEXT, version TEXT, entry_name TEXT NOT NULL DEFAULT '');
         INSERT INTO games VALUES (2, 'PAYDAY 2');
         INSERT INTO sources VALUES (2, 2);",
    )
    .unwrap();
    IdentificationIndex::from_connection(conn)
}

fn make_mod_dir(
    game: &std::path::Path,
    location: Option<&str>,
    name: &str,
    marker: &str,
    body: &str,
) {
    let base = match location {
        Some("mod_overrides") => game.join("assets").join("mod_overrides"),
        _ => game.join("mods"),
    };
    let dir = base.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(marker), body).unwrap();
}

fn run_identify(
    game: &std::path::Path,
    untracked: Vec<(String, bool, Option<String>)>,
    sha256s: Vec<Option<String>>,
    conn: &IdentificationIndex,
) -> Vec<InstalledMod> {
    let mut state = ModsState::default();
    identify_untracked(
        &mut state,
        &untracked,
        &sha256s,
        &std::collections::HashMap::new(),
        engine_for_game("pd2").unwrap(),
        game.to_str().unwrap(),
        Some(conn),
    )
}

#[test]
fn identifying_untracked_mods_keeps_the_last_record_with_a_duplicate_uid() {
    let game = TempDir::new().unwrap();
    let cfg = engine_for_game("pdth").unwrap();
    let kept = InstalledMod {
        uid: "duplicate".into(),
        filename: "Kept".into(),
        enabled: true,
        priority: Some(4),
        ..InstalledMod::default()
    };
    let mut state = ModsState {
        folders: vec![],
        mods: vec![
            InstalledMod {
                filename: "Dropped".into(),
                enabled: false,
                ..kept.clone()
            },
            kept.clone(),
        ],
    };
    let mods = identify_untracked(
        &mut state,
        &[],
        &[],
        &Default::default(),
        cfg,
        game.path().to_str().unwrap(),
        None,
    );
    assert_eq!(
        serde_json::to_value(mods).unwrap(),
        serde_json::json!([kept])
    );
}

#[test]
fn identifying_untracked_mods_appends_discoveries_after_tied_tracked_records() {
    let game = TempDir::new().unwrap();
    let cfg = engine_for_game("pdth").unwrap();
    let mut state = ModsState {
        folders: vec![],
        mods: ["Zulu", "Echo", "Kilo", "Delta", "Bravo", "Lima"]
            .into_iter()
            .map(|name| InstalledMod {
                uid: name.into(),
                filename: name.into(),
                priority: Some(4),
                ..InstalledMod::default()
            })
            .collect(),
    };
    let mods = identify_untracked(
        &mut state,
        &[("Trout".into(), true, None), ("Perch".into(), true, None)],
        &[None, None],
        &Default::default(),
        cfg,
        game.path().to_str().unwrap(),
        None,
    );

    let filenames: Vec<_> = mods.iter().map(|m| m.filename.as_str()).collect();
    assert_eq!(
        filenames,
        [
            "Zulu", "Echo", "Kilo", "Delta", "Bravo", "Lima", "Trout", "Perch"
        ]
    );
}

#[test]
fn identify_untracked_uses_embedded_id_when_hash_misses() {
    let game = TempDir::new().unwrap();
    make_mod_dir(
        game.path(),
        None,
        "My Cool Mod",
        "main.xml",
        r#"<AssetUpdates id="300" version="2.0" provider="modworkshop"/>"#,
    );
    let conn = make_index();
    conn.conn
        .execute_batch(
            "INSERT INTO mods VALUES (1, 2, 300, 'Cool Mod (Official Name)');
         INSERT INTO files VALUES (1, 1, 700, 'indexsha', '2.5', 'x/main.xml');",
        )
        .unwrap();

    let mods = run_identify(
        game.path(),
        vec![("My Cool Mod".to_string(), true, None)],
        vec![Some("does-not-match".to_string())],
        &conn,
    );

    assert_eq!(mods.len(), 1);
    let m = &mods[0];
    // identified by the embedded modworkshop id; id itself is an opaque source-scoped key
    assert_eq!(m.remote_id.as_deref(), Some("300"));
    assert_eq!(
        m.id,
        crate::commands::sources::source_native_local_id("modworkshop", "300")
    );
    assert_eq!(m.name, "Cool Mod (Official Name)"); // real name pulled from the index
    assert_eq!(m.file_id, None); // a drifted install pins no specific file
    assert_eq!(m.version, "2.0"); // installed version = the mod's own declaration
    assert_eq!(
        m.identity.as_ref().unwrap().evidence,
        IdentityEvidence::EmbeddedCatalogId
    );
}

#[test]
fn identify_untracked_refuses_an_embedded_id_belonging_to_another_project() {
    // Some mods ship another project's ModWorkshop id. The index can settle it, and a name
    // with nothing in common means the id is not this mod's.
    let game = TempDir::new().unwrap();
    make_mod_dir(
        game.path(),
        None,
        "KineticTrackers",
        "main.xml",
        r#"<mod name="KineticTrackers"><AssetUpdates id="52000" provider="modworkshop"/></mod>"#,
    );
    let conn = make_index();
    conn.conn
        .execute_batch(
            "INSERT INTO mods VALUES (1, 2, 52000, 'PAYDAY 2 Savefile Import/Export Tool');
         INSERT INTO files VALUES (1, 1, 700, 'indexsha', '2.5', 'x/main.xml');",
        )
        .unwrap();

    let mods = run_identify(
        game.path(),
        vec![("KineticTrackers".to_string(), true, None)],
        vec![Some("does-not-match".to_string())],
        &conn,
    );

    // No name row matches either, so the install stays unidentified rather than inheriting
    // a stranger's page.
    assert_eq!(mods[0].remote_id, None);
    assert_eq!(mods[0].identity, None);
}

#[test]
fn identify_untracked_hash_beats_embedded_id() {
    let game = TempDir::new().unwrap();
    make_mod_dir(
        game.path(),
        None,
        "My Cool Mod",
        "main.xml",
        r#"<AssetUpdates id="300" version="2.0" provider="modworkshop"/>"#,
    );
    let conn = make_index();
    conn.conn
        .execute_batch(
            "INSERT INTO mods VALUES (1, 2, 300, 'Embedded Mod');
         INSERT INTO mods VALUES (2, 2, 999, 'Hash Match Mod');
         INSERT INTO files VALUES (1, 2, 555, 'deadbeef', '9.0', 'x/main.xml');",
        )
        .unwrap();

    let mods = run_identify(
        game.path(),
        vec![("My Cool Mod".to_string(), true, None)],
        vec![Some("deadbeef".to_string())], // marker hash matches mod 999
        &conn,
    );

    let m = &mods[0];
    // exact hash wins over the embedded id 300
    assert_eq!(m.remote_id.as_deref(), Some("999"));
    assert_eq!(
        m.id,
        crate::commands::sources::source_native_local_id("modworkshop", "999")
    );
    assert_eq!(m.name, "Hash Match Mod");
    assert_eq!(m.file_id, Some(555));
    assert_eq!(m.version, "9.0");
    assert_eq!(
        m.identity.as_ref().unwrap().evidence,
        IdentityEvidence::CatalogHash
    );
}

#[test]
fn identify_untracked_embedded_without_version_uses_index_version() {
    let game = TempDir::new().unwrap();
    make_mod_dir(
        game.path(),
        Some("mod_overrides"),
        "Beardlib Mod",
        "main.xml",
        r#"<AssetUpdates id="301" provider="modworkshop"/>"#,
    );
    let conn = make_index();
    conn.conn
        .execute_batch(
            "INSERT INTO mods VALUES (1, 2, 301, 'Beardlib Mod Official');
         INSERT INTO files VALUES (1, 1, 800, 'sha', '3.3', 'x/main.xml');",
        )
        .unwrap();

    let mods = run_identify(
        game.path(),
        vec![(
            "Beardlib Mod".to_string(),
            true,
            Some("mod_overrides".to_string()),
        )],
        vec![Some("nomatch".to_string())],
        &conn,
    );

    let m = &mods[0];
    assert_eq!(m.remote_id.as_deref(), Some("301"));
    assert_eq!(
        m.id,
        crate::commands::sources::source_native_local_id("modworkshop", "301")
    );
    assert_eq!(m.version, "3.3"); // no declared version, so the index's current version
    assert_eq!(m.file_id, None);
}

#[test]
fn identify_untracked_falls_back_to_name_without_embedded() {
    let game = TempDir::new().unwrap();
    // mod.txt mod with no main.xml, so no embedded id and resolution drops to a name match.
    make_mod_dir(game.path(), None, "SomeMod", "mod.txt", "{}");
    let conn = make_index();
    conn.conn
        .execute_batch(
            "INSERT INTO mods VALUES (1, 2, 555, 'SomeMod');
         INSERT INTO files VALUES (1, 1, 900, 'othersha', '1.0', 'x/mod.txt');",
        )
        .unwrap();

    let mods = run_identify(
        game.path(),
        vec![("SomeMod".to_string(), true, None)],
        vec![Some("nomatch".to_string())],
        &conn,
    );

    let m = &mods[0];
    // matched by name
    assert_eq!(m.remote_id.as_deref(), Some("555"));
    assert_eq!(
        m.id,
        crate::commands::sources::source_native_local_id("modworkshop", "555")
    );
    assert_eq!(m.file_id, None);
    // SHA256 missed the index's current file, so the installed bytes are known-stale.
    // Outdated (not Unknown) is what surfaces an update instead of suppressing it, and
    // the version stays empty because no comparable value was ever recovered.
    assert_eq!(m.update_status, UpdateStatus::Outdated);
    assert_eq!(m.version, "");
    assert_eq!(
        m.identity.as_ref().unwrap().evidence,
        IdentityEvidence::CatalogName
    );
}

#[test]
fn identify_untracked_leaves_missing_ambiguous_and_midword_names_unidentified() {
    let game = TempDir::new().unwrap();
    let conn = make_index();
    conn.conn
        .execute_batch(
            "INSERT INTO mods VALUES (1, 2, 555, 'Crosshair Red');
         INSERT INTO mods VALUES (2, 2, 556, 'Crosshair Blue');
         INSERT INTO mods VALUES (3, 2, 557, 'Blue Bodybag Contour');
         INSERT INTO files VALUES (1, 1, 900, 'redsha', '1.0', 'x/mod.txt');
         INSERT INTO files VALUES (2, 2, 901, 'bluesha', '1.0', 'x/mod.txt');
         INSERT INTO files VALUES (3, 3, 902, 'contoursha', '1.0', 'x/mod.txt');",
        )
        .unwrap();

    for name in ["Unlisted Mod", "Crosshair", "Bag Contour"] {
        make_mod_dir(game.path(), None, name, "mod.txt", "{}");
        let mods = run_identify(
            game.path(),
            vec![(name.to_string(), true, None)],
            vec![Some("installedsha".to_string())],
            &conn,
        );

        assert_eq!(mods[0].remote_id, None, "{name}");
        assert_eq!(mods[0].update_status, UpdateStatus::Unknown, "{name}");
    }
}

// ── Link-hosted PAYDAY 2 mods identify by their marker hash ──────────────────
// A ModWorkshop mod can publish its download as a link to GitHub or the author's own host
// instead of a file ModWorkshop stores. Nothing about that reaches the disk: the folder is
// named by whatever the archive wrapped its files in, and no BLT mod.txt carries a
// ModWorkshop id, so the SHA256 of the marker file is the only identity such an install has.
// Both sides must therefore hash the same file, which is what these two tests pin down.

#[tokio::test]
async fn hash_untracked_hashes_the_mod_txt_marker() {
    let game = TempDir::new().unwrap();
    let dir = game.path().join("mods").join("Link Hosted Mod");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.txt"), b"{\"name\":\"Link Hosted Mod\"}").unwrap();
    // A BeardLib marker alongside it must not win: modrex-index's selectMarkerPath checks
    // mod.txt first, so hashing main.xml here would miss every mod that ships both.
    fs::write(dir.join("main.xml"), b"<mod/>").unwrap();

    let cfg = engine_for_game("pd2").unwrap();
    let untracked = vec![("Link Hosted Mod".to_string(), true, None)];
    let hashes = hash_untracked(game.path().to_str().unwrap(), &untracked, cfg).await;

    let expected = compute_sha256(&dir.join("mod.txt")).await.unwrap();
    assert_eq!(hashes, vec![Some(expected)]);
}

#[tokio::test]
async fn identify_untracked_matches_link_hosted_mod_by_marker_hash_only() {
    let game = TempDir::new().unwrap();
    // The folder name a GitHub source archive unwraps to. It resembles neither the mod's
    // ModWorkshop name nor its mod.txt name, so a name match cannot rescue this install.
    let folder = "pd2_check_for_wallbangs-main";
    make_mod_dir(
        game.path(),
        None,
        folder,
        "mod.txt",
        "{\"name\":\"CheckForWallbangs\"}",
    );
    let dir = game.path().join("mods").join(folder);
    let sha = compute_sha256(&dir.join("mod.txt")).await.unwrap();

    let conn = make_index();
    let unindexed = run_identify(
        game.path(),
        vec![(folder.to_string(), true, None)],
        vec![Some(sha.clone())],
        &conn,
    );
    // The mod page exists, but with no record of its content the install stays unidentified
    // rather than being guessed onto a similarly named mod.
    assert_eq!(unindexed[0].remote_id, None);

    conn.conn
        .execute_batch("INSERT INTO mods VALUES (1, 2, 47414, 'Check For Wallbangs');")
        .unwrap();
    // A link-sourced row carries the negated ModWorkshop link id, since links are numbered
    // separately from files and installedUtils groups installs by file id game-wide.
    conn.conn.execute(
        "INSERT INTO files VALUES (1, 1, -1347, ?1, '1.2.2', 'pd2_check_for_wallbangs-main/mod.txt');",
        [&sha],
    )
    .unwrap();

    let mods = run_identify(
        game.path(),
        vec![(folder.to_string(), true, None)],
        vec![Some(sha)],
        &conn,
    );

    let m = &mods[0];
    assert_eq!(m.remote_id.as_deref(), Some("47414"));
    assert_eq!(m.name, "Check For Wallbangs");
    assert_eq!(m.version, "1.2.2");
    assert_eq!(m.update_status, UpdateStatus::Known);
    assert_eq!(m.file_id, Some(-1347));
}

// ── A GitHub source archive names its folder after the repository ────────────
// "PD2-DiscordRichPresence-main" is what GitHub's archive/refs/heads/main.zip unwraps to, and
// it matches no mod page. The name the mod declares for itself does.

#[tokio::test]
async fn identify_untracked_falls_back_to_the_declared_name_when_the_folder_matches_nothing() {
    let game = TempDir::new().unwrap();
    let folder = "PD2-DiscordRichPresence-main";
    make_mod_dir(
        game.path(),
        None,
        folder,
        "mod.txt",
        "{\n\t\"name\" : \"Discord Rich Presence\",\n\t\"version\" : \"1.15\"\n}\n",
    );
    let conn = make_index();
    conn.conn
        .execute_batch(
            "INSERT INTO mods VALUES (1, 2, 55704, 'Discord Rich Presence');
         INSERT INTO files VALUES (1, 1, -2629, 'currentsha', '1.16', 'x/mod.txt');",
        )
        .unwrap();

    let mods = run_identify(
        game.path(),
        vec![(folder.to_string(), true, None)],
        // The installed copy is older than the archive the link now serves, so the hash misses.
        vec![Some("older-version-sha".to_string())],
        &conn,
    );

    let m = &mods[0];
    assert_eq!(m.remote_id.as_deref(), Some("55704"));
    // Known-stale bytes, so the update is surfaced rather than suppressed.
    assert_eq!(m.update_status, UpdateStatus::Outdated);
}

/// The table shape apps/index/postgres/export-sqlite.ts writes into a published snapshot,
/// so the tests below read the same file the app downloads rather than a hand-shaped one.
const SNAPSHOT_SCHEMA: &str = "
    CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT NOT NULL, slug TEXT NOT NULL UNIQUE);
    CREATE TABLE sources (id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL REFERENCES games(id),
        name TEXT NOT NULL, base_url TEXT NOT NULL, game_ref TEXT NOT NULL);
    CREATE TABLE mods (id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES sources(id),
        remote_id INTEGER NOT NULL, name TEXT NOT NULL, url TEXT NOT NULL,
        UNIQUE(source_id, remote_id));
    CREATE TABLE file_contents (sha256 TEXT PRIMARY KEY);
    CREATE TABLE files (id INTEGER PRIMARY KEY, mod_id INTEGER NOT NULL REFERENCES mods(id),
        sha256 TEXT NOT NULL REFERENCES file_contents(sha256), remote_id INTEGER NOT NULL,
        version TEXT NOT NULL, indexed_at TEXT NOT NULL, entry_name TEXT NOT NULL DEFAULT '');
    CREATE INDEX idx_files_sha256 ON files(sha256);
    CREATE TABLE metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    INSERT INTO games VALUES (1, 'PAYDAY 2', 'pd2');
    INSERT INTO sources VALUES (1, 1, 'modworkshop', 'https://modworkshop.net', '1');
";

/// Writes a snapshot holding one link-sourced row, the shape process-content.ts stores after
/// following a mod page's off-site download, then opens it exactly as mod_index::open_index
/// does (read-only, no mutex).
fn snapshot_with_link_row(path: &std::path::Path, sha256: &str) -> rusqlite::Connection {
    let writer = rusqlite::Connection::open(path).unwrap();
    writer.execute_batch(SNAPSHOT_SCHEMA).unwrap();
    writer
        .execute_batch(
            "INSERT INTO mods VALUES (1, 1, 47414, 'Check For Wallbangs', 'https://modworkshop.net/mod/47414');",
        )
        .unwrap();
    writer
        .execute(
            "INSERT INTO file_contents VALUES (?1)",
            rusqlite::params![sha256],
        )
        .unwrap();
    writer
        .execute(
            "INSERT INTO files VALUES (1, 1, ?1, -1347, '1.2.2', '2026-08-14T00:00:00Z',
             'pd2_check_for_wallbangs-main/mod.txt')",
            rusqlite::params![sha256],
        )
        .unwrap();
    drop(writer);

    rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .unwrap()
}

#[test]
fn a_name_miss_is_shared_by_discovery_and_later_scans_of_the_same_snapshot() {
    let game = TempDir::new().unwrap();
    let name = "Local Mod";
    make_mod_dir(
        game.path(),
        None,
        name,
        "mod.txt",
        r#"{"name":"Unlisted Title"}"#,
    );
    let shard = game.path().join("pd2.db");
    let legacy = game.path().join("mod-index.db");
    let writer = rusqlite::Connection::open(&shard).unwrap();
    writer.execute_batch(SNAPSHOT_SCHEMA).unwrap();
    drop(writer);
    fs::write(shard.with_extension("json"), r#"{"sha256":"first"}"#).unwrap();

    let index = open_identification_index_at(&shard, &legacy).unwrap();
    NAME_QUERY_COUNT.set(0);
    let mut mods = run_identify(
        game.path(),
        vec![(name.to_string(), true, None)],
        vec![Some("installedsha".to_string())],
        &index,
    );
    assert_eq!(mods[0].remote_id, None);
    assert_eq!(NAME_QUERY_COUNT.get(), 2);
    drop(index);

    let index = open_identification_index_at(&shard, &legacy).unwrap();
    assert!(!upgrade_negative_ids_with_index(
        &index,
        game.path().to_str().unwrap(),
        engine_for_game("pd2").unwrap(),
        &[],
        &mut mods,
    ));
    assert_eq!(mods[0].remote_id, None);
    assert_eq!(NAME_QUERY_COUNT.get(), 2);
}

#[test]
fn a_replaced_index_retries_a_name_miss_and_identifies_the_mod() {
    for use_shard in [true, false] {
        let game = TempDir::new().unwrap();
        let name = "Check For Wallbangs";
        make_mod_dir(game.path(), None, name, "mod.txt", "{}");
        let shard = game.path().join("pd2.db");
        let legacy = game.path().join("mod-index.db");
        let path = if use_shard { &shard } else { &legacy };
        let writer = rusqlite::Connection::open(path).unwrap();
        writer.execute_batch(SNAPSHOT_SCHEMA).unwrap();
        drop(writer);
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
        if use_shard {
            fs::write(shard.with_extension("json"), r#"{"sha256":"first"}"#).unwrap();
        }

        let index = open_identification_index_at(&shard, &legacy).unwrap();
        NAME_QUERY_COUNT.set(0);
        let mut mods = run_identify(
            game.path(),
            vec![(name.to_string(), true, None)],
            vec![Some("installedsha".to_string())],
            &index,
        );
        assert_eq!(mods[0].remote_id, None);
        assert_eq!(NAME_QUERY_COUNT.get(), 1);
        drop(index);

        let replacement = game.path().join("replacement.db");
        drop(snapshot_with_link_row(&replacement, "catalogsha"));
        fs::rename(replacement, path).unwrap();

        let index = open_identification_index_at(&shard, &legacy).unwrap();
        assert!(upgrade_negative_ids_with_index(
            &index,
            game.path().to_str().unwrap(),
            engine_for_game("pd2").unwrap(),
            &[],
            &mut mods,
        ));
        assert_eq!(NAME_QUERY_COUNT.get(), 2);
        assert_eq!(mods[0].remote_id.as_deref(), Some("47414"));
        assert_eq!(mods[0].update_status, UpdateStatus::Outdated);
        assert_eq!(
            mods[0].identity.as_ref().unwrap().evidence,
            IdentityEvidence::CatalogName
        );
    }
}

/// Everything get_installed does for an ambient PAYDAY 2 install, in its own order, against a
/// real snapshot file: scan, hash, identify. The link-sourced row is the only record of this
/// mod that can exist, since ModWorkshop hosts no file for it.
#[tokio::test]
async fn link_sourced_snapshot_row_identifies_a_manual_install_end_to_end() {
    let game = TempDir::new().unwrap();
    let folder = "pd2_check_for_wallbangs-main";
    let dir = game.path().join("mods").join(folder);
    fs::create_dir_all(dir.join("lua")).unwrap();
    fs::write(
        dir.join("mod.txt"),
        b"{\n\t\"name\" : \"CheckForWallbangs\"\n}\n",
    )
    .unwrap();
    fs::write(dir.join("lua").join("mod.lua"), b"-- lua\n").unwrap();

    let cfg = engine_for_game("pd2").unwrap();
    let game_path = game.path().to_str().unwrap();

    let untracked = find_untracked_paks(game_path, &HashSet::new(), cfg).await;
    assert_eq!(untracked, vec![(folder.to_string(), true, None)]);

    let sha256s = hash_untracked(game_path, &untracked, cfg).await;
    let sha = sha256s[0].clone().expect("marker hashed");

    let index = TempDir::new().unwrap();
    let conn = IdentificationIndex::from_connection(snapshot_with_link_row(
        &index.path().join("pd2.db"),
        &sha,
    ));

    let mut state = ModsState::default();
    let folder_path_to_id = ensure_untracked_folders(&mut state, &untracked);
    let mods = identify_untracked(
        &mut state,
        &untracked,
        &sha256s,
        &folder_path_to_id,
        cfg,
        game_path,
        Some(&conn),
    );

    assert_eq!(mods.len(), 1);
    let m = &mods[0];
    // isIdentified() in the renderer reads exactly this, and it is what keeps the mod out of
    // Health Check's Unidentified tab.
    assert_eq!(m.remote_id.as_deref(), Some("47414"));
    assert_eq!(m.name, "Check For Wallbangs");
    assert_eq!(m.version, "1.2.2");
    assert_eq!(m.update_status, UpdateStatus::Known);
    assert_eq!(m.file_id, Some(-1347));
    assert_eq!(m.sha256.as_deref(), Some(sha.as_str()));
}

/// The recovery path for everyone who already has these mods on disk: they were scanned while
/// the index had no record, so state holds an unidentified entry. A later snapshot that does
/// have the record must fix that entry in place, with no reinstall, rename or state wipe.
#[tokio::test]
async fn unidentified_entry_self_heals_when_a_later_snapshot_gains_the_mod() {
    let game = TempDir::new().unwrap();
    let folder = "pd2_check_for_wallbangs-main";
    let dir = game.path().join("mods").join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("mod.txt"),
        b"{\n\t\"name\" : \"CheckForWallbangs\"\n}\n",
    )
    .unwrap();

    let cfg = engine_for_game("pd2").unwrap();
    let game_path = game.path().to_str().unwrap();
    let untracked = find_untracked_paks(game_path, &HashSet::new(), cfg).await;
    let sha256s = hash_untracked(game_path, &untracked, cfg).await;
    let sha = sha256s[0].clone().expect("marker hashed");

    // First scan, against a snapshot that has no row for this mod.
    let index = TempDir::new().unwrap();
    let empty_path = index.path().join("empty.db");
    let empty = rusqlite::Connection::open(&empty_path).unwrap();
    empty.execute_batch(SNAPSHOT_SCHEMA).unwrap();
    drop(empty);
    let empty = rusqlite::Connection::open_with_flags(
        &empty_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .unwrap();

    let mut state = ModsState::default();
    let folder_path_to_id = ensure_untracked_folders(&mut state, &untracked);
    let mods = identify_untracked(
        &mut state,
        &untracked,
        &sha256s,
        &folder_path_to_id,
        cfg,
        game_path,
        Some(&IdentificationIndex::from_connection(empty)),
    );
    assert_eq!(mods[0].remote_id, None);
    assert_eq!(mods[0].update_status, UpdateStatus::Unknown);

    // Persist and re-read it, so the second pass starts from the same state file a user has.
    let state_path = game.path().join("mods").join(".modrex.json");
    save_state(
        &state_path,
        &ModsState {
            folders: state.folders.clone(),
            mods: mods.clone(),
        },
    )
    .unwrap();
    let mut stored = read_state(&state_path).unwrap();
    let uid_before = stored.mods[0].uid.clone();
    let filename_before = stored.mods[0].filename.clone();

    // The snapshot refresh lands, carrying the row the link fallback produced.
    let conn = IdentificationIndex::from_connection(snapshot_with_link_row(
        &index.path().join("pd2.db"),
        &sha,
    ));
    let upgraded =
        upgrade_negative_ids_with_index(&conn, game_path, cfg, &stored.folders, &mut stored.mods);

    assert!(upgraded, "the caller must be told to persist the repair");
    let healed = &stored.mods[0];
    assert_eq!(healed.remote_id.as_deref(), Some("47414"));
    assert_eq!(healed.name, "Check For Wallbangs");
    assert_eq!(healed.version, "1.2.2");
    // Unknown would keep useModData skipping this mod for updates forever, even though the
    // hash match just handed over a version that is exactly comparable.
    assert_eq!(healed.update_status, UpdateStatus::Known);
    assert_eq!(healed.file_id, Some(-1347));
    let identity = healed.identity.as_ref().unwrap();
    assert_eq!(identity.namespace, "modworkshop");
    assert_eq!(identity.key, "47414");
    assert_eq!(identity.evidence, IdentityEvidence::CatalogHash);
    // Nothing about the install moved: same tracked file, same uid, so no reinstall happened.
    assert_eq!(healed.uid, uid_before);
    assert_eq!(healed.filename, filename_before);
}

// ── File-unit install/enable/disable/uninstall carry IoStore sidecars ────────
// Crime Boss (and some PAYDAY 3) mods ship a .pak plus .ucas/.utoc siblings sharing one
// stem; every File-unit op must move all three together even though InstalledMod only
// ever stores the .pak filename.

fn iostore_mod_source() -> (TempDir, std::path::PathBuf) {
    let src = TempDir::new().unwrap();
    let pak = src.path().join("TestMod.pak");
    fs::write(&pak, b"pak header").unwrap();
    fs::write(src.path().join("TestMod.ucas"), b"bulk data").unwrap();
    fs::write(src.path().join("TestMod.utoc"), b"table of contents").unwrap();
    (src, pak)
}

fn iostore_mod_data() -> InstalledMod {
    InstalledMod {
        uid: "1".into(),
        id: 1,
        name: "Test Mod".into(),
        filename: "TestMod.pak".into(),
        enabled: true,
        file_id: Some(1),
        ..InstalledMod::default()
    }
}

#[test]
fn install_carries_iostore_sidecars_alongside_pak() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    let (_src, pak) = iostore_mod_source();

    install_mod_from_path(
        game,
        &sp,
        iostore_mod_data(),
        &pak,
        None,
        cfg,
        cfg.target_for(Some("paks")),
    )
    .unwrap();

    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    let stem = std::path::Path::new(&filename)
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap();
    let active_dir = tmp.path().join("CrimeBoss/Content/Paks/~mods");
    assert_eq!(fs::read(active_dir.join(&filename)).unwrap(), b"pak header");
    assert_eq!(
        fs::read(active_dir.join(format!("{stem}.ucas"))).unwrap(),
        b"bulk data"
    );
    assert_eq!(
        fs::read(active_dir.join(format!("{stem}.utoc"))).unwrap(),
        b"table of contents"
    );
}

#[test]
fn disable_then_enable_carries_iostore_sidecars() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    let (_src, pak) = iostore_mod_source();
    install_mod_from_path(
        game,
        &sp,
        iostore_mod_data(),
        &pak,
        None,
        cfg,
        cfg.target_for(Some("paks")),
    )
    .unwrap();

    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    let stem = std::path::Path::new(&filename)
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let active_dir = tmp.path().join("CrimeBoss/Content/Paks/~mods");
    let disabled_dir = active_dir.join("disabled");

    disable_mod_op(game, &sp, "1", cfg, None).unwrap();
    assert!(!active_dir.join(format!("{stem}.ucas")).exists());
    assert!(!active_dir.join(format!("{stem}.utoc")).exists());
    // Disabled File-unit mods get both a different directory and a .disabled-suffixed
    // filename (see naming::sidecar_path), so sidecars must carry the same suffix.
    assert!(disabled_dir.join(format!("{stem}.ucas.disabled")).exists());
    assert!(disabled_dir.join(format!("{stem}.utoc.disabled")).exists());

    enable_mod_op(game, &sp, "1", cfg, None).unwrap();
    assert!(active_dir.join(format!("{stem}.ucas")).exists());
    assert!(active_dir.join(format!("{stem}.utoc")).exists());
    assert!(!disabled_dir.join(format!("{stem}.ucas")).exists());
    assert!(!disabled_dir.join(format!("{stem}.utoc")).exists());
}

#[test]
fn uninstall_removes_iostore_sidecars() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    let (_src, pak) = iostore_mod_source();
    install_mod_from_path(
        game,
        &sp,
        iostore_mod_data(),
        &pak,
        None,
        cfg,
        cfg.target_for(Some("paks")),
    )
    .unwrap();

    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    let stem = std::path::Path::new(&filename)
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let active_dir = tmp.path().join("CrimeBoss/Content/Paks/~mods");

    uninstall_mod_op(game, &sp, "1", cfg).unwrap();

    assert!(!active_dir.join(&filename).exists());
    assert!(!active_dir.join(format!("{stem}.ucas")).exists());
    assert!(!active_dir.join(format!("{stem}.utoc")).exists());
}

// Real-world Crime Boss ModKit "Package Mod" output is a folder users are told to copy into
// CrimeBoss/Mods/<name>/: <name>/Content/Paks/WindowsNoEditor/<name>-WindowsNoEditor.{pak,ucas,utoc}
// (verified against the actual "More Multiplayer Jobs" download from modworkshop, mod id 54316).
// CrimeBoss/Mods/ is the primary install target (the official UGC mod-loader there merges
// multiple mods' Data Table Extensions additively; the legacy ~mods target is generic Unreal
// pak-mounting with no merge semantics, see engine.rs's CRIMEBOSS_ENGINE comment). Regardless
// of how the archive nests the triplet, Modrex always synthesizes the canonical
// Content/Paks/WindowsNoEditor/ skeleton itself rather than copying the archive's wrapper
// folder as-is.

// ── the companion set is package data, not a constant ───────────────────────
// The three tests above run on Crime Boss, which declares ucas and utoc. These cross a
// File-unit target with other declarations so a hardcoded pak-sidecar list could not pass.

const fn companion_target(companions: &'static [&'static str]) -> ScanTarget {
    ScanTarget {
        tag: "paks",
        label_key: "pakMods",
        label_name: None,
        shared_paks: None,
        unit: ModUnit::File {
            keeps_archive_filename: false,
            extension: "pak",
            disabled_suffix: ".disabled",
            priority_prefix: false,
        },
        companions,
        contained_extension: None,
        enabled_state: Activation::Filesystem,
        mods_subpath: &["Paks"],
        disabled_subpath: &["Paks", "disabled"],
        legacy_backup_subpath: Some(&["Paks.bak"]),
        store_layouts: &[],
    }
}

static NO_COMPANION_TARGETS: [ScanTarget; 1] = [companion_target(&[])];
static SIG_COMPANION_TARGETS: [ScanTarget; 1] = [companion_target(&["sig"])];

const fn companion_engine(targets: &'static [ScanTarget]) -> ModEngineConfig {
    ModEngineConfig {
        game_id: "fixture",
        decoders: &[],
        index_game_name: "Fixture",
        mod_metadata: ModMetadata::None,
        targets,
    }
}

static NO_COMPANIONS: ModEngineConfig = companion_engine(&NO_COMPANION_TARGETS);
static SIG_COMPANION: ModEngineConfig = companion_engine(&SIG_COMPANION_TARGETS);

// ── the declared extension and suffix govern every file-unit operation ──────
// A target that declares neither .pak nor .disabled, so any operation still reaching for
// those literals fails rather than passing by coincidence.

const VPK_TARGETS: [ScanTarget; 1] = [ScanTarget {
    tag: "paks",
    label_key: "pakMods",
    label_name: None,
    shared_paks: None,
    unit: ModUnit::File {
        keeps_archive_filename: false,
        extension: "vpk",
        disabled_suffix: ".off",
        priority_prefix: false,
    },
    companions: &["vsig"],
    contained_extension: None,
    enabled_state: Activation::Filesystem,
    mods_subpath: &["Paks"],
    disabled_subpath: &["Paks", "disabled"],
    legacy_backup_subpath: Some(&["Paks.bak"]),
    store_layouts: &[],
}];

static VPK_ENGINE: ModEngineConfig = companion_engine(&VPK_TARGETS);

fn vpk_source() -> (TempDir, std::path::PathBuf) {
    let src = TempDir::new().unwrap();
    let main = src.path().join("TestMod.vpk");
    fs::write(&main, b"vpk bytes").unwrap();
    fs::write(src.path().join("TestMod.vsig"), b"signature").unwrap();
    // A .pak sharing the stem must be left alone: it is not this target's family.
    fs::write(src.path().join("TestMod.pak"), b"not mine").unwrap();
    (src, main)
}

fn vpk_mod_data() -> InstalledMod {
    InstalledMod {
        uid: "1".into(),
        id: 1,
        name: "Test Mod".into(),
        filename: "TestMod.vpk".into(),
        enabled: true,
        file_id: Some(1),
        ..InstalledMod::default()
    }
}

#[test]
fn a_declared_extension_governs_install_disable_enable_and_uninstall() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = &VPK_ENGINE;
    let sp = get_state_path(game, cfg);
    let (_src, main) = vpk_source();

    install_mod_from_path(game, &sp, vpk_mod_data(), &main, None, cfg, cfg.primary()).unwrap();
    let active = tmp.path().join("Paks");
    assert!(active.join("TestMod.vpk").is_file());
    assert_eq!(fs::read(active.join("TestMod.vsig")).unwrap(), b"signature");
    assert!(
        !active.join("TestMod.pak").exists(),
        "an unrelated stem-sharing file was taken"
    );

    disable_mod_op(game, &sp, "1", cfg, None).unwrap();
    let disabled = active.join("disabled");
    assert!(disabled.join("TestMod.vpk.off").is_file());
    assert!(disabled.join("TestMod.vsig.off").is_file());
    assert!(!active.join("TestMod.vpk").exists());

    enable_mod_op(game, &sp, "1", cfg, None).unwrap();
    assert!(active.join("TestMod.vpk").is_file());
    assert!(active.join("TestMod.vsig").is_file());

    uninstall_mod_op(game, &sp, "1", cfg).unwrap();
    assert!(!active.join("TestMod.vpk").exists());
    assert!(!active.join("TestMod.vsig").exists());
}

/// The scan reads the declared extension and suffix, so an installed mod is found in both
/// states and a file of another type in the same folder is not mistaken for one.
#[tokio::test]
async fn the_scan_finds_declared_units_in_both_states() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = &VPK_ENGINE;
    let active = tmp.path().join("Paks");
    let disabled = active.join("disabled");
    fs::create_dir_all(&disabled).unwrap();
    fs::write(active.join("Enabled.vpk"), b"a").unwrap();
    fs::write(active.join("Stranger.pak"), b"b").unwrap();
    fs::write(disabled.join("Disabled.vpk.off"), b"c").unwrap();

    let found = find_untracked_paks(game, &HashSet::new(), cfg).await;
    let mut names: Vec<(String, bool)> = found
        .into_iter()
        .map(|(rel, enabled, _)| (rel, enabled))
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            ("Disabled.vpk".to_string(), false),
            ("Enabled.vpk".to_string(), true),
        ]
    );
}

/// The name a download is installed under carries the target's extension, not a fixed one.
#[test]
fn the_install_filename_carries_the_declared_extension() {
    let cfg = &VPK_ENGINE;
    let tmp = TempDir::new().unwrap();
    assert_eq!(
        decisions::install_filename_from_mod_name(
            cfg,
            cfg.primary(),
            "My Mod",
            tmp.path(),
            crate::commands::mods::staged::NameSource::FromModDisplayName,
        ),
        "My_Mod.vpk"
    );
    assert_eq!(
        decisions::install_filename_for_dropped(cfg, cfg.primary(), "My Mod"),
        "My_Mod.vpk"
    );
}

/// Archive classification looks for the declared extension, so an archive holding only the
/// old hardcoded type is not treated as installable content.
#[test]
fn archive_classification_reads_the_declared_extension() {
    let zip = make_zip(&[("Mod.vpk", b"a"), ("Other.pak", b"b")]);
    assert_eq!(
        super::zip::list_unit_entries(zip.path(), "vpk").unwrap(),
        vec!["Mod.vpk".to_string()]
    );
    assert_eq!(
        super::zip::list_unit_entries(zip.path(), "pak").unwrap(),
        vec!["Other.pak".to_string()]
    );
}

/// Writes TestMod.pak with a .ucas and a .sig beside it, and returns the pak.
fn pak_with_neighbours() -> (TempDir, std::path::PathBuf) {
    let src = TempDir::new().unwrap();
    let pak = src.path().join("TestMod.pak");
    fs::write(&pak, b"pak header").unwrap();
    fs::write(src.path().join("TestMod.ucas"), b"bulk data").unwrap();
    fs::write(src.path().join("TestMod.sig"), b"signature").unwrap();
    (src, pak)
}

#[test]
fn a_package_declaring_no_companions_installs_the_file_alone() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = &NO_COMPANIONS;
    let sp = get_state_path(game, cfg);
    let (_src, pak) = pak_with_neighbours();

    install_mod_from_path(
        game,
        &sp,
        iostore_mod_data(),
        &pak,
        None,
        cfg,
        cfg.primary(),
    )
    .unwrap();

    let active_dir = tmp.path().join("Paks");
    assert!(active_dir.join("TestMod.pak").is_file());
    assert!(!active_dir.join("TestMod.ucas").exists());
    assert!(!active_dir.join("TestMod.sig").exists());

    disable_mod_op(game, &sp, "1", cfg, None).unwrap();
    let disabled_dir = active_dir.join("disabled");
    assert!(disabled_dir.join("TestMod.pak.disabled").is_file());
    assert!(!disabled_dir.join("TestMod.ucas.disabled").exists());
}

#[test]
fn a_package_declaring_its_own_companion_carries_that_one_and_no_other() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = &SIG_COMPANION;
    let sp = get_state_path(game, cfg);
    let (_src, pak) = pak_with_neighbours();

    install_mod_from_path(
        game,
        &sp,
        iostore_mod_data(),
        &pak,
        None,
        cfg,
        cfg.primary(),
    )
    .unwrap();

    let active_dir = tmp.path().join("Paks");
    assert_eq!(
        fs::read(active_dir.join("TestMod.sig")).unwrap(),
        b"signature"
    );
    assert!(!active_dir.join("TestMod.ucas").exists());

    disable_mod_op(game, &sp, "1", cfg, None).unwrap();
    let disabled_dir = active_dir.join("disabled");
    assert!(disabled_dir.join("TestMod.sig.disabled").is_file());
    assert!(!active_dir.join("TestMod.sig").exists());

    enable_mod_op(game, &sp, "1", cfg, None).unwrap();
    assert!(active_dir.join("TestMod.sig").is_file());

    uninstall_mod_op(game, &sp, "1", cfg).unwrap();
    assert!(!active_dir.join("TestMod.pak").exists());
    assert!(!active_dir.join("TestMod.sig").exists());
}

#[test]
fn modkit_packaged_archive_installs_into_crimeboss_mods_skeleton() {
    let zip = make_zip(&[
        ("MoreMPJobs/", b""),
        ("MoreMPJobs/Content/", b""),
        ("MoreMPJobs/Content/Paks/", b""),
        ("MoreMPJobs/Content/Paks/WindowsNoEditor/", b""),
        (
            "MoreMPJobs/Content/Paks/WindowsNoEditor/MoreMPJobsCrimeBoss-WindowsNoEditor.pak",
            b"pak header",
        ),
        (
            "MoreMPJobs/Content/Paks/WindowsNoEditor/MoreMPJobsCrimeBoss-WindowsNoEditor.ucas",
            b"bulk data",
        ),
        (
            "MoreMPJobs/Content/Paks/WindowsNoEditor/MoreMPJobsCrimeBoss-WindowsNoEditor.utoc",
            b"table of contents",
        ),
    ]);

    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);

    let staged =
        resolve_archive_download(zip.path().to_path_buf(), cfg, &StagingRegistry::new()).unwrap();
    let (extracted, location_tag) = (staged.root.clone(), staged.target_tag.clone());
    assert_eq!(
        location_tag, None,
        "new installs always resolve to the primary Mods/ target"
    );

    let mod_name = "More Multiplayer Jobs";
    let mod_data = InstalledMod {
        uid: "1".into(),
        id: 1,
        name: mod_name.into(),
        filename: mod_folder_name(mod_name),
        enabled: true,
        file_id: Some(1),
        ..InstalledMod::default()
    };
    install_mod_from_path(game, &sp, mod_data, &extracted, None, cfg, cfg.primary()).unwrap();

    let pak_dir = tmp
        .path()
        .join("CrimeBoss/Mods/More_Multiplayer_Jobs/Content/Paks/WindowsNoEditor");
    assert_eq!(
        fs::read(pak_dir.join("MoreMPJobsCrimeBoss-WindowsNoEditor.pak")).unwrap(),
        b"pak header"
    );
    assert_eq!(
        fs::read(pak_dir.join("MoreMPJobsCrimeBoss-WindowsNoEditor.ucas")).unwrap(),
        b"bulk data"
    );
    assert_eq!(
        fs::read(pak_dir.join("MoreMPJobsCrimeBoss-WindowsNoEditor.utoc")).unwrap(),
        b"table of contents"
    );
    // The legacy loose-triplet target is never touched by a new install.
    assert!(!tmp.path().join("CrimeBoss/Content/Paks/~mods").exists());
}

// The loose-triplet convention (no wrapper folder at all, e.g. modworkshop's #1 most-downloaded
// Crime Boss mod, "Total Mission Value") must resolve into the exact same Mods/ skeleton.
#[test]
fn loose_triplet_archive_also_installs_into_crimeboss_mods_skeleton() {
    let zip = make_zip(&[
        ("Nadz_TotalMissionValue_P.pak", b"pak header"),
        ("Nadz_TotalMissionValue_P.ucas", b"bulk data"),
        ("Nadz_TotalMissionValue_P.utoc", b"table of contents"),
    ]);

    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);

    let staged =
        resolve_archive_download(zip.path().to_path_buf(), cfg, &StagingRegistry::new()).unwrap();
    let (extracted, location_tag) = (staged.root.clone(), staged.target_tag.clone());
    assert_eq!(location_tag, None);

    let mod_name = "Total Mission Value";
    let mod_data = InstalledMod {
        uid: "1".into(),
        id: 1,
        name: mod_name.into(),
        filename: mod_folder_name(mod_name),
        enabled: true,
        file_id: Some(1),
        ..InstalledMod::default()
    };
    install_mod_from_path(game, &sp, mod_data, &extracted, None, cfg, cfg.primary()).unwrap();

    let pak_dir = tmp
        .path()
        .join("CrimeBoss/Mods/Total_Mission_Value/Content/Paks/WindowsNoEditor");
    assert_eq!(
        fs::read(pak_dir.join("Nadz_TotalMissionValue_P.pak")).unwrap(),
        b"pak header"
    );
    assert_eq!(
        fs::read(pak_dir.join("Nadz_TotalMissionValue_P.ucas")).unwrap(),
        b"bulk data"
    );
}

// Identification of pre-existing/manually-placed Mods/ content must hash the .pak specifically,
// not "first file alphabetically". A sibling Config/ folder (custom gameplay tags, per the
// ModKit docs) sorts before Content/ and would otherwise be hashed instead.
#[test]
fn hashable_file_for_mod_dir_prefers_pak_over_alphabetically_first_file() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("Config/Tags")).unwrap();
    fs::write(dir.path().join("Config/Tags/Tags.ini"), b"[Mod]\n").unwrap();
    let pak_dir = dir.path().join("Content/Paks/WindowsNoEditor");
    fs::create_dir_all(&pak_dir).unwrap();
    fs::write(pak_dir.join("SomeMod-WindowsNoEditor.pak"), b"pak bytes").unwrap();

    let hashed = hashable_file_for_mod_dir(dir.path(), Some("pak")).unwrap();
    assert_eq!(hashed, pak_dir.join("SomeMod-WindowsNoEditor.pak"));
}

// RAID BLT mods: the marker must win over the alphabetical-first file (which sorts before
// supermod.xml for typical mods, e.g. WolfgangHUD's WolfgangHUDTweakData.lua) because
// modrex-index records SHA256 for the marker, not the first file.
#[test]
fn hashable_file_for_mod_dir_prefers_raid_supermod_marker() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("AaaFirst.lua"), b"lua").unwrap();
    fs::write(dir.path().join("supermod.xml"), b"<mod/>").unwrap();
    assert_eq!(
        hashable_file_for_mod_dir(dir.path(), Some("pak")).unwrap(),
        dir.path().join("supermod.xml")
    );
}

#[test]
fn hashable_file_for_mod_dir_prefers_supermod_over_legacy_mod_xml() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("mod.xml"), b"<table/>").unwrap();
    fs::write(dir.path().join("supermod.xml"), b"<mod/>").unwrap();
    assert_eq!(
        hashable_file_for_mod_dir(dir.path(), Some("pak")).unwrap(),
        dir.path().join("supermod.xml")
    );
}

// ── crimeboss_settings: ModSettings id derivation / file sync ────────────────
// Derivation and schema verified against real installs (see .agents/rules/games.md):
// e.g. DallasPDCrimeBoss-WindowsNoEditor.pak <-> Saved/ModSettings/dallaspd.json.

#[test]
fn settings_id_strips_suffix_and_lowercases() {
    assert_eq!(
        settings_id_from_pak_filename("DallasPDCrimeBoss-WindowsNoEditor.pak"),
        Some("dallaspd".to_string())
    );
    assert_eq!(
        settings_id_from_pak_filename("MoreWeaponVariantsCrimeBoss-WindowsNoEditor.pak"),
        Some("moreweaponvariants".to_string())
    );
}

#[test]
fn settings_id_strips_legacy_priority_prefix_first() {
    // The legacy ~mods target applies a load-order prefix (e.g. 001_) that the in-game id has
    // no awareness of, so stripping it must happen before suffix-matching, not after.
    assert_eq!(
        settings_id_from_pak_filename("001_DallasPDCrimeBoss-WindowsNoEditor.pak"),
        Some("dallaspd".to_string())
    );
}

#[test]
fn settings_id_none_for_non_modkit_naming() {
    // "Total Mission Value", a real mod that bypasses the ModKit's standard pipeline.
    assert_eq!(
        settings_id_from_pak_filename("Nadz_TotalMissionValue_P.pak"),
        None
    );
    assert_eq!(
        settings_id_from_pak_filename("CrimeBoss-WindowsNoEditor.pak"),
        None
    );
    assert_eq!(settings_id_from_pak_filename("NotEvenAPak.txt"), None);
}

#[test]
fn find_pak_in_dir_finds_the_pak_and_ignores_siblings() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("SomeMod-WindowsNoEditor.ucas"), b"").unwrap();
    fs::write(dir.path().join("SomeMod-WindowsNoEditor.pak"), b"").unwrap();
    assert_eq!(
        find_content_file_in_dir(dir.path(), "pak"),
        Some(dir.path().join("SomeMod-WindowsNoEditor.pak"))
    );
}

#[test]
fn find_pak_in_dir_none_when_missing() {
    let dir = TempDir::new().unwrap();
    assert_eq!(find_content_file_in_dir(dir.path(), "pak"), None);
    assert_eq!(
        find_content_file_in_dir(&dir.path().join("nonexistent"), "pak"),
        None
    );
}

#[test]
fn set_enabled_in_file_noops_when_file_missing() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nonexistent.json");
    set_enabled_in_file(&path, false).unwrap();
    assert!(!path.exists());
}

#[test]
fn set_enabled_in_file_flips_value_preserving_other_entries() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mod.json");
    fs::write(
        &path,
        r#"[{"name":"enabled","value":"true"},{"name":"volume","value":"0.8"}]"#,
    )
    .unwrap();

    set_enabled_in_file(&path, false).unwrap();

    let entries: Vec<serde_json::Value> =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(entries.len(), 2, "custom setting must survive the write");
    let enabled = entries
        .iter()
        .find(|e| e["name"] == "enabled")
        .expect("enabled entry");
    assert_eq!(enabled["value"], "false");
    let volume = entries
        .iter()
        .find(|e| e["name"] == "volume")
        .expect("volume entry untouched");
    assert_eq!(volume["value"], "0.8");
}

#[test]
fn set_enabled_in_file_appends_entry_when_absent() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mod.json");
    fs::write(&path, r#"[{"name":"volume","value":"0.8"}]"#).unwrap();

    set_enabled_in_file(&path, true).unwrap();

    let entries: Vec<serde_json::Value> =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(
        entries
            .iter()
            .any(|e| e["name"] == "enabled" && e["value"] == "true")
    );
}

#[test]
fn read_enabled_from_file_reads_the_current_value() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mod.json");
    fs::write(&path, r#"[{"name":"enabled","value":"false"}]"#).unwrap();
    assert_eq!(read_enabled_from_file(&path), Some(false));
}

#[test]
fn read_enabled_from_file_none_when_missing_or_malformed() {
    let dir = TempDir::new().unwrap();
    assert_eq!(
        read_enabled_from_file(&dir.path().join("nonexistent.json")),
        None
    );

    let bad = dir.path().join("bad.json");
    fs::write(&bad, "not json").unwrap();
    assert_eq!(read_enabled_from_file(&bad), None);

    let no_enabled_entry = dir.path().join("no_enabled.json");
    fs::write(&no_enabled_entry, r#"[{"name":"volume","value":"0.8"}]"#).unwrap();
    assert_eq!(read_enabled_from_file(&no_enabled_entry), None);
}

// ── enable after in-game disable (M40 / resync bug) ──────────────────────────
// resync_crimeboss_enabled_flags sets m.enabled=false without moving files, leaving them at the
// active path. enable_mod_op must still sync the settings file in that state.
#[test]
fn enable_mod_op_syncs_settings_when_files_are_at_active_path_but_state_says_disabled() {
    let game_tmp = TempDir::new().unwrap();
    let game = game_tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);

    // Lay down the pak at the active location (files are here, as after a first install).
    let pak_dir = game_tmp
        .path()
        .join("CrimeBoss/Mods/M40_Dallas_Payday/Content/Paks/WindowsNoEditor");
    fs::create_dir_all(&pak_dir).unwrap();
    fs::write(
        pak_dir.join("M40DallasPDCrimeBoss-WindowsNoEditor.pak"),
        b"pak",
    )
    .unwrap();

    // State as left by resync_crimeboss_enabled_flags: enabled=false but files at active path.
    let mut s = read_state(&sp).unwrap();
    s.mods.push(InstalledMod {
        uid: "1".into(),
        id: 1,
        name: "M40 Dallas Payday".into(),
        filename: "M40_Dallas_Payday".into(),
        enabled: false,
        ..InstalledMod::default()
    });
    save_state(&sp, &s).unwrap();

    // ModSettings file exists (game created it on first launch) with "false".
    let profile_tmp = TempDir::new().unwrap();
    let settings_dir = profile_tmp
        .path()
        .join("Saved Games/CrimeBoss/Steam/Saved/ModSettings");
    fs::create_dir_all(&settings_dir).unwrap();
    let settings_file = settings_dir.join("m40dallaspd.json");
    fs::write(&settings_file, r#"[{"name":"enabled","value":"false"}]"#).unwrap();

    crimeboss_settings::USER_PROFILE.set(Some(profile_tmp.path().to_path_buf()));

    enable_mod_op(game, &sp, "1", cfg, Some("steam")).unwrap();

    let entries: Vec<serde_json::Value> =
        serde_json::from_str(&fs::read_to_string(&settings_file).unwrap()).unwrap();
    let enabled_val = entries
        .iter()
        .find(|e| e["name"] == "enabled")
        .and_then(|e| e["value"].as_str())
        .unwrap_or("missing");
    assert_eq!(
        enabled_val, "true",
        "settings file must be synced to true so the next resync doesn't immediately re-disable"
    );
    assert!(
        read_state(&sp).unwrap().mods[0].enabled,
        "state must reflect enabled"
    );
}

// Crime Boss activation is the settings file, not the folder, so writing it before the copies
// on disk are understood meant a refused operation had already switched the mod on in-game.
#[test]
fn a_duplicated_crimeboss_mod_is_refused_before_the_game_is_switched() {
    let game_tmp = TempDir::new().unwrap();
    let game = game_tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);

    for base in [
        "CrimeBoss/Mods/M40_Dallas_Payday",
        "CrimeBoss/Mods/disabled/M40_Dallas_Payday",
    ] {
        let pak_dir = game_tmp
            .path()
            .join(base)
            .join("Content/Paks/WindowsNoEditor");
        fs::create_dir_all(&pak_dir).unwrap();
        fs::write(
            pak_dir.join("M40DallasPDCrimeBoss-WindowsNoEditor.pak"),
            b"pak",
        )
        .unwrap();
    }

    let mut state = read_state(&sp).unwrap();
    state.mods.push(InstalledMod {
        uid: "1".into(),
        id: 1,
        name: "M40 Dallas Payday".into(),
        filename: "M40_Dallas_Payday".into(),
        enabled: true,
        ..InstalledMod::default()
    });
    save_state(&sp, &state).unwrap();

    let profile_tmp = TempDir::new().unwrap();
    let settings_dir = profile_tmp
        .path()
        .join("Saved Games/CrimeBoss/Steam/Saved/ModSettings");
    fs::create_dir_all(&settings_dir).unwrap();
    let settings_file = settings_dir.join("m40dallaspd.json");
    let before = r#"[{"name":"enabled","value":"true"},{"name":"volume","value":"0.8"}]"#;
    fs::write(&settings_file, before).unwrap();

    crimeboss_settings::USER_PROFILE.set(Some(profile_tmp.path().to_path_buf()));
    let err = disable_mod_op(game, &sp, "1", cfg, Some("steam")).unwrap_err();

    assert!(
        err.contains("both the active and disabled folders"),
        "unexpected error: {err}"
    );
    assert_eq!(
        fs::read_to_string(&settings_file).unwrap(),
        before,
        "a refused disable must leave the game's own activation switch alone"
    );
    assert!(
        read_state(&sp).unwrap().mods[0].enabled,
        "the record must still say enabled"
    );
}

// ── ue4ss_modstxt: UE4SS mods.txt sync ────────────────────────────────────────
// Fixture matches the real UE4SS-CB mods.txt byte-for-byte (BOM, CRLF, blank lines, comment,
// trailing "do not move up" warning), verified against the actual downloaded release.

const UE4SS_MODSTXT_FIXTURE: &str = "\u{FEFF}CheatManagerEnablerMod : 1\r\nActorDumperMod : 0\r\nConsoleCommandsMod : 1\r\nConsoleEnablerMod : 1\r\n\r\n\r\n; Built-in keybinds, do not move up!\r\nKeybinds : 1\r\n";

#[test]
fn entry_name_ignores_bom_blanks_and_comments() {
    assert_eq!(
        entry_name("\u{FEFF}CheatManagerEnablerMod : 1"),
        Some("CheatManagerEnablerMod")
    );
    assert_eq!(entry_name("ActorDumperMod : 0"), Some("ActorDumperMod"));
    assert_eq!(entry_name(""), None);
    assert_eq!(entry_name("; Built-in keybinds, do not move up!"), None);
}

#[test]
fn set_enabled_in_mods_txt_noops_when_file_missing() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mods.txt");
    set_enabled_in_mods_txt(&path, "Anything", true).unwrap();
    assert!(!path.exists());
}

#[test]
fn set_enabled_in_mods_txt_flips_first_entry_despite_leading_bom() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mods.txt");
    fs::write(&path, UE4SS_MODSTXT_FIXTURE).unwrap();

    set_enabled_in_mods_txt(&path, "CheatManagerEnablerMod", false).unwrap();
    assert_eq!(
        read_enabled_from_mods_txt(&path, "CheatManagerEnablerMod"),
        Some(false)
    );
    // Untouched entries keep their values.
    assert_eq!(
        read_enabled_from_mods_txt(&path, "ActorDumperMod"),
        Some(false)
    );
    assert_eq!(
        read_enabled_from_mods_txt(&path, "ConsoleCommandsMod"),
        Some(true)
    );
}

#[test]
fn set_enabled_in_mods_txt_preserves_comments_and_blank_lines() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mods.txt");
    fs::write(&path, UE4SS_MODSTXT_FIXTURE).unwrap();

    set_enabled_in_mods_txt(&path, "Keybinds", false).unwrap();
    let content = fs::read_to_string(&path).unwrap();
    assert!(content.contains("; Built-in keybinds, do not move up!"));
    assert!(content.contains("\r\n\r\n\r\n"));
    assert_eq!(read_enabled_from_mods_txt(&path, "Keybinds"), Some(false));
}

#[test]
fn set_enabled_in_mods_txt_appends_a_new_line_for_an_unknown_mod() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mods.txt");
    fs::write(&path, UE4SS_MODSTXT_FIXTURE).unwrap();

    set_enabled_in_mods_txt(&path, "MyNewSubMod", true).unwrap();
    assert_eq!(read_enabled_from_mods_txt(&path, "MyNewSubMod"), Some(true));
    // Existing entries are still intact.
    assert_eq!(read_enabled_from_mods_txt(&path, "Keybinds"), Some(true));
}

#[test]
fn disable_then_enable_ue4ss_submod_edits_mods_txt_not_files() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    let target = cfg.target_for(Some("ue4ss_mods"));

    // The source folder a fresh install would extract: Mods/CoolMod/Scripts/main.lua.
    let src_parent = TempDir::new().unwrap();
    let src = src_parent.path().join("CoolMod");
    fs::create_dir_all(src.join("Scripts")).unwrap();
    fs::write(src.join("Scripts").join("main.lua"), b"-- lua").unwrap();

    let mod_data = InstalledMod {
        uid: "1".into(),
        id: 1,
        name: "Cool Mod".into(),
        filename: "CoolMod".into(),
        enabled: true,
        file_id: Some(1),
        ..InstalledMod::default()
    };
    install_mod_from_path(game, &sp, mod_data, &src, None, cfg, target).unwrap();

    // UE4SS owns mods.txt, so simulate it already existing with this mod enabled.
    let mods_txt = mods_base(game, target).join("mods.txt");
    fs::write(&mods_txt, "CoolMod : 1\r\n").unwrap();
    let main_lua = mods_base(game, target)
        .join("CoolMod")
        .join("Scripts")
        .join("main.lua");
    assert!(main_lua.exists());

    disable_mod_op(game, &sp, "1", cfg, None).unwrap();
    // The files never move. Only the mods.txt line and the tracked flag change.
    assert!(main_lua.exists());
    assert_eq!(
        read_enabled_from_mods_txt(&mods_txt, "CoolMod"),
        Some(false)
    );
    assert!(!read_state(&sp).unwrap().mods[0].enabled);

    enable_mod_op(game, &sp, "1", cfg, None).unwrap();
    assert!(main_lua.exists());
    assert_eq!(read_enabled_from_mods_txt(&mods_txt, "CoolMod"), Some(true));
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

#[test]
fn read_enabled_from_mods_txt_none_when_missing_or_unknown() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mods.txt");
    assert_eq!(read_enabled_from_mods_txt(&path, "Anything"), None);

    fs::write(&path, UE4SS_MODSTXT_FIXTURE).unwrap();
    assert_eq!(read_enabled_from_mods_txt(&path, "NotInFile"), None);
}

// ── input decoder selection ────────────────────────────────────────

const fn overrides_target() -> ScanTarget {
    ScanTarget {
        tag: "mod_overrides",
        label_key: "overrides",
        label_name: None,
        shared_paks: None,
        unit: ModUnit::Directory {
            entry_markers: &[],
            scan_markers: &[],
            index_gated_markers: &[],
            excluded_names: &[],
            priority_prefix: false,
            unreal_plugin: false,
        },
        companions: &[],
        contained_extension: None,
        enabled_state: Activation::Filesystem,
        mods_subpath: &["assets", "mod_overrides"],
        disabled_subpath: &["assets", "mod_overrides", "disabled"],
        legacy_backup_subpath: Some(&["assets", "mod_overrides.bak"]),
        store_layouts: &[],
    }
}

static DECODER_TARGETS: [ScanTarget; 1] = [overrides_target()];
static PDMOD_BINDING: std::sync::LazyLock<Vec<crate::game_package::DecoderBinding>> =
    std::sync::LazyLock::new(|| {
        vec![crate::game_package::DecoderBinding::Pdmod {
            target: "mod_overrides".to_string(),
        }]
    });

fn decoder_engine(game_id: &'static str, decoders: bool) -> ModEngineConfig {
    ModEngineConfig {
        game_id,
        decoders: if decoders { &PDMOD_BINDING } else { &[] },
        index_game_name: "Fixture",
        mod_metadata: ModMetadata::Diesel,
        targets: &DECODER_TARGETS,
    }
}

fn written_pdmod() -> NamedTempFile {
    let bytes = super::pdmod::build_pdmod(&[("units/weapons/glock/glock", "texture", b"pixels")]);
    let file = NamedTempFile::with_suffix(".pdmod").unwrap();
    fs::write(file.path(), &bytes).unwrap();
    file
}

#[test]
fn a_declared_decoder_runs_under_any_game_id() {
    let file = written_pdmod();
    let registry = StagingRegistry::new();
    let staged = resolve_archive_download(
        file.path().to_path_buf(),
        &decoder_engine("raid", true),
        &registry,
    )
    .expect("declared decoder resolves");
    assert_eq!(staged.target_tag.as_deref(), Some("mod_overrides"));
    assert!(staged.root.to_string_lossy().contains("modrex-pdmod-"));
}

#[test]
fn the_pdth_game_id_alone_does_not_select_a_decoder() {
    let file = written_pdmod();
    let registry = StagingRegistry::new();
    let resolved = resolve_archive_download(
        file.path().to_path_buf(),
        &decoder_engine("pdth", false),
        &registry,
    );
    let decoded = match &resolved {
        Ok(staged) => staged.root.to_string_lossy().contains("modrex-pdmod-"),
        Err(_) => false,
    };
    assert!(!decoded, "an undeclared decoder must not run");
}

// ── enabled-state mechanism selection ────────────────────────────────────────

fn target_named(game_id: &str, tag: &str) -> &'static ScanTarget {
    engine_for_game(game_id)
        .unwrap()
        .targets
        .iter()
        .find(|t| t.tag == tag)
        .unwrap()
}

#[test]
fn ue4ss_targets_select_mods_txt_activation() {
    for game_id in ["pd3", "cb"] {
        assert_eq!(
            target_named(game_id, "ue4ss_mods").enabled_state,
            Activation::Ue4ssModsTxt,
            "{game_id}"
        );
    }
}

#[test]
fn file_unit_targets_select_filesystem_activation() {
    for (game_id, tag) in [("pd3", "paks"), ("cb", "paks")] {
        let target = target_named(game_id, tag);
        assert!(!target.is_directory_unit(), "{game_id}/{tag}");
        assert_eq!(
            target.enabled_state,
            Activation::Filesystem,
            "{game_id}/{tag}"
        );
    }
}

#[test]
fn directory_unit_targets_select_filesystem_activation() {
    for (game_id, tag) in [
        ("cb", "mods"),
        ("pd2", "mods"),
        ("pd2", "mod_overrides"),
        ("pdth", "mods"),
        ("pdth", "mod_overrides"),
        ("raid", "mods"),
    ] {
        let target = target_named(game_id, tag);
        assert!(target.is_directory_unit(), "{game_id}/{tag}");
        assert_eq!(
            target.enabled_state,
            Activation::Filesystem,
            "{game_id}/{tag}"
        );
    }
}

const fn crossed_target(tag: &'static str, enabled_state: Activation) -> ScanTarget {
    ScanTarget {
        tag,
        label_key: "loaderMods",
        label_name: Some("UE4SS"),
        shared_paks: None,
        unit: ModUnit::Directory {
            entry_markers: &["Scripts/main.lua"],
            scan_markers: &["Scripts/main.lua"],
            index_gated_markers: &[],
            excluded_names: &[],
            priority_prefix: false,
            unreal_plugin: false,
        },
        companions: &[],
        contained_extension: None,
        enabled_state,
        mods_subpath: &["Binaries", "Win64", "Mods"],
        disabled_subpath: &["Binaries", "Win64", "Mods", "disabled"],
        legacy_backup_subpath: Some(&["Binaries", "Win64", "Mods.bak"]),
        store_layouts: &[],
    }
}

const fn crossed_engine(targets: &'static [ScanTarget]) -> ModEngineConfig {
    ModEngineConfig {
        game_id: "fixture",
        decoders: &[],
        index_game_name: "Fixture",
        mod_metadata: ModMetadata::None,
        targets,
    }
}

static MODS_TXT_UNDER_ANOTHER_TAG: [ScanTarget; 1] =
    [crossed_target("scripts", Activation::Ue4ssModsTxt)];
static FILESYSTEM_UNDER_THE_UE4SS_TAG: [ScanTarget; 1] =
    [crossed_target("ue4ss_mods", Activation::Filesystem)];
static MODS_TXT_TAG_ENGINE: ModEngineConfig = crossed_engine(&MODS_TXT_UNDER_ANOTHER_TAG);
static FILESYSTEM_TAG_ENGINE: ModEngineConfig = crossed_engine(&FILESYSTEM_UNDER_THE_UE4SS_TAG);

/// Returns the state path, the mods.txt path and the sub-mod's script.
fn stage_crossed_submod(game: &TempDir, cfg: &ModEngineConfig) -> (PathBuf, PathBuf, PathBuf) {
    let root = game.path().to_str().unwrap();
    let mods = mods_base(root, cfg.primary());
    let main_lua = mods.join("CoolMod").join("Scripts").join("main.lua");
    fs::create_dir_all(main_lua.parent().unwrap()).unwrap();
    fs::write(&main_lua, b"-- lua").unwrap();
    let mods_txt = mods.join("mods.txt");
    fs::write(&mods_txt, "CoolMod : 1\r\n").unwrap();

    let sp = get_state_path(root, cfg);
    let mut state = read_state(&sp).unwrap();
    state.mods.push(InstalledMod {
        uid: "1".into(),
        id: 1,
        name: "Cool Mod".into(),
        filename: "CoolMod".into(),
        enabled: true,
        ..InstalledMod::default()
    });
    save_state(&sp, &state).unwrap();
    (sp, mods_txt, main_lua)
}

#[test]
fn the_mods_txt_mechanism_applies_under_a_tag_other_than_ue4ss_mods() {
    let game = TempDir::new().unwrap();
    let cfg = &MODS_TXT_TAG_ENGINE;
    let root = game.path().to_str().unwrap();
    assert_eq!(cfg.primary().tag, "scripts");
    let (sp, mods_txt, main_lua) = stage_crossed_submod(&game, cfg);

    disable_mod_op(root, &sp, "1", cfg, None).unwrap();
    assert!(main_lua.exists(), "the files must not move");
    assert_eq!(
        read_enabled_from_mods_txt(&mods_txt, "CoolMod"),
        Some(false)
    );
    assert!(!read_state(&sp).unwrap().mods[0].enabled);

    enable_mod_op(root, &sp, "1", cfg, None).unwrap();
    assert!(main_lua.exists(), "the files must not move");
    assert_eq!(read_enabled_from_mods_txt(&mods_txt, "CoolMod"), Some(true));
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

#[test]
fn the_ue4ss_mods_tag_alone_does_not_select_the_mods_txt_mechanism() {
    let game = TempDir::new().unwrap();
    let cfg = &FILESYSTEM_TAG_ENGINE;
    let root = game.path().to_str().unwrap();
    assert_eq!(cfg.primary().tag, "ue4ss_mods");
    let (sp, mods_txt, main_lua) = stage_crossed_submod(&game, cfg);
    let disabled_lua = disabled_mod_path(root, "CoolMod", None, cfg.primary())
        .join("Scripts")
        .join("main.lua");

    disable_mod_op(root, &sp, "1", cfg, None).unwrap();
    assert!(!main_lua.exists());
    assert!(
        disabled_lua.exists(),
        "the folder must move to the disabled dir"
    );
    assert_eq!(
        read_enabled_from_mods_txt(&mods_txt, "CoolMod"),
        Some(true),
        "mods.txt must be untouched"
    );
    assert!(!read_state(&sp).unwrap().mods[0].enabled);

    enable_mod_op(root, &sp, "1", cfg, None).unwrap();
    assert!(main_lua.exists());
    assert!(!disabled_lua.exists());
    assert_eq!(read_enabled_from_mods_txt(&mods_txt, "CoolMod"), Some(true));
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

// ── Crime Boss multi-pak bundle archives (ZIP_MULTI_PAK) ──────────────────────
// Real-world shape verified against modworkshop mod id 56196 ("Career Criminal Janitor Set"):
// two independent mods ("The Cleaner", "The Sweeper") bundled in one archive, each with its own
// Content/Paks/WindowsNoEditor triplet. install_from_zip_entry (the command this exercises the
// underlying pieces of) cannot be unit-tested directly, needing an AppHandle and a network
// call, but resolve_archive_download's detection and extract_entry_into_crimeboss_skeleton's
// per-entry extraction are exactly what it relies on, and both are directly testable.

fn janitor_bundle_zip() -> NamedTempFile {
    make_zip(&[
        ("The Cleaner/", b""),
        ("The Cleaner/Content/", b""),
        ("The Cleaner/Content/Paks/", b""),
        ("The Cleaner/Content/Paks/WindowsNoEditor/", b""),
        (
            "The Cleaner/Content/Paks/WindowsNoEditor/Slippery_JanitorCrimeBoss-WindowsNoEditor.pak",
            b"cleaner pak",
        ),
        (
            "The Cleaner/Content/Paks/WindowsNoEditor/Slippery_JanitorCrimeBoss-WindowsNoEditor.ucas",
            b"cleaner bulk data",
        ),
        (
            "The Cleaner/Content/Paks/WindowsNoEditor/Slippery_JanitorCrimeBoss-WindowsNoEditor.utoc",
            b"cleaner toc",
        ),
        ("The Sweeper/", b""),
        ("The Sweeper/Content/", b""),
        ("The Sweeper/Content/Paks/", b""),
        ("The Sweeper/Content/Paks/WindowsNoEditor/", b""),
        (
            "The Sweeper/Content/Paks/WindowsNoEditor/Career_Criminal_JanitorCrimeBoss-WindowsNoEditor.pak",
            b"sweeper pak",
        ),
        (
            "The Sweeper/Content/Paks/WindowsNoEditor/Career_Criminal_JanitorCrimeBoss-WindowsNoEditor.ucas",
            b"sweeper bulk data",
        ),
        (
            "The Sweeper/Content/Paks/WindowsNoEditor/Career_Criminal_JanitorCrimeBoss-WindowsNoEditor.utoc",
            b"sweeper toc",
        ),
    ])
}

#[test]
fn crimeboss_bundle_archive_resolves_to_zip_multi_pak_with_both_entries() {
    let zip = janitor_bundle_zip();
    let cfg = engine_for_game("cb").unwrap();

    let err = resolve_archive_download(zip.path().to_path_buf(), cfg, &StagingRegistry::new())
        .unwrap_err();
    let ResolveError::Prompt(prompt) = err else {
        panic!("expected a prompt, got {err:?}");
    };
    let InstallPrompt::ZipMultiPak(zip) = *prompt else {
        panic!("expected a multi-pak prompt");
    };
    // Assert on the serialized shape: it is the renderer wire payload.
    let payload = serde_json::to_value(&zip).unwrap();
    let entries: Vec<&str> = payload["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap())
        .collect();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().any(|e| e.contains("Slippery_Janitor")));
    assert!(
        entries
            .iter()
            .any(|e| e.contains("Career_Criminal_Janitor"))
    );
}

#[test]
fn crimeboss_bundle_archive_each_entry_installs_independently_without_cross_contamination() {
    let zip = janitor_bundle_zip();
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);

    for (entry, mod_name, expected_pak, expected_bytes) in [
        (
            "The Cleaner/Content/Paks/WindowsNoEditor/Slippery_JanitorCrimeBoss-WindowsNoEditor.pak",
            "The Cleaner",
            "Slippery_JanitorCrimeBoss-WindowsNoEditor.pak",
            b"cleaner pak".as_slice(),
        ),
        (
            "The Sweeper/Content/Paks/WindowsNoEditor/Career_Criminal_JanitorCrimeBoss-WindowsNoEditor.pak",
            "The Sweeper",
            "Career_Criminal_JanitorCrimeBoss-WindowsNoEditor.pak",
            b"sweeper pak".as_slice(),
        ),
    ] {
        let skeleton = super::zip::extract_entry_into_crimeboss_skeleton_at(
            zip.path(),
            &super::zip::staged_entry_for_test(zip.path(), entry),
            &["ucas", "utoc"],
        )
        .unwrap();
        let mod_data = InstalledMod {
            uid: entry.to_string(),
            id: 1,
            name: mod_name.to_string(),
            filename: mod_folder_name(mod_name),
            enabled: true,
            file_id: Some(1),
            ..InstalledMod::default()
        };
        install_mod_from_path(game, &sp, mod_data, &skeleton, None, cfg, cfg.primary()).unwrap();

        let pak_dir = tmp
            .path()
            .join("CrimeBoss/Mods")
            .join(mod_folder_name(mod_name))
            .join("Content/Paks/WindowsNoEditor");
        assert_eq!(
            fs::read(pak_dir.join(expected_pak)).unwrap(),
            expected_bytes
        );
    }

    // Neither install's content leaked into the other's folder.
    let cleaner_dir = tmp
        .path()
        .join("CrimeBoss/Mods/The_Cleaner/Content/Paks/WindowsNoEditor");
    let sweeper_dir = tmp
        .path()
        .join("CrimeBoss/Mods/The_Sweeper/Content/Paks/WindowsNoEditor");
    assert!(
        !cleaner_dir
            .join("Career_Criminal_JanitorCrimeBoss-WindowsNoEditor.pak")
            .exists()
    );
    assert!(
        !sweeper_dir
            .join("Slippery_JanitorCrimeBoss-WindowsNoEditor.pak")
            .exists()
    );
}

// ── reorder respects each target's priority_prefix flag ──────────────────────

#[test]
fn reorder_skips_priority_prefix_for_targets_that_dont_use_it() {
    // Crime Boss's primary mods target manages order via ModSettings JSON, not filename
    // prefixes (engine.rs: priority_prefix: false), so reordering must leave the name as-is.
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![
                InstalledMod {
                    uid: "a".to_string(),
                    filename: "Foo".to_string(),
                    enabled: true,
                    ..InstalledMod::default()
                },
                InstalledMod {
                    uid: "b".to_string(),
                    filename: "Bar".to_string(),
                    enabled: true,
                    ..InstalledMod::default()
                },
            ],
        },
    )
    .unwrap();

    reorder_mods_in_folder_op(game, &sp, None, &["b".to_string(), "a".to_string()], cfg).unwrap();

    let state = read_state(&sp).unwrap();
    let filenames: Vec<&str> = state.mods.iter().map(|m| m.filename.as_str()).collect();
    assert_eq!(filenames, vec!["Foo", "Bar"]);
}

#[test]
fn reorder_applies_priority_prefix_for_targets_that_use_it() {
    // PD3's paks target relies on the numeric prefix for UE5's alphabetical pak load order.
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![
                InstalledMod {
                    uid: "a".to_string(),
                    filename: "Foo.pak".to_string(),
                    enabled: true,
                    ..InstalledMod::default()
                },
                InstalledMod {
                    uid: "b".to_string(),
                    filename: "Bar.pak".to_string(),
                    enabled: true,
                    ..InstalledMod::default()
                },
            ],
        },
    )
    .unwrap();

    reorder_mods_in_folder_op(game, &sp, None, &["b".to_string(), "a".to_string()], cfg).unwrap();

    let state = read_state(&sp).unwrap();
    let filenames: Vec<&str> = state.mods.iter().map(|m| m.filename.as_str()).collect();
    assert_eq!(filenames, vec!["001_Foo.pak", "002_Bar.pak"]);
}

// ── renames carry .ucas and .utoc ────────────────────────────────────────────

fn write_triplet(dir: &Path, stem: &str, suffix: &str) {
    fs::create_dir_all(dir).unwrap();
    for ext in ["pak", "ucas", "utoc"] {
        fs::write(
            dir.join(format!("{stem}.{ext}{suffix}")),
            format!("{stem} {ext}"),
        )
        .unwrap();
    }
}

fn assert_triplet(dir: &Path, stem: &str, suffix: &str, content_stem: &str) {
    for ext in ["pak", "ucas", "utoc"] {
        let path = dir.join(format!("{stem}.{ext}{suffix}"));
        assert_eq!(
            fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}")),
            format!("{content_stem} {ext}")
        );
    }
}

fn pak_record(uid: &str, filename: &str, enabled: bool, priority: i64) -> InstalledMod {
    InstalledMod {
        uid: uid.into(),
        filename: filename.into(),
        enabled,
        priority: Some(priority),
        ..InstalledMod::default()
    }
}

#[test]
fn target_scoped_move_of_crime_boss_modkit_mod_leaves_legacy_paks_untouched() {
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    let legacy = cfg.target_for(Some("paks"));
    let legacy_active = mods_dir(game, legacy);
    let legacy_disabled = disabled_dir(game, legacy);
    fs::create_dir_all(active.join("Skins/Moving")).unwrap();
    fs::create_dir_all(active.join("High")).unwrap();
    fs::create_dir_all(active.join("Low")).unwrap();
    write_triplet(&legacy_active, "077_Legacy", "");
    write_triplet(&legacy_disabled, "088_Disabled", ".disabled");
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("f", "Skins", None)],
            mods: vec![
                InstalledMod {
                    folder_id: Some("f".into()),
                    ..pak_record("moving", "Moving", true, 4)
                },
                pak_record("low", "Low", true, 3),
                InstalledMod {
                    location: Some("mods".into()),
                    ..pak_record("high", "High", true, 9)
                },
                InstalledMod {
                    location: Some("paks".into()),
                    ..pak_record("legacy", "077_Legacy.pak", true, 77)
                },
                InstalledMod {
                    location: Some("paks".into()),
                    ..pak_record("disabled", "088_Disabled.pak", false, 88)
                },
            ],
        },
    )
    .unwrap();
    let before = read_state(&sp).unwrap();

    move_mod_to_folder_op(game, &sp, "moving", None, 1, cfg).unwrap();

    let state = read_state(&sp).unwrap();
    assert!(active.join("Moving").is_dir());
    assert!(!active.join("Skins/Moving").exists());
    assert_eq!(state.mods[0].folder_id, None);
    assert_eq!(state.mods[0].priority, Some(2));
    assert_eq!(state.mods[1].priority, Some(1));
    assert_eq!(state.mods[2].priority, Some(3));
    assert_eq!(state.mods[0].filename, "Moving");
    for index in [3, 4] {
        assert_eq!(
            serde_json::to_value(&state.mods[index]).unwrap(),
            serde_json::to_value(&before.mods[index]).unwrap()
        );
    }
    assert_triplet(&legacy_active, "077_Legacy", "", "077_Legacy");
    assert_triplet(
        &legacy_disabled,
        "088_Disabled",
        ".disabled",
        "088_Disabled",
    );
    assert_eq!(fs::read_dir(&legacy_active).unwrap().count(), 4);
    assert_eq!(fs::read_dir(&legacy_disabled).unwrap().count(), 3);
    assert_eq!(state.folders[0].priority, before.folders[0].priority);

    move_mod_to_folder_op(game, &sp, "high", None, 2, cfg).unwrap();

    let state = read_state(&sp).unwrap();
    assert_eq!(state.mods[0].priority, Some(3));
    assert_eq!(state.mods[1].priority, Some(2));
    assert_eq!(state.mods[2].priority, Some(1));
    assert_triplet(&legacy_active, "077_Legacy", "", "077_Legacy");
}

#[test]
fn target_scoped_pd3_move_ignores_root_ue4ss_mod_and_clamps_position() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    write_triplet(&active.join("001_Skins"), "009_Moving", "");
    write_triplet(&active, "005_Root", "");
    fs::create_dir_all(lua.join("LuaMod/Scripts")).unwrap();
    fs::write(lua.join("LuaMod/Scripts/main.lua"), b"script").unwrap();
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("f", "001_Skins", None)],
            mods: vec![
                InstalledMod {
                    folder_id: Some("f".into()),
                    ..pak_record("moving", "009_Moving.pak", true, 9)
                },
                pak_record("root", "005_Root.pak", true, 5),
                InstalledMod {
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("lua", "LuaMod", true, 99)
                },
            ],
        },
    )
    .unwrap();

    move_mod_to_folder_op(game, &sp, "moving", None, usize::MAX, cfg).unwrap();

    let state = read_state(&sp).unwrap();
    assert_eq!(state.mods[0].priority, Some(1));
    assert_eq!(state.mods[1].priority, Some(2));
    assert_eq!(state.mods[2].priority, Some(99));
    assert_eq!(state.mods[2].filename, "LuaMod");
    assert_eq!(state.mods[2].folder_id, None);
    assert_triplet(&active, "001_Moving", "", "009_Moving");
    assert_triplet(&active, "002_Root", "", "005_Root");
    assert_eq!(
        fs::read(lua.join("LuaMod/Scripts/main.lua")).unwrap(),
        b"script"
    );
}

#[test]
fn target_scoped_reorder_in_folder_numbers_each_location_independently() {
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let legacy = mods_dir(game, cfg.target_for(Some("paks")));
    write_triplet(&legacy, "008_Legacy", "");
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![
                pak_record("a", "A", true, 5),
                InstalledMod {
                    location: Some("mods".into()),
                    ..pak_record("b", "B", true, 6)
                },
                InstalledMod {
                    location: Some("paks".into()),
                    ..pak_record("legacy", "008_Legacy.pak", true, 8)
                },
                InstalledMod {
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("lua", "LuaMod", true, 55)
                },
            ],
        },
    )
    .unwrap();

    reorder_mods_in_folder_op(
        game,
        &sp,
        None,
        &["a".into(), "legacy".into(), "b".into()],
        cfg,
    )
    .unwrap();

    let state = read_state(&sp).unwrap();
    assert_eq!(state.mods[0].priority, Some(2));
    assert_eq!(state.mods[1].priority, Some(1));
    assert_eq!(state.mods[2].priority, Some(1));
    assert_eq!(state.mods[3].priority, Some(55));
    assert_eq!(state.mods[3].filename, "LuaMod");
    assert_triplet(&legacy, "001_Legacy", "", "008_Legacy");
}

#[test]
fn target_scoped_reorder_children_preserves_folder_priority_handling() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    write_triplet(&active, "008_Root", "");
    write_triplet(&active.join("002_Skins"), "009_Child", "");
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("f", "002_Skins", None)],
            mods: vec![
                pak_record("root", "008_Root.pak", true, 8),
                InstalledMod {
                    folder_id: Some("f".into()),
                    ..pak_record("child", "009_Child.pak", true, 9)
                },
                InstalledMod {
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("lua", "LuaMod", true, 99)
                },
                InstalledMod {
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("other", "OtherLuaMod", true, 77)
                },
            ],
        },
    )
    .unwrap();

    reorder_children_op(
        game,
        &sp,
        None,
        &[
            TopLevelItem::Mod { id: "root".into() },
            TopLevelItem::Mod { id: "lua".into() },
            TopLevelItem::Folder { id: "f".into() },
            TopLevelItem::Mod { id: "child".into() },
        ],
        cfg,
    )
    .unwrap();

    let state = read_state(&sp).unwrap();
    assert_eq!(state.folders[0].priority, 1);
    assert_eq!(state.folders[0].disk_name, "001_Skins");
    assert_eq!(state.mods[0].priority, Some(2));
    assert!(state.mods[0].priority.unwrap() > state.folders[0].priority);
    assert_eq!(state.mods[1].priority, Some(9));
    assert_eq!(state.mods[2].priority, Some(1));
    assert_eq!(state.mods[2].filename, "LuaMod");
    assert_eq!(state.mods[3].priority, Some(77));
    assert_eq!(state.mods[3].filename, "OtherLuaMod");
    assert_triplet(&active, "002_Root", "", "008_Root");
    assert_triplet(&active.join("001_Skins"), "009_Child", "", "009_Child");
}

#[test]
fn target_scoped_folder_delete_ignores_other_locations_when_promoting_mods() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    write_triplet(&active.join("001_Skins"), "009_Child", "");
    write_triplet(&active, "004_Root", "");
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("f", "001_Skins", None)],
            mods: vec![
                InstalledMod {
                    folder_id: Some("f".into()),
                    ..pak_record("child", "009_Child.pak", true, 9)
                },
                pak_record("root", "004_Root.pak", true, 4),
                InstalledMod {
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("lua", "LuaMod", true, 99)
                },
            ],
        },
    )
    .unwrap();

    delete_folder_op(game, &sp, "f", cfg).unwrap();

    let state = read_state(&sp).unwrap();
    assert!(state.folders.is_empty());
    assert_eq!(state.mods[0].priority, Some(5));
    assert_eq!(state.mods[0].folder_id, None);
    assert_eq!(state.mods[1].priority, Some(4));
    assert_eq!(state.mods[2].priority, Some(99));
    assert_eq!(state.mods[2].filename, "LuaMod");
    assert_triplet(&active, "005_Child", "", "009_Child");
    assert_triplet(&active, "004_Root", "", "004_Root");
}

#[test]
fn reorder_in_folder_renames_companions_of_enabled_and_disabled_mods() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    let disabled = disabled_dir(game, cfg.primary());
    write_triplet(&active, "005_A_P", "");
    write_triplet(&disabled, "009_B_P", ".disabled");
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![
                pak_record("a", "005_A_P.pak", true, 5),
                pak_record("b", "009_B_P.pak", false, 9),
            ],
        },
    )
    .unwrap();

    reorder_mods_in_folder_op(game, &sp, None, &["a".into(), "b".into()], cfg).unwrap();

    assert_triplet(&active, "002_A_P", "", "005_A_P");
    assert_triplet(&disabled, "001_B_P", ".disabled", "009_B_P");
    let names: Vec<String> = read_state(&sp)
        .unwrap()
        .mods
        .into_iter()
        .map(|m| m.filename)
        .collect();
    assert_eq!(names, vec!["002_A_P.pak", "001_B_P.pak"]);
}

#[test]
fn reorder_children_renames_companions_and_folders_together() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    write_triplet(&active, "001_A_P", "");
    write_triplet(&active.join("002_Skins"), "001_S_P", "");
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("f", "002_Skins", None)],
            mods: vec![
                pak_record("a", "001_A_P.pak", true, 1),
                InstalledMod {
                    folder_id: Some("f".into()),
                    ..pak_record("s", "001_S_P.pak", true, 1)
                },
            ],
        },
    )
    .unwrap();

    reorder_children_op(
        game,
        &sp,
        None,
        &[
            TopLevelItem::Mod { id: "a".into() },
            TopLevelItem::Folder { id: "f".into() },
        ],
        cfg,
    )
    .unwrap();

    assert_triplet(&active, "002_A_P", "", "001_A_P");
    assert_triplet(&active.join("001_Skins"), "001_S_P", "", "001_S_P");
    assert!(!active.join("002_Skins").exists());
}

#[test]
fn moving_a_mod_into_a_folder_takes_its_companions() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    let disabled = disabled_dir(game, cfg.primary());
    write_triplet(&active, "003_A_P", "");
    write_triplet(&disabled, "004_B_P", ".disabled");
    fs::create_dir_all(active.join("001_Skins")).unwrap();
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("f", "001_Skins", None)],
            mods: vec![
                pak_record("a", "003_A_P.pak", true, 3),
                pak_record("b", "004_B_P.pak", false, 4),
            ],
        },
    )
    .unwrap();

    move_mod_to_folder_op(game, &sp, "a", Some("f".into()), 0, cfg).unwrap();
    move_mod_to_folder_op(game, &sp, "b", Some("f".into()), 0, cfg).unwrap();

    assert_triplet(&active.join("001_Skins"), "001_A_P", "", "003_A_P");
    assert_triplet(
        &disabled.join("001_Skins"),
        "002_B_P",
        ".disabled",
        "004_B_P",
    );
    assert_eq!(fs::read_dir(&active).unwrap().count(), 3);
}

#[test]
fn reordering_legacy_crime_boss_paks_renames_their_companions() {
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let legacy = cfg.target_for(Some("paks"));
    let active = mods_dir(game, legacy);
    write_triplet(&active, "004_Loose", "");
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![InstalledMod {
                location: Some("paks".into()),
                ..pak_record("l", "004_Loose.pak", true, 4)
            }],
        },
    )
    .unwrap();

    reorder_mods_in_folder_op(game, &sp, None, &["l".into()], cfg).unwrap();

    assert_triplet(&active, "001_Loose", "", "004_Loose");
}

#[test]
fn deleting_a_folder_moves_its_mods_and_companions_to_the_parent() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    let disabled = disabled_dir(game, cfg.primary());
    write_triplet(&active, "001_R_P", "");
    write_triplet(&active.join("002_Skins"), "001_S_P", "");
    write_triplet(&disabled.join("002_Skins"), "002_T_P", ".disabled");
    write_triplet(&active.join("002_Skins").join("001_Sub"), "001_U_P", "");
    save_state(
        &sp,
        &ModsState {
            folders: vec![
                folder("f", "002_Skins", None),
                folder("g", "001_Sub", Some("f")),
            ],
            mods: vec![
                pak_record("r", "001_R_P.pak", true, 1),
                InstalledMod {
                    folder_id: Some("f".into()),
                    ..pak_record("s", "001_S_P.pak", true, 1)
                },
                InstalledMod {
                    folder_id: Some("f".into()),
                    ..pak_record("t", "002_T_P.pak", false, 2)
                },
                InstalledMod {
                    folder_id: Some("g".into()),
                    ..pak_record("u", "001_U_P.pak", true, 1)
                },
            ],
        },
    )
    .unwrap();

    delete_folder_op(game, &sp, "f", cfg).unwrap();

    assert_triplet(&active, "002_S_P", "", "001_S_P");
    assert_triplet(&disabled, "003_T_P", ".disabled", "002_T_P");
    assert_triplet(&active.join("004_Sub"), "001_U_P", "", "001_U_P");
    assert!(!active.join("002_Skins").exists());
    assert!(!disabled.join("002_Skins").exists());
    let state = read_state(&sp).unwrap();
    assert_eq!(state.folders.len(), 1);
    assert_eq!(state.folders[0].disk_name, "004_Sub");
}

#[test]
fn deleting_a_folder_keeps_files_no_mod_tracks() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    write_triplet(&active.join("001_Skins"), "001_S_P", "");
    fs::write(active.join("001_Skins").join("notes.txt"), "mine").unwrap();
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("f", "001_Skins", None)],
            mods: vec![InstalledMod {
                folder_id: Some("f".into()),
                ..pak_record("s", "001_S_P.pak", true, 1)
            }],
        },
    )
    .unwrap();

    delete_folder_op(game, &sp, "f", cfg).unwrap();

    assert_triplet(&active, "001_S_P", "", "001_S_P");
    assert_eq!(
        fs::read_to_string(active.join("001_Skins").join("notes.txt")).unwrap(),
        "mine"
    );
    assert!(read_state(&sp).unwrap().folders.is_empty());
}

// ── restore_install_identities ──────────────────────────────────────────────

struct Relabeled {
    _tmp: TempDir,
    game: String,
    cfg: &'static ModEngineConfig,
    index: rusqlite::Connection,
    record: InstalledMod,
}

/// A disabled mod installed from file 102527 of mod 53507, relabeled as Real HUD Icons
/// (mod 49168, file 102103) whose pak stub carries the same bytes.
fn relabeled() -> Relabeled {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap().to_string();
    let cfg = engine_for_game("pd3").unwrap();
    let disabled = disabled_dir(&game, cfg.primary());
    fs::create_dir_all(&disabled).unwrap();
    fs::write(disabled.join("003_Dust_P.pak.disabled"), "shared stub").unwrap();
    fs::write(disabled.join("003_Dust_P.ucas.disabled"), "dust ucas").unwrap();
    fs::write(disabled.join("003_Dust_P.utoc.disabled"), "dust utoc").unwrap();
    let hash = |name: &str| hash_file(&disabled.join(name)).unwrap().unwrap();

    let index = rusqlite::Connection::open_in_memory().unwrap();
    index
        .execute_batch(
            "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE sources (id INTEGER PRIMARY KEY, game_id INTEGER);
             CREATE TABLE mods (id INTEGER PRIMARY KEY, source_id INTEGER, remote_id INTEGER, name TEXT);
             CREATE TABLE files (id INTEGER PRIMARY KEY, mod_id INTEGER, remote_id INTEGER, sha256 TEXT, version TEXT, entry_name TEXT NOT NULL DEFAULT '');
             INSERT INTO games VALUES (1, 'PAYDAY 3');
             INSERT INTO sources VALUES (1, 1);
             INSERT INTO mods VALUES (1, 1, 49168, 'Real HUD Icons');
             INSERT INTO mods VALUES (2, 1, 53507, 'remove KU-59 dust cover');",
        )
        .unwrap();
    let stub = hash("003_Dust_P.pak.disabled");
    index
        .execute(
            "INSERT INTO files (mod_id, remote_id, sha256, version, entry_name) VALUES
             (1, 102103, ?1, '3.0', 'RealHudIcons_P.pak'),
             (2, 102527, ?1, '1.2', 'no dust cover ku59_P.pak'),
             (2, 102527, ?2, '1.2', 'no dust cover ku59_P.ucas')",
            rusqlite::params![stub, hash("003_Dust_P.ucas.disabled")],
        )
        .unwrap();

    let mut record = InstalledMod {
        uid: "102527".into(),
        name: "Real HUD Icons".into(),
        version: "3.0".into(),
        filename: "003_Dust_P.pak".into(),
        enabled: false,
        file_id: Some(102103),
        ..InstalledMod::default()
    };
    record.attach_catalog(
        "modworkshop",
        "49168".into(),
        IdentityEvidence::CatalogReference,
    );
    Relabeled {
        _tmp: tmp,
        game,
        cfg,
        index,
        record,
    }
}

impl Relabeled {
    fn restore(&self, record: InstalledMod) -> (bool, InstalledMod) {
        let mut mods = [record];
        let restored =
            restore_install_identities(&self.index, &self.game, self.cfg, &[], &mut mods);
        let [record] = mods;
        (restored, record)
    }
}

#[test]
fn a_relabeled_record_gets_back_the_mod_it_was_installed_as() {
    let case = relabeled();
    let (restored, m) = case.restore(case.record.clone());

    assert!(restored);
    assert_eq!(m.remote_id.as_deref(), Some("53507"));
    assert_eq!(m.name, "remove KU-59 dust cover");
    assert_eq!(m.version, "1.2");
    assert_eq!(m.file_id, Some(102527));
    assert_eq!(
        m.id,
        crate::commands::sources::source_native_local_id("modworkshop", "53507")
    );
    assert_eq!(m.identity.unwrap().evidence, IdentityEvidence::CatalogHash);
    assert_eq!(m.uid, "102527");
    assert_eq!(m.filename, "003_Dust_P.pak");
}

#[test]
fn a_record_is_not_restored_on_a_hash_other_mods_share() {
    let case = relabeled();
    fs::write(
        disabled_dir(&case.game, case.cfg.primary()).join("003_Dust_P.ucas.disabled"),
        "bytes the index never saw",
    )
    .unwrap();

    let (restored, m) = case.restore(case.record.clone());

    assert!(!restored);
    assert_eq!(m.remote_id.as_deref(), Some("49168"));
}

#[test]
fn an_installed_or_non_modworkshop_record_is_never_relabeled_back() {
    let case = relabeled();
    let mut installed = case.record.clone();
    installed.attach_catalog(
        "modworkshop",
        "49168".into(),
        IdentityEvidence::InstallProvenance,
    );
    let mut nexus = case.record.clone();
    nexus.attach_catalog("nexus", "49168".into(), IdentityEvidence::CatalogReference);

    assert!(!case.restore(installed).0);
    assert!(!case.restore(nexus).0);
}

#[test]
fn a_record_whose_uid_and_file_agree_is_left_alone() {
    let case = relabeled();
    let mut m = case.record.clone();
    m.file_id = Some(102527);

    assert!(!case.restore(m).0);
}

#[test]
fn an_archive_entry_reinstalled_in_place_keeps_its_newer_file() {
    let case = relabeled();
    let mut m = case.record.clone();
    m.uid = "102527_Dust_P".into();
    m.file_id = Some(102999);
    m.attach_catalog(
        "modworkshop",
        "53507".into(),
        IdentityEvidence::CatalogReference,
    );

    let (restored, m) = case.restore(m);

    assert!(!restored);
    assert_eq!(m.file_id, Some(102999));
}

#[test]
fn a_reorder_blocked_by_a_stray_file_changes_nothing() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    write_triplet(&active, "005_A_P", "");
    fs::write(active.join("001_A_P.utoc"), "stray").unwrap();
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![pak_record("a", "005_A_P.pak", true, 5)],
        },
    )
    .unwrap();
    let before = fs::read(&sp).unwrap();

    let err = reorder_mods_in_folder_op(game, &sp, None, &["a".into()], cfg).unwrap_err();

    assert!(err.contains("001_A_P.utoc"), "{err}");
    assert_eq!(fs::read(&sp).unwrap(), before);
    assert_triplet(&active, "005_A_P", "", "005_A_P");
    assert_eq!(
        fs::read_to_string(active.join("001_A_P.utoc")).unwrap(),
        "stray"
    );
}

// ── move_crimeboss_mod_target_op ──────────────────────────────────────────────

fn write_skeleton_pak(skeleton_root: &Path, pak_name: &str, content: &[u8]) {
    let pak_dir = skeleton_root
        .join("Content")
        .join("Paks")
        .join("WindowsNoEditor");
    fs::create_dir_all(&pak_dir).unwrap();
    fs::write(pak_dir.join(pak_name), content).unwrap();
}

#[test]
fn move_crimeboss_mod_unwraps_skeleton_into_legacy_paks() {
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);

    let skeleton = tmp.path().join("src-skeleton");
    write_skeleton_pak(&skeleton, "FooCrimeBoss-WindowsNoEditor.pak", b"pak bytes");
    install_mod_from_path(
        game,
        &sp,
        InstalledMod {
            uid: "a".to_string(),
            name: "Foo".to_string(),
            filename: mod_folder_name("Foo"),
            enabled: true,
            file_id: Some(1),
            ..InstalledMod::default()
        },
        &skeleton,
        None,
        cfg,
        cfg.primary(),
    )
    .unwrap();

    move_crimeboss_mod_target_op(game, &sp, "a", cfg, None).unwrap();

    let state = read_state(&sp).unwrap();
    let m = state.mods.iter().find(|m| m.uid == "a").unwrap();
    assert_eq!(m.location.as_deref(), Some("paks"));
    assert_eq!(m.filename, "001_FooCrimeBoss-WindowsNoEditor.pak");
    assert!(
        !tmp.path()
            .join("CrimeBoss/Mods")
            .join(mod_folder_name("Foo"))
            .exists()
    );
    let moved = tmp
        .path()
        .join("CrimeBoss/Content/Paks/~mods")
        .join(&m.filename);
    assert_eq!(fs::read(&moved).unwrap(), b"pak bytes");
}

#[test]
fn move_crimeboss_mod_wraps_legacy_pak_into_skeleton() {
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);

    let pak_src = tmp.path().join("FooCrimeBoss-WindowsNoEditor.pak");
    fs::write(&pak_src, b"pak bytes").unwrap();
    let paks_target = cfg.targets.iter().find(|t| t.tag == "paks").unwrap();
    install_mod_from_path(
        game,
        &sp,
        InstalledMod {
            uid: "a".to_string(),
            name: "Foo".to_string(),
            filename: "FooCrimeBoss-WindowsNoEditor.pak".to_string(),
            enabled: true,
            file_id: Some(1),
            ..InstalledMod::default()
        },
        &pak_src,
        None,
        cfg,
        paks_target,
    )
    .unwrap();
    // priority_prefix is enabled for the legacy target, confirming the fixture is realistic.
    let state = read_state(&sp).unwrap();
    assert_eq!(
        state.mods[0].filename,
        "001_FooCrimeBoss-WindowsNoEditor.pak"
    );

    move_crimeboss_mod_target_op(game, &sp, "a", cfg, None).unwrap();

    let state = read_state(&sp).unwrap();
    let m = state.mods.iter().find(|m| m.uid == "a").unwrap();
    assert_eq!(m.location, None);
    assert_eq!(m.filename, mod_folder_name("Foo"));
    assert!(
        !tmp.path()
            .join("CrimeBoss/Content/Paks/~mods/001_FooCrimeBoss-WindowsNoEditor.pak")
            .exists()
    );
    let moved = tmp
        .path()
        .join("CrimeBoss/Mods")
        .join(mod_folder_name("Foo"))
        .join("Content/Paks/WindowsNoEditor/FooCrimeBoss-WindowsNoEditor.pak");
    assert_eq!(fs::read(&moved).unwrap(), b"pak bytes");
}

#[test]
fn move_crimeboss_mod_preserves_disabled_state() {
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);

    let skeleton = tmp.path().join("src-skeleton");
    write_skeleton_pak(&skeleton, "FooCrimeBoss-WindowsNoEditor.pak", b"pak bytes");
    install_mod_from_path(
        game,
        &sp,
        InstalledMod {
            uid: "a".to_string(),
            name: "Foo".to_string(),
            filename: mod_folder_name("Foo"),
            enabled: true,
            file_id: Some(1),
            ..InstalledMod::default()
        },
        &skeleton,
        None,
        cfg,
        cfg.primary(),
    )
    .unwrap();
    disable_mod_op(game, &sp, "a", cfg, None).unwrap();
    assert!(!read_state(&sp).unwrap().mods[0].enabled);

    move_crimeboss_mod_target_op(game, &sp, "a", cfg, None).unwrap();

    let state = read_state(&sp).unwrap();
    let m = state.mods.iter().find(|m| m.uid == "a").unwrap();
    assert!(!m.enabled);
    assert_eq!(m.location.as_deref(), Some("paks"));
    let disabled_path = tmp
        .path()
        .join("CrimeBoss/Content/Paks/~mods/disabled")
        .join(format!("{}.disabled", m.filename));
    assert!(disabled_path.exists());
}

// ── stale_entry_for_zip_install ───────────────────────────────────────────────
// Real-world regression shape (Dark Matter Skins, modworkshop 56976): a select-all batch
// install of a 36-entry archive left only the last entry, because every install saw exactly
// one same-id entry, the sibling installed a moment earlier, and pre-removed it.

fn zip_install_entry(uid: &str, remote_id: i64, file_id: i64) -> InstalledMod {
    InstalledMod {
        uid: uid.to_string(),
        id: crate::commands::sources::source_native_local_id("modworkshop", &remote_id.to_string()),
        remote_id: Some(remote_id.to_string()),
        filename: format!("{uid}.pak"),
        enabled: true,
        file_id: Some(file_id),
        ..InstalledMod::default()
    }
}

#[test]
fn stale_entry_keeps_same_archive_sibling() {
    let mods = vec![zip_install_entry("98276_zDarkMatter_AG-9", 56976, 98276)];
    assert!(stale_uids(&mods, "98276_zDarkMatter_ATK-7").is_empty());
}

fn stale_uids(mods: &[InstalledMod], uid: &str) -> Vec<String> {
    let filename = format!("{}.pak", uid.split_once('_').map_or(uid, |(_, stem)| stem));
    stale_entries_for_zip_install(mods, uid, 56976, 98276, &filename, None, None)
        .into_iter()
        .map(|m| m.uid.clone())
        .collect()
}

#[test]
fn stale_entry_removes_bare_packaging_of_same_file() {
    let mods = vec![zip_install_entry("98276", 56976, 98276)];
    assert_eq!(stale_uids(&mods, "98276_zDarkMatter_AG-9"), ["98276"]);
}

#[test]
fn stale_entry_removes_older_file_id() {
    for old_uid in ["90000", "90000_OldEntry"] {
        let mods = vec![zip_install_entry(old_uid, 56976, 90000)];
        assert_eq!(stale_uids(&mods, "98276_zDarkMatter_AG-9"), [old_uid]);
    }
}

#[test]
fn stale_entry_removes_every_older_copy_of_the_same_entry() {
    let mods = vec![
        zip_install_entry("90000_zDarkMatter_AG-9", 56976, 90000),
        zip_install_entry("90000_zDarkMatter_ATK-7", 56976, 90000),
        zip_install_entry("89000_zDarkMatter_AG-9", 56976, 90000),
    ];
    assert_eq!(
        stale_uids(&mods, "98276_zDarkMatter_AG-9"),
        ["90000_zDarkMatter_AG-9", "89000_zDarkMatter_AG-9"]
    );
    assert!(stale_uids(&mods, "98276_zDarkMatter_New").is_empty());
}

#[test]
fn stale_entry_none_when_uid_already_installed() {
    let mods = vec![zip_install_entry("98276_zDarkMatter_AG-9", 56976, 98276)];
    assert!(stale_uids(&mods, "98276_zDarkMatter_AG-9").is_empty());
}

#[test]
fn stale_entry_none_for_multi_entry_mods_and_negative_ids() {
    let mods = vec![
        zip_install_entry("90000", 56976, 90000),
        zip_install_entry("90001", 56976, 90001),
    ];
    assert!(stale_uids(&mods, "98276_zDarkMatter_AG-9").is_empty());

    let mods = vec![zip_install_entry("Foo", -42, 0)];
    assert!(
        stale_entries_for_zip_install(
            &mods,
            "98276_zDarkMatter_AG-9",
            -42,
            98276,
            "zDarkMatter_AG-9.pak",
            None,
            None
        )
        .is_empty()
    );
}

#[test]
fn stale_entry_removes_an_older_record_at_the_install_path() {
    let entry = |uid: &str, file_id: i64| InstalledMod {
        filename: "Improved_Roguelite_Multiplayer".into(),
        ..zip_install_entry(uid, 54961, file_id)
    };
    let mods = vec![
        entry("99742", 99742),
        entry("102936_ImprovedRogue", 102936),
        entry("102936_ImprovedRogue2", 102936),
    ];
    let stale: Vec<_> = stale_entries_for_zip_install(
        &mods,
        "102936_ImprovedRogue",
        54961,
        102936,
        "Improved_Roguelite_Multiplayer",
        None,
        None,
    )
    .into_iter()
    .map(|m| m.uid.as_str())
    .collect();
    assert_eq!(stale, ["99742"]);
}

#[test]
fn loading_drops_an_older_record_at_a_path_a_newer_file_claims() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    fs::create_dir_all(active_mod_path(game, "Roguelite", None, cfg.primary())).unwrap();
    let entry = |uid: &str, file_id: i64| InstalledMod {
        filename: "Roguelite".into(),
        ..zip_install_entry(uid, 54961, file_id)
    };
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![
                entry("99742", 99742),
                entry("102936_Rogue", 102936),
                entry("102936_Rogue2", 102936),
            ],
        },
    )
    .unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();

    let uids: Vec<_> = state.mods.iter().map(|m| m.uid.as_str()).collect();
    assert_eq!(uids, ["102936_Rogue", "102936_Rogue2"]);
    assert_eq!(read_state(&sp).unwrap().mods.len(), 2);
}

#[test]
fn records_at_different_paths_or_states_are_not_superseded() {
    let at = |uid: &str, file_id: i64, filename: &str, enabled: bool| InstalledMod {
        filename: filename.into(),
        enabled,
        ..zip_install_entry(uid, 54961, file_id)
    };
    let mods = vec![
        at("1", 1, "A.pak", true),
        at("2", 2, "B.pak", true),
        at("3", 3, "C.pak", false),
        at("4", 4, "C.pak", true),
    ];
    assert!(super::state::superseded_records(&mods).is_empty());
}

#[test]
fn a_stale_entry_sharing_its_folder_keeps_the_folder() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    let folder = active_mod_path(game, "Roguelite", None, cfg.primary());
    fs::create_dir_all(&folder).unwrap();
    let entry = |uid: &str| InstalledMod {
        filename: "Roguelite".into(),
        ..zip_install_entry(uid, 54961, 101909)
    };
    let mods = vec![entry("101909_Rogue"), entry("101909_Rogue2")];
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: mods.clone(),
        },
    )
    .unwrap();

    remove_stale_zip_entry(game, &sp, cfg, &mods, &mods[0]).unwrap();

    assert!(folder.exists());
    let left: Vec<_> = read_state(&sp)
        .unwrap()
        .mods
        .into_iter()
        .map(|m| m.uid)
        .collect();
    assert_eq!(left, ["101909_Rogue2"]);
}

// ── Legacy version-sentinel migration ────────────────────────────────────────

#[test]
fn read_state_migrates_legacy_version_sentinels() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(".modrex.json");
    // Written by a build predating update_status: the two states were encoded in the
    // version string itself, so an unmigrated read would compare them as real versions.
    fs::write(
        &path,
        r#"{"folders":[],"mods":[
            {"uid":"1","id":1,"name":"Stale","version":"outdated","filename":"a.pak",
             "enabled":true,"installedAt":"2024-01-01"},
            {"uid":"2","id":-2,"name":"Mystery","version":"unknown","filename":"b.pak",
             "enabled":true,"installedAt":"2024-01-01"},
            {"uid":"3","id":3,"name":"Real","version":"2.11","filename":"c.pak",
             "enabled":true,"installedAt":"2024-01-01"}]}"#,
    )
    .unwrap();

    let state = read_state(&path).unwrap();
    assert_eq!(state.mods[0].update_status, UpdateStatus::Outdated);
    assert_eq!(
        state.mods[0].version, "",
        "sentinel must not survive as a version"
    );
    assert_eq!(state.mods[1].update_status, UpdateStatus::Unknown);
    assert_eq!(state.mods[1].version, "");
    // A real version is left completely alone.
    assert_eq!(state.mods[2].update_status, UpdateStatus::Known);
    assert_eq!(state.mods[2].version, "2.11");
}

// ── staged_content_sha256 ─────────────────────────────────────────────────

#[tokio::test]
async fn staged_content_sha256_hashes_a_file_unit_directly() {
    let dir = TempDir::new().unwrap();
    let pak = dir.path().join("Mod.pak");
    fs::write(&pak, b"pak bytes").unwrap();
    let cfg = engine_for_game("pd3").unwrap();

    let got = super::identify::staged_content_sha256(cfg.target_for(Some("paks")), &pak)
        .await
        .unwrap();
    assert_eq!(got, compute_sha256(&pak).await.unwrap());
}

#[tokio::test]
async fn staged_content_sha256_hashes_the_declared_marker_of_a_directory_unit() {
    let dir = TempDir::new().unwrap();
    let staged = dir.path().join("Welrod");
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("mod.txt"), b"marker bytes").unwrap();
    fs::write(staged.join("zzz.lua"), b"other bytes").unwrap();
    let cfg = engine_for_game("pd2").unwrap();

    let got = super::identify::staged_content_sha256(cfg.primary(), &staged)
        .await
        .unwrap();
    assert_eq!(got, compute_sha256(&staged.join("mod.txt")).await.unwrap());
}

/// PD2 declares mod.txt before main.xml; a mod shipping only the second must still hash.
#[tokio::test]
async fn staged_content_sha256_falls_through_to_a_later_marker() {
    let dir = TempDir::new().unwrap();
    let staged = dir.path().join("Welrod");
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("main.xml"), b"second marker").unwrap();
    let cfg = engine_for_game("pd2").unwrap();

    let got = super::identify::staged_content_sha256(cfg.primary(), &staged)
        .await
        .unwrap();
    assert_eq!(got, compute_sha256(&staged.join("main.xml")).await.unwrap());
}

#[tokio::test]
async fn staged_content_sha256_uses_the_representative_file_when_no_marker_is_declared() {
    let dir = TempDir::new().unwrap();
    let staged = dir.path().join("SomeMod");
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("b.txt"), b"bee").unwrap();
    fs::write(staged.join("a.txt"), b"aye").unwrap();
    let cfg = engine_for_game("raid").unwrap();

    let got = super::identify::staged_content_sha256(cfg.primary(), &staged)
        .await
        .unwrap();
    let representative = hashable_file_for_mod_dir(&staged, Some("pak")).unwrap();
    assert_eq!(got, compute_sha256(&representative).await.unwrap());
}

#[tokio::test]
async fn staged_content_sha256_reports_an_empty_directory() {
    let dir = TempDir::new().unwrap();
    let staged = dir.path().join("Empty");
    fs::create_dir_all(&staged).unwrap();
    let cfg = engine_for_game("raid").unwrap();

    assert_eq!(
        super::identify::staged_content_sha256(cfg.primary(), &staged).await,
        Err("mod directory is empty".to_string())
    );
}

// ── State load and activation failure paths ───────────────────────────────
//
// Every construction below uses the real filesystem. Assertions are on failure and on the
// resulting disk and state, never on a std::io::ErrorKind: Windows and Linux return
// different kinds for the same construction (PermissionDenied vs IsADirectory).

use super::state::StateLoadError;

fn state_file_with(body: &[u8]) -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(".modrex.json");
    fs::write(&path, body).unwrap();
    (dir, path)
}

const TWO_MODS: &str = r#"{"folders":[{"id":"f1","diskName":"001_favs","displayName":"Favs","priority":1,"parentId":null}],
"mods":[{"uid":"a","id":1,"name":"Alpha","version":"1","filename":"a.pak","enabled":true,"installedAt":"t"},
        {"uid":"b","id":2,"name":"Beta","version":"2","filename":"b.pak","enabled":true,"installedAt":"t"}]}"#;

#[test]
fn read_state_rejects_invalid_utf8() {
    let (_dir, path) = state_file_with(&[0x7b, 0xff, 0xfe, 0x7d]);
    assert_matches!(
        read_state(&path),
        Err(StateLoadError::Unreadable(_) | StateLoadError::Invalid(_))
    );
}

// Indexing a JSON array by a string key yields null, so the old reader saw a state with no
// mods and no folders here and would have written that emptiness back.
#[test]
fn read_state_rejects_a_wrong_top_level_shape() {
    let (_dir, path) = state_file_with(b"[1,2,3]");
    assert_matches!(read_state(&path), Err(StateLoadError::Invalid(_)));
}

#[test]
fn read_state_refuses_a_newer_file_and_leaves_it_alone() {
    let (_dir, path) = state_file_with(br#"{"schemaVersion":999,"folders":[],"mods":[]}"#);
    let before = fs::read(&path).unwrap();
    assert_matches!(read_state(&path), Err(StateLoadError::Newer));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn read_state_accepts_a_file_from_before_versioning() {
    let (_dir, path) = state_file_with(br#"{"folders":[],"mods":[]}"#);
    assert!(read_state(&path).is_ok());
}

#[test]
fn read_state_rejects_a_schema_version_that_is_not_a_number() {
    let (_dir, path) = state_file_with(br#"{"schemaVersion":"1","folders":[],"mods":[]}"#);
    assert_matches!(read_state(&path), Err(StateLoadError::Invalid(_)));
}

#[test]
fn save_state_writes_the_schema_version() {
    let (_dir, path) = state_file_with(b"{}");
    save_state(&path, &ModsState::default()).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["schemaVersion"], 1);
    assert!(read_state(&path).is_ok());
}

#[test]
fn hidden_state_path_follows_the_folder_a_file_unit_game_renamed() {
    let cfg = engine_for_game("pd3").unwrap();
    let state_path = get_state_path("/game", cfg);
    let set_aside = Path::new("/game/.modrex/vanilla/paks");
    assert_eq!(
        hidden_state_path(set_aside, &state_path, cfg),
        set_aside.join(STATE_FILENAME)
    );
}

#[test]
fn hidden_state_path_stays_put_for_a_directory_unit_game() {
    let cfg = engine_for_game("pd2").unwrap();
    let state_path = get_state_path("/game", cfg);
    let set_aside = Path::new("/game/.modrex/vanilla/mods");
    assert_eq!(hidden_state_path(set_aside, &state_path, cfg), state_path);
}

#[test]
fn read_state_rejects_an_empty_file() {
    let (_dir, path) = state_file_with(b"");
    assert_matches!(read_state(&path), Err(StateLoadError::Invalid(_)));
}

// A dropped entry is invisible: the interface looks normal with one mod fewer, and the next
// save makes the loss permanent.
#[test]
fn read_state_fails_rather_than_dropping_one_invalid_mod() {
    let body = TWO_MODS.replace(r#""name":"Beta","#, "");
    let (_dir, path) = state_file_with(body.as_bytes());
    assert_matches!(read_state(&path), Err(StateLoadError::Invalid(_)));
}

#[test]
fn read_state_fails_rather_than_dropping_one_invalid_folder() {
    let body = TWO_MODS.replace(r#""displayName":"Favs","#, "");
    let (_dir, path) = state_file_with(body.as_bytes());
    assert_matches!(read_state(&path), Err(StateLoadError::Invalid(_)));
}

// A newer release adding a field must not make its files unreadable by an older one.
#[test]
fn read_state_still_accepts_unknown_future_fields() {
    let body = TWO_MODS.replace(r#""uid":"b","#, r#""uid":"b","futureField":{"x":1},"#);
    let (_dir, path) = state_file_with(body.as_bytes());
    let state = read_state(&path).unwrap();
    assert_eq!(state.mods.len(), 2);
    assert_eq!(state.folders.len(), 1);
}

/// The guarantee behind all of this: whatever the operation, an unreadable file comes out
/// byte for byte as it went in, and nothing new appears beside it.
fn assert_untouched(path: &std::path::Path, before: &[u8]) {
    assert_eq!(
        fs::read(path).unwrap(),
        before,
        "the state file must come out byte-identical"
    );
    let siblings: Vec<String> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != ".modrex.json")
        .collect();
    assert!(
        siblings.is_empty(),
        "no recovery or temporary file may be left behind, found {siblings:?}"
    );
}

#[test]
fn an_unreadable_state_file_is_not_overwritten_by_an_install() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    fs::create_dir_all(sp.parent().unwrap()).unwrap();
    fs::write(&sp, b"{ not json").unwrap();
    let before = fs::read(&sp).unwrap();
    let (_src, pak) = iostore_mod_source();

    let err = install_mod_from_path(
        game,
        &sp,
        iostore_mod_data(),
        &pak,
        None,
        cfg,
        cfg.target_for(Some("paks")),
    )
    .unwrap_err();

    assert!(!err.is_empty());
    assert_untouched(&sp, &before);
    // The copy must not have run either: nothing may touch the game folder on a load failure.
    assert!(
        !tmp.path().join("CrimeBoss/Content/Paks/~mods").exists(),
        "no mod files may be written before the state is known to be loadable"
    );
}

#[test]
fn an_unreadable_state_file_is_not_overwritten_by_creating_a_folder() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let sp = get_state_path(game, cfg);
    fs::create_dir_all(sp.parent().unwrap()).unwrap();
    fs::write(&sp, b"{ not json").unwrap();
    let before = fs::read(&sp).unwrap();

    assert!(create_folder_op(game, &sp, "New Folder", None, cfg).is_err());
    assert_untouched(&sp, &before);
}

// The reorder ops held nothing back before: with an empty state they wrote that emptiness
// over the file, erasing every record with nothing left to rebuild from.
#[test]
fn an_unreadable_state_file_is_not_overwritten_by_a_reorder() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let sp = get_state_path(game, cfg);
    fs::create_dir_all(sp.parent().unwrap()).unwrap();
    fs::write(&sp, b"{ not json").unwrap();
    let before = fs::read(&sp).unwrap();

    assert!(reorder_mods_in_folder_op(game, &sp, None, &["a".into()], cfg).is_err());
    assert_untouched(&sp, &before);
}

#[test]
fn an_unreadable_state_file_is_not_overwritten_by_a_toggle() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    fs::create_dir_all(sp.parent().unwrap()).unwrap();
    fs::write(&sp, b"{ not json").unwrap();
    let before = fs::read(&sp).unwrap();

    assert!(disable_mod_op(game, &sp, "1", cfg, None).is_err());
    assert!(enable_mod_op(game, &sp, "1", cfg, None).is_err());
    assert_untouched(&sp, &before);
}

// A locked file is intact and reads again as soon as the handle goes, so treating it as
// corruption would throw away a perfectly good mod list. Windows is where a sharing denial
// is reproducible: Unix lets a process read a file another one holds open.
#[cfg(windows)]
#[test]
fn a_locked_state_file_is_left_alone_and_reads_again_once_released() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_dir, path) = state_file_with(TWO_MODS.as_bytes());
    let before = fs::read(&path).unwrap();

    {
        let _held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert_matches!(read_state(&path), Err(StateLoadError::Unreadable(_)));
    }

    assert_untouched(&path, &before);
    assert_eq!(read_state(&path).unwrap().mods.len(), 2);
}

/// A game folder whose state file holds the given bytes, ready for a scan.
fn scan_fixture(body: &[u8]) -> (TempDir, std::path::PathBuf, &'static ModEngineConfig) {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let sp = get_state_path(tmp.path().to_str().unwrap(), cfg);
    fs::create_dir_all(sp.parent().unwrap()).unwrap();
    fs::write(&sp, body).unwrap();
    (tmp, sp, cfg)
}

/// The state a scan would have rebuilt, which is exactly what must not be written back.
fn rebuilt_state() -> ModsState {
    ModsState {
        folders: vec![],
        mods: vec![InstalledMod {
            uid: "scanned".into(),
            name: "Scanned".into(),
            filename: "scanned.pak".into(),
            ..Default::default()
        }],
    }
}

// get_installed keeps working when the state file will not load: the scan still describes the
// mods on disk. What it must never do is save that description, because the folders, ordering
// and per-mod metadata exist only in the file it could not read.
#[test]
fn a_scan_over_an_unreadable_state_file_may_not_write_it_back() {
    let (tmp, sp, cfg) = scan_fixture(b"{ not json");
    let before = fs::read(&sp).unwrap();

    let (state, writeback) = load_for_scan(tmp.path().to_str().unwrap(), &sp, cfg);

    assert!(
        writeback.blocked(),
        "an unreadable state must block the save"
    );
    assert!(state.mods.is_empty(), "the scan starts from an empty state");
    assert!(state.folders.is_empty());

    writeback.save(&sp, &rebuilt_state(), "the scanned state");
    assert_untouched(&sp, &before);
}

// A file that parses as JSON but not as a state is the more dangerous case: the old reader
// accepted it and silently dropped whatever did not fit.
#[test]
fn a_scan_over_an_invalid_state_file_may_not_write_it_back() {
    let body = TWO_MODS.replace(r#""name":"Beta","#, "");
    let (tmp, sp, cfg) = scan_fixture(body.as_bytes());
    let before = fs::read(&sp).unwrap();

    let (_state, writeback) = load_for_scan(tmp.path().to_str().unwrap(), &sp, cfg);

    assert!(writeback.blocked());
    writeback.save(&sp, &rebuilt_state(), "refreshed identities");
    assert_untouched(&sp, &before);
}

#[test]
fn a_scan_over_a_newer_state_file_may_not_write_it_back() {
    let (tmp, sp, cfg) = scan_fixture(br#"{"schemaVersion":999,"folders":[],"mods":[]}"#);
    let before = fs::read(&sp).unwrap();

    let (_state, writeback) = load_for_scan(tmp.path().to_str().unwrap(), &sp, cfg);

    assert!(writeback.blocked());
    assert!(writeback.newer());
    writeback.save(&sp, &rebuilt_state(), "the scanned state");
    assert_untouched(&sp, &before);
}

#[test]
fn a_scan_over_a_readable_state_file_writes_back_normally() {
    let (tmp, sp, cfg) = scan_fixture(TWO_MODS.as_bytes());

    let (state, writeback) = load_for_scan(tmp.path().to_str().unwrap(), &sp, cfg);

    assert!(!writeback.blocked());
    assert_eq!(state.mods.len(), 2);

    writeback.save(&sp, &rebuilt_state(), "the scanned state");
    let saved = read_state(&sp).unwrap();
    assert_eq!(saved.mods.len(), 1);
    assert_eq!(saved.mods[0].uid, "scanned");
}

#[tokio::test]
async fn repeated_pdth_scans_with_refused_framework_folders_keep_order_and_skip_writes() {
    let game = TempDir::new().unwrap();
    let game_path = game.path().to_str().unwrap();
    let cfg = engine_for_game("pdth").unwrap();
    let state_path = get_state_path(game_path, cfg);
    let mut state = ModsState::default();
    for (number, name) in ["Zulu", "Echo", "Kilo", "Delta", "Bravo", "Lima"]
        .into_iter()
        .enumerate()
    {
        make_mod_dir(game.path(), None, name, "mod.txt", "{}");
        state.mods.push(InstalledMod {
            uid: name.into(),
            name: name.into(),
            filename: name.into(),
            enabled: true,
            priority: Some(4),
            archive_broken: Some(false),
            ..InstalledMod::from_catalog(
                "modworkshop",
                (number + 1).to_string(),
                identity::IdentityEvidence::CatalogReference,
            )
        });
    }
    for name in ["Framework Core", "Framework Menu"] {
        make_mod_dir(game.path(), None, name, "base.lua", "return {}\n");
    }
    save_state(&state_path, &state).unwrap();
    let index = make_index();
    index
        .conn
        .execute_batch(
            "INSERT INTO games VALUES (3, 'PAYDAY: The Heist');
             INSERT INTO sources VALUES (3, 3);
             INSERT INTO mods VALUES (3, 3, 31, 'Catalog Mod');
             INSERT INTO files (id, mod_id, remote_id, sha256, version)
             VALUES (3, 3, 32, 'other', '1.0');",
        )
        .unwrap();
    let tracked: HashSet<_> = state
        .mods
        .iter()
        .map(|m| format!(":{}", m.filename))
        .collect();
    let expected = serde_json::to_value(&state.mods).unwrap();
    let mut responses = Vec::new();
    let mut saved = Vec::new();
    let sentinel = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    for scan in 0..2 {
        if scan == 1 {
            File::options()
                .write(true)
                .open(&state_path)
                .unwrap()
                .set_modified(sentinel)
                .unwrap();
            assert_eq!(
                fs::metadata(&state_path).unwrap().modified().unwrap(),
                sentinel
            );
        }
        let (mut state, writeback) = load_for_scan(game_path, &state_path, cfg);
        assert!(!writeback.blocked());
        let untracked = find_untracked_paks(game_path, &tracked, cfg).await;
        let candidates: HashSet<_> = untracked.iter().map(|(name, _, _)| name.as_str()).collect();
        assert_eq!(
            candidates,
            HashSet::from(["Framework Core", "Framework Menu"])
        );
        let folders = ensure_untracked_folders(&mut state, &untracked);
        let hashes = hash_untracked(game_path, &untracked, cfg).await;
        let mut mods = identify_untracked(
            &mut state,
            &untracked,
            &hashes,
            &folders,
            cfg,
            game_path,
            Some(&index),
        );
        identity::ensure_identities(game_path, cfg, &state.folders, &mut mods, Some(&index.conn));
        let (mut mods, _) = mark_archive_files(game_path, &state.folders, mods, cfg);
        mark_containers(game_path, cfg.game_id, cfg, &state.folders, &mut mods);
        state.mods = mods;
        writeback.save(&state_path, &state, "the scanned state");
        responses.push(serde_json::to_value(&state.mods).unwrap());
        saved.push(fs::read(&state_path).unwrap());
    }

    let order_preserved = responses.iter().all(|response| response == &expected);
    let same_bytes = saved[0] == saved[1];
    let rewritten = fs::metadata(&state_path).unwrap().modified().unwrap() != sentinel;
    assert!(
        order_preserved && same_bytes && !rewritten,
        "tracked order preserved: {order_preserved}, bytes unchanged: {same_bytes}, state rewritten: {rewritten}"
    );
}

// Degraded mode is a state of the file, not of the session: repairing the file must restore
// saving without a restart, or a user who fixes their mod list stays stuck read-only.
#[test]
fn persistence_resumes_once_the_state_file_reads_again() {
    let (tmp, sp, cfg) = scan_fixture(b"{ not json");
    let game = tmp.path().to_str().unwrap();
    let before = fs::read(&sp).unwrap();

    let (_state, blocked) = load_for_scan(game, &sp, cfg);
    blocked.save(&sp, &rebuilt_state(), "the scanned state");
    assert_untouched(&sp, &before);

    fs::write(&sp, TWO_MODS.as_bytes()).unwrap();
    let (_state, allowed) = load_for_scan(game, &sp, cfg);

    assert!(!allowed.blocked());
    allowed.save(&sp, &rebuilt_state(), "the scanned state");
    assert_eq!(read_state(&sp).unwrap().mods[0].uid, "scanned");
}

// ── Activation transitions ────────────────────────────────────────────────

/// A PAYDAY 3 pak install with its iostore companions, ready to toggle. PD3 rather than
/// Crime Boss because Crime Boss reads activation from the game's own settings file, so its
/// toggles deliberately tolerate files that are not where Modrex expects.
fn installed_pak_fixture() -> (TempDir, std::path::PathBuf, &'static ModEngineConfig) {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();
    let sp = get_state_path(&game, cfg);
    let (_src, pak) = iostore_mod_source();
    install_mod_from_path(
        &game,
        &sp,
        iostore_mod_data(),
        &pak,
        None,
        cfg,
        cfg.primary(),
    )
    .unwrap();
    (tmp, sp, cfg)
}

fn paks_dir(tmp: &TempDir) -> std::path::PathBuf {
    tmp.path().join("PAYDAY3/Content/Paks/~mods")
}

/// The disabled name a companion takes, which is not the active name with a suffix appended:
/// the extension is swapped inside the name and the disabled suffix stays last.
fn disabled_companion(filename: &str, ext: &str) -> String {
    format!("{}.{ext}.disabled", filename.trim_end_matches(".pak"))
}

#[test]
fn disable_reports_a_blocked_destination_and_changes_nothing() {
    let (tmp, sp, cfg) = installed_pak_fixture();
    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    // A directory standing where the disabled pak belongs; renaming onto it fails on both
    // platforms, whereas an empty directory destination does not.
    let blocker = paks_dir(&tmp)
        .join("disabled")
        .join(format!("{filename}.disabled"));
    fs::create_dir_all(&blocker).unwrap();
    fs::write(blocker.join("occupied"), b"x").unwrap();

    let err = disable_mod_op(tmp.path().to_str().unwrap(), &sp, "1", cfg, None).unwrap_err();

    assert!(err.contains("could not move"), "unexpected message: {err}");
    assert!(
        paks_dir(&tmp).join(&filename).is_file(),
        "the pak must stay put"
    );
    assert!(
        read_state(&sp).unwrap().mods[0].enabled,
        "a move that did not happen must not be recorded"
    );
}

#[test]
fn enable_reports_a_blocked_destination_and_changes_nothing() {
    let (tmp, sp, cfg) = installed_pak_fixture();
    let game = tmp.path().to_str().unwrap().to_string();
    disable_mod_op(&game, &sp, "1", cfg, None).unwrap();
    let filename = read_state(&sp).unwrap().mods[0].filename.clone();

    let blocker = paks_dir(&tmp).join(&filename);
    fs::create_dir_all(&blocker).unwrap();
    fs::write(blocker.join("occupied"), b"x").unwrap();

    let err = enable_mod_op(&game, &sp, "1", cfg, None).unwrap_err();

    assert!(err.contains("could not move"), "unexpected message: {err}");
    assert!(!read_state(&sp).unwrap().mods[0].enabled);
}

// A directory sitting where the pak belongs is exactly what a blocked move leaves behind.
// Reading the path as occupied would report the mod as active when it is not.
#[test]
fn a_directory_standing_in_for_the_mod_is_not_read_as_the_mod() {
    let (tmp, sp, cfg) = installed_pak_fixture();
    let game = tmp.path().to_str().unwrap().to_string();
    disable_mod_op(&game, &sp, "1", cfg, None).unwrap();
    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    fs::create_dir_all(paks_dir(&tmp).join(&filename)).unwrap();

    let err = enable_mod_op(&game, &sp, "1", cfg, None).unwrap_err();

    // Had the check been a bare exists(), both locations would have looked occupied and this
    // would have been reported as a duplicate instead of an attempted move.
    assert!(
        err.contains("could not move"),
        "the blocking directory was mistaken for the mod: {err}"
    );
}

#[test]
fn a_mod_present_in_both_locations_is_reported_rather_than_guessed() {
    let (tmp, sp, cfg) = installed_pak_fixture();
    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    let disabled = paks_dir(&tmp).join("disabled");
    fs::create_dir_all(&disabled).unwrap();
    fs::write(disabled.join(format!("{filename}.disabled")), b"pak header").unwrap();

    let err = disable_mod_op(tmp.path().to_str().unwrap(), &sp, "1", cfg, None).unwrap_err();

    assert!(err.contains("both"), "unexpected message: {err}");
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

#[test]
fn a_mod_that_is_no_longer_on_disk_is_reported() {
    let (tmp, sp, cfg) = installed_pak_fixture();
    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    fs::remove_file(paks_dir(&tmp).join(&filename)).unwrap();

    let err = disable_mod_op(tmp.path().to_str().unwrap(), &sp, "1", cfg, None).unwrap_err();

    assert!(err.contains("no longer"), "unexpected message: {err}");
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

// A pak that arrives without the container its ucas and utoc hold is a mod the game mounts
// and cannot read, so the group goes back rather than landing half-moved.
#[test]
fn a_companion_that_cannot_move_puts_the_whole_group_back() {
    let (tmp, sp, cfg) = installed_pak_fixture();
    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    let stem = std::path::Path::new(&filename)
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let disabled = paks_dir(&tmp).join("disabled");
    fs::create_dir_all(&disabled).unwrap();
    let blocker = disabled.join(disabled_companion(&filename, "ucas"));
    fs::create_dir_all(&blocker).unwrap();
    fs::write(blocker.join("occupied"), b"x").unwrap();

    let err = disable_mod_op(tmp.path().to_str().unwrap(), &sp, "1", cfg, None).unwrap_err();

    assert!(err.contains("could not move"), "unexpected message: {err}");
    let active = paks_dir(&tmp);
    assert!(active.join(&filename).is_file(), "the pak must be back");
    assert!(
        active.join(format!("{stem}.utoc")).is_file(),
        "the utoc must be back"
    );
    assert!(
        active.join(format!("{stem}.ucas")).is_file(),
        "the ucas never moved"
    );
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

// The record cannot describe a layout it was never written to, and the scan reads a mod as
// known wherever it sits, so the files go back rather than drifting out of step silently.
#[test]
fn a_failed_save_after_a_successful_move_puts_the_files_back() {
    let (tmp, sp, cfg) = installed_pak_fixture();
    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    let before = fs::read(&sp).unwrap();
    // save_state writes its temporary file first; a directory in that name's place fails the
    // write on both platforms while leaving the real file readable.
    let mut tmp_name = sp.file_name().unwrap().to_os_string();
    tmp_name.push(".tmp");
    fs::create_dir_all(sp.with_file_name(tmp_name)).unwrap();

    let err = disable_mod_op(tmp.path().to_str().unwrap(), &sp, "1", cfg, None).unwrap_err();

    assert!(
        err.contains("could not be saved"),
        "unexpected message: {err}"
    );
    assert!(
        paks_dir(&tmp).join(&filename).is_file(),
        "the pak must be back at the active location"
    );
    assert_eq!(
        fs::read(&sp).unwrap(),
        before,
        "a complete reversal needs no second write, so the file is untouched"
    );
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

// The record already said what the disk now shows, so this corrects the record and moves
// nothing. It is what makes a toggle interrupted between the move and the save recoverable
// by repeating it.
#[test]
fn a_mod_already_at_the_destination_only_has_its_record_corrected() {
    let (tmp, sp, cfg) = installed_pak_fixture();
    let game = tmp.path().to_str().unwrap().to_string();
    disable_mod_op(&game, &sp, "1", cfg, None).unwrap();
    let mut state = read_state(&sp).unwrap();
    state.mods[0].enabled = true;
    save_state(&sp, &state).unwrap();

    disable_mod_op(&game, &sp, "1", cfg, None).unwrap();

    assert!(!read_state(&sp).unwrap().mods[0].enabled);
}

#[test]
fn a_mod_with_no_companions_still_toggles() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap().to_string();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(&game, cfg);
    let src = TempDir::new().unwrap();
    let pak = src.path().join("Bare.pak");
    fs::write(&pak, b"pak header").unwrap();
    install_mod_from_path(
        &game,
        &sp,
        InstalledMod {
            filename: "Bare.pak".into(),
            ..iostore_mod_data()
        },
        &pak,
        None,
        cfg,
        cfg.target_for(Some("paks")),
    )
    .unwrap();

    disable_mod_op(&game, &sp, "1", cfg, None).unwrap();
    assert!(!read_state(&sp).unwrap().mods[0].enabled);
    enable_mod_op(&game, &sp, "1", cfg, None).unwrap();
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

/// A directory unit is a folder in both locations, so a folder standing at the destination is
/// indistinguishable from the mod already being there. Saying so beats picking one.
#[test]
fn a_directory_unit_in_both_locations_is_reported() {
    let (tmp, game, sp, cfg) = installed_dir_fixture();
    let blocker = tmp.path().join("mods/disabled/DirMod");
    fs::create_dir_all(&blocker).unwrap();
    fs::write(blocker.join("occupied"), b"x").unwrap();

    let err = disable_mod_op(&game, &sp, "1", cfg, None).unwrap_err();

    assert!(err.contains("both"), "unexpected message: {err}");
    assert!(tmp.path().join("mods/DirMod/mod.txt").is_file());
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

/// The whole-folder move has the same reversal as a file group: the record could not be
/// written, so the folder goes back where it was.
#[test]
fn a_directory_unit_move_is_put_back_when_the_save_fails() {
    let (tmp, game, sp, cfg) = installed_dir_fixture();
    let before = fs::read(&sp).unwrap();
    let mut tmp_name = sp.file_name().unwrap().to_os_string();
    tmp_name.push(".tmp");
    fs::create_dir_all(sp.with_file_name(tmp_name)).unwrap();

    let err = disable_mod_op(&game, &sp, "1", cfg, None).unwrap_err();

    assert!(
        err.contains("could not be saved"),
        "unexpected message: {err}"
    );
    assert!(
        tmp.path().join("mods/DirMod/mod.txt").is_file(),
        "the folder must be back at the active location"
    );
    assert!(!tmp.path().join("mods/disabled/DirMod").exists());
    assert_eq!(fs::read(&sp).unwrap(), before);
    assert!(read_state(&sp).unwrap().mods[0].enabled);
}

/// A PAYDAY 2 mod folder install, the directory-unit shape.
fn installed_dir_fixture() -> (
    TempDir,
    String,
    std::path::PathBuf,
    &'static ModEngineConfig,
) {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap().to_string();
    let cfg = engine_for_game("pd2").unwrap();
    let sp = get_state_path(&game, cfg);
    let src = TempDir::new().unwrap();
    fs::write(src.path().join("mod.txt"), b"{}").unwrap();
    install_mod_from_path(
        &game,
        &sp,
        InstalledMod {
            uid: "1".into(),
            id: 1,
            name: "Dir Mod".into(),
            filename: "DirMod".into(),
            enabled: true,
            ..InstalledMod::default()
        },
        src.path(),
        None,
        cfg,
        cfg.primary(),
    )
    .unwrap();
    (tmp, game, sp, cfg)
}

/// Nothing moved here, so there is nothing to put back. Reversing anyway would carry the mod
/// out of the location it was already sitting in before the toggle was asked for.
#[test]
fn a_failed_save_moves_nothing_back_when_nothing_moved() {
    let (tmp, sp, cfg) = installed_pak_fixture();
    let game = tmp.path().to_str().unwrap().to_string();
    disable_mod_op(&game, &sp, "1", cfg, None).unwrap();
    let filename = read_state(&sp).unwrap().mods[0].filename.clone();
    // The record disagrees with the disk, which is the state an interrupted toggle leaves.
    let mut state = read_state(&sp).unwrap();
    state.mods[0].enabled = true;
    save_state(&sp, &state).unwrap();
    let mut tmp_name = sp.file_name().unwrap().to_os_string();
    tmp_name.push(".tmp");
    fs::create_dir_all(sp.with_file_name(tmp_name)).unwrap();

    let err = disable_mod_op(&game, &sp, "1", cfg, None).unwrap_err();

    assert!(
        err.contains("could not be saved"),
        "unexpected message: {err}"
    );
    assert!(
        paks_dir(&tmp)
            .join("disabled")
            .join(format!("{filename}.disabled"))
            .is_file(),
        "the pak must stay where it already was"
    );
    assert!(!paks_dir(&tmp).join(&filename).exists());
}

// ── Sidecar copy and remove ───────────────────────────────────────────────

#[test]
fn a_failed_companion_copy_removes_only_what_that_attempt_created() {
    let dir = TempDir::new().unwrap();
    let (_src, pak) = iostore_mod_source();
    let dest = dir.path().join("TestMod.pak");
    // The ucas destination cannot be written, so the copy of the pak beside it must not be
    // left behind reported as a complete mod.
    fs::create_dir_all(dir.path().join("TestMod.ucas")).unwrap();

    let err =
        super::install::copy_file_with_sidecars(&pak, &dest, "pak", &["ucas", "utoc"]).unwrap_err();

    assert!(err.contains("could not copy"), "unexpected message: {err}");
    assert!(!dest.exists(), "the partial copy must be cleaned up");
}

#[test]
fn a_pak_copied_over_an_iostore_set_removes_the_companions_it_does_not_ship() {
    let dir = TempDir::new().unwrap();
    let dest = dir.path().join("TestMod.pak");
    for name in ["TestMod.pak", "TestMod.ucas", "TestMod.utoc"] {
        fs::write(dir.path().join(name), b"old").unwrap();
    }
    let src = TempDir::new().unwrap();
    let pak = src.path().join("TestMod.pak");
    fs::write(&pak, b"new").unwrap();

    super::install::copy_file_with_sidecars(&pak, &dest, "pak", &["ucas", "utoc"]).unwrap();

    assert_eq!(fs::read(&dest).unwrap(), b"new");
    assert!(!dir.path().join("TestMod.ucas").exists());
    assert!(!dir.path().join("TestMod.utoc").exists());
}

#[test]
fn a_companion_that_will_not_go_stops_the_copy_before_the_pak_changes() {
    let dir = TempDir::new().unwrap();
    let dest = dir.path().join("TestMod.pak");
    fs::write(&dest, b"old").unwrap();
    let stuck = dir.path().join("TestMod.ucas");
    fs::create_dir_all(&stuck).unwrap();
    let src = TempDir::new().unwrap();
    let pak = src.path().join("TestMod.pak");
    fs::write(&pak, b"new").unwrap();

    let err = super::install::copy_file_with_sidecars(&pak, &dest, "pak", &["ucas"]).unwrap_err();

    assert!(
        err.contains("could not remove the old"),
        "unexpected message: {err}"
    );
    assert_eq!(fs::read(&dest).unwrap(), b"old");
}

// Nothing puts a deleted file back, so a companion that will not go is reported rather than
// dressed up as a reversible failure.
#[test]
fn a_failed_companion_removal_is_reported() {
    let dir = TempDir::new().unwrap();
    let pak = dir.path().join("TestMod.pak");
    fs::write(&pak, b"pak").unwrap();
    let stuck = dir.path().join("TestMod.ucas");
    fs::create_dir_all(&stuck).unwrap();
    fs::write(stuck.join("occupied"), b"x").unwrap();

    let err = super::install::remove_file_with_sidecars(&pak, "pak", &["ucas"]).unwrap_err();

    assert!(err.contains("TestMod.ucas"), "unexpected message: {err}");
    assert!(!pak.exists(), "the primary was removed and stays removed");
}

#[test]
fn a_missing_optional_companion_is_not_a_failure() {
    let dir = TempDir::new().unwrap();
    let pak = dir.path().join("TestMod.pak");
    fs::write(&pak, b"pak").unwrap();
    let dest = dir.path().join("moved.pak");

    super::install::rename_with_sidecars(&pak, &dest, "pak", &["ucas", "utoc"]).unwrap();

    assert!(dest.is_file());
}

// ── dropped_install_folder_id ────────────────────────────────────────────────
// PD3 mods are commonly filed into Modrex folders for load order, and a drop carries no
// folder of its own. Both install routes have to leave an updated mod in the folder it is
// already filed in, so the pair below pins the same destination from each side.

fn pd3_pak(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, bytes).unwrap();
    p
}

fn pd3_dropped_entry(filename: &str) -> InstalledMod {
    InstalledMod {
        uid: strip_priority_prefix(filename).to_string(),
        id: hash_filename(filename),
        name: "MyHud_P".to_string(),
        filename: filename.to_string(),
        enabled: true,
        ..InstalledMod::default()
    }
}

#[test]
fn a_dropped_archive_stays_in_the_folder_its_entry_is_filed_in() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let folder = create_folder_op(game, &sp, "HUD", None, cfg).unwrap();

    install_mod_from_path(
        game,
        &sp,
        pd3_dropped_entry("MyHud_P.pak"),
        &pd3_pak(tmp.path(), "v1.pak", b"v1"),
        Some(folder.id.clone()),
        cfg,
        cfg.primary(),
    )
    .unwrap();

    // The drop route supplies no folder of its own, so it has to resolve the one already
    // recorded for this uid.
    let saved = read_state(&sp).unwrap();
    let entry = pd3_dropped_entry("MyHud_P.pak");
    let effective = dropped_install_folder_id(None, &saved.mods, &entry.uid);
    install_mod_from_path(
        game,
        &sp,
        entry,
        &pd3_pak(tmp.path(), "v2.pak", b"v2"),
        effective,
        cfg,
        cfg.primary(),
    )
    .unwrap();

    let state = read_state(&sp).unwrap();
    let m = state.mods.iter().find(|m| m.uid == "MyHud_P.pak").unwrap();
    assert_eq!(m.folder_id.as_deref(), Some(folder.id.as_str()));
    let in_folder = mods_base(game, cfg.primary())
        .join(&folder.disk_name)
        .join(&m.filename);
    assert_eq!(fs::read(&in_folder).unwrap(), b"v2");
    assert!(
        !mods_base(game, cfg.primary()).join(&m.filename).exists(),
        "the update must not be written to the mods root as well"
    );
}

#[test]
fn a_reinstall_from_the_mod_page_stays_in_the_same_folder() {
    // The install-button route computes its folder from the existing entry before calling
    // install_mod_from_path (install_mod / install_file's effective_folder_id); this pins the
    // destination the drop route above has to agree with.
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let folder = create_folder_op(game, &sp, "HUD", None, cfg).unwrap();

    let page_entry = || InstalledMod {
        uid: "9001".to_string(),
        name: "My HUD".to_string(),
        filename: "My HUD.pak".to_string(),
        enabled: true,
        file_id: Some(9001),
        ..InstalledMod::from_catalog(
            "modworkshop",
            "555".to_string(),
            IdentityEvidence::InstallProvenance,
        )
    };

    install_mod_from_path(
        game,
        &sp,
        page_entry(),
        &pd3_pak(tmp.path(), "v1.pak", b"v1"),
        Some(folder.id.clone()),
        cfg,
        cfg.primary(),
    )
    .unwrap();

    let saved = read_state(&sp).unwrap();
    let inherited = saved
        .mods
        .iter()
        .find(|m| m.uid == "9001")
        .and_then(|m| m.folder_id.clone());
    install_mod_from_path(
        game,
        &sp,
        page_entry(),
        &pd3_pak(tmp.path(), "v2.pak", b"v2"),
        inherited,
        cfg,
        cfg.primary(),
    )
    .unwrap();

    let state = read_state(&sp).unwrap();
    let m = state.mods.iter().find(|m| m.uid == "9001").unwrap();
    assert_eq!(m.folder_id.as_deref(), Some(folder.id.as_str()));
    let in_folder = mods_base(game, cfg.primary())
        .join(&folder.disk_name)
        .join(&m.filename);
    assert_eq!(fs::read(&in_folder).unwrap(), b"v2");
}

#[test]
fn an_explicit_drop_folder_wins_over_the_entrys_current_one() {
    let mods = vec![InstalledMod {
        uid: "MyHud_P.pak".to_string(),
        folder_id: Some("current".to_string()),
        ..InstalledMod::default()
    }];
    assert_eq!(
        dropped_install_folder_id(Some("chosen".to_string()), &mods, "MyHud_P.pak"),
        Some("chosen".to_string())
    );
}

#[test]
fn a_first_time_drop_lands_in_no_folder() {
    let mods = vec![InstalledMod {
        uid: "Other_P.pak".to_string(),
        folder_id: Some("current".to_string()),
        ..InstalledMod::default()
    }];
    assert_eq!(dropped_install_folder_id(None, &mods, "MyHud_P.pak"), None);
}

// ── Reconciliation ownership ────────────────────────────────────────────────
//
// Phase 1 of identify_untracked decides whether an untracked file is a tracked mod's own
// files moved on disk. An IoStore pak is a container stub whose bytes are shared by
// unrelated mods, so a hash match alone cannot answer that, and uninstall, enable, disable
// and reorder all resolve through the filename the answer writes. These cover every way a
// record's files could change hands.

/// Bytes an IoStore pak stub has in common with unrelated mods: the whole distinguishing
/// payload sits in the ucas beside it.
const OWN_STUB: &[u8] = b"IOSTORE-STUB-PAK-SHARED-BY-UNRELATED-MODS";

fn own_mods_dir(game: &Path) -> PathBuf {
    game.join("PAYDAY3/Content/Paks/~mods")
}

fn own_write_family(game: &Path, stem: &str, pak: &[u8], ucas: &[u8]) {
    let dir = own_mods_dir(game);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{stem}.pak")), pak).unwrap();
    fs::write(dir.join(format!("{stem}.ucas")), ucas).unwrap();
    fs::write(dir.join(format!("{stem}.utoc")), b"toc").unwrap();
}

fn own_write_lone_pak(game: &Path, stem: &str, pak: &[u8]) {
    let dir = own_mods_dir(game);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{stem}.pak")), pak).unwrap();
}

/// (pak, ucas, utoc) presence, so a lost companion is as visible as a lost pak.
fn own_family_on_disk(game: &Path, stem: &str) -> (bool, bool, bool) {
    let dir = own_mods_dir(game);
    (
        dir.join(format!("{stem}.pak")).is_file(),
        dir.join(format!("{stem}.ucas")).is_file(),
        dir.join(format!("{stem}.utoc")).is_file(),
    )
}

fn own_read(game: &Path, rel: &str) -> Vec<u8> {
    fs::read(own_mods_dir(game).join(rel)).unwrap()
}

fn own_tracked(uid: &str, filename: &str, sha: &str) -> InstalledMod {
    InstalledMod {
        uid: uid.to_string(),
        id: -1,
        name: format!("Mod {uid}"),
        filename: filename.to_string(),
        enabled: true,
        sha256: Some(sha.to_string()),
        ..InstalledMod::default()
    }
}

async fn own_sha(path: &Path) -> String {
    compute_sha256(path).await.unwrap()
}

/// The untracked branch of get_installed, in its order: known set, discovery, hashing,
/// folder creation, then identification. The index is None, which is what an offline
/// scan passes.
async fn own_scan(
    game: &str,
    cfg: &'static ModEngineConfig,
    state: &mut ModsState,
) -> Vec<InstalledMod> {
    let known: HashSet<String> = state
        .mods
        .iter()
        .map(|m| {
            let rel = get_folder_path(&state.folders, m.folder_id.as_deref());
            let rel_path = match rel {
                Some(r) => format!("{}/{}", r, m.filename),
                None => m.filename.clone(),
            };
            format!("{}:{}", m.location.as_deref().unwrap_or(""), rel_path)
        })
        .collect();
    let untracked = find_untracked_paks(game, &known, cfg).await;
    let sha256s = hash_untracked(game, &untracked, cfg).await;
    let folder_path_to_id = ensure_untracked_folders(state, &untracked);
    identify_untracked(
        state,
        &untracked,
        &sha256s,
        &folder_path_to_id,
        cfg,
        game,
        None,
    )
}

fn own_filename(mods: &[InstalledMod], wanted: &str) -> String {
    mods.iter()
        .find(|m| m.uid == wanted)
        .unwrap_or_else(|| panic!("{wanted} missing from the scan result"))
        .filename
        .clone()
}

#[tokio::test]
async fn an_installed_twin_cannot_take_over_a_record_that_still_has_its_files() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    own_write_family(tmp.path(), "001_ModA_P", OWN_STUB, b"AAAA-only-in-A");
    own_write_family(tmp.path(), "002_ModB_P", OWN_STUB, b"BBBB-only-in-B");
    let sha = own_sha(&own_mods_dir(tmp.path()).join("001_ModA_P.pak")).await;
    let b_ucas = own_read(tmp.path(), "002_ModB_P.ucas");

    let mut state = ModsState {
        folders: vec![],
        mods: vec![own_tracked("a", "001_ModA_P.pak", &sha)],
    };
    let mods = own_scan(&game, cfg, &mut state).await;
    let sp = get_state_path(&game, cfg);
    save_state(
        &sp,
        &ModsState {
            folders: state.folders.clone(),
            mods,
        },
    )
    .unwrap();

    uninstall_mod_op(&game, &sp, "a", cfg).unwrap();

    assert_eq!(
        own_family_on_disk(tmp.path(), "002_ModB_P"),
        (true, true, true),
        "uninstalling A must not touch B"
    );
    assert_eq!(
        own_read(tmp.path(), "002_ModB_P.ucas"),
        b_ucas,
        "B's content must be unchanged"
    );
    assert_eq!(
        own_family_on_disk(tmp.path(), "001_ModA_P"),
        (false, false, false),
        "A's own family is what uninstall removes"
    );
}

#[tokio::test]
async fn a_twin_cannot_take_over_a_record_whose_files_are_gone() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    // A was deleted outside Modrex. Only the unrelated twin is on disk.
    own_write_family(tmp.path(), "002_ModB_P", OWN_STUB, b"BBBB-only-in-B");
    let sha = own_sha(&own_mods_dir(tmp.path()).join("002_ModB_P.pak")).await;
    let b_ucas = own_read(tmp.path(), "002_ModB_P.ucas");

    let mut state = ModsState {
        folders: vec![],
        mods: vec![own_tracked("a", "001_ModA_P.pak", &sha)],
    };
    let mods = own_scan(&game, cfg, &mut state).await;
    let sp = get_state_path(&game, cfg);
    save_state(
        &sp,
        &ModsState {
            folders: state.folders.clone(),
            mods,
        },
    )
    .unwrap();

    uninstall_mod_op(&game, &sp, "a", cfg).unwrap();

    assert_eq!(
        own_family_on_disk(tmp.path(), "002_ModB_P"),
        (true, true, true),
        "B survives even though A's own files were already gone"
    );
    assert_eq!(own_read(tmp.path(), "002_ModB_P.ucas"), b_ucas);
}

#[tokio::test]
async fn a_companion_target_refuses_a_primary_only_relocation() {
    // The candidate looks exactly like a renamed A: same pak bytes, nothing else to
    // compare. Without stored family evidence that is not enough to move ownership.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    own_write_lone_pak(tmp.path(), "009_Renamed_P", OWN_STUB);
    let sha = own_sha(&own_mods_dir(tmp.path()).join("009_Renamed_P.pak")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![own_tracked("a", "001_ModA_P.pak", &sha)],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(
        own_filename(&mods, "a"),
        "001_ModA_P.pak",
        "the record keeps its own filename"
    );
    assert_eq!(mods.len(), 2, "the candidate is listed on its own");
}

#[tokio::test]
async fn two_tracked_records_sharing_a_hash_pick_no_winner() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    own_write_family(tmp.path(), "003_ModC_P", OWN_STUB, b"CCCC");
    let sha = own_sha(&own_mods_dir(tmp.path()).join("003_ModC_P.pak")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![
            own_tracked("a", "001_ModA_P.pak", &sha),
            own_tracked("b", "002_ModB_P.pak", &sha),
        ],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(own_filename(&mods, "a"), "001_ModA_P.pak");
    assert_eq!(own_filename(&mods, "b"), "002_ModB_P.pak");
    assert_eq!(mods.len(), 3, "C is listed rather than absorbed");
}

#[tokio::test]
async fn two_candidates_sharing_a_hash_pick_no_winner() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    own_write_family(tmp.path(), "002_ModB_P", OWN_STUB, b"BBBB");
    own_write_family(tmp.path(), "003_ModC_P", OWN_STUB, b"CCCC");
    let sha = own_sha(&own_mods_dir(tmp.path()).join("002_ModB_P.pak")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![own_tracked("a", "001_ModA_P.pak", &sha)],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(own_filename(&mods, "a"), "001_ModA_P.pak");
    assert_eq!(mods.len(), 3, "both candidates stay visible");
}

#[tokio::test]
async fn a_present_record_still_counts_when_another_sharing_its_hash_is_gone() {
    // Diesel target, so the companion policy is not what refuses here. One record is
    // present and one is missing; filtering the present one out first would leave a
    // single candidate and a single record and manufacture a match.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    let mods_dir = tmp.path().join("mods");
    for name in ["Present", "Candidate"] {
        let dir = mods_dir.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("mod.txt"), b"{\"name\":\"shared\"}").unwrap();
    }
    let sha = own_sha(&mods_dir.join("Present/mod.txt")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![
            own_tracked("present", "Present", &sha),
            own_tracked("gone", "Deleted", &sha),
        ],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(own_filename(&mods, "gone"), "Deleted");
    assert_eq!(own_filename(&mods, "present"), "Present");
    assert_eq!(mods.len(), 3, "Candidate is listed on its own");
}

#[tokio::test]
async fn the_outcome_does_not_depend_on_input_order() {
    // The same two records and the same two candidates every time. Only the order the
    // records sit in the state file, and the order the candidates are written to disk,
    // change between runs.
    async fn run(reversed_records: bool, written_first: &str) -> Vec<(String, String)> {
        let tmp = TempDir::new().unwrap();
        let cfg = engine_for_game("pd3").unwrap();
        let game = tmp.path().to_str().unwrap().to_string();
        let other = if written_first == "100_First_P" {
            "900_Last_P"
        } else {
            "100_First_P"
        };
        own_write_family(tmp.path(), written_first, OWN_STUB, b"XXXX");
        own_write_family(tmp.path(), other, OWN_STUB, b"YYYY");
        let sha = own_sha(&own_mods_dir(tmp.path()).join("100_First_P.pak")).await;
        let a = own_tracked("a", "001_Tracked_P.pak", &sha);
        let b = own_tracked("b", "002_Tracked_P.pak", &sha);
        let mut state = ModsState {
            folders: vec![],
            mods: if reversed_records {
                vec![b, a]
            } else {
                vec![a, b]
            },
        };
        let mut out: Vec<(String, String)> = own_scan(&game, cfg, &mut state)
            .await
            .into_iter()
            .map(|m| (m.uid, m.filename))
            .collect();
        out.sort();
        out
    }

    let forward = run(false, "100_First_P").await;
    let reversed = run(true, "900_Last_P").await;
    assert_eq!(forward, reversed, "ownership must not follow input order");
    assert_eq!(
        forward,
        vec![
            ("First_P.pak".to_string(), "100_First_P.pak".to_string()),
            ("Last_P.pak".to_string(), "900_Last_P.pak".to_string()),
            ("a".to_string(), "001_Tracked_P.pak".to_string()),
            ("b".to_string(), "002_Tracked_P.pak".to_string()),
        ],
        "both records keep their own files and both candidates are listed"
    );
}

#[tokio::test]
async fn equal_hashes_in_different_targets_do_not_reconcile() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    own_write_family(tmp.path(), "001_ModA_P", OWN_STUB, b"AAAA");
    let sha = own_sha(&own_mods_dir(tmp.path()).join("001_ModA_P.pak")).await;
    // A UE4SS sub-mod whose marker file happens to hold the same bytes.
    let scripts = tmp
        .path()
        .join("PAYDAY3/Binaries/Win64/UE4SS/Mods/SomeLuaMod/Scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(scripts.join("main.lua"), OWN_STUB).unwrap();

    let mut state = ModsState {
        folders: vec![],
        mods: vec![own_tracked("a", "001_ModA_P.pak", &sha)],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    let a = mods.iter().find(|m| m.uid == "a").unwrap();
    assert_eq!(a.filename, "001_ModA_P.pak");
    assert_eq!(a.location, None, "the record stays in the paks target");
    assert!(
        mods.iter()
            .any(|m| m.filename == "SomeLuaMod" && m.location.as_deref() == Some("ue4ss_mods")),
        "the lua mod is listed under its own target"
    );
}

#[tokio::test]
async fn an_unreadable_original_path_is_not_treated_as_absence() {
    // An interior NUL makes the metadata call fail rather than answer "not found", which
    // is the one portable way to reach the error arm of the presence check. A record whose
    // own path cannot be inspected must not become relocatable.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    let dir = tmp.path().join("mods/Candidate");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.txt"), b"{\"name\":\"c\"}").unwrap();
    let sha = own_sha(&dir.join("mod.txt")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![own_tracked("a", "Unreadable\u{0}Name", &sha)],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(
        own_filename(&mods, "a"),
        "Unreadable\u{0}Name",
        "a record whose path cannot be inspected keeps its filename"
    );
    assert_eq!(mods.len(), 2, "the candidate is listed separately");
}

#[tokio::test]
async fn a_disabled_original_still_counts_as_present() {
    // The record's files sit in the disabled area, so it owns an installation and is not
    // relocatable, even though nothing stands at its active path.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    let disabled = tmp.path().join("mods/disabled/Original");
    fs::create_dir_all(&disabled).unwrap();
    fs::write(disabled.join("mod.txt"), b"{\"name\":\"o\"}").unwrap();
    let candidate = tmp.path().join("mods/Elsewhere");
    fs::create_dir_all(&candidate).unwrap();
    fs::write(candidate.join("mod.txt"), b"{\"name\":\"o\"}").unwrap();
    let sha = own_sha(&disabled.join("mod.txt")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![InstalledMod {
            enabled: false,
            ..own_tracked("a", "Original", &sha)
        }],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(own_filename(&mods, "a"), "Original");
    assert_eq!(mods.len(), 2);
}

#[tokio::test]
async fn a_refused_candidate_is_identified_on_its_own() {
    // The refusal must not be swallowed by the phase that follows it: the candidate has
    // to reach identification and appear as its own entry.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    own_write_family(tmp.path(), "001_ModA_P", OWN_STUB, b"AAAA");
    own_write_family(tmp.path(), "002_ModB_P", OWN_STUB, b"BBBB");
    let sha = own_sha(&own_mods_dir(tmp.path()).join("001_ModA_P.pak")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![own_tracked("a", "001_ModA_P.pak", &sha)],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(mods.len(), 2);
    let b = mods
        .iter()
        .find(|m| m.filename == "002_ModB_P.pak")
        .expect("B is listed");
    assert_ne!(
        b.uid, "a",
        "B must not share the record it was refused against"
    );
    assert_eq!(b.sha256.as_deref(), Some(sha.as_str()));
}

#[tokio::test]
async fn a_unique_move_in_a_target_without_companions_is_still_followed() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    let dir = tmp.path().join("mods/Renamed By Hand");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.txt"), b"{\"name\":\"m\"}").unwrap();
    let sha = own_sha(&dir.join("mod.txt")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![own_tracked("a", "Original Name", &sha)],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(
        own_filename(&mods, "a"),
        "Renamed By Hand",
        "a Diesel mod renamed on disk keeps its identity"
    );
    assert_eq!(mods.len(), 1, "no duplicate entry is created");
}

#[tokio::test]
async fn a_host_pack_record_is_never_relocated() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();

    let dir = tmp.path().join("mods/Candidate");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.txt"), b"{\"name\":\"c\"}").unwrap();
    let sha = own_sha(&dir.join("mod.txt")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![InstalledMod {
            location: Some("host:17160:Assets".to_string()),
            ..own_tracked("pack", "Some Set", &sha)
        }],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(own_filename(&mods, "pack"), "Some Set");
    assert_eq!(mods.len(), 2);
}

// ── UE4SS mods folder migration ────────────────────────────────────────────────

fn ue4ss_dirs(game: &Path) -> (PathBuf, PathBuf) {
    (
        game.join("PAYDAY3/Binaries/Win64/Mods"),
        game.join("PAYDAY3/Binaries/Win64/UE4SS/Mods"),
    )
}

fn write_submod(dir: &Path, name: &str, body: &[u8]) {
    let scripts = dir.join(name).join("Scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::write(scripts.join("main.lua"), body).unwrap();
}

#[test]
fn ue4ss_submods_move_to_the_folder_the_loader_reads() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let (legacy, current) = ue4ss_dirs(tmp.path());
    write_submod(&legacy, "CoolMod", b"-- lua");

    let sp = get_state_path(tmp.path().to_str().unwrap(), cfg);
    super::state::reconcile_state(tmp.path().to_str().unwrap(), &sp, cfg).unwrap();

    assert_eq!(
        fs::read(current.join("CoolMod/Scripts/main.lua")).unwrap(),
        b"-- lua"
    );
    assert!(!legacy.join("CoolMod").exists());
}

#[test]
fn the_loaders_own_mods_txt_is_left_where_it_is() {
    // The shipped loader writes its own with AllowModsMod enabled; an older copy moved over
    // it would turn the pak-mod bypass back off.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let (legacy, current) = ue4ss_dirs(tmp.path());
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("mods.txt"), b"CoolMod : 1").unwrap();
    fs::create_dir_all(&current).unwrap();
    fs::write(current.join("mods.txt"), b"AllowModsMod : 1").unwrap();

    let sp = get_state_path(tmp.path().to_str().unwrap(), cfg);
    super::state::reconcile_state(tmp.path().to_str().unwrap(), &sp, cfg).unwrap();

    assert_eq!(
        fs::read(current.join("mods.txt")).unwrap(),
        b"AllowModsMod : 1"
    );
    assert!(legacy.join("mods.txt").is_file());
}

#[test]
fn a_submod_already_in_place_is_not_overwritten() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let (legacy, current) = ue4ss_dirs(tmp.path());
    write_submod(&legacy, "CoolMod", b"-- moved");
    write_submod(&current, "CoolMod", b"-- already here");

    let sp = get_state_path(tmp.path().to_str().unwrap(), cfg);
    super::state::reconcile_state(tmp.path().to_str().unwrap(), &sp, cfg).unwrap();

    assert_eq!(
        fs::read(current.join("CoolMod/Scripts/main.lua")).unwrap(),
        b"-- already here",
        "the mod standing there keeps its name and content"
    );
    assert_eq!(
        fs::read(current.join("CoolMod (2)/Scripts/main.lua")).unwrap(),
        b"-- moved",
        "and the one being moved takes a free name beside it"
    );
    assert!(!legacy.join("CoolMod").exists());
}

#[test]
fn a_game_without_a_ue4ss_target_migrates_nothing() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let dir = tmp.path().join("mods/CoolMod");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.txt"), b"{}").unwrap();

    let sp = get_state_path(tmp.path().to_str().unwrap(), cfg);
    super::state::reconcile_state(tmp.path().to_str().unwrap(), &sp, cfg).unwrap();

    assert!(dir.join("mod.txt").is_file());
}

// ── UE4SS mods on a Microsoft Store build ──────────────────────────────────────

fn store_build() -> TempDir {
    let tmp = TempDir::new().unwrap();
    let bin = tmp.path().join("PAYDAY3/Binaries/WinGDK");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("PAYDAY3-WinGDK-Shipping.exe"), b"").unwrap();
    tmp
}

fn reconcile(tmp: &TempDir, cfg: &ModEngineConfig) {
    let game = tmp.path().to_str().unwrap();
    super::state::reconcile_state(game, &get_state_path(game, cfg), cfg).unwrap();
}

#[test]
fn a_store_build_moves_submods_out_of_win64() {
    let tmp = store_build();
    let cfg = engine_for_game("pd3").unwrap();
    let win64 = tmp.path().join("PAYDAY3/Binaries/Win64");
    let gdk = tmp.path().join("PAYDAY3/Binaries/WinGDK/UE4SS");
    write_submod(&win64.join("UE4SS/Mods"), "CoolMod", b"-- lua");
    write_submod(&win64.join("UE4SS/Mods.bak"), "HiddenMod", b"-- hidden");
    write_submod(&win64.join("Mods"), "OldMod", b"-- old");

    reconcile(&tmp, cfg);

    assert_eq!(
        fs::read(gdk.join("Mods/CoolMod/Scripts/main.lua")).unwrap(),
        b"-- lua"
    );
    assert_eq!(
        fs::read(gdk.join("Mods.bak/HiddenMod/Scripts/main.lua")).unwrap(),
        b"-- hidden"
    );
    assert!(gdk.join("Mods/OldMod/Scripts/main.lua").is_file());
    assert!(!win64.exists());
}

#[test]
fn a_store_build_keeps_the_copy_already_in_wingdk() {
    let tmp = store_build();
    let cfg = engine_for_game("pd3").unwrap();
    let stray = tmp.path().join("PAYDAY3/Binaries/Win64/UE4SS/Mods");
    let gdk = tmp.path().join("PAYDAY3/Binaries/WinGDK/UE4SS/Mods");
    write_submod(&stray, "CoolMod", b"-- stray");
    write_submod(&gdk, "CoolMod", b"-- by hand");

    reconcile(&tmp, cfg);

    assert_eq!(
        fs::read(gdk.join("CoolMod/Scripts/main.lua")).unwrap(),
        b"-- by hand"
    );
    assert!(!gdk.join("CoolMod (2)").exists(), "UE4SS would load both");
    assert!(stray.join("CoolMod/Scripts/main.lua").is_file());
}

#[test]
fn a_store_build_deletes_a_stray_copy_identical_to_the_one_in_wingdk() {
    let tmp = store_build();
    let cfg = engine_for_game("pd3").unwrap();
    let gdk = tmp.path().join("PAYDAY3/Binaries/WinGDK/UE4SS/Mods");
    write_submod(
        &tmp.path().join("PAYDAY3/Binaries/Win64/UE4SS/Mods"),
        "CoolMod",
        b"-- same",
    );
    write_submod(&gdk, "CoolMod", b"-- same");

    reconcile(&tmp, cfg);

    assert_eq!(
        fs::read(gdk.join("CoolMod/Scripts/main.lua")).unwrap(),
        b"-- same"
    );
    assert!(!tmp.path().join("PAYDAY3/Binaries/Win64").exists());
}

#[test]
fn a_store_build_keeps_a_stray_copy_with_an_extra_file() {
    let tmp = store_build();
    let cfg = engine_for_game("pd3").unwrap();
    let stray = tmp.path().join("PAYDAY3/Binaries/Win64/UE4SS/Mods");
    write_submod(&stray, "CoolMod", b"-- same");
    fs::write(stray.join("CoolMod/config.lua"), b"-- tuned").unwrap();
    write_submod(
        &tmp.path().join("PAYDAY3/Binaries/WinGDK/UE4SS/Mods"),
        "CoolMod",
        b"-- same",
    );

    reconcile(&tmp, cfg);

    assert!(stray.join("CoolMod/config.lua").is_file());
}

#[test]
fn a_store_build_leaves_files_behind() {
    let tmp = store_build();
    let cfg = engine_for_game("pd3").unwrap();
    let stray = tmp.path().join("PAYDAY3/Binaries/Win64/UE4SS/Mods");
    write_submod(&stray, "CoolMod", b"-- lua");
    fs::write(stray.join("mods.txt"), b"CoolMod : 1").unwrap();

    reconcile(&tmp, cfg);

    assert!(stray.join("mods.txt").is_file());
    assert!(
        tmp.path()
            .join("PAYDAY3/Binaries/WinGDK/UE4SS/Mods/CoolMod")
            .is_dir()
    );
}

fn flat_ue4ss(bin: &Path) {
    fs::create_dir_all(bin.join("Mods")).unwrap();
    fs::write(bin.join("UE4SS.dll"), b"").unwrap();
}

#[test]
fn a_flat_ue4ss_gets_the_submods_0_15_2_put_in_ue4ss_mods() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let win64 = tmp.path().join("PAYDAY3/Binaries/Win64");
    flat_ue4ss(&win64);
    write_submod(&win64.join("Mods"), "Existing", b"-- here");
    write_submod(&win64.join("UE4SS/Mods"), "CoolMod", b"-- lua");
    write_submod(&win64.join("UE4SS/Mods"), "AllowModsMod", b"-- bundled");
    write_submod(&win64.join("UE4SS/Mods.bak"), "HiddenMod", b"-- hidden");

    reconcile(&tmp, cfg);

    let game = tmp.path().to_str().unwrap();
    assert_eq!(
        mods_base(game, cfg.target_for(Some("ue4ss_mods"))),
        win64.join("Mods")
    );
    for name in ["Existing", "CoolMod", "AllowModsMod"] {
        assert!(
            win64
                .join("Mods")
                .join(name)
                .join("Scripts/main.lua")
                .is_file(),
            "{name}"
        );
    }
    assert!(win64.join("Mods.bak/HiddenMod/Scripts/main.lua").is_file());
    assert!(!win64.join("UE4SS").exists());
}

#[test]
fn a_flat_ue4ss_keeps_its_mods_folder_in_place() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let win64 = tmp.path().join("PAYDAY3/Binaries/Win64");
    flat_ue4ss(&win64);
    write_submod(&win64.join("Mods"), "CoolMod", b"-- lua");

    reconcile(&tmp, cfg);

    assert!(win64.join("Mods/CoolMod/Scripts/main.lua").is_file());
    assert!(!win64.join("Mods/CoolMod (2)").exists());
    assert!(!win64.join("UE4SS").exists());
}

#[test]
fn a_nested_ue4ss_keeps_the_submods_where_0_15_2_put_them() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let nested = tmp.path().join("PAYDAY3/Binaries/Win64/UE4SS");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("UE4SS.dll"), b"").unwrap();
    write_submod(&nested.join("Mods"), "CoolMod", b"-- lua");

    reconcile(&tmp, cfg);

    assert!(nested.join("Mods/CoolMod/Scripts/main.lua").is_file());
}

#[test]
fn a_store_build_with_a_flat_ue4ss_gets_its_submods_in_wingdk_mods() {
    let tmp = store_build();
    let cfg = engine_for_game("pd3").unwrap();
    let gdk = tmp.path().join("PAYDAY3/Binaries/WinGDK");
    flat_ue4ss(&gdk);
    write_submod(
        &tmp.path().join("PAYDAY3/Binaries/Win64/UE4SS/Mods"),
        "CoolMod",
        b"-- lua",
    );

    reconcile(&tmp, cfg);

    assert!(gdk.join("Mods/CoolMod/Scripts/main.lua").is_file());
    assert!(!tmp.path().join("PAYDAY3/Binaries/Win64").exists());
}

#[test]
fn a_win64_build_keeps_its_submods_in_win64() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let (_, current) = ue4ss_dirs(tmp.path());
    write_submod(&current, "CoolMod", b"-- lua");

    reconcile(&tmp, cfg);

    assert!(current.join("CoolMod/Scripts/main.lua").is_file());
    assert!(!tmp.path().join("PAYDAY3/Binaries/WinGDK").exists());
}

// ── Archive filenames on file-unit targets ─────────────────────────────────────

#[test]
fn an_unreal_pak_keeps_the_name_its_author_gave_it() {
    // _P is what tells Unreal a container holds patch content, so it has to reach the disk.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let src = TempDir::new().unwrap();
    let staged = src.path().join("pakchunk123-Windows_P.pak");
    fs::write(&staged, b"pak").unwrap();
    fs::write(src.path().join("pakchunk123-Windows_P.ucas"), b"bulk").unwrap();
    fs::write(src.path().join("pakchunk123-Windows_P.utoc"), b"toc").unwrap();

    let filename = decisions::install_filename_from_mod_name(
        cfg,
        cfg.primary(),
        "Clean Main Menu (CMM)",
        &staged,
        super::staged::NameSource::FromArchive,
    );
    assert_eq!(filename, "pakchunk123-Windows_P.pak");

    install_mod_from_path(
        game,
        &sp,
        InstalledMod {
            uid: "1".into(),
            filename,
            enabled: true,
            ..InstalledMod::default()
        },
        &staged,
        None,
        cfg,
        cfg.primary(),
    )
    .unwrap();

    let mods_dir = tmp.path().join("PAYDAY3/Content/Paks/~mods");
    assert!(mods_dir.join("001_pakchunk123-Windows_P.pak").is_file());
    assert!(mods_dir.join("001_pakchunk123-Windows_P.ucas").is_file());
    assert!(mods_dir.join("001_pakchunk123-Windows_P.utoc").is_file());
}

#[test]
fn a_bare_download_still_takes_the_mods_name() {
    // Nothing staged an archive name here, so the mod's title is the only readable choice.
    let cfg = engine_for_game("pd3").unwrap();
    let staged = std::path::Path::new("/tmp/modrex-mod-9f2c.pak");
    assert_eq!(
        decisions::install_filename_from_mod_name(
            cfg,
            cfg.primary(),
            "Clean Main Menu (CMM)",
            staged,
            super::staged::NameSource::FromModDisplayName,
        ),
        "Clean_Main_Menu_CMM.pak"
    );
}

#[test]
fn a_diesel_mod_is_unaffected_by_archive_naming() {
    let cfg = engine_for_game("pd2").unwrap();
    let staged = std::path::Path::new("/tmp/modrex-mod-abc/Some Folder");
    assert_eq!(
        decisions::install_filename_from_mod_name(
            cfg,
            cfg.primary(),
            "Some Mod",
            staged,
            super::staged::NameSource::FromArchive,
        ),
        "Some Folder"
    );
}

#[test]
fn a_lua_submod_is_recognized_whatever_case_its_scripts_folder_uses() {
    // The UE4SS sub-mods published since the UE5 update ship a lowercase scripts/ folder.
    let cfg = engine_for_game("pd3").unwrap();
    for marker in [
        "RT-FOV-2.4/scripts/main.lua",
        "RT-FOV-2.4/Scripts/main.lua",
        "RT-FOV-2.4/SCRIPTS/Main.lua",
    ] {
        let dirs = classify_archive_dirs(&[marker.to_string()], cfg);
        assert_eq!(
            dirs,
            vec![("RT-FOV-2.4".to_string(), Some("ue4ss_mods".to_string()))],
            "{marker}"
        );
    }
}

#[test]
fn a_marker_at_the_archive_root_names_no_mod_folder() {
    let cfg = engine_for_game("pd3").unwrap();
    assert!(classify_archive_dirs(&["scripts/main.lua".to_string()], cfg).is_empty());
}

// ── UE4SS enabled.txt ──────────────────────────────────────────────────────────

fn ue4ss_mod_fixture(ships_marker: bool) -> (TempDir, PathBuf, PathBuf, &'static ModEngineConfig) {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let base = tmp.path().join("PAYDAY3/Binaries/Win64/UE4SS/Mods");
    let dir = base.join("CoolMod");
    fs::create_dir_all(dir.join("Scripts")).unwrap();
    fs::write(dir.join("Scripts/main.lua"), b"-- lua").unwrap();
    if ships_marker {
        fs::write(dir.join("enabled.txt"), b"").unwrap();
    }
    fs::write(base.join("mods.txt"), b"CoolMod : 1\n").unwrap();
    let sp = get_state_path(tmp.path().to_str().unwrap(), cfg);
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![InstalledMod {
                uid: "1".into(),
                filename: "CoolMod".into(),
                enabled: true,
                location: Some("ue4ss_mods".into()),
                ..InstalledMod::default()
            }],
        },
    )
    .unwrap();
    (tmp, sp, dir, cfg)
}

#[test]
fn disabling_a_submod_parks_the_marker_that_would_load_it_anyway() {
    let (tmp, sp, dir, cfg) = ue4ss_mod_fixture(true);
    let game = tmp.path().to_str().unwrap();

    disable_mod_op(game, &sp, "1", cfg, None).unwrap();
    assert!(
        !dir.join("enabled.txt").exists(),
        "the loader would still start it"
    );
    assert!(dir.join("enabled.txt.disabled").is_file());

    enable_mod_op(game, &sp, "1", cfg, None).unwrap();
    assert!(
        dir.join("enabled.txt").is_file(),
        "the mod gets its marker back"
    );
    assert!(!dir.join("enabled.txt.disabled").exists());
}

#[test]
fn a_submod_that_never_shipped_a_marker_never_gains_one() {
    let (tmp, sp, dir, cfg) = ue4ss_mod_fixture(false);
    let game = tmp.path().to_str().unwrap();

    disable_mod_op(game, &sp, "1", cfg, None).unwrap();
    enable_mod_op(game, &sp, "1", cfg, None).unwrap();
    assert!(!dir.join("enabled.txt").exists());
    assert!(!dir.join("enabled.txt.disabled").exists());
}

#[test]
fn the_mods_txt_entry_still_tracks_the_toggle() {
    let (tmp, sp, _dir, cfg) = ue4ss_mod_fixture(true);
    let game = tmp.path().to_str().unwrap();
    let mods_txt = tmp
        .path()
        .join("PAYDAY3/Binaries/Win64/UE4SS/Mods/mods.txt");

    disable_mod_op(game, &sp, "1", cfg, None).unwrap();
    assert!(
        fs::read_to_string(&mods_txt)
            .unwrap()
            .contains("CoolMod : 0")
    );
    assert!(!read_state(&sp).unwrap().mods[0].enabled);
}

#[test]
fn two_same_named_files_in_different_folders_both_stay_visible() {
    // by_uid keeps the first entry under a key, so two files reducing to one uid would leave
    // the second out of the list entirely.
    let mut by_uid: std::collections::HashMap<String, InstalledMod> =
        std::collections::HashMap::new();
    by_uid.insert(
        "CoolMod.pak".to_string(),
        InstalledMod {
            uid: "CoolMod.pak".into(),
            ..InstalledMod::default()
        },
    );
    let uid = super::identify::unique_uid(
        &by_uid,
        "001_CoolMod.pak",
        "Favourites/001_CoolMod.pak",
        false,
    );
    assert_eq!(uid, "Favourites/001_CoolMod.pak");
    assert!(!by_uid.contains_key(&uid));
}

#[test]
fn a_uid_is_found_even_when_the_path_is_taken_too() {
    let mut by_uid: std::collections::HashMap<String, InstalledMod> =
        std::collections::HashMap::new();
    for taken in ["CoolMod.pak", "Favourites/CoolMod.pak"] {
        by_uid.insert(taken.to_string(), InstalledMod::default());
    }
    let uid = super::identify::unique_uid(&by_uid, "CoolMod.pak", "Favourites/CoolMod.pak", false);
    assert_eq!(uid, "Favourites/CoolMod.pak#2");
}

#[test]
fn shared_author_prefixes_keep_distinct_scan_identities() {
    let mut by_uid = std::collections::HashMap::new();
    let first = super::identify::unique_uid(&by_uid, "001_Foo_P.pak", "001_Foo_P.pak", true);
    by_uid.insert(first.clone(), InstalledMod::default());
    let second = super::identify::unique_uid(&by_uid, "002_Foo_P.pak", "002_Foo_P.pak", true);
    assert_eq!(first, "001_Foo_P.pak");
    assert_eq!(second, "002_Foo_P.pak");
}

#[test]
fn a_crime_boss_install_is_not_touched_by_the_ue4ss_migration() {
    // Its ue4ss target never moved, so there is no legacy folder to walk back to. Reading the
    // parent of the parent would name CrimeBoss/Binaries/Mods, which means nothing.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let mods = tmp
        .path()
        .join("CrimeBoss/Binaries/Win64/Mods/CoolMod/Scripts");
    fs::create_dir_all(&mods).unwrap();
    fs::write(mods.join("main.lua"), b"-- lua").unwrap();
    let stray = tmp.path().join("CrimeBoss/Binaries/Mods/Stray");
    fs::create_dir_all(&stray).unwrap();

    let sp = get_state_path(tmp.path().to_str().unwrap(), cfg);
    super::state::reconcile_state(tmp.path().to_str().unwrap(), &sp, cfg).unwrap();

    assert!(mods.join("main.lua").is_file(), "the real mod stays put");
    assert!(
        stray.is_dir(),
        "nothing is moved out of a path that means nothing"
    );
}

#[test]
fn a_companion_that_cannot_be_read_yields_no_hash() {
    // An interior NUL makes the open fail rather than answer "not found".
    assert!(super::identify::hash_file(std::path::Path::new("bad\u{0}name.ucas")).is_err());
}

#[test]
fn a_missing_companion_is_not_an_error() {
    let tmp = TempDir::new().unwrap();
    assert_eq!(
        super::identify::hash_file(&tmp.path().join("absent.ucas")).unwrap(),
        None
    );
}

#[test]
fn a_colliding_name_moves_aside_and_keeps_its_record() {
    // Both folders hold CoolMod and they are different mods, right down to sharing the same
    // bootstrap main.lua, which is why comparing markers cannot settle ownership. The mod
    // being moved takes a free name and the record follows it.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let (legacy, current) = ue4ss_dirs(tmp.path());
    write_submod(&legacy, "CoolMod", b"-- shared bootstrap");
    fs::write(legacy.join("CoolMod/Scripts/tracked_only.lua"), b"-- mine").unwrap();
    write_submod(&current, "CoolMod", b"-- shared bootstrap");
    fs::write(current.join("CoolMod/Scripts/other_only.lua"), b"-- theirs").unwrap();

    let sp = get_state_path(tmp.path().to_str().unwrap(), cfg);
    save_state(&sp, &ue4ss_state(None)).unwrap();

    let state = super::state::reconcile_state(tmp.path().to_str().unwrap(), &sp, cfg).unwrap();

    assert_eq!(state.mods.len(), 1, "the record is kept, not dropped");
    assert_eq!(state.mods[0].filename, "CoolMod (2)");
    assert_eq!(
        fs::read(current.join("CoolMod (2)/Scripts/tracked_only.lua")).unwrap(),
        b"-- mine",
        "the tracked mod moved whole"
    );
    assert_eq!(
        fs::read(current.join("CoolMod/Scripts/other_only.lua")).unwrap(),
        b"-- theirs",
        "the mod already there keeps its name and files"
    );
    assert!(
        !legacy.join("CoolMod").exists(),
        "nothing is left unscannable"
    );
}

#[test]
fn uninstalling_the_moved_record_leaves_the_other_mod_alone() {
    // The exact hazard: identical marker bytes, different contents, then an uninstall.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap();
    let (legacy, current) = ue4ss_dirs(tmp.path());
    write_submod(&legacy, "CoolMod", b"-- shared bootstrap");
    write_submod(&current, "CoolMod", b"-- shared bootstrap");
    fs::write(current.join("CoolMod/Scripts/other_only.lua"), b"-- theirs").unwrap();

    let sp = get_state_path(game, cfg);
    save_state(&sp, &ue4ss_state(None)).unwrap();
    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    save_state(&sp, &state).unwrap();

    uninstall_mod_op(game, &sp, "1", cfg).unwrap();

    assert!(
        current.join("CoolMod/Scripts/other_only.lua").is_file(),
        "the other mod's files must survive"
    );
    assert!(current.join("CoolMod/Scripts/main.lua").is_file());
    assert!(
        !current.join("CoolMod (2)").exists(),
        "only the record's own copy goes"
    );
}

#[test]
fn a_moved_record_keeps_loading_under_its_new_name() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let (legacy, current) = ue4ss_dirs(tmp.path());
    write_submod(&legacy, "CoolMod", b"-- mine");
    write_submod(&current, "CoolMod", b"-- theirs");
    fs::write(
        current.join("mods.txt"),
        b"CoolMod : 1
",
    )
    .unwrap();

    let sp = get_state_path(tmp.path().to_str().unwrap(), cfg);
    save_state(&sp, &ue4ss_state(None)).unwrap();
    super::state::reconcile_state(tmp.path().to_str().unwrap(), &sp, cfg).unwrap();

    let mods_txt = fs::read_to_string(current.join("mods.txt")).unwrap();
    assert!(
        mods_txt.contains("CoolMod (2) : 1"),
        "the renamed folder needs its own entry or the loader stops reading it: {mods_txt}"
    );
    assert!(
        mods_txt.contains("CoolMod : 1"),
        "the other mod's entry is untouched"
    );
}

fn ue4ss_state(sha: Option<&str>) -> ModsState {
    ModsState {
        folders: vec![],
        mods: vec![InstalledMod {
            uid: "1".into(),
            filename: "CoolMod".into(),
            enabled: true,
            location: Some("ue4ss_mods".into()),
            sha256: sha.map(str::to_string),
            ..InstalledMod::default()
        }],
    }
}

#[tokio::test]
async fn a_refused_twin_survives_a_scan_persist_rescan_round_trip() {
    // The whole path, not just the uid allocator: a record whose files are gone, two
    // same-named twins in different folders, saved and read back. Both have to be listed on
    // both passes, and uninstalling the tracked record must not reach either of them.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();
    let mods_dir = own_mods_dir(tmp.path());
    for folder in ["Alpha", "Beta"] {
        fs::create_dir_all(mods_dir.join(folder)).unwrap();
        fs::write(mods_dir.join(folder).join("Twin_P.pak"), OWN_STUB).unwrap();
        fs::write(mods_dir.join(folder).join("Twin_P.ucas"), folder.as_bytes()).unwrap();
    }
    let sha = own_sha(&mods_dir.join("Alpha/Twin_P.pak")).await;

    let mut state = ModsState {
        folders: vec![],
        mods: vec![own_tracked("gone", "Deleted_P.pak", &sha)],
    };
    let first = own_scan(&game, cfg, &mut state).await;
    let sp = get_state_path(&game, cfg);
    save_state(
        &sp,
        &ModsState {
            folders: state.folders.clone(),
            mods: first.clone(),
        },
    )
    .unwrap();

    let listed: Vec<&str> = first.iter().map(|m| m.filename.as_str()).collect();
    assert_eq!(listed.iter().filter(|f| **f == "Twin_P.pak").count(), 2);
    assert_eq!(first.len(), 3, "the record plus both twins");

    // Rescan from the persisted state: everything is tracked now, so nothing is rediscovered
    // and no entry has been collapsed away.
    let mut reloaded = read_state(&sp).unwrap();
    let second = own_scan(&game, cfg, &mut reloaded).await;
    assert_eq!(second.len(), 3, "the round trip keeps every entry");

    uninstall_mod_op(&game, &sp, "gone", cfg).unwrap();
    for folder in ["Alpha", "Beta"] {
        assert!(
            mods_dir.join(folder).join("Twin_P.pak").is_file(),
            "{folder} must be untouched"
        );
        assert!(mods_dir.join(folder).join("Twin_P.ucas").is_file());
    }
}

#[test]
fn a_loader_row_refuses_the_operations_it_cannot_perform() {
    // Its uid is not in state.json, so these ops would otherwise find nothing and report
    // success for work they never did. Guarded at the op rather than at the controls,
    // because several renderer paths reach them.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    save_state(&sp, &ModsState::default()).unwrap();

    let removed = uninstall_mod_op(game, &sp, "loader:ue4ss", cfg).unwrap_err();
    assert!(removed.contains("mod loader"), "unexpected: {removed}");
    let disabled = disable_mod_op(game, &sp, "loader:ue4ss", cfg, None).unwrap_err();
    assert!(disabled.contains("mod loader"), "unexpected: {disabled}");
    let enabled = enable_mod_op(game, &sp, "loader:ue4ss", cfg, None).unwrap_err();
    assert!(enabled.contains("mod loader"), "unexpected: {enabled}");
}

#[tokio::test]
async fn a_loader_row_is_never_written_into_the_saved_mod_list() {
    // It is built into the response, so a scan that saves must not persist it and a rescan
    // must not then treat it as a mod that went missing.
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();
    let dir = tmp.path().join("PAYDAY3/Binaries/Win64");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("dwmapi.dll"), b"a loader of some kind").unwrap();
    own_write_family(tmp.path(), "001_ModA_P", b"REAL-A", b"AAAA");

    let mut state = ModsState::default();
    let mods = own_scan(&game, cfg, &mut state).await;
    let sp = get_state_path(&game, cfg);
    save_state(
        &sp,
        &ModsState {
            folders: state.folders.clone(),
            mods,
        },
    )
    .unwrap();

    let saved = read_state(&sp).unwrap();
    assert!(
        saved.mods.iter().all(|m| !m.uid.starts_with("loader:")),
        "the loader must not reach state.json"
    );
}

#[tokio::test]
async fn shared_folder_scan_assigns_one_folder_to_each_targets_nested_mods() {
    for game_id in ["cb", "pd3"] {
        let cfg = engine_for_game(game_id).unwrap();
        let tmp = TempDir::new().unwrap();
        let game = tmp.path().to_str().unwrap();
        let pak_target = cfg.target_for(Some("paks"));
        write_triplet(&mods_dir(game, pak_target).join("Pack"), "Legacy", "");
        let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
        fs::create_dir_all(lua.join("Pack/LuaMod/Scripts")).unwrap();
        fs::write(lua.join("Pack/LuaMod/Scripts/main.lua"), b"lua mod").unwrap();
        let mut state = ModsState::default();
        state.mods = own_scan(game, cfg, &mut state).await;
        assert_eq!(state.folders.len(), 1);
        assert_eq!(state.mods.len(), 2);
        for m in &state.mods {
            assert_eq!(m.folder_id.as_deref(), Some(state.folders[0].id.as_str()));
        }
    }
}

#[test]
fn shared_folder_crime_boss_rename_and_delete_move_modkit_and_legacy_files() {
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let modkit = mods_dir(game, cfg.primary());
    let modkit_disabled = disabled_dir(game, cfg.primary());
    let legacy = cfg.target_for(Some("paks"));
    let paks = mods_dir(game, legacy);
    let disabled_paks = disabled_dir(game, legacy);
    write_skeleton_pak(
        &modkit.join("Pack/Kit"),
        "KitCrimeBoss-WindowsNoEditor.pak",
        b"kit",
    );
    write_skeleton_pak(
        &modkit_disabled.join("Pack/OffKit"),
        "OffCrimeBoss-WindowsNoEditor.pak",
        b"off kit",
    );
    write_triplet(&paks.join("Pack"), "009_Legacy", "");
    write_triplet(&disabled_paks.join("Pack"), "010_OffLegacy", ".disabled");
    write_triplet(&paks, "004_Root", "");
    write_triplet(&paks.join("Pack/Child"), "011_Nested", "");
    save_state(
        &sp,
        &ModsState {
            folders: vec![
                folder("pack", "Pack", None),
                folder("child", "Child", Some("pack")),
            ],
            mods: vec![
                InstalledMod {
                    folder_id: Some("pack".into()),
                    ..pak_record("kit", "Kit", true, 99)
                },
                InstalledMod {
                    folder_id: Some("pack".into()),
                    ..pak_record("offkit", "OffKit", false, 100)
                },
                InstalledMod {
                    folder_id: Some("pack".into()),
                    location: Some("paks".into()),
                    ..pak_record("pak", "009_Legacy.pak", true, 9)
                },
                InstalledMod {
                    folder_id: Some("pack".into()),
                    location: Some("paks".into()),
                    ..pak_record("offpak", "010_OffLegacy.pak", false, 10)
                },
                InstalledMod {
                    location: Some("paks".into()),
                    ..pak_record("root", "004_Root.pak", true, 4)
                },
                InstalledMod {
                    folder_id: Some("child".into()),
                    location: Some("paks".into()),
                    ..pak_record("nested", "011_Nested.pak", true, 11)
                },
            ],
        },
    )
    .unwrap();
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    assert!(!lua.exists());
    rename_folder_op(game, &sp, "pack", "Renamed", cfg).unwrap();
    assert_eq!(
        fs::read(
            modkit
                .join("Renamed/Kit/Content/Paks/WindowsNoEditor/KitCrimeBoss-WindowsNoEditor.pak")
        )
        .unwrap(),
        b"kit"
    );
    assert_triplet(&paks.join("Renamed"), "009_Legacy", "", "009_Legacy");
    assert_triplet(
        &disabled_paks.join("Renamed"),
        "010_OffLegacy",
        ".disabled",
        "010_OffLegacy",
    );
    delete_folder_op(game, &sp, "pack", cfg).unwrap();
    assert_eq!(
        fs::read(modkit.join("Kit/Content/Paks/WindowsNoEditor/KitCrimeBoss-WindowsNoEditor.pak"))
            .unwrap(),
        b"kit"
    );
    assert_eq!(
        fs::read(
            modkit_disabled
                .join("OffKit/Content/Paks/WindowsNoEditor/OffCrimeBoss-WindowsNoEditor.pak")
        )
        .unwrap(),
        b"off kit"
    );
    assert_triplet(&paks, "005_Legacy", "", "009_Legacy");
    assert_triplet(
        &disabled_paks,
        "006_OffLegacy",
        ".disabled",
        "010_OffLegacy",
    );
    assert_triplet(&paks.join("Child"), "011_Nested", "", "011_Nested");
    assert_triplet(&paks, "004_Root", "", "004_Root");
    let state = read_state(&sp).unwrap();
    assert_eq!(state.folders.len(), 1);
    assert_eq!(state.folders[0].parent_id, None);
    for base in [&modkit, &modkit_disabled, &paks, &disabled_paks] {
        assert!(!base.join("Pack").exists());
        assert!(!base.join("Renamed").exists());
    }
    assert!(!lua.exists());
}

fn shared_folder_pd3_fixture() -> (TempDir, PathBuf, &'static ModEngineConfig) {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let sp = get_state_path(game, cfg);
    let paks = mods_dir(game, cfg.primary());
    write_triplet(&paks.join("001_Pack"), "009_Pak", "");
    write_triplet(
        &disabled_dir(game, cfg.primary()).join("001_Pack"),
        "010_OffPak",
        ".disabled",
    );
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    for name in ["Direct", "001_Child/Nested"] {
        let dir = lua.join("001_Pack").join(name);
        fs::create_dir_all(dir.join("Scripts")).unwrap();
        fs::write(dir.join("Scripts/main.lua"), name.as_bytes()).unwrap();
        fs::write(dir.join("enabled.txt.disabled"), b"marker").unwrap();
    }
    fs::write(
        lua.join("mods.txt"),
        b"Direct : 0\nNested : 0\nUntouched : 1\n",
    )
    .unwrap();
    let mut parent = folder("parent", "002_Parent", None);
    parent.priority = 2;
    save_state(
        &sp,
        &ModsState {
            folders: vec![
                folder("pack", "001_Pack", None),
                folder("child", "001_Child", Some("pack")),
                parent,
            ],
            mods: vec![
                InstalledMod {
                    folder_id: Some("pack".into()),
                    ..pak_record("pak", "009_Pak.pak", true, 9)
                },
                InstalledMod {
                    folder_id: Some("pack".into()),
                    ..pak_record("offpak", "010_OffPak.pak", false, 10)
                },
                InstalledMod {
                    folder_id: Some("pack".into()),
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("direct", "Direct", false, 1)
                },
                InstalledMod {
                    folder_id: Some("child".into()),
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("nested", "Nested", false, 99)
                },
            ],
        },
    )
    .unwrap();
    (tmp, sp, cfg)
}

#[test]
fn shared_folder_pd3_rename_delete_and_toggle_preserve_nested_disabled_ue4ss_mods() {
    let (tmp, sp, cfg) = shared_folder_pd3_fixture();
    let game = tmp.path().to_str().unwrap();
    let lua_target = cfg.target_for(Some("ue4ss_mods"));
    let lua = mods_dir(game, lua_target);
    let mods_txt = fs::read(lua.join("mods.txt")).unwrap();
    rename_folder_op(game, &sp, "pack", "Renamed", cfg).unwrap();
    assert!(
        lua.join("001_Renamed/001_Child/Nested/Scripts/main.lua")
            .exists()
    );
    enable_mod_op(game, &sp, "nested", cfg, None).unwrap();
    assert!(
        lua.join("001_Renamed/001_Child/Nested/enabled.txt")
            .exists()
    );
    disable_mod_op(game, &sp, "nested", cfg, None).unwrap();
    assert_eq!(fs::read(lua.join("mods.txt")).unwrap(), mods_txt);
    delete_folder_op(game, &sp, "pack", cfg).unwrap();
    let state = read_state(&sp).unwrap();
    let child_rel = get_folder_path(&state.folders, Some("child")).unwrap();
    assert!(!child_rel.contains('/'));
    assert_eq!(
        fs::read(lua.join(&child_rel).join("Nested/Scripts/main.lua")).unwrap(),
        b"001_Child/Nested"
    );
    assert!(
        lua.join(&child_rel)
            .join("Nested/enabled.txt.disabled")
            .exists()
    );
    assert!(lua.join("Direct/enabled.txt.disabled").exists());
    assert_triplet(&mods_dir(game, cfg.primary()), "003_Pak", "", "009_Pak");
    assert_triplet(
        &disabled_dir(game, cfg.primary()),
        "004_OffPak",
        ".disabled",
        "010_OffPak",
    );
    assert_eq!(fs::read(lua.join("mods.txt")).unwrap(), mods_txt);
    assert!(!disabled_dir(game, lua_target).exists());
    enable_mod_op(game, &sp, "nested", cfg, None).unwrap();
    enable_mod_op(game, &sp, "direct", cfg, None).unwrap();
    assert!(lua.join(&child_rel).join("Nested/enabled.txt").exists());
    assert!(lua.join("Direct/enabled.txt").exists());
    assert!(!lua.join("001_Renamed").exists());
}

#[test]
fn shared_folder_nest_and_unnest_move_each_existing_target_tree() {
    let (tmp, sp, cfg) = shared_folder_pd3_fixture();
    let game = tmp.path().to_str().unwrap();
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    move_folder_op(game, &sp, "pack", Some("parent".into()), cfg).unwrap();
    assert!(
        lua.join("002_Parent/001_Pack/001_Child/Nested/Scripts/main.lua")
            .exists()
    );
    assert_triplet(
        &mods_dir(game, cfg.primary()).join("002_Parent/001_Pack"),
        "009_Pak",
        "",
        "009_Pak",
    );
    assert_triplet(
        &disabled_dir(game, cfg.primary()).join("002_Parent/001_Pack"),
        "010_OffPak",
        ".disabled",
        "010_OffPak",
    );
    move_folder_op(game, &sp, "pack", None, cfg).unwrap();
    let state = read_state(&sp).unwrap();
    let rel = get_folder_path(&state.folders, Some("pack")).unwrap();
    assert_eq!(rel, "003_Pack");
    assert!(
        lua.join(&rel)
            .join("001_Child/Nested/Scripts/main.lua")
            .exists()
    );
    assert_triplet(
        &mods_dir(game, cfg.primary()).join(&rel),
        "009_Pak",
        "",
        "009_Pak",
    );
    assert!(!disabled_dir(game, cfg.target_for(Some("ue4ss_mods"))).exists());
}

#[test]
fn shared_folder_reorder_changes_each_targets_folder_without_renumbering_its_mods() {
    let (tmp, sp, cfg) = shared_folder_pd3_fixture();
    let game = tmp.path().to_str().unwrap();
    reorder_children_op(
        game,
        &sp,
        None,
        &[
            TopLevelItem::Folder { id: "pack".into() },
            TopLevelItem::Folder {
                id: "parent".into(),
            },
        ],
        cfg,
    )
    .unwrap();
    let paks = mods_dir(game, cfg.primary());
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    assert_triplet(&paks.join("002_Pack"), "009_Pak", "", "009_Pak");
    assert!(
        lua.join("002_Pack/001_Child/Nested/Scripts/main.lua")
            .exists()
    );
    assert!(!lua.join("001_Pack").exists());
    assert_eq!(read_state(&sp).unwrap().mods[3].priority, Some(99));
}

#[test]
fn shared_folder_secondary_collision_refuses_rename_nest_and_delete_without_moving_files() {
    let (tmp, sp, cfg) = shared_folder_pd3_fixture();
    let game = tmp.path().to_str().unwrap();
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    let before = fs::read(&sp).unwrap();
    fs::create_dir_all(lua.join("001_Renamed")).unwrap();
    assert!(rename_folder_op(game, &sp, "pack", "Renamed", cfg).is_err());
    fs::create_dir_all(lua.join("002_Parent/001_Pack")).unwrap();
    assert!(move_folder_op(game, &sp, "pack", Some("parent".into()), cfg).is_err());
    fs::create_dir_all(lua.join("Direct")).unwrap();
    fs::write(lua.join("Direct/untracked.txt"), b"keep").unwrap();
    assert!(delete_folder_op(game, &sp, "pack", cfg).is_err());
    assert_eq!(fs::read(&sp).unwrap(), before);
    assert!(lua.join("001_Pack/Direct/Scripts/main.lua").exists());
    assert!(
        lua.join("001_Pack/001_Child/Nested/Scripts/main.lua")
            .exists()
    );
    assert_eq!(fs::read(lua.join("Direct/untracked.txt")).unwrap(), b"keep");
    assert_triplet(
        &mods_dir(game, cfg.primary()).join("001_Pack"),
        "009_Pak",
        "",
        "009_Pak",
    );
}

#[test]
fn shared_folder_save_failure_restores_all_target_trees() {
    let (tmp, sp, cfg) = shared_folder_pd3_fixture();
    let game = tmp.path().to_str().unwrap();
    let before = fs::read(&sp).unwrap();
    let state_tmp = sp.with_file_name(format!("{}.tmp", STATE_FILENAME));
    fs::create_dir(&state_tmp).unwrap();
    assert!(rename_folder_op(game, &sp, "pack", "Renamed", cfg).is_err());
    assert_eq!(fs::read(&sp).unwrap(), before);
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    assert!(lua.join("001_Pack/Direct/Scripts/main.lua").exists());
    assert!(!lua.join("001_Renamed").exists());
    assert_triplet(
        &mods_dir(game, cfg.primary()).join("001_Pack"),
        "009_Pak",
        "",
        "009_Pak",
    );
    assert_triplet(
        &disabled_dir(game, cfg.primary()).join("001_Pack"),
        "010_OffPak",
        ".disabled",
        "010_OffPak",
    );
}

#[test]
fn shared_folder_reconciliation_compacts_secondary_only_folders_and_preserves_empty_ones() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    fs::create_dir_all(lua.join("009_Pack/LuaMod/Scripts")).unwrap();
    fs::write(lua.join("009_Pack/LuaMod/Scripts/main.lua"), b"lua").unwrap();
    fs::create_dir_all(lua.join("010_Empty")).unwrap();
    let primary = mods_dir(game, cfg.primary());
    fs::create_dir_all(primary.join("010_Empty")).unwrap();
    let mut pack = folder("pack", "009_Pack", None);
    pack.priority = 9;
    let mut empty = folder("empty", "010_Empty", None);
    empty.priority = 10;
    save_state(
        &sp,
        &ModsState {
            folders: vec![pack, empty],
            mods: vec![InstalledMod {
                folder_id: Some("pack".into()),
                location: Some("ue4ss_mods".into()),
                ..pak_record("lua", "LuaMod", false, 1)
            }],
        },
    )
    .unwrap();
    super::state::reconcile_state(game, &sp, cfg).unwrap();
    assert!(lua.join("001_Pack/LuaMod/Scripts/main.lua").exists());
    assert!(lua.join("010_Empty").is_dir());
    assert!(!lua.join("002_Empty").exists());
    let state = read_state(&sp).unwrap();
    assert_eq!(state.folders.len(), 2);
    let empty = state.folders.iter().find(|f| f.id == "empty").unwrap();
    assert_eq!(empty.disk_name, "002_Empty");
    assert_eq!(empty.priority, 2);
    assert_eq!(state.mods[0].missing, None);
    assert!(!mods_dir(game, cfg.primary()).join("001_Pack").exists());
    assert!(primary.join("002_Empty").is_dir());
    assert!(!primary.join("010_Empty").exists());
}

#[test]
fn shared_folder_primary_folder_order_ignores_other_targets_root_priorities() {
    let (tmp, sp, cfg) = shared_folder_pd3_fixture();
    let game = tmp.path().to_str().unwrap();
    let mut state = read_state(&sp).unwrap();
    state.mods.push(InstalledMod {
        location: Some("ue4ss_mods".into()),
        ..pak_record("other", "Other", true, 99)
    });
    save_state(&sp, &state).unwrap();
    move_folder_op(game, &sp, "pack", Some("parent".into()), cfg).unwrap();
    move_folder_op(game, &sp, "pack", None, cfg).unwrap();
    let state = read_state(&sp).unwrap();
    assert_eq!(
        get_folder_path(&state.folders, Some("pack")).as_deref(),
        Some("003_Pack")
    );
    delete_folder_op(game, &sp, "pack", cfg).unwrap();
    let state = read_state(&sp).unwrap();
    assert_eq!(state.mods.last().unwrap().priority, Some(99));
    assert_triplet(&mods_dir(game, cfg.primary()), "003_Pak", "", "009_Pak");
    assert_eq!(
        state
            .folders
            .iter()
            .find(|f| f.id == "child")
            .unwrap()
            .disk_name,
        "005_Child"
    );
}

#[test]
fn shared_folder_compaction_failure_keeps_files_and_saved_names_together() {
    let (tmp, sp, cfg) = shared_folder_pd3_fixture();
    let game = tmp.path().to_str().unwrap();
    let mut state = read_state(&sp).unwrap();
    state.folders[0].priority = 9;
    state.folders[0].disk_name = "009_Pack".into();
    for target in cfg.targets {
        for base in [mods_dir(game, target), disabled_dir(game, target)] {
            let old = base.join("001_Pack");
            if old.exists() {
                fs::rename(old, base.join("009_Pack")).unwrap();
            }
        }
    }
    let mut later = folder("later", "010_Later", None);
    later.priority = 10;
    state.folders.push(later);
    state.mods.push(InstalledMod {
        folder_id: Some("later".into()),
        ..pak_record("later", "001_LaterMod.pak", true, 1)
    });
    write_triplet(
        &mods_dir(game, cfg.primary()).join("010_Later"),
        "001_LaterMod",
        "",
    );
    save_state(&sp, &state).unwrap();
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    fs::create_dir_all(lua.join("001_Pack")).unwrap();
    let reconciled = super::state::reconcile_state(game, &sp, cfg).unwrap();
    let pack = reconciled.folders.iter().find(|f| f.id == "pack").unwrap();
    assert_eq!(pack.disk_name, "009_Pack");
    assert_eq!(pack.priority, 9);
    assert!(reconciled.mods.iter().all(|m| m.missing != Some(true)));
    let saved = read_state(&sp).unwrap();
    assert_eq!(
        saved
            .folders
            .iter()
            .find(|f| f.id == "pack")
            .unwrap()
            .disk_name,
        "009_Pack"
    );
    assert_eq!(
        saved
            .folders
            .iter()
            .find(|f| f.id == "pack")
            .unwrap()
            .priority,
        9
    );
    let later = saved.folders.iter().find(|f| f.id == "later").unwrap();
    assert_eq!(later.disk_name, "002_Later");
    assert_eq!(later.priority, 2);
    assert_triplet(
        &mods_dir(game, cfg.primary()).join("002_Later"),
        "001_LaterMod",
        "",
        "001_LaterMod",
    );
    assert!(lua.join("009_Pack/Direct/Scripts/main.lua").exists());
    assert_triplet(
        &mods_dir(game, cfg.primary()).join("009_Pack"),
        "009_Pak",
        "",
        "009_Pak",
    );
}

#[test]
fn pd2_folder_rename_leaves_same_named_override_mod_alone() {
    let cfg = engine_for_game("pd2").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let mods = mods_dir(game, cfg.primary());
    fs::create_dir_all(mods.join("HUD/BltMod")).unwrap();
    fs::write(mods.join("HUD/BltMod/mod.txt"), b"{}").unwrap();
    let overrides = mods_dir(game, cfg.target_for(Some("mod_overrides")));
    fs::create_dir_all(overrides.join("HUD/guis")).unwrap();
    fs::write(overrides.join("HUD/guis/a.texture"), b"x").unwrap();
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("hud", "HUD", None)],
            mods: vec![
                InstalledMod {
                    folder_id: Some("hud".into()),
                    ..pak_record("blt", "BltMod", true, 1)
                },
                InstalledMod {
                    location: Some("mod_overrides".into()),
                    ..pak_record("ovr", "HUD", true, 1)
                },
            ],
        },
    )
    .unwrap();
    rename_folder_op(game, &sp, "hud", "Interface", cfg).unwrap();
    assert!(mods.join("Interface/BltMod/mod.txt").exists());
    assert!(
        overrides.join("HUD/guis/a.texture").exists(),
        "override mod HUD was renamed to {:?}",
        fs::read_dir(&overrides)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect::<Vec<_>>()
    );
}

#[test]
fn raid_case_only_folder_rename() {
    let cfg = engine_for_game("raid").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let mods = mods_dir(game, cfg.primary());
    fs::create_dir_all(mods.join("Weapons/ModA")).unwrap();
    fs::write(mods.join("Weapons/ModA/mod.txt"), b"{}").unwrap();
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("w", "Weapons", None)],
            mods: vec![InstalledMod {
                folder_id: Some("w".into()),
                ..pak_record("a", "ModA", true, 1)
            }],
        },
    )
    .unwrap();
    rename_folder_op(game, &sp, "w", "weapons", cfg).unwrap();
    assert_eq!(read_state(&sp).unwrap().folders[0].disk_name, "weapons");
    assert!(mods.join("weapons/ModA/mod.txt").is_file());
    let names = fs::read_dir(&mods)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    assert!(names.contains(&std::ffi::OsString::from("weapons")));
    assert!(
        !names
            .iter()
            .any(|name| name.to_string_lossy().starts_with("__modrex_move_"))
    );
}

#[test]
fn pd3_reorder_children_keeps_root_pak_above_folder() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    write_triplet(&active, "001_Root", "");
    write_triplet(&active.join("002_Skins"), "001_Child", "");
    let mut f = folder("f", "002_Skins", None);
    f.priority = 2;
    save_state(
        &sp,
        &ModsState {
            folders: vec![f],
            mods: vec![
                pak_record("root", "001_Root.pak", true, 1),
                InstalledMod {
                    folder_id: Some("f".into()),
                    ..pak_record("child", "001_Child.pak", true, 1)
                },
                InstalledMod {
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("l1", "L1", true, 2)
                },
                InstalledMod {
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("l2", "L2", true, 1)
                },
            ],
        },
    )
    .unwrap();
    reorder_children_op(
        game,
        &sp,
        None,
        &[
            TopLevelItem::Mod { id: "root".into() },
            TopLevelItem::Folder { id: "f".into() },
            TopLevelItem::Mod { id: "l1".into() },
            TopLevelItem::Mod { id: "l2".into() },
        ],
        cfg,
    )
    .unwrap();
    let state = read_state(&sp).unwrap();
    let root = state.mods[0].priority.unwrap();
    let folder_p = state.folders[0].priority;
    assert!(
        root > folder_p,
        "root {} ({}) not above folder {} ({})",
        root,
        state.mods[0].filename,
        folder_p,
        state.folders[0].disk_name
    );
}

#[test]
fn crime_boss_folder_ops_preserve_ue4ss_infrastructure() {
    for name in ["shared", "Keybinds"] {
        for operation in ["rename", "move", "delete"] {
            let cfg = engine_for_game("cb").unwrap();
            let tmp = TempDir::new().unwrap();
            let game = tmp.path().to_str().unwrap();
            let sp = get_state_path(game, cfg);
            let active = mods_dir(game, cfg.primary());
            fs::create_dir_all(active.join(name).join("Nested/Kit")).unwrap();
            fs::write(active.join(name).join("Nested/Kit/content.pak"), b"kit").unwrap();
            let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
            let infrastructure = lua.join(name);
            fs::create_dir_all(infrastructure.join("empty/library")).unwrap();
            fs::write(infrastructure.join("UEHelpers.lua"), b"loader library").unwrap();
            save_state(
                &sp,
                &ModsState {
                    folders: vec![
                        folder("app", name, None),
                        folder("nested", "Nested", Some("app")),
                        folder("parent", "Parent", None),
                    ],
                    mods: vec![InstalledMod {
                        folder_id: Some("nested".into()),
                        ..pak_record("kit", "Kit", true, 1)
                    }],
                },
            )
            .unwrap();
            match operation {
                "rename" => rename_folder_op(game, &sp, "app", "Interface", cfg).unwrap(),
                "move" => move_folder_op(game, &sp, "app", Some("parent".into()), cfg).unwrap(),
                "delete" => delete_folder_op(game, &sp, "app", cfg).unwrap(),
                _ => unreachable!(),
            }
            assert_eq!(
                fs::read(infrastructure.join("UEHelpers.lua")).unwrap(),
                b"loader library"
            );
            assert!(
                infrastructure.join("empty/library").is_dir(),
                "{name} {operation}"
            );
            let kit_path = match operation {
                "rename" => active.join("Interface/Nested/Kit/content.pak"),
                "move" => active
                    .join("Parent")
                    .join(name)
                    .join("Nested/Kit/content.pak"),
                "delete" => active.join("Nested/Kit/content.pak"),
                _ => unreachable!(),
            };
            assert_eq!(fs::read(kit_path).unwrap(), b"kit");
        }
    }
}

#[test]
fn diesel_folder_ops_preserve_same_named_override_mods() {
    for game_id in ["pd2", "pdth"] {
        for operation in ["rename", "move", "delete"] {
            let cfg = engine_for_game(game_id).unwrap();
            let tmp = TempDir::new().unwrap();
            let game = tmp.path().to_str().unwrap();
            let sp = get_state_path(game, cfg);
            let active = mods_dir(game, cfg.primary());
            fs::create_dir_all(active.join("HUD/BltMod")).unwrap();
            fs::write(active.join("HUD/BltMod/mod.txt"), b"{}").unwrap();
            let overrides = mods_dir(game, cfg.target_for(Some("mod_overrides")));
            fs::create_dir_all(overrides.join("HUD/guis")).unwrap();
            fs::create_dir_all(overrides.join("HUD/empty/subdir")).unwrap();
            fs::write(overrides.join("HUD/guis/a.texture"), b"texture").unwrap();
            let off_overrides = disabled_dir(game, cfg.target_for(Some("mod_overrides")));
            fs::create_dir_all(off_overrides.join("HUD/empty/subdir")).unwrap();
            save_state(
                &sp,
                &ModsState {
                    folders: vec![folder("hud", "HUD", None), folder("parent", "Parent", None)],
                    mods: vec![
                        InstalledMod {
                            folder_id: Some("hud".into()),
                            ..pak_record("blt", "BltMod", true, 1)
                        },
                        InstalledMod {
                            location: Some("mod_overrides".into()),
                            ..pak_record("override", "HUD", true, 1)
                        },
                    ],
                },
            )
            .unwrap();
            match operation {
                "rename" => rename_folder_op(game, &sp, "hud", "Interface", cfg).unwrap(),
                "move" => move_folder_op(game, &sp, "hud", Some("parent".into()), cfg).unwrap(),
                "delete" => delete_folder_op(game, &sp, "hud", cfg).unwrap(),
                _ => unreachable!(),
            }
            assert_eq!(
                fs::read(overrides.join("HUD/guis/a.texture")).unwrap(),
                b"texture"
            );
            assert!(
                overrides.join("HUD/empty/subdir").is_dir(),
                "{game_id} {operation}"
            );
            assert!(
                off_overrides.join("HUD/empty/subdir").is_dir(),
                "{game_id} {operation}"
            );
            let blt_path = match operation {
                "rename" => active.join("Interface/BltMod/mod.txt"),
                "move" => active.join("Parent/HUD/BltMod/mod.txt"),
                "delete" => active.join("BltMod/mod.txt"),
                _ => unreachable!(),
            };
            assert_eq!(fs::read(blt_path).unwrap(), b"{}");
        }
    }
}

#[test]
fn folder_compaction_preserves_other_targets_root_mod() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    write_triplet(&active.join("009_Pack"), "001_Child", "");
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    fs::create_dir_all(lua.join("009_Pack/Scripts")).unwrap();
    fs::write(lua.join("009_Pack/Scripts/main.lua"), b"root lua mod").unwrap();
    let mut app = folder("app", "009_Pack", None);
    app.priority = 9;
    save_state(
        &sp,
        &ModsState {
            folders: vec![app],
            mods: vec![
                InstalledMod {
                    folder_id: Some("app".into()),
                    ..pak_record("child", "001_Child.pak", true, 1)
                },
                InstalledMod {
                    location: Some("ue4ss_mods".into()),
                    ..pak_record("lua", "009_Pack", true, 1)
                },
            ],
        },
    )
    .unwrap();
    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();
    assert_eq!(state.folders[0].disk_name, "001_Pack");
    assert_triplet(&active.join("001_Pack"), "001_Child", "", "001_Child");
    assert_eq!(
        fs::read(lua.join("009_Pack/Scripts/main.lua")).unwrap(),
        b"root lua mod"
    );
    assert!(!lua.join("001_Pack").exists());
}

#[test]
fn root_folder_create_and_rename_reject_disabled_in_any_case() {
    for game_id in ["pd2", "pd3", "pdth", "raid", "cb"] {
        for name in ["disabled", "Disabled", "DISABLED", " DisAbLeD "] {
            let cfg = engine_for_game(game_id).unwrap();
            let tmp = TempDir::new().unwrap();
            let game = tmp.path().to_str().unwrap();
            let sp = get_state_path(game, cfg);
            save_state(&sp, &ModsState::default()).unwrap();
            let before = fs::read(&sp).unwrap();
            assert!(
                create_folder_op(game, &sp, name, None, cfg)
                    .unwrap_err()
                    .contains("reserved")
            );
            assert_eq!(fs::read(&sp).unwrap(), before);
            let app = create_folder_op(game, &sp, "Safe", None, cfg).unwrap();
            let before = fs::read(&sp).unwrap();
            assert!(
                rename_folder_op(game, &sp, &app.id, name, cfg)
                    .unwrap_err()
                    .contains("reserved")
            );
            assert_eq!(fs::read(&sp).unwrap(), before);
            assert!(mods_dir(game, cfg.primary()).join(&app.disk_name).is_dir());
        }
    }
}

fn tracked_directory_collision(game_id: &str, operation: &str, nested: bool) {
    let cfg = engine_for_game(game_id).unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let parent_id = nested.then_some("scope");
    let mut app = folder("app", "X", parent_id);
    app.priority = 9;
    let mut folders = vec![app, folder("destination", "Destination", None)];
    if nested {
        folders.push(folder("scope", "Scope", None));
    }
    let rel = get_folder_path(&folders, Some("app")).unwrap();
    let root_mod = InstalledMod {
        id: -1,
        folder_id: parent_id.map(String::from),
        ..pak_record("root", "X", true, 5)
    };
    let root_before = serde_json::to_value(&root_mod).unwrap();
    let primary = mods_dir(game, cfg.primary());
    let disabled = disabled_dir(game, cfg.primary());
    for base in [&primary, &disabled] {
        fs::create_dir_all(base.join(&rel).join("empty/library")).unwrap();
        fs::write(base.join(&rel).join("mod.txt"), b"tracked root").unwrap();
    }
    let target = cfg.target_for(Some(if game_id == "cb" {
        "paks"
    } else {
        "mod_overrides"
    }));
    let filename = if target.is_directory_unit() {
        "Override"
    } else {
        "Legacy.pak"
    };
    let child_path = mods_dir(game, target).join(&rel).join(filename);
    if target.is_directory_unit() {
        fs::create_dir_all(&child_path).unwrap();
        fs::write(child_path.join("asset.texture"), b"legacy").unwrap();
    } else {
        fs::create_dir_all(child_path.parent().unwrap()).unwrap();
        fs::write(&child_path, b"legacy").unwrap();
    }
    save_state(
        &sp,
        &ModsState {
            folders,
            mods: vec![
                root_mod,
                InstalledMod {
                    id: -2,
                    folder_id: Some("app".into()),
                    location: Some(target.tag.into()),
                    ..pak_record("child", filename, true, 1)
                },
            ],
        },
    )
    .unwrap();
    match operation {
        "rename" => rename_folder_op(game, &sp, "app", "Renamed", cfg).unwrap(),
        "move" => move_folder_op(game, &sp, "app", Some("destination".into()), cfg).unwrap(),
        "delete" => delete_folder_op(game, &sp, "app", cfg).unwrap(),
        "reorder" => reorder_children_op(
            game,
            &sp,
            parent_id,
            &[TopLevelItem::Folder { id: "app".into() }],
            cfg,
        )
        .unwrap(),
        "compact" => {
            super::state::reconcile_state(game, &sp, cfg).unwrap();
        }
        _ => unreachable!(),
    }
    for base in [&primary, &disabled] {
        assert!(
            base.join(&rel).join("mod.txt").exists(),
            "{game_id} {operation}: tracked mod moved"
        );
        assert!(
            base.join(&rel).join("empty/library").is_dir(),
            "{game_id} {operation}: tracked mod directory removed"
        );
    }
    let saved = read_state(&sp).unwrap();
    let root = saved.mods.iter().find(|m| m.uid == "root").unwrap();
    assert_eq!(serde_json::to_value(root).unwrap(), root_before);
    let child = saved.mods.iter().find(|m| m.uid == "child").unwrap();
    let child_rel = get_folder_path(&saved.folders, child.folder_id.as_deref());
    let moved = active_mod_path(game, &child.filename, child_rel.as_deref(), target);
    let content = if target.is_directory_unit() {
        moved.join("asset.texture")
    } else {
        moved
    };
    assert_eq!(fs::read(content).unwrap(), b"legacy");
    if matches!(operation, "rename" | "move" | "delete") {
        assert!(!child_path.exists());
    }
    if operation == "compact" {
        assert_eq!(
            saved
                .folders
                .iter()
                .find(|f| f.id == "app")
                .unwrap()
                .priority,
            1
        );
    }
}

#[test]
fn tracked_directory_collision_cb_rename() {
    for nested in [false, true] {
        tracked_directory_collision("cb", "rename", nested);
    }
}

#[test]
fn tracked_directory_collision_cb_move() {
    for nested in [false, true] {
        tracked_directory_collision("cb", "move", nested);
    }
}

#[test]
fn tracked_directory_collision_cb_delete() {
    for nested in [false, true] {
        tracked_directory_collision("cb", "delete", nested);
    }
}

#[test]
fn tracked_directory_collision_cb_compact_and_reorder() {
    for operation in ["compact", "reorder"] {
        tracked_directory_collision("cb", operation, false);
    }
}

#[test]
fn tracked_directory_collision_diesel_primary() {
    for game_id in ["pd2", "pdth"] {
        for operation in ["rename", "move", "delete", "compact", "reorder"] {
            for nested in [false, true] {
                tracked_directory_collision(game_id, operation, nested);
            }
        }
    }
}

#[test]
fn tracked_directory_collision_cb_delete_children() {
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let primary = mods_dir(game, cfg.primary());
    let paks = mods_dir(game, cfg.target_for(Some("paks")));
    for base in [primary.clone(), disabled_dir(game, cfg.primary())] {
        fs::create_dir_all(base.join("X/Child/empty/library")).unwrap();
        fs::write(base.join("X/Child/author.txt"), b"author content").unwrap();
    }
    fs::create_dir_all(paks.join("X/Child")).unwrap();
    fs::write(paks.join("X/Child/Legacy.pak"), b"legacy").unwrap();
    let root = InstalledMod {
        id: -1,
        ..pak_record("root", "X", true, 1)
    };
    let root_before = serde_json::to_value(&root).unwrap();
    let mut state = ModsState {
        folders: vec![],
        mods: vec![root],
    };
    let folder_ids = super::identify::ensure_untracked_folders(
        &mut state,
        &[("X/Child/Legacy.pak".into(), true, Some("paks".into()))],
    );
    state.mods.push(InstalledMod {
        id: -2,
        folder_id: Some(folder_ids["X/Child"].clone()),
        location: Some("paks".into()),
        ..pak_record("legacy", "Legacy.pak", true, 1)
    });
    save_state(&sp, &state).unwrap();
    delete_folder_op(game, &sp, &folder_ids["X"], cfg).unwrap();
    for base in [primary, disabled_dir(game, cfg.primary())] {
        assert!(
            base.join("X/Child/author.txt").exists(),
            "delete moved a child directory inside the tracked mod"
        );
        assert!(base.join("X/Child/empty/library").is_dir());
        assert!(!base.join("Child").exists());
    }
    assert_eq!(fs::read(paks.join("Child/Legacy.pak")).unwrap(), b"legacy");
    assert!(!paks.join("X").exists());
    let saved = read_state(&sp).unwrap();
    assert_eq!(serde_json::to_value(&saved.mods[0]).unwrap(), root_before);
    assert_eq!(saved.folders.len(), 1);
    assert_eq!(saved.folders[0].parent_id, None);
}

#[test]
fn tracked_directory_collision_delete_parent_moves_mod_once() {
    for game_id in ["cb", "pd2", "pdth"] {
        let cfg = engine_for_game(game_id).unwrap();
        let tmp = TempDir::new().unwrap();
        let game = tmp.path().to_str().unwrap();
        let sp = get_state_path(game, cfg);
        let primary = mods_dir(game, cfg.primary());
        let target = cfg.target_for(Some(if game_id == "cb" {
            "paks"
        } else {
            "mod_overrides"
        }));
        let secondary = mods_dir(game, target);
        fs::create_dir_all(primary.join("Parent/X/empty/library")).unwrap();
        fs::write(primary.join("Parent/X/mod.txt"), b"root mod").unwrap();
        let filename = if target.is_directory_unit() {
            "Override"
        } else {
            "Legacy.pak"
        };
        let legacy = secondary.join("Parent/X").join(filename);
        if target.is_directory_unit() {
            fs::create_dir_all(&legacy).unwrap();
        } else {
            fs::create_dir_all(legacy.parent().unwrap()).unwrap();
            fs::write(&legacy, b"legacy").unwrap();
        }
        save_state(
            &sp,
            &ModsState {
                folders: vec![
                    folder("parent", "Parent", None),
                    folder("app", "X", Some("parent")),
                ],
                mods: vec![
                    InstalledMod {
                        id: -1,
                        folder_id: Some("parent".into()),
                        ..pak_record("root", "X", true, 1)
                    },
                    InstalledMod {
                        id: -2,
                        folder_id: Some("app".into()),
                        location: Some(target.tag.into()),
                        ..pak_record("legacy", filename, true, 1)
                    },
                ],
            },
        )
        .unwrap();
        delete_folder_op(game, &sp, "parent", cfg).unwrap();
        assert_eq!(fs::read(primary.join("X/mod.txt")).unwrap(), b"root mod");
        assert!(primary.join("X/empty/library").is_dir());
        assert!(secondary.join("X").join(filename).exists());
        let saved = read_state(&sp).unwrap();
        assert_eq!(saved.mods[0].filename, "X");
        assert_eq!(saved.mods[0].folder_id, None);
        assert_eq!(saved.folders[0].parent_id, None);
    }
}

#[test]
fn folder_move_collision_leaves_no_destination_parents() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let active = mods_dir(game, cfg.primary());
    let lua = mods_dir(game, cfg.target_for(Some("ue4ss_mods")));
    fs::create_dir_all(active.join("Pack/Child")).unwrap();
    fs::create_dir_all(lua.join("Pack/LuaMod")).unwrap();
    fs::create_dir_all(lua.join("Parent/Pack")).unwrap();
    let mut moves = super::moves::Moves::for_game(game, cfg).unwrap();
    let targets = cfg.targets.iter().collect::<Vec<_>>();
    moves.folder(game, &targets, "Pack", "Parent/Pack").unwrap();
    assert!(!active.join("Parent").exists());
    assert!(moves.run().err().unwrap().contains("in the way"));
    assert!(!active.join("Parent").exists());
    assert!(active.join("Pack/Child").is_dir());
    assert!(lua.join("Pack/LuaMod").is_dir());
}

#[test]
fn case_only_folder_rename_rolls_back_when_state_save_fails() {
    let cfg = engine_for_game("raid").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    fs::create_dir_all(active.join("Weapons/ModA")).unwrap();
    fs::write(active.join("Weapons/ModA/mod.txt"), b"{}").unwrap();
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("w", "Weapons", None)],
            mods: vec![InstalledMod {
                folder_id: Some("w".into()),
                ..pak_record("a", "ModA", true, 1)
            }],
        },
    )
    .unwrap();
    let before = fs::read(&sp).unwrap();
    fs::create_dir(super::state::temporary_state_path(&sp)).unwrap();
    assert!(rename_folder_op(game, &sp, "w", "weapons", cfg).is_err());
    assert_eq!(fs::read(&sp).unwrap(), before);
    assert_eq!(
        fs::read(active.join("Weapons/ModA/mod.txt")).unwrap(),
        b"{}"
    );
    let names = fs::read_dir(&active)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    assert!(names.contains(&std::ffi::OsString::from("Weapons")));
    assert!(
        !names
            .iter()
            .any(|name| name.to_string_lossy().starts_with("__modrex_move_"))
    );
}

#[test]
fn unknown_locations_share_primary_priority_and_folder_routing() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    write_triplet(&active, "008_Root", "");
    write_triplet(&active.join("001_Pack"), "009_Child", "");
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("pack", "001_Pack", None)],
            mods: vec![
                InstalledMod {
                    location: Some("unknown".into()),
                    ..pak_record("root", "008_Root.pak", true, 8)
                },
                InstalledMod {
                    folder_id: Some("pack".into()),
                    ..pak_record("child", "009_Child.pak", true, 9)
                },
            ],
        },
    )
    .unwrap();
    move_mod_to_folder_op(game, &sp, "root", Some("pack".into()), 0, cfg).unwrap();
    reorder_mods_in_folder_op(
        game,
        &sp,
        Some("pack"),
        &["child".into(), "root".into()],
        cfg,
    )
    .unwrap();
    let state = read_state(&sp).unwrap();
    assert_eq!(state.mods[0].priority, Some(1));
    assert_eq!(state.mods[1].priority, Some(2));
    assert_triplet(&active.join("001_Pack"), "001_Root", "", "008_Root");
    assert_triplet(&active.join("001_Pack"), "002_Child", "", "009_Child");
    delete_folder_op(game, &sp, "pack", cfg).unwrap();
    assert_triplet(&active, "001_Root", "", "008_Root");
    assert_triplet(&active, "002_Child", "", "009_Child");
}

#[test]
fn primary_folder_relocation_leaves_host_packs_outside_scan_targets() {
    let cfg = engine_for_game("pd2").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let active = mods_dir(game, cfg.primary());
    fs::create_dir_all(active.join("BltMod")).unwrap();
    fs::create_dir_all(active.join("Host/Assets/Set")).unwrap();
    fs::write(active.join("BltMod/mod.txt"), b"{}").unwrap();
    fs::write(active.join("Host/Assets/Set/movie.mp4"), b"video").unwrap();
    save_state(
        &sp,
        &ModsState {
            folders: vec![folder("app", "App", None)],
            mods: vec![
                pak_record("blt", "BltMod", true, 1),
                InstalledMod {
                    location: Some("host:17160:Assets".into()),
                    ..pak_record("pack", "Set", true, 99)
                },
            ],
        },
    )
    .unwrap();
    let before = fs::read(&sp).unwrap();
    move_mod_to_folder_op(game, &sp, "pack", Some("app".into()), 0, cfg).unwrap();
    assert_eq!(fs::read(&sp).unwrap(), before);
    move_mod_to_folder_op(game, &sp, "blt", None, 0, cfg).unwrap();
    let state = read_state(&sp).unwrap();
    assert_eq!(state.mods[0].priority, Some(1));
    assert_eq!(state.mods[1].priority, Some(99));
    assert_eq!(state.mods[1].folder_id, None);
    assert_eq!(
        fs::read(active.join("Host/Assets/Set/movie.mp4")).unwrap(),
        b"video"
    );
}

// ── install_id ────────────────────────────────────────────────────────────────
// A profile names installed mods by install_id, so each operation below must leave it alone
// or hand it to the record that replaces it.

fn install_id_of(sp: &Path, uid: &str) -> String {
    read_state(sp)
        .unwrap()
        .mods
        .into_iter()
        .find(|m| m.uid == uid)
        .unwrap_or_else(|| panic!("{uid} is not in the state file"))
        .install_id
}

fn install_pd3_pak(game: &str, sp: &Path, record: InstalledMod, folder: Option<String>) {
    let cfg = engine_for_game("pd3").unwrap();
    let source = Path::new(game).join(format!("staged-{}.pak", record.uid.replace(':', "_")));
    fs::write(&source, record.uid.as_bytes()).unwrap();
    install_mod_from_path(game, sp, record, &source, folder, cfg, cfg.primary()).unwrap();
}

fn catalog_pak(uid: &str, filename: &str, file_id: i64) -> InstalledMod {
    InstalledMod {
        uid: uid.to_string(),
        name: "Foo".to_string(),
        filename: filename.to_string(),
        enabled: true,
        file_id: Some(file_id),
        ..InstalledMod::from_catalog(
            "modworkshop",
            "7".to_string(),
            IdentityEvidence::InstallProvenance,
        )
    }
}

#[test]
fn a_state_file_without_install_ids_reads_with_the_same_ids_every_time() {
    let tmp = TempDir::new().unwrap();
    let sp = tmp.path().join(".modrex.json");
    fs::write(
        &sp,
        r#"{"folders":[],"mods":[
            {"uid":"11","id":1,"name":"A","version":"","filename":"A.pak","enabled":true,"installedAt":""},
            {"uid":"12","id":2,"name":"B","version":"","filename":"B.pak","enabled":true,"installedAt":""}
        ]}"#,
    )
    .unwrap();

    let first: Vec<String> = read_state(&sp)
        .unwrap()
        .mods
        .into_iter()
        .map(|m| m.install_id)
        .collect();
    let second: Vec<String> = read_state(&sp)
        .unwrap()
        .mods
        .into_iter()
        .map(|m| m.install_id)
        .collect();

    assert_eq!(first, second);
    assert!(first.iter().all(|id| uuid::Uuid::parse_str(id).is_ok()));
    assert_ne!(first[0], first[1]);
}

#[test]
fn two_old_rows_with_one_uid_get_different_install_ids() {
    let tmp = TempDir::new().unwrap();
    let sp = tmp.path().join(".modrex.json");
    fs::write(
        &sp,
        r#"{"mods":[
            {"uid":"Foo.pak","id":1,"name":"A","version":"","filename":"Foo.pak","enabled":true,"installedAt":"","folderId":"left"},
            {"uid":"Foo.pak","id":1,"name":"B","version":"","filename":"Foo.pak","enabled":true,"installedAt":"","folderId":"right"}
        ]}"#,
    )
    .unwrap();

    let mods = read_state(&sp).unwrap().mods;

    assert_ne!(mods[0].install_id, mods[1].install_id);
    let again = read_state(&sp).unwrap().mods;
    assert_eq!(mods[1].install_id, again[1].install_id);
}

#[test]
fn a_saved_install_id_is_read_back_as_written() {
    let tmp = TempDir::new().unwrap();
    let sp = tmp.path().join(".modrex.json");
    let record = catalog_pak("11", "Foo.pak", 11);
    let id = record.install_id.clone();
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![record],
        },
    )
    .unwrap();

    assert_eq!(install_id_of(&sp, "11"), id);
}

#[test]
fn reordering_and_moving_to_a_folder_keep_install_ids() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    install_pd3_pak(game, &sp, catalog_pak("a", "A_P.pak", 1), None);
    install_pd3_pak(game, &sp, catalog_pak("b", "B_P.pak", 2), None);
    let (a, b) = (install_id_of(&sp, "a"), install_id_of(&sp, "b"));

    reorder_mods_in_folder_op(game, &sp, None, &["b".to_string(), "a".to_string()], cfg).unwrap();
    let folder = create_folder_op(game, &sp, "HUD", None, cfg).unwrap();
    move_mod_to_folder_op(game, &sp, "a", Some(folder.id.clone()), 0, cfg).unwrap();

    let state = read_state(&sp).unwrap();
    let moved = state.mods.iter().find(|m| m.uid == "a").unwrap();
    assert_eq!(moved.folder_id.as_deref(), Some(folder.id.as_str()));
    assert_eq!(moved.install_id, a);
    assert_eq!(install_id_of(&sp, "b"), b);
}

#[test]
fn disabling_and_enabling_keep_the_install_id() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    install_pd3_pak(game, &sp, catalog_pak("a", "A_P.pak", 1), None);
    let id = install_id_of(&sp, "a");

    disable_mod_op(game, &sp, "a", cfg, None).unwrap();
    assert_eq!(install_id_of(&sp, "a"), id);
    enable_mod_op(game, &sp, "a", cfg, None).unwrap();
    assert_eq!(install_id_of(&sp, "a"), id);
}

#[test]
fn a_crime_boss_target_move_keeps_the_install_id() {
    let cfg = engine_for_game("cb").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let skeleton = tmp.path().join("src-skeleton");
    write_skeleton_pak(&skeleton, "FooCrimeBoss-WindowsNoEditor.pak", b"pak bytes");
    install_mod_from_path(
        game,
        &sp,
        InstalledMod {
            uid: "a".to_string(),
            name: "Foo".to_string(),
            filename: mod_folder_name("Foo"),
            enabled: true,
            file_id: Some(1),
            ..InstalledMod::default()
        },
        &skeleton,
        None,
        cfg,
        cfg.primary(),
    )
    .unwrap();
    let id = install_id_of(&sp, "a");

    move_crimeboss_mod_target_op(game, &sp, "a", cfg, None).unwrap();
    assert_eq!(install_id_of(&sp, "a"), id);
    move_crimeboss_mod_target_op(game, &sp, "a", cfg, None).unwrap();
    assert_eq!(install_id_of(&sp, "a"), id);
}

#[test]
fn identification_never_changes_the_install_id() {
    let conn = setup_identify_index();
    let unidentified = |name: &str, sha: &str| InstalledMod {
        uid: format!("{name}.pak"),
        id: -1,
        name: name.to_string(),
        filename: format!("{name}.pak"),
        enabled: true,
        sha256: Some(sha.to_string()),
        ..InstalledMod::default()
    };
    let mut mods = vec![
        unidentified("by_hash", "crosspostedsha"),
        unidentified("Alternative RinoHUD Icons", "no-longer-the-current-file"),
    ];
    let before: Vec<String> = mods.iter().map(|m| m.install_id.clone()).collect();

    let changed = super::identify::upgrade_negative_ids_with_index(
        &conn,
        "",
        engine_for_game("pd3").unwrap(),
        &[],
        &mut mods,
    );

    assert!(changed);
    assert_eq!(
        mods[0].identity.as_ref().unwrap().evidence,
        IdentityEvidence::CatalogHash
    );
    assert_eq!(
        mods[1].identity.as_ref().unwrap().evidence,
        IdentityEvidence::CatalogName
    );
    let after: Vec<String> = mods.iter().map(|m| m.install_id.clone()).collect();
    assert_eq!(after, before);
}

#[test]
fn a_catalog_update_continues_the_installation_it_replaces() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let folder = create_folder_op(game, &sp, "HUD", None, cfg).unwrap();
    install_pd3_pak(
        game,
        &sp,
        catalog_pak("11", "Foo_P.pak", 11),
        Some(folder.id.clone()),
    );
    let id = install_id_of(&sp, "11");

    // install_mod's own sequence for a newer file of a mod with one record.
    let saved = read_state(&sp).unwrap();
    let predecessor = catalog_predecessor(&saved.mods, "12", 7).cloned().unwrap();
    remove_replaced_workshop_file(game, &sp, cfg, &saved.mods, "12", 7).unwrap();
    let mut update = catalog_pak("12", "Foo_P.pak", 12);
    update.inherit_install_id(&predecessor);
    install_pd3_pak(game, &sp, update, predecessor.folder_id.clone());

    let mods = read_state(&sp).unwrap().mods;
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].uid, "12");
    assert_eq!(mods[0].install_id, id);
}

#[test]
fn an_archive_reinstall_of_the_same_entry_continues_the_installation() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    install_pd3_pak(
        game,
        &sp,
        InstalledMod {
            archive_member: Some("Variants/Foo_P.pak".to_string()),
            ..catalog_pak("11_Foo_P", "Foo_P.pak", 11)
        },
        None,
    );
    let id = install_id_of(&sp, "11_Foo_P");

    // install_from_zip_entry's own sequence for the same entry in a newer file.
    let saved = read_state(&sp).unwrap();
    let mut update = InstalledMod {
        archive_member: Some("Variants/Foo_P.pak".to_string()),
        ..catalog_pak("12_Foo_P", "Foo_P.pak", 12)
    };
    let stale =
        stale_entries_for_zip_install(&saved.mods, &update.uid, 7, 12, "Foo_P.pak", None, None);
    update.inherit_install_id(zip_entry_predecessor(&stale, &update).unwrap());
    for stale in stale {
        remove_stale_zip_entry(game, &sp, cfg, &saved.mods, stale).unwrap();
    }
    install_pd3_pak(game, &sp, update, None);

    let mods = read_state(&sp).unwrap().mods;
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].uid, "12_Foo_P");
    assert_eq!(mods[0].install_id, id);
}

#[test]
fn two_members_with_one_file_name_keep_their_own_install_ids() {
    let cfg = engine_for_game("pd3").unwrap();
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let sp = get_state_path(game, cfg);
    let left = create_folder_op(game, &sp, "Left", None, cfg).unwrap();
    let right = create_folder_op(game, &sp, "Right", None, cfg).unwrap();
    let member = |uid: &str, path: &str, file_id: i64| InstalledMod {
        archive_member: Some(path.to_string()),
        ..catalog_pak(uid, "Foo_P.pak", file_id)
    };
    install_pd3_pak(
        game,
        &sp,
        member("11:A", "A/Foo_P.pak", 11),
        Some(left.id.clone()),
    );
    install_pd3_pak(
        game,
        &sp,
        member("11:B", "B/Foo_P.pak", 11),
        Some(right.id.clone()),
    );
    let (a, b) = (install_id_of(&sp, "11:A"), install_id_of(&sp, "11:B"));
    assert_ne!(a, b);

    // A newer file's B member, offered both installed members as candidates, continues B.
    let saved = read_state(&sp).unwrap();
    let candidates: Vec<&InstalledMod> = saved.mods.iter().collect();
    let incoming = member("12:B", "B/Foo_P.pak", 12);
    assert_eq!(
        zip_entry_predecessor(&candidates, &incoming)
            .unwrap()
            .install_id,
        b
    );

    // A member installed through the other member's uid replaces that row but is not it.
    install_pd3_pak(
        game,
        &sp,
        member("11:A", "B/Foo_P.pak", 11),
        Some(left.id.clone()),
    );
    let replaced = install_id_of(&sp, "11:A");
    assert_ne!(replaced, a);
    assert_ne!(replaced, b);
}

#[test]
fn a_record_superseded_on_load_hands_its_install_id_to_the_newer_one() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    fs::create_dir_all(active_mod_path(game, "Roguelite", None, cfg.primary())).unwrap();
    let entry = |uid: &str, file_id: i64| InstalledMod {
        filename: "Roguelite".into(),
        ..zip_install_entry(uid, 54961, file_id)
    };
    let oldest = entry("99000", 99000);
    let id = oldest.install_id.clone();
    save_state(
        &sp,
        &ModsState {
            folders: vec![],
            mods: vec![entry("99742", 99742), oldest, entry("102936_Rogue", 102936)],
        },
    )
    .unwrap();

    let state = super::state::reconcile_state(game, &sp, cfg).unwrap();

    assert_eq!(state.mods.len(), 1);
    assert_eq!(state.mods[0].install_id, id);
    assert_eq!(install_id_of(&sp, "102936_Rogue"), id);
}

#[tokio::test]
async fn a_mod_renamed_by_hand_keeps_its_install_id() {
    let tmp = TempDir::new().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let game = tmp.path().to_str().unwrap().to_string();
    let dir = tmp.path().join("mods/Renamed By Hand");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mod.txt"), b"{\"name\":\"m\"}").unwrap();
    let sha = own_sha(&dir.join("mod.txt")).await;
    let tracked = own_tracked("a", "Original Name", &sha);
    let id = tracked.install_id.clone();

    let mut state = ModsState {
        folders: vec![],
        mods: vec![tracked],
    };
    let mods = own_scan(&game, cfg, &mut state).await;

    assert_eq!(own_filename(&mods, "a"), "Renamed By Hand");
    assert_eq!(mods[0].install_id, id);
}

#[test]
fn a_repeated_install_id_is_kept_only_by_the_first_record() {
    let tmp = TempDir::new().unwrap();
    let sp = tmp.path().join(".modrex.json");
    let shared = "6f2a8f0e-0000-4000-8000-000000000001";
    fs::write(
        &sp,
        format!(
            r#"{{"mods":[
            {{"uid":"A.pak","installId":"{shared}","id":1,"name":"A","version":"","filename":"A.pak","enabled":true,"installedAt":""}},
            {{"uid":"B.pak","installId":"{shared}","id":2,"name":"B","version":"","filename":"B.pak","enabled":true,"installedAt":""}}
        ]}}"#
        ),
    )
    .unwrap();

    let mods = read_state(&sp).unwrap().mods;

    assert_eq!(mods[0].install_id, shared);
    assert_ne!(mods[1].install_id, shared);
    assert_eq!(
        read_state(&sp).unwrap().mods[1].install_id,
        mods[1].install_id
    );
}

#[test]
fn a_modworkshop_install_never_continues_another_sources_mod_with_the_same_number() {
    let nexus = InstalledMod {
        uid: "nexus-7".to_string(),
        name: "Other".to_string(),
        filename: "Other.pak".to_string(),
        enabled: true,
        ..InstalledMod::from_catalog(
            "nexus",
            "7".to_string(),
            IdentityEvidence::InstallProvenance,
        )
    };

    assert!(catalog_predecessor(&[nexus], "12", 7).is_none());
}

// ── a failure is reported rather than recorded as done ───────────────────────

fn installed_with(game: &str, game_id: &str, filename: &str) -> PathBuf {
    let sp = get_state_path(game, engine_for_game(game_id).unwrap());
    let mut state = read_state(&sp).unwrap();
    state.mods.push(InstalledMod {
        uid: "1".into(),
        id: 1,
        name: "Stuck Mod".into(),
        filename: filename.into(),
        enabled: true,
        ..InstalledMod::default()
    });
    save_state(&sp, &state).unwrap();
    sp
}

#[test]
fn a_mod_whose_file_cannot_be_removed_stays_installed() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd3").unwrap();
    let sp = installed_with(game, "pd3", "001_Stuck.pak");
    // A directory under the name of the pak is something remove_file refuses on every system.
    fs::create_dir_all(mods_base(game, cfg.primary()).join("001_Stuck.pak")).unwrap();

    uninstall_mod_op(game, &sp, "1", cfg).unwrap_err();

    assert_eq!(read_state(&sp).unwrap().mods.len(), 1);
}

#[test]
fn a_mod_whose_folder_cannot_be_removed_stays_installed() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("pd2").unwrap();
    let sp = installed_with(game, "pd2", "Stuck");
    let mods_dir = mods_base(game, cfg.primary());
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("Stuck"), b"not a folder").unwrap();

    uninstall_mod_op(game, &sp, "1", cfg).unwrap_err();

    assert_eq!(read_state(&sp).unwrap().mods.len(), 1);
}

#[test]
fn a_companion_that_cannot_be_extracted_fails_the_install() {
    let zip = make_zip(&[("TestMod.pak", b"pak"), ("TestMod.ucas", b"ucas")]);
    let tmp = TempDir::new().unwrap();
    let dest = tmp.path().join("TestMod.pak");
    fs::create_dir(dest.with_extension("ucas")).unwrap();

    super::zip::extract_staged_entry_with_sidecars(
        zip.path(),
        &super::zip::staged_entry_for_test(zip.path(), "TestMod.pak"),
        &dest,
        &["ucas", "utoc"],
    )
    .unwrap_err();
}

#[test]
fn a_crimeboss_mod_the_game_was_not_told_about_keeps_its_state() {
    let game_tmp = TempDir::new().unwrap();
    let game = game_tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = installed_with(game, "cb", "Stuck");
    let pak_dir = game_tmp
        .path()
        .join("CrimeBoss/Mods/Stuck/Content/Paks/WindowsNoEditor");
    fs::create_dir_all(&pak_dir).unwrap();
    fs::write(pak_dir.join("StuckCrimeBoss-WindowsNoEditor.pak"), b"pak").unwrap();
    let profile = TempDir::new().unwrap();
    let settings = profile
        .path()
        .join("Saved Games/CrimeBoss/Steam/Saved/ModSettings");
    fs::create_dir_all(&settings).unwrap();
    fs::write(settings.join("stuck.json"), b"not json").unwrap();
    crimeboss_settings::USER_PROFILE.set(Some(profile.path().to_path_buf()));

    disable_mod_op(game, &sp, "1", cfg, Some("steam")).unwrap_err();

    assert!(read_state(&sp).unwrap().mods[0].enabled);
    assert!(pak_dir.exists(), "the mod must stay in the active folder");
}

// ── a failed extraction leaves nothing in the temp folder ────────────────────

/// Whether a staging folder in the temp folder holds this path. Each test makes its path unique,
/// because the tests share that folder.
fn is_staged(path: &str) -> bool {
    fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .any(|staging| staging.path().join(path).exists())
}

#[test]
fn a_mod_folder_that_fails_to_extract_leaves_no_staging_folder() {
    let name = format!("Broken-{}", Uuid::new_v4());
    // The second entry needs a folder where the first one put a file.
    let zip = make_zip(&[
        (&format!("{name}/mod.txt"), br#"{"name":"Broken"}"#),
        (&format!("{name}/data"), b"a file"),
        (&format!("{name}/data/inner.lua"), b"--"),
    ]);
    let archive = zip.path().to_path_buf();

    let result = resolve_archive_download(
        archive.clone(),
        engine_for_game("pd2").unwrap(),
        &StagingRegistry::new(),
    );

    assert_matches!(result, Err(ResolveError::Failure(_)));
    assert!(!is_staged(&name));
    assert!(archive.exists(), "the download is the caller's to remove");
}

#[test]
fn a_skeleton_with_a_damaged_companion_leaves_no_staging_folder() {
    let name = format!("Broken-{}", Uuid::new_v4());
    let pak = format!("{name}.pak");
    let zip = NamedTempFile::new().unwrap();
    let mut writer = ::zip::ZipWriter::new(File::create(zip.path()).unwrap());
    let stored = ::zip::write::SimpleFileOptions::default()
        .compression_method(::zip::CompressionMethod::Stored);
    for (entry, data) in [(&pak, "pak bytes"), (&format!("{name}.ucas"), "companion")] {
        writer.start_file(entry, stored).unwrap();
        writer.write_all(data.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    // The entry's checksum stops matching its bytes.
    let mut bytes = fs::read(zip.path()).unwrap();
    let at = bytes.windows(9).position(|w| w == b"companion").unwrap();
    bytes[at] = b'X';
    fs::write(zip.path(), bytes).unwrap();

    super::zip::extract_entry_into_crimeboss_skeleton_at(
        zip.path(),
        &super::zip::staged_entry_for_test(zip.path(), &pak),
        &["ucas"],
    )
    .unwrap_err();

    assert!(!is_staged(&format!("Content/Paks/WindowsNoEditor/{pak}")));
}

// ── uninstall only forgets a mod once its files are gone ─────────────────────

#[test]
fn uninstalling_again_still_reports_a_companion_that_stays() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = installed_with(game, "cb", "001_Stuck.pak");
    let mut state = read_state(&sp).unwrap();
    state.mods[0].location = Some("paks".into());
    // Switched off inside the game, which leaves the files in the active folder.
    state.mods[0].enabled = false;
    save_state(&sp, &state).unwrap();
    let dir = mods_base(game, cfg.target_for(Some("paks")));
    fs::create_dir_all(dir.join("001_Stuck.ucas")).unwrap();
    fs::write(dir.join("001_Stuck.pak"), b"pak").unwrap();

    for _ in 0..2 {
        uninstall_mod_op(game, &sp, "1", cfg).unwrap_err();
        assert_eq!(read_state(&sp).unwrap().mods.len(), 1);
    }

    fs::remove_dir(dir.join("001_Stuck.ucas")).unwrap();
    uninstall_mod_op(game, &sp, "1", cfg).unwrap();
    assert!(read_state(&sp).unwrap().mods.is_empty());
}

#[test]
fn a_mod_switched_off_inside_crimeboss_is_removed_from_the_active_folder() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = installed_with(game, "cb", "Switched");
    let mut state = read_state(&sp).unwrap();
    state.mods[0].enabled = false;
    save_state(&sp, &state).unwrap();
    let mod_dir = mods_base(game, cfg.primary()).join("Switched");
    fs::create_dir_all(&mod_dir).unwrap();

    uninstall_mod_op(game, &sp, "1", cfg).unwrap();

    assert!(!mod_dir.exists());
    assert!(read_state(&sp).unwrap().mods.is_empty());
}

/// Writes a Crime Boss settings file for the mod id and points this thread at its profile.
fn crimeboss_profile(id: &str, content: &str) -> (TempDir, PathBuf) {
    let profile = TempDir::new().unwrap();
    let dir = profile
        .path()
        .join("Saved Games/CrimeBoss/Steam/Saved/ModSettings");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{id}.json"));
    fs::write(&file, content).unwrap();
    crimeboss_settings::USER_PROFILE.set(Some(profile.path().to_path_buf()));
    (profile, file)
}

#[test]
fn a_legacy_crimeboss_pak_is_switched_on_again_in_the_game() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let pak = "001_FooCrimeBoss-WindowsNoEditor.pak";
    let sp = installed_with(game, "cb", pak);
    let mut state = read_state(&sp).unwrap();
    state.mods[0].location = Some("paks".into());
    save_state(&sp, &state).unwrap();
    let dir = mods_base(game, cfg.target_for(Some("paks")));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(pak), b"pak").unwrap();
    let (_profile, settings) = crimeboss_profile("foo", r#"[{"name":"enabled","value":"true"}]"#);

    disable_mod_op(game, &sp, "1", cfg, Some("steam")).unwrap();
    assert_eq!(read_enabled_from_file(&settings), Some(false));
    enable_mod_op(game, &sp, "1", cfg, Some("steam")).unwrap();
    assert_eq!(read_enabled_from_file(&settings), Some(true));
}

#[test]
fn a_failed_crimeboss_toggle_puts_the_settings_file_back_as_it_was() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = installed_with(game, "cb", "Foo");
    let mod_dir = mods_base(game, cfg.primary()).join("Foo");
    let pak_dir = mod_dir.join("Content/Paks/WindowsNoEditor");
    fs::create_dir_all(&pak_dir).unwrap();
    fs::write(pak_dir.join("FooCrimeBoss-WindowsNoEditor.pak"), b"pak").unwrap();
    // A folder where the save writes its temporary file makes it fail on every platform.
    let mut in_the_way = sp.clone().into_os_string();
    in_the_way.push(".tmp");
    fs::create_dir_all(in_the_way).unwrap();
    let before = r#"[{"name":"volume","value":"0.8"}]"#;
    let (_profile, settings) = crimeboss_profile("foo", before);

    disable_mod_op(game, &sp, "1", cfg, Some("steam")).unwrap_err();

    assert_eq!(fs::read_to_string(&settings).unwrap(), before);
}

#[test]
fn a_crimeboss_move_that_cannot_switch_the_mod_off_leaves_one_copy() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let pak = "001_FooCrimeBoss-WindowsNoEditor.pak";
    let sp = installed_with(game, "cb", pak);
    let mut state = read_state(&sp).unwrap();
    state.mods[0].location = Some("paks".into());
    state.mods[0].enabled = false;
    save_state(&sp, &state).unwrap();
    let old = disabled_mod_path(game, pak, None, cfg.target_for(Some("paks")));
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, b"pak").unwrap();
    let (_profile, _settings) = crimeboss_profile("foo", "not json");

    move_crimeboss_mod_target_op(game, &sp, "1", cfg, Some("steam")).unwrap_err();

    assert!(!old.exists(), "the game would load both copies");
    let state = read_state(&sp).unwrap();
    assert_eq!(state.mods[0].location, None);
    assert!(state.mods[0].enabled, "the record says what the game loads");
    let moved = mods_base(game, cfg.primary()).join(&state.mods[0].filename);
    assert!(moved.join("Content/Paks/WindowsNoEditor").exists());
}

/// Installs a Crime Boss mod, switches it off, installs another of the same name into the folder
/// and removes the files of the first, whose record then points at nothing.
fn assert_uninstall_spares_the_second(second_folder: Option<ModFolder>) {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    let folder_id = second_folder.as_ref().map(|f| f.id.clone());
    let folder_name = second_folder.as_ref().map(|f| f.disk_name.clone());
    let source = tmp.path().join("source");
    let install = |uid: &str, folder_id: Option<&str>| {
        write_skeleton_pak(&source, "FooCrimeBoss-WindowsNoEditor.pak", uid.as_bytes());
        let m = InstalledMod {
            uid: uid.into(),
            name: "Foo".into(),
            filename: "Foo".into(),
            ..InstalledMod::default()
        };
        let folder_id = folder_id.map(str::to_string);
        install_mod_from_path(game, &sp, m, &source, folder_id, cfg, cfg.primary()).unwrap();
    };
    install("first", None);
    disable_mod_op(game, &sp, "first", cfg, None).unwrap();
    let mut state = read_state(&sp).unwrap();
    state.folders.extend(second_folder);
    save_state(&sp, &state).unwrap();
    install("second", folder_id.as_deref());
    fs::remove_dir_all(disabled_mod_path(game, "Foo", None, cfg.primary())).unwrap();

    uninstall_mod_op(game, &sp, "first", cfg).unwrap();

    let mods = read_state(&sp).unwrap().mods;
    assert_eq!(mods.iter().map(|m| &m.uid).collect::<Vec<_>>(), ["second"]);
    let pak = active_mod_path(game, "Foo", folder_name.as_deref(), cfg.primary())
        .join("Content/Paks/WindowsNoEditor/FooCrimeBoss-WindowsNoEditor.pak");
    assert_eq!(fs::read(pak).unwrap(), b"second");
}

#[test]
fn uninstalling_a_mod_without_files_spares_another_of_the_same_name() {
    assert_uninstall_spares_the_second(None);
}

/// A scan can list the folder itself as a mod, which must not protect the mods inside it.
#[test]
fn uninstalling_a_crimeboss_mod_off_in_the_game_removes_it_from_a_folder() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    let folder = create_folder_op(game, &sp, "Set", None, cfg).unwrap();
    let path = active_mod_path(game, "Foo", Some(&folder.disk_name), cfg.primary());
    write_skeleton_pak(&path, "FooCrimeBoss-WindowsNoEditor.pak", b"foo");
    let mut state = read_state(&sp).unwrap();
    state.mods = vec![
        InstalledMod {
            uid: "foo".into(),
            filename: "Foo".into(),
            folder_id: Some(folder.id),
            ..InstalledMod::default()
        },
        InstalledMod {
            uid: "set".into(),
            filename: folder.disk_name,
            enabled: true,
            ..InstalledMod::default()
        },
    ];
    save_state(&sp, &state).unwrap();

    uninstall_mod_op(game, &sp, "foo", cfg).unwrap();

    assert!(!path.exists());
}

/// Converting reads the disabled folder for a mod that is off, which can hold the files of
/// another mod with the same name.
#[test]
fn converting_a_crimeboss_mod_refuses_when_both_folders_have_its_name() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    let install = |uid: &str| {
        let source = tmp.path().join(uid);
        write_skeleton_pak(&source, "FooCrimeBoss-WindowsNoEditor.pak", uid.as_bytes());
        let m = InstalledMod {
            uid: uid.into(),
            name: "Foo".into(),
            filename: "Foo".into(),
            ..InstalledMod::default()
        };
        install_mod_from_path(game, &sp, m, &source, None, cfg, cfg.primary()).unwrap();
    };
    install("one");
    disable_mod_op(game, &sp, "one", cfg, None).unwrap();
    install("two");
    let mut state = read_state(&sp).unwrap();
    for m in &mut state.mods {
        m.enabled = false;
    }
    save_state(&sp, &state).unwrap();

    let err = move_crimeboss_mod_target_op(game, &sp, "two", cfg, None).unwrap_err();
    assert!(err.contains("will not guess"), "{err}");
    uninstall_mod_op(game, &sp, "one", cfg).unwrap();

    let two = active_mod_path(game, "Foo", None, cfg.primary())
        .join("Content/Paks/WindowsNoEditor/FooCrimeBoss-WindowsNoEditor.pak");
    assert_eq!(fs::read(two).unwrap(), b"two");
}

/// UE4SS keeps a disabled mod in the active folder. A Crime Boss mod of the same name sits in
/// another folder, so it is no reason to leave the files.
#[test]
fn uninstalling_a_disabled_ue4ss_mod_removes_its_files() {
    for game_id in ["pd3", "cb"] {
        let tmp = TempDir::new().unwrap();
        let game = tmp.path().to_str().unwrap();
        let cfg = engine_for_game(game_id).unwrap();
        let sp = get_state_path(game, cfg);
        let lua = cfg.target_for(Some("ue4ss_mods"));
        let source = tmp.path().join("source");
        fs::create_dir_all(source.join("Scripts")).unwrap();
        fs::write(source.join("Scripts/main.lua"), b"lua").unwrap();
        let m = InstalledMod {
            uid: "lua".into(),
            name: "Foo".into(),
            filename: "Foo".into(),
            ..InstalledMod::default()
        };
        install_mod_from_path(game, &sp, m, &source, None, cfg, lua).unwrap();
        disable_mod_op(game, &sp, "lua", cfg, None).unwrap();
        let mut state = read_state(&sp).unwrap();
        state.mods.push(InstalledMod {
            uid: "other".into(),
            filename: "Foo".into(),
            enabled: true,
            ..InstalledMod::default()
        });
        save_state(&sp, &state).unwrap();
        let path = active_mod_path(game, "Foo", None, lua);
        assert!(path.exists(), "{game_id}: a disabled mod stays in place");

        uninstall_mod_op(game, &sp, "lua", cfg).unwrap();

        assert!(!path.exists(), "{game_id}");
    }
}

/// Moving a mod that is off in the game updates its record and leaves its files behind, so two
/// records can end up naming each other's files.
#[test]
fn uninstalling_spares_a_mod_whose_record_was_swapped_with_this_one() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().to_str().unwrap();
    let cfg = engine_for_game("cb").unwrap();
    let sp = get_state_path(game, cfg);
    let x = create_folder_op(game, &sp, "X", None, cfg).unwrap();
    let y = create_folder_op(game, &sp, "Y", None, cfg).unwrap();
    for (uid, folder) in [("east", &x), ("west", &y)] {
        let source = tmp.path().join(uid);
        write_skeleton_pak(&source, "FooCrimeBoss-WindowsNoEditor.pak", uid.as_bytes());
        let m = InstalledMod {
            uid: uid.into(),
            name: "Foo".into(),
            filename: "Foo".into(),
            ..InstalledMod::default()
        };
        let folder_id = Some(folder.id.clone());
        install_mod_from_path(game, &sp, m, &source, folder_id, cfg, cfg.primary()).unwrap();
    }
    let mut state = read_state(&sp).unwrap();
    for m in &mut state.mods {
        m.enabled = false;
    }
    save_state(&sp, &state).unwrap();
    move_mod_to_folder_op(game, &sp, "east", Some(y.id.clone()), 0, cfg).unwrap();
    move_mod_to_folder_op(game, &sp, "west", Some(x.id.clone()), 0, cfg).unwrap();

    uninstall_mod_op(game, &sp, "east", cfg).unwrap();

    let west = active_mod_path(game, "Foo", Some(&y.disk_name), cfg.primary())
        .join("Content/Paks/WindowsNoEditor/FooCrimeBoss-WindowsNoEditor.pak");
    assert_eq!(fs::read(west).unwrap(), b"west");
}

#[test]
fn uninstalling_a_mod_without_files_spares_a_folder_of_the_same_name() {
    assert_uninstall_spares_the_second(Some(ModFolder {
        id: "folder".into(),
        disk_name: "Foo".into(),
        display_name: "Foo".into(),
        priority: 1,
        parent_id: None,
    }));
}
