//! End-to-end checks of transfer and login swap against a fake HOME (never the real Claude data).
//! One test function, because HOME is process-wide.

use crate::sessions::{self, TransferMode, Workspace};
use crate::snapshot;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const ACC_A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const ACC_B: &str = "bbbbbbbb-0000-4000-8000-000000000002";
const ORG_A: &str = "cccccccc-0000-4000-8000-000000000003";
const ORG_B: &str = "dddddddd-0000-4000-8000-000000000004";
const ACC_C: &str = "eeeeeeee-0000-4000-8000-00000000000a";
const ORG_C: &str = "ffffffff-0000-4000-8000-00000000000b";
const SID: &str = "local_11111111-0000-4000-8000-000000000005";
const SID2: &str = "local_22222222-0000-4000-8000-000000000006";
const CLI: &str = "33333333-0000-4000-8000-000000000007";

fn read(p: &Path) -> Value {
    serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
}

#[test]
fn transfer_and_switch_end_to_end() {
    let home = std::env::temp_dir().join(format!("ccm-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    unsafe { std::env::set_var("HOME", &home) };
    let data = dirs::config_dir().unwrap().join("Claude");
    assert!(data.starts_with(&home), "fake HOME not honored: {}", data.display());

    let dir_a = data.join("claude-code-sessions").join(ACC_A).join(ORG_A);
    let dir_b = data.join("claude-code-sessions").join(ACC_B).join(ORG_B);
    fs::create_dir_all(&dir_a).unwrap();
    fs::create_dir_all(&dir_b).unwrap();
    fs::write(dir_a.join(format!("{SID}.json")), json!({
        "sessionId": SID, "cliSessionId": CLI, "lastAssistantCliSessionId": CLI,
        "title": "Hello", "cwd": "/x", "priorCliSessionIds": ["old"], "isArchived": false
    }).to_string()).unwrap();
    fs::write(dir_a.join(format!("{SID2}.json")), json!({ "sessionId": SID2, "title": "Archived one", "isArchived": true }).to_string()).unwrap();
    fs::write(dir_a.join("archived-sessions.idx"), json!({ "v": 1, "archived": [SID2] }).to_string()).unwrap();
    fs::write(dir_b.join(format!("deleted_{}", SID2.trim_start_matches("local_"))), "123").unwrap();

    let project = home.join(".claude/projects/-x");
    fs::create_dir_all(project.join(CLI).join("subagents")).unwrap();
    fs::write(project.join(format!("{CLI}.jsonl")), format!("{{\"sessionId\":\"{CLI}\"}}\n")).unwrap();
    fs::write(project.join(CLI).join("subagents/a.jsonl"), "x").unwrap();

    let a = Workspace { account_id: ACC_A.into(), org_id: ORG_A.into() };
    let b = Workspace { account_id: ACC_B.into(), org_id: ORG_B.into() };
    let backups = home.join("backups");

    // Listing
    let list = sessions::list_workspaces().unwrap();
    let la = list.iter().find(|w| w.workspace == a).unwrap();
    assert_eq!(la.sessions.len(), 2);
    assert!(la.sessions.iter().any(|s| s.id == SID && s.has_transcript));
    assert!(la.sessions.iter().any(|s| s.id == SID2 && s.archived));

    // Copy: new ids, duplicated transcript, original untouched
    let new_id = sessions::transfer(&a, SID, &b, TransferMode::Copy, &backups.join("1")).unwrap();
    assert_ne!(new_id, SID);
    let copied = read(&dir_b.join(format!("{new_id}.json")));
    let new_cli = copied["cliSessionId"].as_str().unwrap();
    assert_ne!(new_cli, CLI);
    assert_eq!(copied["lastAssistantCliSessionId"], new_cli);
    assert!(copied.get("priorCliSessionIds").is_none());
    let new_transcript = fs::read_to_string(project.join(format!("{new_cli}.jsonl"))).unwrap();
    assert!(new_transcript.contains(new_cli) && !new_transcript.contains(CLI));
    assert!(project.join(new_cli).join("subagents/a.jsonl").is_file());
    assert!(dir_a.join(format!("{SID}.json")).is_file());

    // Move: archived state follows, deletion marker in target removed, backup written
    assert_eq!(sessions::transfer(&a, SID2, &b, TransferMode::Move, &backups.join("2")).unwrap(), SID2);
    assert!(!dir_a.join(format!("{SID2}.json")).exists());
    assert!(dir_b.join(format!("{SID2}.json")).is_file());
    assert_eq!(read(&dir_a.join("archived-sessions.idx"))["archived"], json!([]));
    assert_eq!(read(&dir_b.join("archived-sessions.idx"))["archived"], json!([SID2]));
    assert!(!dir_b.join(format!("deleted_{}", SID2.trim_start_matches("local_"))).exists());
    assert!(backups.join("2/sources.json").is_file());

    // Errors: moving onto an existing id, path traversal, same workspace
    assert!(sessions::transfer(&b, SID2, &b, TransferMode::Move, &backups.join("3")).is_err());
    assert!(sessions::transfer(&a, "local_../../x", &b, TransferMode::Copy, &backups.join("4")).is_err());
    fs::write(dir_a.join(format!("{SID2}.json")), "{}").unwrap();
    assert!(sessions::transfer(&b, SID2, &a, TransferMode::Move, &backups.join("5")).is_err());

    // Bulk: a bad id and a repeated id do not stop or duplicate the rest
    let sid3 = "local_44444444-0000-4000-8000-000000000008";
    let missing = "local_55555555-0000-4000-8000-000000000009";
    fs::write(dir_a.join(format!("{sid3}.json")), json!({ "sessionId": sid3, "title": "Third" }).to_string()).unwrap();
    let ids: Vec<String> = [SID, missing, sid3, SID].map(String::from).to_vec();
    let c = Workspace { account_id: ACC_C.into(), org_id: ORG_C.into() };
    let dir_c = data.join("claude-code-sessions").join(ACC_C).join(ORG_C);
    let report = sessions::transfer_many(&a, &ids, &c, TransferMode::Move, &backups, 7);
    assert_eq!(report.done, [SID, sid3]);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].session_id, missing);
    assert!(dir_c.join(format!("{SID}.json")).is_file(), "an account with no folder yet can receive");
    assert!(!dir_a.join(format!("{sid3}.json")).exists());
    assert!(backups.join(format!("7-{SID}/sources.json")).is_file());
    let report = sessions::transfer_many(&c, &[SID.into(), SID.into()], &b, TransferMode::Copy, &backups, 8);
    assert_eq!(report.done.len(), 1);

    // Login snapshots
    let snaps = home.join("snapshots");
    let config = data.join("config.json");
    fs::write(&config, json!({ "lastKnownAccountUuid": ACC_A, "oauth:tokenCache": "tokA", "locale": "en" }).to_string()).unwrap();
    fs::write(data.join("Cookies"), "cookiesA").unwrap();
    snapshot::save_current(&data, &snaps).unwrap();

    // User signs in to B by hand, then saves B.
    fs::write(&config, json!({ "lastKnownAccountUuid": ACC_B, "oauth:tokenCache": "tokB", "locale": "en" }).to_string()).unwrap();
    fs::write(data.join("Cookies"), "cookiesB").unwrap();
    snapshot::save_current(&data, &snaps).unwrap();
    assert_eq!(snapshot::list(&snaps).unwrap().len(), 2);

    snapshot::switch_to(&data, &snaps, ACC_A).unwrap();
    let c = read(&config);
    assert_eq!(c["lastKnownAccountUuid"], ACC_A);
    assert_eq!(c["oauth:tokenCache"], "tokA");
    assert_eq!(c["locale"], "en");
    assert_eq!(fs::read_to_string(data.join("Cookies")).unwrap(), "cookiesA");
    assert!(snapshot::switch_to(&data, &snaps, ACC_A).is_err(), "already active");

    snapshot::switch_to(&data, &snaps, ACC_B).unwrap();
    assert_eq!(fs::read_to_string(data.join("Cookies")).unwrap(), "cookiesB");

    // Three accounts: every switch keeps the login that was current, including rotated tokens.
    let sign_in = |account: &str, org: &str, token: &str| {
        fs::write(&config, json!({
            "lastKnownAccountUuid": account, "lastActiveOrgUuid": org, "oauth:tokenCache": token,
            "windowSizeWasSignedIn": true, "locale": "en"
        }).to_string()).unwrap();
        fs::write(data.join("Cookies"), format!("cookies-{token}")).unwrap();
    };
    let token = || read(&config)["oauth:tokenCache"].clone();
    sign_in(ACC_B, ORG_B, "tokB2");
    snapshot::sign_out_locally(&data, &snaps).unwrap();
    assert_eq!(snapshot::active_login(&data).unwrap(), None);
    assert!(!data.join("Cookies").exists());
    assert_eq!(read(&config)["locale"], "en");
    sign_in(ACC_C, ORG_C, "tokC");
    snapshot::switch_to(&data, &snaps, ACC_A).unwrap();
    assert_eq!(token(), "tokA");
    snapshot::switch_to(&data, &snaps, ACC_C).unwrap();
    assert_eq!(token(), "tokC", "C was saved by the switch away from it");
    snapshot::switch_to(&data, &snaps, ACC_B).unwrap();
    assert_eq!(token(), "tokB2", "B was saved again by Add account");
    let saved = snapshot::list(&snaps).unwrap();
    assert_eq!(saved.len(), 3);
    assert_eq!(saved.iter().find(|s| s.account_id == ACC_C).unwrap().org_id.as_deref(), Some(ORG_C));

    // Signed out inside Claude: the account id stays in config, but the good snapshot must survive.
    fs::write(&config, json!({
        "lastKnownAccountUuid": ACC_B, "oauth:tokenCache": "stale", "windowSizeWasSignedIn": false
    }).to_string()).unwrap();
    assert!(snapshot::save_current(&data, &snaps).is_err());
    snapshot::switch_to(&data, &snaps, ACC_B).unwrap();
    assert_eq!(token(), "tokB2");

    // A target that cannot be applied leaves the current login in place.
    fs::write(snaps.join(ACC_C).join("auth.json"), "not json").unwrap();
    assert!(snapshot::switch_to(&data, &snaps, ACC_C).is_err());
    assert_eq!(token(), "tokB2");
    assert_eq!(fs::read_to_string(data.join("Cookies")).unwrap(), "cookies-tokB2");

    // Same when it fails halfway, after the cookies were already replaced.
    fs::write(snaps.join(ACC_C).join("auth.json"), "{}").unwrap();
    let unreadable = snaps.join(ACC_C).join("IndexedDB");
    fs::write(&unreadable, "x").unwrap();
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(snapshot::switch_to(&data, &snaps, ACC_C).is_err());
    assert_eq!(token(), "tokB2");
    assert_eq!(fs::read_to_string(data.join("Cookies")).unwrap(), "cookies-tokB2");

    // Own window (main is on B): signed in as A, and sharing the conversation list
    let window = home.join("windows").join(ACC_A);
    fs::write(data.join("claude_desktop_config.json"), "{}").unwrap();
    snapshot::prepare_window(&data, &snaps, &window, ACC_A).unwrap();
    assert_eq!(snapshot::active_login(&window).unwrap().unwrap().account_id, ACC_A);
    assert_eq!(fs::read_to_string(window.join("Cookies")).unwrap(), "cookiesA");
    assert!(window.join("claude_desktop_config.json").is_file());
    assert_eq!(
        fs::canonicalize(window.join("claude-code-sessions")).unwrap(),
        fs::canonicalize(data.join("claude-code-sessions")).unwrap()
    );
    assert_eq!(token(), "tokB2", "the main login is untouched");
    assert!(snapshot::prepare_window(&data, &snaps, &home.join("w"), ACC_B).is_err(), "B is open in main");
    assert!(snapshot::prepare_window(&data, &snaps, &home.join("w"), "../x").is_err());

    // The window renews its token: reopening keeps it, and switching main to A gets it.
    let renew = |token: &str| {
        let mut c = read(&window.join("config.json"));
        c["oauth:tokenCache"] = json!(token);
        fs::write(window.join("config.json"), c.to_string()).unwrap();
    };
    renew("tokA2");
    snapshot::prepare_window(&data, &snaps, &window, ACC_A).unwrap();
    assert_eq!(read(&window.join("config.json"))["oauth:tokenCache"], "tokA2");
    snapshot::save_window(&snaps, &window, ACC_A).unwrap();
    snapshot::switch_to(&data, &snaps, ACC_A).unwrap();
    assert_eq!(token(), "tokA2");

    // Main renews it in turn: the window's copy is now the old one and must not win.
    std::thread::sleep(std::time::Duration::from_millis(5));
    sign_in(ACC_A, ORG_A, "tokA3");
    snapshot::switch_to(&data, &snaps, ACC_B).unwrap();
    snapshot::save_window(&snaps, &window, ACC_A).unwrap();
    snapshot::prepare_window(&data, &snaps, &window, ACC_A).unwrap();
    assert_eq!(read(&window.join("config.json"))["oauth:tokenCache"], "tokA3");

    fs::remove_dir_all(&home).unwrap();
}
