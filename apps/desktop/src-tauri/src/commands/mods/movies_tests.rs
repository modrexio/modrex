use super::super::resource_state::{AFTER_LIVE_RESOURCE_HASH, LIVE_RESOURCE_HASHES};
use super::*;
use crate::game_package::Storefront;
use std::fs;

fn movies_in(formats: &[MovieFormat]) -> MovieReplacement {
    MovieReplacement {
        formats: formats.to_vec(),
        directory: vec!["Media".into()],
        storefronts: vec![Storefront::Steam],
    }
}

fn declared_movies() -> MovieReplacement {
    movies_in(&[MovieFormat::Bink])
}

#[test]
fn mp4_inventory_uses_the_declared_extension_and_exact_native_names() {
    let temp = tempfile::tempdir().unwrap();
    for name in [
        "ReadyOrNot_StartupMovie.MP4",
        "Intro.bk2",
        "intro.bak2",
        "hidden.mp4.disabled",
    ] {
        fs::write(temp.path().join(name), b"on disk").unwrap();
    }
    fs::create_dir(temp.path().join("folder.mp4")).unwrap();
    let root = temp.path().canonicalize().unwrap();
    let definition = movies_in(&[MovieFormat::Mp4]);
    let inventory = slot_inventory_for(&definition, &root).unwrap();
    assert_eq!(inventory, ["ReadyOrNot_StartupMovie.MP4"]);
    assert_eq!(
        slot_destination(&root, &inventory[0], &inventory).unwrap(),
        root.join(&inventory[0])
    );
    assert!(
        slot_destination(&root, "Sins_MovieScreen_Cherade1963_film_B.mp4", &inventory).is_err()
    );
    assert_eq!(
        slot_inventory_for(&declared_movies(), temp.path()).unwrap(),
        ["Intro.bk2"]
    );
}

#[test]
fn a_movie_folder_without_movies_points_to_store_verification() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("Intro.mp4"), b"other format").unwrap();
    let error = slot_inventory_for(&declared_movies(), temp.path()).unwrap_err();
    assert!(error.contains("has no .bk2 movies"));
    assert!(error.contains("Verify the game files"));
}

#[cfg(windows)]
#[test]
fn movie_slot_identity_uses_windows_ordinal_case_comparison() {
    assert!(same_slot_name("INTRO.MP4", "intro.mp4").unwrap());
    assert!(same_slot_name("Ä.MP4", "ä.mp4").unwrap());
    assert!(!same_slot_name("Ä.MP4", "a.mp4").unwrap());
}

#[test]
fn movie_destinations_and_store_permissions_follow_the_declaration() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path().join("Media");
    fs::create_dir(&directory).unwrap();
    let definition = declared_movies();
    for launcher in [Some("steam"), Some("manual"), None] {
        assert_eq!(
            movies_dir_for(&definition, temp.path().to_str().unwrap(), launcher).unwrap(),
            directory.canonicalize().unwrap()
        );
    }
    for launcher in ["epic", "xbox"] {
        assert!(
            movies_dir_for(&definition, temp.path().to_str().unwrap(), Some(launcher))
                .unwrap_err()
                .contains("not verified")
        );
    }
}

#[test]
fn payday_3_store_installs_offer_their_movies() {
    let content = tempfile::tempdir().unwrap();
    let movies = content
        .path()
        .join("PAYDAY3")
        .join("Content")
        .join("Movies");
    fs::create_dir_all(&movies).unwrap();
    fs::write(movies.join("BG_LoginVideo_01.bk2"), b"login").unwrap();
    fs::write(movies.join("StartUp_SBZ.bk2"), b"intro").unwrap();
    let dir = movies_dir("pd3", content.path().to_str().unwrap(), Some("xbox")).unwrap();
    assert_eq!(dir, movies.canonicalize().unwrap());
    assert_eq!(
        slot_inventory("pd3", &dir).unwrap(),
        ["BG_LoginVideo_01.bk2", "StartUp_SBZ.bk2"]
    );
}

#[test]
fn payday_3_offers_nested_movies_but_not_its_unused_mp4() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("Heists")).unwrap();
    fs::create_dir_all(root.join("StoryMode")).unwrap();
    for name in [
        "BG_LoginVideo_01.bk2",
        "PD3_SplashScreen_01_intro.mp4",
        "Heists/HeistBG_BranchBank.bk2",
        "StoryMode/StoryMode_Cinematic_01.bk2",
        "StoryMode/StoryMode_Cinematic_01_en.srt",
    ] {
        fs::write(root.join(name), b"movie").unwrap();
    }
    let inventory = slot_inventory("pd3", &root).unwrap();
    assert_eq!(
        inventory,
        [
            "BG_LoginVideo_01.bk2",
            "Heists/HeistBG_BranchBank.bk2",
            "StoryMode/StoryMode_Cinematic_01.bk2",
        ]
    );
    assert_eq!(
        slot_destination(&root, "Heists/HeistBG_BranchBank.bk2", &inventory).unwrap(),
        root.join("Heists").join("HeistBG_BranchBank.bk2")
    );
}

#[test]
fn a_pack_keeps_the_slots_it_created_when_their_files_are_gone() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::write(root.join("StartUp_SBZ.bk2"), b"intro").unwrap();
    let own = |slot: &str| MovieSlot {
        slot: slot.into(),
        destination: root.join(slot).to_string_lossy().into_owned(),
        entry_name: "replacement.bk2".into(),
        payload_sha256: "0".repeat(64),
        payload_size: 1,
    };
    assert_eq!(
        pack_inventory("pd3", &root, &[own("BG_LoginVideo_01.bk2")]).unwrap(),
        ["StartUp_SBZ.bk2", "BG_LoginVideo_01.bk2"]
    );
    fs::remove_file(root.join("StartUp_SBZ.bk2")).unwrap();
    assert_eq!(
        pack_inventory("pd3", &root, &[own("BG_LoginVideo_01.bk2")]).unwrap(),
        ["BG_LoginVideo_01.bk2"]
    );
    // A recorded slot in a format the game does not declare stays usable, so its pack can
    // be turned off and restore the original.
    let dropped = own("PD3_SplashScreen_01_intro.mp4");
    assert!(
        pack_inventory("pd3", &root, std::slice::from_ref(&dropped))
            .unwrap()
            .contains(&dropped.slot)
    );
    for unsafe_slot in [
        "../Intro.bk2",
        "Heists/../Intro.bk2",
        "/Intro.bk2",
        "Heists//Intro.bk2",
    ] {
        assert!(pack_inventory("pd3", &root, &[own(unsafe_slot)]).is_err());
    }
    // Unix reads these as plain file names, which cannot leave the folder there.
    #[cfg(windows)]
    for unsafe_slot in [r"Heists\..\Intro.bk2", "C:Intro.bk2"] {
        assert!(pack_inventory("pd3", &root, &[own(unsafe_slot)]).is_err());
    }
}

#[cfg(unix)]
#[test]
fn declared_movie_directory_cannot_link_outside_the_installation() {
    let install = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), install.path().join("Media")).unwrap();
    assert!(
        movies_dir_for(
            &declared_movies(),
            install.path().to_str().unwrap(),
            Some("steam")
        )
        .unwrap_err()
        .contains("outside the game folder")
    );
}

#[cfg(unix)]
#[test]
fn case_colliding_movie_slots_are_refused_before_mapping() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("Intro.bk2"), b"first").unwrap();
    fs::write(temp.path().join("intro.BK2"), b"second").unwrap();
    let error = slot_inventory("pd3", temp.path()).unwrap_err();
    assert!(error.contains("differ only in case"));
    assert_eq!(fs::read(temp.path().join("Intro.bk2")).unwrap(), b"first");
    assert_eq!(fs::read(temp.path().join("intro.BK2")).unwrap(), b"second");
}

#[test]
fn an_unmanaged_matching_movie_needs_neither_a_write_nor_a_baseline() {
    let temp = tempfile::tempdir().unwrap();
    let store = ResourceStore::at(temp.path().join("recovery"));
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"manual movie").unwrap();
    let payload = store.put_bytes(b"manual movie").unwrap();
    let deployment = pack("matching", &path, &payload);
    let plan = plan_apply(&store, &store.load_manifest().unwrap(), &deployment, None).unwrap();
    assert!(plan.steps.is_empty());
    assert!(plan.new_baselines.is_empty());
    assert_eq!(plan.already_current, [path.to_string_lossy().into_owned()]);
    assert_eq!(fs::read(&path).unwrap(), b"manual movie");
}

#[test]
fn releasing_one_slot_releases_every_transitively_overlapping_pack_without_writing_files() {
    let temp = tempfile::tempdir().unwrap();
    let store = ResourceStore::at(temp.path().join("recovery"));
    let first = temp.path().join("First.bk2");
    let second = temp.path().join("Second.bk2");
    let third = temp.path().join("Third.bk2");
    let payload = store.put_bytes(b"personal movie").unwrap();
    for path in [&first, &second, &third] {
        fs::write(path, b"personal movie").unwrap();
    }
    let mut a = pack("a", &first, &payload);
    let mut b = pack("b", &second, &payload);
    let c = pack("c", &third, &payload);
    if let DeploymentBody::Movie { slots } = &mut a.body {
        slots.extend(slots_of(&b).to_vec());
    }
    if let DeploymentBody::Movie { slots } = &mut b.body {
        slots.extend(slots_of(&c).to_vec());
    }
    b.enabled = false;
    let mut manifest = store.load_manifest().unwrap();
    manifest.deployments = vec![a, b];
    store.save_manifest(&manifest).unwrap();
    store
        .keep_current("pd3", vec![first.clone()], None, 0)
        .unwrap();
    assert!(store.load_manifest().unwrap().deployments.is_empty());
    for path in [&first, &second, &third] {
        assert_eq!(fs::read(path).unwrap(), b"personal movie");
    }
    let Content::Present { sha256, size } = payload else {
        unreachable!()
    };
    assert_eq!(store.read_object(&sha256, size).unwrap(), b"personal movie");
}

fn pack(id: &str, destination: &Path, payload: &Content) -> Deployment {
    let Content::Present { sha256, size } = payload else {
        unreachable!()
    };
    Deployment {
        id: id.into(),
        game_id: "pd3".into(),
        game_path: destination.parent().unwrap().to_string_lossy().into(),
        canonical_game_path: destination.parent().unwrap().to_string_lossy().into(),
        launcher: Some("steam".into()),
        name: id.into(),
        version: "1".into(),
        source: None,
        remote_id: None,
        file_id: None,
        installed_at: "t".into(),
        enabled: true,
        body: DeploymentBody::Movie {
            slots: vec![MovieSlot {
                slot: "Intro.bk2".into(),
                destination: destination.to_string_lossy().into(),
                entry_name: "download.bk2".into(),
                payload_sha256: sha256.clone(),
                payload_size: *size,
            }],
        },
    }
}

#[test]
fn pack_diverged_reports_an_unchanged_movie_as_applied() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"movie a").unwrap();
    let deployment = pack("a", &path, &live_content(&path).unwrap());

    assert!(!pack_diverged(&deployment).unwrap());
}

#[test]
fn pack_diverged_reports_a_missing_movie_as_diverged() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"movie a").unwrap();
    let deployment = pack("a", &path, &live_content(&path).unwrap());
    assert!(!pack_diverged(&deployment).unwrap());

    fs::remove_file(&path).unwrap();

    assert!(pack_diverged(&deployment).unwrap());
}

#[test]
fn pack_diverged_reports_a_different_size_as_diverged() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"movie a").unwrap();
    let deployment = pack("a", &path, &live_content(&path).unwrap());
    assert!(!pack_diverged(&deployment).unwrap());

    fs::write(&path, b"stock movie").unwrap();

    assert!(pack_diverged(&deployment).unwrap());
}

#[test]
fn pack_diverged_detects_a_same_size_rewrite_with_a_new_modified_time() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"movie a").unwrap();
    let deployment = pack("a", &path, &live_content(&path).unwrap());
    assert!(!pack_diverged(&deployment).unwrap());
    let modified = fs::metadata(&path).unwrap().modified().unwrap();

    fs::write(&path, b"movie b").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified - std::time::Duration::from_secs(60))
        .unwrap();

    assert!(pack_diverged(&deployment).unwrap());
}

#[test]
fn pack_diverged_detects_a_same_size_movie_replaced_by_rename() {
    #[cfg(windows)]
    use std::os::windows::fs::FileTimesExt;

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"movie a").unwrap();
    let deployment = pack("a", &path, &live_content(&path).unwrap());
    assert!(!pack_diverged(&deployment).unwrap());
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let replacement = temp.path().join("replacement.bk2");
    fs::write(&replacement, b"movie b").unwrap();
    let replacement_file = File::options().write(true).open(&replacement).unwrap();
    #[cfg(windows)]
    replacement_file
        .set_times(fs::FileTimes::new().set_created(modified - std::time::Duration::from_secs(60)))
        .unwrap();
    replacement_file.set_modified(modified).unwrap();
    drop(replacement_file);

    fs::rename(replacement, &path).unwrap();

    assert!(pack_diverged(&deployment).unwrap());
}

#[test]
fn pack_diverged_detects_a_same_size_overwrite_with_restored_times() {
    use std::io::Write;
    #[cfg(windows)]
    use std::os::windows::fs::FileTimesExt;

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"movie a").unwrap();
    let deployment = pack("a", &path, &live_content(&path).unwrap());
    assert!(!pack_diverged(&deployment).unwrap());
    let meta = fs::metadata(&path).unwrap();
    let times = fs::FileTimes::new().set_modified(meta.modified().unwrap());
    #[cfg(windows)]
    let times = times.set_created(meta.created().unwrap());

    std::thread::sleep(std::time::Duration::from_millis(20));
    let mut file = File::options().write(true).open(&path).unwrap();
    file.write_all(b"movie b").unwrap();
    file.set_times(times).unwrap();
    drop(file);

    let restored = fs::metadata(&path).unwrap();
    assert_eq!(restored.modified().unwrap(), meta.modified().unwrap());
    assert_eq!(restored.created().ok(), meta.created().ok());
    assert!(pack_diverged(&deployment).unwrap());
}

#[test]
fn pack_diverged_errors_when_a_matching_size_destination_is_not_a_file() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::create_dir(&path).unwrap();
    let payload = Content::Present {
        sha256: "0".repeat(64),
        size: fs::metadata(&path).unwrap().len(),
    };
    let deployment = pack("a", &path, &payload);

    assert!(
        pack_diverged(&deployment)
            .unwrap_err()
            .contains("is not a regular resource file")
    );
}

#[cfg(windows)]
#[test]
fn pack_diverged_errors_when_an_applied_movie_is_blocked_and_recovers_afterward() {
    use std::os::windows::fs::OpenOptionsExt;

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"movie a").unwrap();
    let deployment = pack("a", &path, &live_content(&path).unwrap());
    assert!(!pack_diverged(&deployment).unwrap());

    let blocked = File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(pack_diverged(&deployment).is_err());
    drop(blocked);

    assert!(!pack_diverged(&deployment).unwrap());
}

#[test]
fn pack_diverged_hashes_an_unchanged_movie_only_once() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"movie a").unwrap();
    let deployment = pack("a", &path, &live_content(&path).unwrap());
    LIVE_RESOURCE_HASHES.set(0);

    assert!(!pack_diverged(&deployment).unwrap());
    assert!(!pack_diverged(&deployment).unwrap());
    assert_eq!(LIVE_RESOURCE_HASHES.get(), 1);
}

#[test]
fn pack_diverged_does_not_cache_a_movie_changed_between_stamp_reads() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Intro.bk2");
    fs::write(&path, b"movie a").unwrap();
    let deployment = pack("a", &path, &live_content(&path).unwrap());
    LIVE_RESOURCE_HASHES.set(0);
    AFTER_LIVE_RESOURCE_HASH.set(Some(|path| {
        let modified = fs::metadata(path).unwrap().modified().unwrap();
        fs::write(path, b"movie b").unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(modified - std::time::Duration::from_secs(60))
            .unwrap();
    }));

    assert!(!pack_diverged(&deployment).unwrap());
    assert!(
        MOVIE_STATUS_CONTENT
            .lock()
            .unwrap()
            .keys()
            .all(|key| key.destination != path)
    );
    assert!(pack_diverged(&deployment).unwrap());
    assert!(pack_diverged(&deployment).unwrap());
    assert_eq!(LIVE_RESOURCE_HASHES.get(), 2);
}

#[test]
fn switching_packs_keeps_first_personal_baseline_and_refuses_divergence() {
    let temp = tempfile::tempdir().unwrap();
    let store = ResourceStore::at(temp.path().join("recovery"));
    let path = temp.path().canonicalize().unwrap().join("Intro.bk2");
    fs::write(&path, b"already replaced before Modrex").unwrap();
    let original = live_content(&path).unwrap();
    let a = pack("a", &path, &store.put_bytes(b"movie a").unwrap());
    let mut manifest = store.load_manifest().unwrap();
    let plan = plan_apply(&store, &manifest, &a, None).unwrap();
    store
        .apply("pd3", plan.steps, |m| {
            m.movie_baselines.extend(plan.new_baselines);
            m.deployments.push(a.clone());
        })
        .unwrap();
    manifest = store.load_manifest().unwrap();
    let b = pack("b", &path, &store.put_bytes(b"movie b").unwrap());
    let plan = plan_apply(&store, &manifest, &b, None).unwrap();
    assert_eq!(plan.switched_off, ["a"]);
    assert!(plan.new_baselines.is_empty());
    store
        .apply("pd3", plan.steps, |m| {
            m.deployments[0].enabled = false;
            m.deployments.push(b.clone());
        })
        .unwrap();
    manifest = store.load_manifest().unwrap();
    assert_eq!(plan_restore(&manifest, &b).unwrap()[0].after, original);
    assert!(!pack_diverged(&b).unwrap());
    fs::write(&path, b"movie c").unwrap();

    LIVE_RESOURCE_HASHES.set(0);
    assert_eq!(
        plan_restore(&manifest, &b).unwrap_err(),
        diverged("Intro.bk2")
    );
    assert_eq!(
        plan_apply(&store, &manifest, &a, Some(&b.id))
            .err()
            .unwrap(),
        diverged("Intro.bk2")
    );
    assert_eq!(LIVE_RESOURCE_HASHES.get(), 2);
    assert_eq!(fs::read(&path).unwrap(), b"movie c");
}

#[test]
fn container_validation_checks_frame_index_and_known_revisions() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sample.bk2");
    for (signature, index) in [(b"BIKi", 44usize), (b"KB2i", 48), (b"KB2n", 48)] {
        let mut bytes = vec![0u8; 64];
        bytes[..4].copy_from_slice(signature);
        for (offset, value) in [
            (4, 56u32),
            (8, 1),
            (12, 16),
            (16, 1),
            (20, 1280),
            (24, 720),
            (28, 30),
            (32, 1),
            (index, (index + 4) as u32),
        ] {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        fs::write(&path, &bytes).unwrap();
        assert!(validate_bink(&path).is_ok());
        let both = movies_in(&[MovieFormat::Bink, MovieFormat::Mp4]);
        assert!(validate_payload_for(&declared_movies(), "Intro.bk2", &path).is_ok());
        assert!(validate_payload_for(&both, "Movies/Intro.BK2", &path).is_ok());
        assert!(validate_payload_for(&both, "Splash.mp4", &path).is_err());
        assert!(validate_payload_for(&declared_movies(), "Splash.mp4", &path).is_err());
        bytes[index..index + 4].copy_from_slice(&0u32.to_le_bytes());
        fs::write(&path, &bytes).unwrap();
        assert!(validate_bink(&path).is_err());
        bytes[3] = b'z';
        fs::write(&path, &bytes).unwrap();
        assert!(validate_bink(&path).is_err());
    }
    assert!(has_movie_extension("INTRO.BK2", "bk2"));
    assert!(!has_movie_extension("intro.bak2", "bk2"));
    assert!(slot_destination(temp.path(), "../Intro.bk2", &["Intro.bk2".into()]).is_err());
}

#[test]
fn slot_details_describe_length_size_and_sound_for_both_formats() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let mut bink = vec![0u8; 64];
    bink[..4].copy_from_slice(b"KB2n");
    for (offset, value) in [
        (4, 56u32),
        (8, 1),
        (12, 16),
        (20, 1920),
        (24, 1080),
        (28, 30),
        (32, 1),
        (48, 52),
    ] {
        bink[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    fs::create_dir(root.join("Heists")).unwrap();
    fs::write(root.join("Heists").join("Intro.bk2"), &bink).unwrap();
    fs::write(
        root.join("Splash.mp4"),
        super::super::mp4_tests::sample_mp4(),
    )
    .unwrap();
    assert_eq!(
        slot_details("pd3", &root, "Heists/Intro.bk2").unwrap(),
        MovieDetails {
            seconds: 1.0 / 30.0,
            width: 1920,
            height: 1080,
            sound: false,
        }
    );
    let splash = slot_details("ron", &root, "Splash.mp4").unwrap();
    assert!(splash.seconds > 0.0 && splash.width > 0 && splash.height > 0);
    assert!(slot_details("pd3", &root, "Missing.bk2").is_err());
}
