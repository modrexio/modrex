use super::decisions::*;
use super::engine::{ModEngineConfig, ScanTarget, engine_for_game};
use super::staged::NameSource;
use super::types::InstalledMod;
use crate::commands::domain::{NexusFileCheck, NexusFileUpdate};
use std::path::PathBuf;

fn target<'a>(cfg: &'a ModEngineConfig, tag: &str) -> &'a ScanTarget {
    cfg.target_for(Some(tag))
}

fn staged_dir() -> PathBuf {
    PathBuf::from("/tmp/modrex-mod-abc/CoolMod")
}

fn raid_engine() -> &'static ModEngineConfig {
    engine_for_game("raid").unwrap()
}

fn pd3_engine() -> &'static ModEngineConfig {
    engine_for_game("pd3").unwrap()
}

fn pd2_engine() -> &'static ModEngineConfig {
    engine_for_game("pd2").unwrap()
}

fn pdth_engine() -> &'static ModEngineConfig {
    engine_for_game("pdth").unwrap()
}

fn cb_engine() -> &'static ModEngineConfig {
    engine_for_game("cb").unwrap()
}

#[test]
fn only_crime_boss_resyncs_enabled_flags() {
    assert!(resyncs_enabled_flags(cb_engine()));
    for cfg in [pd3_engine(), pd2_engine(), pdth_engine(), raid_engine()] {
        assert!(!resyncs_enabled_flags(cfg), "{} must not", cfg.game_id);
    }
}

#[test]
fn filename_from_mod_name_covers_every_game_and_unit() {
    let tmp = staged_dir();

    // File units name the mod after itself, whatever the game.
    assert_eq!(
        install_filename_from_mod_name(
            pd3_engine(),
            target(pd3_engine(), "paks"),
            "CoolMod",
            &tmp,
            NameSource::FromModDisplayName
        ),
        "CoolMod.pak"
    );
    assert_eq!(
        install_filename_from_mod_name(
            cb_engine(),
            target(cb_engine(), "paks"),
            "CoolMod",
            &tmp,
            NameSource::FromModDisplayName
        ),
        "CoolMod.pak"
    );

    // Crime Boss directory units are named after the mod, not the staged directory.
    for tag in ["mods", "ue4ss_mods"] {
        assert_eq!(
            install_filename_from_mod_name(
                cb_engine(),
                target(cb_engine(), tag),
                "CoolMod",
                &tmp,
                NameSource::FromModDisplayName
            ),
            "CoolMod",
            "cb {tag}"
        );
    }

    // Every other directory game takes the staged directory's own name.
    for (cfg, tag) in [
        (pd2_engine(), "mods"),
        (pd2_engine(), "mod_overrides"),
        (pdth_engine(), "mods"),
        (pdth_engine(), "mod_overrides"),
        (raid_engine(), "mods"),
        (pd3_engine(), "ue4ss_mods"),
    ] {
        assert_eq!(
            install_filename_from_mod_name(
                cfg,
                target(cfg, tag),
                "CoolMod",
                &tmp,
                NameSource::FromModDisplayName
            ),
            "CoolMod",
            "{} {tag}",
            cfg.game_id
        );
    }
}

/// The directory fallback reads the staged path, so a staged name that differs from the mod
/// name wins for every game except Crime Boss.
#[test]
fn directory_fallback_prefers_the_staged_directory_name() {
    let tmp = PathBuf::from("/tmp/modrex-mod-abc/OnDiskName");
    assert_eq!(
        install_filename_from_mod_name(
            raid_engine(),
            target(raid_engine(), "mods"),
            "CoolMod",
            &tmp,
            NameSource::FromModDisplayName
        ),
        "OnDiskName"
    );
    assert_eq!(
        install_filename_from_mod_name(
            cb_engine(),
            target(cb_engine(), "mods"),
            "CoolMod",
            &tmp,
            NameSource::FromModDisplayName
        ),
        "CoolMod"
    );
}

#[test]
fn source_file_filename_separates_extras_from_the_main_download() {
    let tmp = staged_dir();
    let paks = target(pd3_engine(), "paks");
    assert_eq!(
        install_filename_for_source_file(
            pd3_engine(),
            paks,
            "CoolMod",
            42,
            "main",
            &tmp,
            NameSource::FromModDisplayName
        ),
        "CoolMod.pak"
    );
    assert_eq!(
        install_filename_for_source_file(
            pd3_engine(),
            paks,
            "CoolMod",
            42,
            "optional",
            &tmp,
            NameSource::FromModDisplayName
        ),
        "CoolMod_42.pak"
    );

    // The file id only reaches file units; directory units ignore it entirely.
    assert_eq!(
        install_filename_for_source_file(
            raid_engine(),
            target(raid_engine(), "mods"),
            "CoolMod",
            42,
            "optional",
            &tmp,
            NameSource::FromModDisplayName
        ),
        "CoolMod"
    );
    assert_eq!(
        install_filename_for_source_file(
            cb_engine(),
            target(cb_engine(), "mods"),
            "CoolMod",
            42,
            "optional",
            &tmp,
            NameSource::FromModDisplayName
        ),
        "CoolMod"
    );
}

/// The only difference from install_filename_from_mod_name: the directory fallback is the
/// recovered stem rather than the staged directory's name.
#[test]
fn dropped_filename_uses_the_recovered_stem_for_directories() {
    assert_eq!(
        install_filename_for_dropped(pd3_engine(), target(pd3_engine(), "paks"), "CoolMod"),
        "CoolMod.pak"
    );
    assert_eq!(
        install_filename_for_dropped(raid_engine(), target(raid_engine(), "mods"), "CoolMod"),
        "CoolMod"
    );
    assert_eq!(
        install_filename_for_dropped(cb_engine(), target(cb_engine(), "mods"), "CoolMod"),
        "CoolMod"
    );
    assert_eq!(
        install_filename_for_dropped(cb_engine(), target(cb_engine(), "paks"), "CoolMod"),
        "CoolMod.pak"
    );
}

#[test]
fn zip_entry_filename_keeps_the_entry_name_off_crime_boss() {
    for cfg in [pd3_engine(), pd2_engine(), pdth_engine(), raid_engine()] {
        assert_eq!(
            install_filename_for_zip_entry(cfg, "CoolMod", "Inner Entry.pak"),
            "Inner Entry.pak",
            "{}",
            cfg.game_id
        );
    }
    assert_eq!(
        install_filename_for_zip_entry(cb_engine(), "CoolMod", "Inner Entry.pak"),
        "CoolMod"
    );
}

#[test]
fn cb_dir_entry_needs_both_crime_boss_and_a_dir_entry_kind() {
    assert!(is_cb_dir_entry(cb_engine(), Some("dir")));
    assert!(!is_cb_dir_entry(cb_engine(), Some("pak")));
    assert!(!is_cb_dir_entry(cb_engine(), None));
    assert!(!is_cb_dir_entry(pd3_engine(), Some("dir")));
    assert!(!is_cb_dir_entry(raid_engine(), Some("dir")));
}

#[test]
fn entry_staging_wraps_only_crime_boss_pak_entries() {
    assert_eq!(
        entry_staging(cb_engine(), target(cb_engine(), "paks"), false),
        EntryStaging::CrimeBossSkeleton
    );

    // A Crime Boss entry classified as a directory is staged like every other directory.
    assert_eq!(
        entry_staging(cb_engine(), target(cb_engine(), "paks"), true),
        EntryStaging::DirectoryUnderNewParent
    );
    assert_eq!(
        entry_staging(cb_engine(), target(cb_engine(), "ue4ss_mods"), true),
        EntryStaging::DirectoryUnderNewParent
    );

    assert_eq!(
        entry_staging(pd3_engine(), target(pd3_engine(), "paks"), false),
        EntryStaging::SingleTempFile
    );
    for (cfg, tag) in [
        (pd3_engine(), "ue4ss_mods"),
        (pd2_engine(), "mods"),
        (pdth_engine(), "mods"),
        (raid_engine(), "mods"),
    ] {
        assert_eq!(
            entry_staging(cfg, target(cfg, tag), false),
            EntryStaging::DirectoryUnderNewParent,
            "{} {tag}",
            cfg.game_id
        );
    }
}

/// Crime Boss pak entries are already on disk once staging built the skeleton, so the
/// extraction step is skipped for them and only for them.
#[test]
fn entry_extraction_skips_only_the_already_staged_crime_boss_entry() {
    assert_eq!(
        entry_extraction(cb_engine(), target(cb_engine(), "paks"), false),
        EntryExtraction::AlreadyStaged
    );
    assert_eq!(
        entry_extraction(cb_engine(), target(cb_engine(), "mods"), false),
        EntryExtraction::AlreadyStaged
    );
    assert_eq!(
        entry_extraction(cb_engine(), target(cb_engine(), "paks"), true),
        EntryExtraction::DirEntry
    );

    assert_eq!(
        entry_extraction(pd3_engine(), target(pd3_engine(), "paks"), false),
        EntryExtraction::EntryWithSidecars
    );
    for (cfg, tag) in [
        (pd3_engine(), "ue4ss_mods"),
        (pd2_engine(), "mods"),
        (pdth_engine(), "mod_overrides"),
        (raid_engine(), "mods"),
    ] {
        assert_eq!(
            entry_extraction(cfg, target(cfg, tag), false),
            EntryExtraction::DirEntry,
            "{} {tag}",
            cfg.game_id
        );
    }
}

/// Every decision that reads the game id, gathered so the Crime Boss difference is visible
/// in one place. A file unit behaves identically on both, which is why only the directory
/// rows differ.
#[test]
fn crime_boss_differs_from_other_games_only_where_production_differs() {
    // The staged directory is deliberately not named after the mod: the two branches produce
    // the same string when it is, so only a differing name exposes the divergence.
    let tmp = PathBuf::from("/tmp/modrex-mod-abc/OnDiskName");
    let cb_dir = target(cb_engine(), "mods");
    let raid_dir = target(raid_engine(), "mods");
    let cb_file = target(cb_engine(), "paks");
    let pd3_file = target(pd3_engine(), "paks");

    assert_ne!(
        install_filename_from_mod_name(
            cb_engine(),
            cb_dir,
            "CoolMod",
            &tmp,
            NameSource::FromModDisplayName
        ),
        install_filename_from_mod_name(
            raid_engine(),
            raid_dir,
            "CoolMod",
            &tmp,
            NameSource::FromModDisplayName
        )
    );
    assert_ne!(
        entry_staging(cb_engine(), cb_file, false),
        entry_staging(pd3_engine(), pd3_file, false)
    );
    assert_ne!(
        entry_extraction(cb_engine(), cb_file, false),
        entry_extraction(pd3_engine(), pd3_file, false)
    );

    // File units agree across games for naming.
    assert_eq!(
        install_filename_from_mod_name(
            cb_engine(),
            cb_file,
            "CoolMod",
            &tmp,
            NameSource::FromModDisplayName
        ),
        install_filename_from_mod_name(
            pd3_engine(),
            pd3_file,
            "CoolMod",
            &tmp,
            NameSource::FromModDisplayName
        )
    );
}

/// Names reach the filename decisions already sanitized by naming, which the extraction
/// left in place.
#[test]
fn filename_decisions_sanitize_through_naming() {
    let tmp = staged_dir();
    assert_eq!(
        install_filename_from_mod_name(
            pd3_engine(),
            target(pd3_engine(), "paks"),
            "Cool Mod",
            &tmp,
            NameSource::FromModDisplayName
        ),
        "Cool_Mod.pak"
    );
    assert_eq!(
        install_filename_for_dropped(cb_engine(), target(cb_engine(), "mods"), "Cool Mod"),
        "Cool_Mod"
    );
}

#[test]
fn dropped_archive_entries_claim_no_catalog_link() {
    let local = archive_provenance(-3357105, -3357105, "Biglobby-3-1.0.1");
    assert!(local.remote_id.is_none());
    assert_eq!(local.file_id, Some(-3357105));
    assert!(local.identity.is_none());
    assert_eq!(local.id, super::naming::hash_filename("Biglobby-3-1.0.1"));
    assert_eq!(local.update_status, super::types::UpdateStatus::Unknown);

    let entry = archive_entry_identity(
        pd2_engine().primary(),
        -3357105,
        -3357105,
        "mods/Biglobby-3-1.0.1",
        "Biglobby-3-1.0",
        "Biglobby-3-1.0.1",
    );
    assert_eq!(entry.uid, "-3357105_Biglobby-3-1.0");
    assert!(entry.remote_id.is_none());

    let catalog = archive_provenance(25629, 61234, "VanillaHUD Plus");
    assert_eq!(catalog.source, "modworkshop");
    assert_eq!(catalog.remote_id.as_deref(), Some("25629"));
    assert_eq!(catalog.file_id, Some(61234));
}

#[test]
fn dropped_archive_entries_are_named_after_themselves() {
    let pd2 = pd2_engine();
    assert_eq!(
        local_entry_name(
            pd2,
            pd2.primary(),
            false,
            "Biglobby-3-1.0",
            "Biglobby-3-1.0.1"
        ),
        "Biglobby-3-1.0.1"
    );
    let pd3 = pd3_engine();
    assert_eq!(
        local_entry_name(pd3, pd3.primary(), false, "CoolSkin_P", "CoolSkin_P.pak"),
        "CoolSkin_P"
    );
}

fn nexus_file(uid: &str, file_id: i64) -> InstalledMod {
    InstalledMod {
        uid: uid.to_string(),
        source: "nexus".to_string(),
        remote_id: Some("27".to_string()),
        file_id: Some(file_id),
        ..InstalledMod::default()
    }
}

fn replaced(old: u32, new: i64) -> NexusFileCheck {
    NexusFileCheck {
        file_id: old,
        update: NexusFileUpdate::Replaced {
            file_id: new,
            version: "2".to_string(),
        },
    }
}

#[test]
fn a_nexus_update_installs_over_the_file_it_replaces() {
    let main = nexus_file("nexus:27:10", 10);
    let optional = nexus_file("nexus:27:20", 20);
    let mods = [main.clone(), optional];
    let target = |file_id, checks: &[NexusFileCheck]| {
        nexus_install_target(
            &mods,
            &format!("nexus:27:{file_id}"),
            27,
            file_id,
            None,
            checks,
        )
        .map(|m| m.uid.clone())
    };
    assert_eq!(target(11, &[replaced(10, 11)]), Some(main.uid.clone()));
    // Nexus gave no answer, or the new file replaces nothing installed.
    assert_eq!(target(11, &[]), None);
    assert_eq!(target(30, &[replaced(10, 11)]), None);
    // The same file again, now under the uid of the file it replaced.
    let mods = [InstalledMod {
        file_id: Some(11),
        ..main
    }];
    let again = nexus_install_target(&mods, "nexus:27:11", 27, 11, None, &[]);
    assert_eq!(again.map(|m| m.uid.as_str()), Some("nexus:27:10"));
}

#[test]
fn a_nexus_update_with_more_than_one_candidate_installs_beside_them() {
    let mods = [
        nexus_file("nexus:27:10", 10),
        nexus_file("nexus:27:10:b", 10),
    ];
    let target = nexus_install_target(&mods, "nexus:27:11", 27, 11, None, &[replaced(10, 11)]);
    assert!(target.is_none());
    // A record of another mod or location is never the one it replaces.
    let other = [InstalledMod {
        location: Some("ue4ss_mods".to_string()),
        ..nexus_file("nexus:27:10", 10)
    }];
    assert!(
        nexus_install_target(&other, "nexus:27:11", 27, 11, None, &[replaced(10, 11)]).is_none()
    );
}

#[test]
fn a_nexus_update_finds_a_record_migrated_from_its_uid() {
    // Migrated from a nexus uid, and renamed since, so only file_remote_id names its file.
    let legacy = InstalledMod {
        uid: "pak-name".to_string(),
        file_id: None,
        file_remote_id: Some("10".to_string()),
        ..nexus_file("", 0)
    };
    let mods = [legacy];
    let target = nexus_install_target(&mods, "nexus:27:11", 27, 11, None, &[replaced(10, 11)]);
    assert_eq!(target.map(|m| m.uid.as_str()), Some("pak-name"));
}
