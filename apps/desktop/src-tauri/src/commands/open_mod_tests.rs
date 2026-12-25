use super::*;
use std::assert_matches;

fn parse(url: &str) -> Result<ModLink, String> {
    parse_open_mod_url(&tauri::Url::parse(url).unwrap())
}

#[test]
fn reads_a_modworkshop_link() {
    assert_eq!(
        parse("modrex://mod/modworkshop/59255").unwrap(),
        ModLink::Modworkshop { mod_id: 59255 }
    );
}

#[test]
fn reads_a_nexus_link_with_a_trailing_slash() {
    assert_eq!(
        parse("modrex://mod/nexus/cp2077/107/").unwrap(),
        ModLink::Nexus {
            game_id: "cp2077".into(),
            mod_id: 107,
        }
    );
}

#[test]
fn refuses_a_nexus_link_without_a_game_nexus_serves() {
    // RAID has no Nexus binding.
    assert!(parse("modrex://mod/nexus/raid/1").is_err());
    assert!(parse("modrex://mod/nexus/nosuchgame/1").is_err());
    assert!(parse("modrex://mod/nexus/1").is_err());
}

#[test]
fn refuses_a_game_in_a_modworkshop_link() {
    assert!(parse("modrex://mod/modworkshop/pd3/1").is_err());
    assert!(parse("modrex://mod/pd3/modworkshop/1").is_err());
}

#[test]
fn refuses_unknown_sources() {
    assert!(parse("modrex://mod/thunderstore/1").is_err());
}

#[test]
fn refuses_bad_mod_ids() {
    assert!(parse("modrex://mod/modworkshop/0").is_err());
    assert!(parse("modrex://mod/modworkshop/-4").is_err());
    assert!(parse("modrex://mod/modworkshop/12abc").is_err());
    assert!(parse("modrex://mod/modworkshop/99999999999").is_err());
    assert!(parse("modrex://mod/nexus/pd3/0").is_err());
}

#[test]
fn refuses_the_wrong_shape() {
    assert!(parse("modrex://mod/modworkshop").is_err());
    assert!(parse("modrex://mod/modworkshop/1/extra").is_err());
    assert!(parse("modrex://oauth/callback?code=a&state=b").is_err());
    assert!(parse("nxm://mod/modworkshop/1").is_err());
}

// The shapes below are trimmed from live api.modworkshop.net/mods/{id} responses.
#[test]
fn finds_the_game_each_workshop_mod_belongs_to() {
    for (workshop_game, game_id) in [
        (853, "pd3"),
        (1, "pd2"),
        (2, "pdth"),
        (857, "cb"),
        (543, "raid"),
    ] {
        let detail = serde_json::json!({ "id": 1, "game_id": workshop_game, "name": "A mod" });
        assert_eq!(workshop_owner(&detail, 1).unwrap(), game_id);
    }
}

#[test]
fn refuses_a_workshop_mod_of_a_game_modrex_does_not_support() {
    // 59617 belongs to PAYDAY: Anarchy Heist, game 881 on ModWorkshop.
    let detail = serde_json::json!({ "id": 59617, "game_id": 881 });
    let (reason, error) = workshop_owner(&detail, 59617).unwrap_err();
    assert_eq!(reason, OpenModFailure::UnsupportedGame);
    assert!(error.contains("881"), "{error}");
}

#[test]
fn reads_a_workshop_response_without_a_game_as_unreadable() {
    for detail in [
        serde_json::json!({ "id": 7 }),
        serde_json::json!({ "id": 7, "game_id": "853" }),
    ] {
        let (reason, _) = workshop_owner(&detail, 7).unwrap_err();
        assert_eq!(reason, OpenModFailure::Unreadable);
    }
}

fn failure() -> OpenModEvent {
    OpenModEvent::Failed {
        reason: OpenModFailure::NotFound,
        page: None,
    }
}

#[test]
fn a_slow_lookup_never_replaces_a_later_link() {
    let mut links = LinkQueue::new();
    links.take();
    let workshop = links.arrive();
    let nexus = links.arrive();
    assert!(links.settle(nexus, failure()).is_some());
    assert!(links.settle(workshop, failure()).is_none());
}

#[test]
fn holds_the_newest_link_until_the_renderer_listens() {
    let mut links = LinkQueue::new();
    let first = links.arrive();
    let second = links.arrive();
    assert!(links.settle(second, failure()).is_none());
    assert!(links.settle(first, failure()).is_none());
    assert_matches!(
        links.take(),
        Some(OpenModEvent::Failed {
            reason: OpenModFailure::NotFound,
            ..
        })
    );
    assert!(links.take().is_none());
}
