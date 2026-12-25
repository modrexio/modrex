use super::*;
use std::collections::HashMap;
use std::io::Write;
use tempfile::NamedTempFile;

#[test]
fn writing_identical_settings_preserves_file_bytes_and_modified_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let settings: Settings = serde_json::from_value(serde_json::json!({
        "games": {
            "pd3": {
                "loaders": {
                    "pdml": { "remoteId": "59255" },
                    "ue4ss": { "remoteId": "61708" }
                }
            },
            "pd2": {}
        }
    }))
    .unwrap();
    let before = serde_json::to_vec_pretty(&settings).unwrap();
    std::fs::write(&path, &before).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
        .unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();

    let settings = serde_json::from_slice(&before).unwrap();
    write_settings(&path, &settings).unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified
    );
}

#[test]
fn writing_changed_settings_replaces_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    write_settings(&path, &Settings::default()).unwrap();
    let changed = Settings {
        analytics_consent_asked: true,
        ..Settings::default()
    };

    write_settings(&path, &changed).unwrap();

    assert_eq!(
        std::fs::read(&path).unwrap(),
        serde_json::to_vec_pretty(&changed).unwrap()
    );
    assert!(!path.with_extension("json.tmp").exists());
}

fn write_to(path: &std::path::Path, settings: &Settings) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, serde_json::to_string_pretty(settings).unwrap()).unwrap();
}

fn read_from(path: &std::path::Path) -> Settings {
    let content = std::fs::read_to_string(path).unwrap_or_default();
    serde_json::from_str(&content).unwrap_or_default()
}

#[test]
fn roundtrip_all_fields_set() {
    let f = NamedTempFile::new().unwrap();
    let mut games = HashMap::new();
    games.insert(
        "pd3".to_string(),
        GameSettings {
            game_path: Some("C:\\Games\\PAYDAY3".to_string()),
            launcher: Some("steam".to_string()),
            launch_options: "-fileopenlog".to_string(),
            suppress_crash_reporter: true,
            ..Default::default()
        },
    );
    games.insert(
        "cb".to_string(),
        GameSettings {
            crimeboss_install_mode: "ask".to_string(),
            ..Default::default()
        },
    );
    let original = Settings {
        games: Some(games),
        skip_file_open_log_warning: true,
        dismissed_deps_warnings: vec![1, 2, 3],
        ..Default::default()
    };
    write_to(f.path(), &original);
    let loaded = read_from(f.path());
    let pd3 = loaded.games.as_ref().unwrap().get("pd3").unwrap();
    assert_eq!(pd3.game_path.as_deref(), Some("C:\\Games\\PAYDAY3"));
    assert_eq!(pd3.launcher.as_deref(), Some("steam"));
    assert_eq!(pd3.launch_options, "-fileopenlog");
    assert!(pd3.suppress_crash_reporter);
    let cb = loaded.games.as_ref().unwrap().get("cb").unwrap();
    assert_eq!(cb.crimeboss_install_mode, "ask");
    assert!(loaded.skip_file_open_log_warning);
    assert_eq!(loaded.dismissed_deps_warnings, vec![1, 2, 3]);
}

#[test]
fn roundtrip_defaults_when_absent() {
    let f = NamedTempFile::new().unwrap();
    let original = Settings::default();
    write_to(f.path(), &original);
    let loaded = read_from(f.path());
    // Truly optional (no default value makes sense): stay None.
    assert_eq!(loaded.game_path, None);
    assert_eq!(loaded.launcher, None);
    assert_eq!(loaded.launch_options, None);
    assert_eq!(loaded.analytics_id, None);
    // Everything else has a real default and must never be null on disk.
    assert!(!loaded.skip_file_open_log_warning);
    assert!(loaded.dismissed_deps_warnings.is_empty());
    assert!(!loaded.analytics_consent_asked);
    assert!(!loaded.analytics_enabled);
    assert!(loaded.discord_rich_presence_enabled);
    assert!(!loaded.auto_launch_sisr);
}

#[test]
fn auto_launch_sisr_roundtrips_and_treats_null_as_disabled() {
    let f = NamedTempFile::new().unwrap();
    let original = Settings {
        auto_launch_sisr: true,
        ..Default::default()
    };
    write_to(f.path(), &original);
    assert!(read_from(f.path()).auto_launch_sisr);

    let settings: Settings = serde_json::from_str(r#"{"autoLaunchSisr":null}"#).unwrap();
    assert!(!settings.auto_launch_sisr);
}

#[test]
fn roundtrip_analytics_fields() {
    let f = NamedTempFile::new().unwrap();
    let original = Settings {
        analytics_consent_asked: true,
        analytics_enabled: true,
        analytics_id: Some("11111111-2222-3333-4444-555555555555".to_string()),
        ..Default::default()
    };
    write_to(f.path(), &original);
    let loaded = read_from(f.path());
    assert!(loaded.analytics_consent_asked);
    assert!(loaded.analytics_enabled);
    assert_eq!(
        loaded.analytics_id.as_deref(),
        Some("11111111-2222-3333-4444-555555555555")
    );
}

#[test]
fn analytics_consent_defaults_to_not_asked() {
    // An old settings file with no analytics keys must read back as "not yet asked",
    // not as an implicit opt-in or opt-out. asked and enabled are two plain bools
    // specifically so this state needs no nullable field to represent it.
    let mut f = NamedTempFile::new().unwrap();
    write!(f, r#"{{"gamePath":"C:\\Games"}}"#).unwrap();
    let loaded = read_from(f.path());
    assert!(!loaded.analytics_consent_asked);
    assert!(!loaded.analytics_enabled);
    assert_eq!(loaded.analytics_id, None);
}

#[test]
fn an_opt_in_from_before_consent_versioning_is_outdated() {
    let mut f = NamedTempFile::new().unwrap();
    write!(
        f,
        r#"{{"analyticsConsentAsked":true,"analyticsEnabled":true}}"#
    )
    .unwrap();
    let mut s = read_from(f.path());
    assert_eq!(s.analytics_consent_version, 0);
    assert_eq!(analytics_consent(&s), AnalyticsConsent::Outdated);

    s.analytics_consent_version = crate::commands::analytics::ANALYTICS_CONSENT_VERSION;
    assert_eq!(analytics_consent(&s), AnalyticsConsent::Granted);
    s.analytics_enabled = false;
    assert_eq!(analytics_consent(&s), AnalyticsConsent::Declined);
    s.analytics_consent_asked = false;
    assert_eq!(analytics_consent(&s), AnalyticsConsent::Unasked);
}

#[test]
fn missing_file_returns_default() {
    let loaded = read_from(std::path::Path::new("/nonexistent/settings.json"));
    assert_eq!(loaded.game_path, None);
    assert_eq!(loaded.launcher, None);
}

#[test]
fn corrupt_json_returns_default() {
    let mut f = NamedTempFile::new().unwrap();
    write!(f, "{{not valid json}}").unwrap();
    let loaded = read_from(f.path());
    assert_eq!(loaded.game_path, None);
}

#[test]
fn unknown_fields_ignored() {
    let mut f = NamedTempFile::new().unwrap();
    write!(f, r#"{{"gamePath":"C:\\Games","unknownField":true}}"#).unwrap();
    let loaded = read_from(f.path());
    // Legacy flat field is still deserializable from old JSON
    assert_eq!(loaded.game_path, Some("C:\\Games".to_string()));
}

#[test]
fn legacy_nexus_api_key_is_not_serialized() {
    let settings: Settings = serde_json::from_str(r#"{"nexusApiKey":"secret"}"#).unwrap();
    let serialized = serde_json::to_string(&settings).unwrap();
    assert!(!serialized.contains("nexusApiKey"));
    assert!(!serialized.contains("secret"));
}

#[test]
fn migration_from_legacy_flat_fields() {
    let mut f = NamedTempFile::new().unwrap();
    write!(
        f,
        r#"{{"gamePath":"C:\\Games\\PAYDAY3","launcher":"steam","skipFileOpenLogWarning":true}}"#
    )
    .unwrap();
    let content = std::fs::read_to_string(f.path()).unwrap();
    let raw: Settings = serde_json::from_str(&content).unwrap();
    let migrated = migrate_settings(raw);
    let pd3 = migrated.games.as_ref().unwrap().get("pd3").unwrap();
    assert_eq!(pd3.game_path.as_deref(), Some("C:\\Games\\PAYDAY3"));
    assert_eq!(pd3.launcher.as_deref(), Some("steam"));
    assert!(migrated.skip_file_open_log_warning);
}

#[test]
fn migration_skipped_when_games_already_present() {
    let mut games = HashMap::new();
    games.insert(
        "pd3".to_string(),
        GameSettings {
            game_path: Some("new_path".to_string()),
            ..Default::default()
        },
    );
    let s = Settings {
        games: Some(games),
        game_path: Some("old_path".to_string()),
        ..Default::default()
    };
    let migrated = migrate_settings(s);
    // Existing games map must not be overwritten by legacy flat field
    assert_eq!(
        migrated
            .games
            .as_ref()
            .unwrap()
            .get("pd3")
            .unwrap()
            .game_path
            .as_deref(),
        Some("new_path")
    );
}

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

#[test]
fn support_prompt_eligible_requires_both_installs_and_age() {
    let first = 1_000_000;
    // Enough installs but too young
    assert!(!support_prompt_eligible(10, first, first + 6 * DAY_MS));
    // Old enough but too few installs
    assert!(!support_prompt_eligible(9, first, first + 8 * DAY_MS));
    // Both thresholds met
    assert!(support_prompt_eligible(10, first, first + 7 * DAY_MS));
    assert!(support_prompt_eligible(25, first, first + 300 * DAY_MS));
}

#[test]
fn support_prompt_eligible_tolerates_clock_moved_backwards() {
    // now < first_install_at (clock skew / manual clock change) must not panic
    // or become eligible via underflow.
    assert!(!support_prompt_eligible(10, 5_000_000, 1_000_000));
}

// A real pre-upgrade settings.json, where every field that is non-Option today is
// present with an explicit null rather than absent. serde(default) alone does not cover
// that, firing only for an absent key, so without null_default (settings.rs) this file
// fails to parse and read_settings falls back to Settings::default(), silently wiping
// every game path, launcher, and preference on the user's next launch.
const PRE_UPGRADE_SETTINGS_JSON: &str = r#"{
  "games": {
    "pd3": {
      "gamePath": "G:/SteamLibrary/steamapps/common/PAYDAY3",
      "launcher": "steam",
      "launchOptions": null,
      "suppressCrashReporter": null,
      "crimebossInstallMode": null
    }
  },
  "skipFileOpenLogWarning": null,
  "dismissedDepsWarnings": null,
  "analyticsEnabled": true,
  "analyticsId": "4ccecb9b-11a9-4784-a0a7-bb1e7bcc91f6",
  "discordRichPresenceEnabled": null,
  "nexusOauth": null,
  "successfulInstalls": null,
  "firstInstallAt": null,
  "supportPromptShown": null
}"#;

#[test]
fn update_channel_follows_the_build_until_the_user_picks_one() {
    let s = Settings::default();
    assert_eq!(update_channel(&s, "0.17.0"), UpdateChannel::Stable);
    assert_eq!(
        update_channel(&s, "0.17.0-nightly.20261107.1"),
        UpdateChannel::Nightly
    );
}

#[test]
fn a_saved_update_channel_overrides_the_build() {
    let s = Settings {
        update_channel: Some(UpdateChannel::Stable),
        ..Settings::default()
    };
    assert_eq!(
        update_channel(&s, "0.17.0-nightly.20261107.1"),
        UpdateChannel::Stable
    );
}

#[test]
fn update_channel_is_saved_in_lowercase_and_reads_back() {
    let s = Settings {
        update_channel: Some(UpdateChannel::Nightly),
        ..Settings::default()
    };
    let json = serde_json::to_value(&s).unwrap();
    assert_eq!(json["updateChannel"], "nightly");
    let read: Settings = serde_json::from_value(json).unwrap();
    assert_eq!(read.update_channel, Some(UpdateChannel::Nightly));
}

#[test]
fn an_unknown_update_channel_keeps_every_other_setting() {
    let json = serde_json::json!({
        "updateChannel": "beta",
        "analyticsEnabled": true,
        "games": { "pd3": { "gamePath": "C:/Games/PAYDAY3" } }
    });
    let s: Settings =
        serde_json::from_value(json).expect("an unknown channel must not fail the file");
    assert_eq!(s.update_channel, None);
    assert!(s.analytics_enabled);
    let pd3 = s.games.as_ref().unwrap().get("pd3").unwrap();
    assert_eq!(pd3.game_path.as_deref(), Some("C:/Games/PAYDAY3"));
    assert_eq!(update_channel(&s, "0.17.0"), UpdateChannel::Stable);
}

#[test]
fn pre_upgrade_settings_with_explicit_nulls_still_parses() {
    let s: Settings =
        serde_json::from_str(PRE_UPGRADE_SETTINGS_JSON).expect("must parse despite explicit nulls");
    let pd3 = s.games.as_ref().unwrap().get("pd3").unwrap();
    assert_eq!(
        pd3.game_path.as_deref(),
        Some("G:/SteamLibrary/steamapps/common/PAYDAY3")
    );
    assert_eq!(pd3.launch_options, "");
    assert!(!pd3.suppress_crash_reporter);
    assert_eq!(pd3.crimeboss_install_mode, "auto");
    assert!(!s.skip_file_open_log_warning);
    assert!(s.dismissed_deps_warnings.is_empty());
    assert!(s.discord_rich_presence_enabled);
    assert_eq!(s.successful_installs, 0);
    assert_eq!(s.first_install_at, 0);
    assert!(!s.support_prompt_shown);
    assert!(s.analytics_enabled);
}

// Every settings file written before copies were tracked lacks this field, and reading it
// back as false is the whole of the repair: it is what makes an existing install re-choose
// its copy once, against the mod list on disk, instead of staying wherever it was pointed.
#[test]
fn settings_written_before_copies_were_tracked_arrive_unpinned() {
    let s: Settings = serde_json::from_str(PRE_UPGRADE_SETTINGS_JSON).unwrap();
    assert!(!s.games.as_ref().unwrap().get("pd3").unwrap().install_pinned);

    // An explicit null must read the same way, since that is what the older writer emitted
    // for absent per-game values.
    let nulled: GameSettings =
        serde_json::from_str(r#"{"gamePath":null,"launcher":null,"installPinned":null}"#)
            .expect("must parse despite an explicit null");
    assert!(!nulled.install_pinned);
}

#[test]
fn recover_legacy_analytics_consent_from_explicit_bool() {
    let mut s: Settings = serde_json::from_str(PRE_UPGRADE_SETTINGS_JSON).unwrap();
    assert!(!s.analytics_consent_asked); // absent in the old file, defaults false
    recover_legacy_analytics_consent(&mut s, PRE_UPGRADE_SETTINGS_JSON.as_bytes());
    // The old file's analyticsEnabled: true proves the user was already asked, so the
    // first-run consent dialog must not be shown to them again.
    assert!(s.analytics_consent_asked);
}

#[test]
fn recover_legacy_analytics_consent_ignores_never_asked_null() {
    let json = r#"{"analyticsEnabled": null}"#;
    let mut s: Settings = serde_json::from_str(json).unwrap();
    recover_legacy_analytics_consent(&mut s, json.as_bytes());
    assert!(!s.analytics_consent_asked);
}

#[test]
fn recover_legacy_analytics_consent_noop_when_key_absent() {
    let json = r#"{}"#;
    let mut s: Settings = serde_json::from_str(json).unwrap();
    recover_legacy_analytics_consent(&mut s, json.as_bytes());
    assert!(!s.analytics_consent_asked);
}

#[test]
fn a_saved_nexus_sign_in_is_read_strictly() {
    assert_eq!(
        sign_in_in_settings(r#"{"nexusOauth":{"expiresAt":1}}"#),
        Ok(true)
    );
    assert_eq!(sign_in_in_settings(r#"{"nexusOauth":null}"#), Ok(false));
    assert_eq!(sign_in_in_settings("{}"), Ok(false));
    // read_settings reads these as defaults, which hold no sign-in.
    assert!(sign_in_in_settings("").is_err());
    assert!(sign_in_in_settings("{\"nexusOauth\":").is_err());
    // Valid JSON that is not valid Settings would still be overwritten with defaults.
    assert!(sign_in_in_settings(r#"{"nexusOauth":null,"analyticsEnabled":"yes"}"#).is_err());
}

fn damaged_copies(dir: &std::path::Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains(DAMAGED_PREFIX))
        .collect()
}

#[test]
fn an_update_keeps_a_copy_of_a_settings_file_that_does_not_parse() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let broken = r#"{"games":{"pd2":{"gamePath":"/games/pd2"}},"#;
    std::fs::write(&path, broken).unwrap();

    update_file(&path, |s| s.auto_launch_sisr = true).unwrap();

    let [copy] = &damaged_copies(dir.path())[..] else {
        panic!("one copy is kept");
    };
    assert_eq!(std::fs::read_to_string(copy).unwrap(), broken);
    let saved: Settings = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(saved.auto_launch_sisr);
}

#[test]
fn an_update_fails_rather_than_replace_a_file_it_could_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    // Reading a directory fails on every system, and not because the file is missing.
    std::fs::create_dir(&path).unwrap();

    update_file(&path, |s| s.auto_launch_sisr = true).unwrap_err();

    assert!(!path.with_extension("json.tmp").exists());
}

#[test]
fn an_update_that_cannot_be_written_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::create_dir(path.with_extension("json.tmp")).unwrap();

    update_file(&path, |s| s.auto_launch_sisr = true).unwrap_err();
}

#[test]
fn a_reset_works_on_a_damaged_file_and_leaves_no_copy_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "not json").unwrap();
    update_file(&path, |s| s.auto_launch_sisr = true).unwrap();
    assert_eq!(damaged_copies(dir.path()).len(), 1);

    reset_file(&path).unwrap();

    assert!(damaged_copies(dir.path()).is_empty());
    let saved: Settings = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(!saved.auto_launch_sisr);
}

#[cfg(unix)]
#[test]
fn a_reset_removes_a_copy_it_cannot_read() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "not json").unwrap();
    update_file(&path, |s| s.auto_launch_sisr = true).unwrap();
    let copy = damaged_copies(dir.path()).remove(0);
    std::fs::set_permissions(&copy, PermissionsExt::from_mode(0o000)).unwrap();

    reset_file(&path).unwrap();

    assert!(!copy.exists());
}

#[cfg(unix)]
#[test]
fn a_reset_that_cannot_remove_the_copies_keeps_the_settings() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    update_file(&path, |s| s.auto_launch_sisr = true).unwrap();
    let saved = std::fs::read(&path).unwrap();
    // The files in a folder that cannot be listed can still be replaced.
    std::fs::set_permissions(dir.path(), PermissionsExt::from_mode(0o300)).unwrap();

    let result = reset_file(&path);

    std::fs::set_permissions(dir.path(), PermissionsExt::from_mode(0o700)).unwrap();
    result.unwrap_err();
    assert_eq!(std::fs::read(&path).unwrap(), saved);
}

#[test]
fn inline_tokens_are_found_in_any_json_layout() {
    for content in [
        r#"{"nexusOauth":{"accessToken":"secret","#,
        "{\n  \"nexusOauth\": {\n    \"refreshToken\": \"sec",
        r#"{"accessToken": null, "refreshToken" : "secret"}"#,
    ] {
        assert!(holds_tokens(content.as_bytes()), "{content}");
    }
    for content in [
        r#"{"accessToken": null, "refreshToken": null}"#,
        r#"{"games":"#,
    ] {
        assert!(!holds_tokens(content.as_bytes()), "{content}");
    }
}

#[test]
fn only_damaged_copies_made_by_modrex_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let copy = |name: &str| dir.path().join(format!("{DAMAGED_PREFIX}{name}"));
    let ours = copy(&uuid::Uuid::new_v4().to_string());
    let without_tokens = copy(&uuid::Uuid::new_v4().to_string());
    std::fs::write(&ours, r#"{"accessToken":"secret""#).unwrap();
    std::fs::write(&without_tokens, r#"{"games":"#).unwrap();
    std::fs::write(copy("recovered"), r#"{"accessToken":"secret""#).unwrap();
    let folder = copy(&uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&folder).unwrap();

    remove_damaged_copies(&path, |copy| Ok(holds_tokens(&std::fs::read(copy)?))).unwrap();
    assert!(!ours.exists());
    assert!(without_tokens.exists());

    reset_file(&path).unwrap();
    assert!(!without_tokens.exists());
    assert!(copy("recovered").exists());
    assert!(folder.exists());
}

#[test]
fn a_save_that_fails_leaves_no_copy_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "{broken").unwrap();
    // A folder where the new file is written first makes the save fail.
    let in_the_way = path.with_extension("json.tmp");
    std::fs::create_dir(&in_the_way).unwrap();
    let names = || {
        let entries = std::fs::read_dir(dir.path()).unwrap();
        entries.map(|e| e.unwrap().file_name()).collect::<Vec<_>>()
    };
    update_file(&path, |_| ()).unwrap_err();
    assert_eq!(names().len(), 2, "{:?}", names());
    assert_eq!(std::fs::read(&path).unwrap(), b"{broken");

    std::fs::remove_dir(&in_the_way).unwrap();
    update_file(&path, |_| ()).unwrap();
    assert_eq!(names().len(), 2, "the settings and one copy: {:?}", names());
}
