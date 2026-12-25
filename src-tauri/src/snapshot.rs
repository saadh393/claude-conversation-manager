//! Login snapshots: save the Claude desktop app's sign-in state per account and swap it back in.
//!
//! The sign-in lives in the app's Chromium storage (cookies, local/session storage, IndexedDB)
//! plus encrypted token entries in config.json. The encryption key is per machine (Keychain on
//! macOS, DPAPI on Windows), so a snapshot only works on the machine that saved it.
//! Unofficial: a Claude update that moves the sign-in elsewhere will need changes here.

use crate::claude::SESSIONS_DIR;
use crate::error::{AppError, AppResult};
use crate::fsutil::{link_dir, remove_path, replace_with_copy, write_atomic};
use serde::Serialize;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Cookies live in "Network" on Windows and next to the others on macOS.
const STORAGE_PATHS: &[&str] = &["Network", "Cookies", "Cookies-journal", "Local Storage", "Session Storage", "IndexedDB"];
const TOKEN_KEYS: &[&str] = &["oauth:tokenCache", "oauth:tokenCacheV2"];
const ACCOUNT_KEY: &str = "lastKnownAccountUuid";
const ORG_KEY: &str = "lastActiveOrgUuid";
/// Claude sets this to false on sign-out, while the account id above stays behind.
const SIGNED_IN_KEY: &str = "windowSizeWasSignedIn";
const CONFIG_KEYS: &[&str] = &[TOKEN_KEYS[0], TOKEN_KEYS[1], ACCOUNT_KEY, ORG_KEY, SIGNED_IN_KEY];
const AUTH_FILE: &str = "auth.json";
const META_FILE: &str = "meta.json";

#[derive(Debug, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotInfo {
    pub account_id: String,
    pub saved_at: u64,
    /// The organization the account was using, so it can receive conversations before it has any.
    /// Missing from snapshots saved by v0.1; `list` fills it in.
    #[serde(default)]
    pub org_id: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveLogin {
    pub account_id: String,
    pub org_id: Option<String>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn read_config(data_dir: &Path) -> AppResult<Map<String, Value>> {
    match serde_json::from_slice(&fs::read(data_dir.join("config.json"))?)? {
        Value::Object(map) => Ok(map),
        _ => Err(AppError::Invalid("Claude config.json is not a JSON object".into())),
    }
}

fn uuid_field(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(Value::as_str).filter(|id| Uuid::parse_str(id).is_ok()).map(str::to_string)
}

/// The account signed in to the Claude that uses `data_dir`, or None when it is signed out.
/// The account id alone is not enough: Claude keeps it after a sign-out, and saving in that
/// state would replace a working snapshot with a signed-out one.
pub fn active_login(data_dir: &Path) -> AppResult<Option<ActiveLogin>> {
    let config = read_config(data_dir)?;
    let has_token = TOKEN_KEYS.iter().any(|k| config.get(*k).and_then(Value::as_str).is_some_and(|t| !t.is_empty()));
    let signed_out = config.get(SIGNED_IN_KEY) == Some(&Value::Bool(false));
    if !has_token || signed_out {
        return Ok(None);
    }
    Ok(uuid_field(&config, ACCOUNT_KEY)
        .map(|account_id| ActiveLogin { account_id, org_id: uuid_field(&config, ORG_KEY) }))
}

pub fn list(snapshots_dir: &Path) -> AppResult<Vec<SnapshotInfo>> {
    if !snapshots_dir.is_dir() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for entry in fs::read_dir(snapshots_dir)? {
        let dir = entry?.path();
        // Skips `<accountId>.tmp`, left behind if the app was killed while saving.
        if !dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| Uuid::parse_str(n).is_ok()) {
            continue;
        }
        let Ok(bytes) = fs::read(dir.join(META_FILE)) else { continue };
        let mut info: SnapshotInfo = serde_json::from_slice(&bytes)?;
        if info.org_id.is_none() {
            let auth: Map<String, Value> = serde_json::from_slice(&fs::read(dir.join(AUTH_FILE))?)?;
            info.org_id = uuid_field(&auth, ORG_KEY);
        }
        out.push(info);
    }
    Ok(out)
}

/// Save the current sign-in as the snapshot for the active account. Caller must close Claude first.
pub fn save_current(data_dir: &Path, snapshots_dir: &Path) -> AppResult<SnapshotInfo> {
    let config = read_config(data_dir)?;
    let ActiveLogin { account_id, org_id } = active_login(data_dir)?
        .ok_or_else(|| AppError::NotFound("a signed-in account in Claude (sign in first)".into()))?;

    // Build in a temp folder and swap it in, so a failed save never destroys the old snapshot.
    let final_dir = snapshots_dir.join(&account_id);
    let tmp_dir = snapshots_dir.join(format!("{account_id}.tmp"));
    remove_path(&tmp_dir)?;
    fs::create_dir_all(&tmp_dir)?;
    let result = (|| {
        for name in STORAGE_PATHS {
            let src = data_dir.join(name);
            if src.exists() {
                replace_with_copy(&src, &tmp_dir.join(name))?;
            }
        }
        let auth: Map<String, Value> = CONFIG_KEYS
            .iter()
            .filter_map(|k| config.get(*k).map(|v| (k.to_string(), v.clone())))
            .collect();
        fs::write(tmp_dir.join(AUTH_FILE), serde_json::to_vec_pretty(&auth)?)?;
        let info = SnapshotInfo { account_id: account_id.clone(), saved_at: now_ms(), org_id };
        fs::write(tmp_dir.join(META_FILE), serde_json::to_vec_pretty(&info)?)?;
        remove_path(&final_dir)?;
        fs::rename(&tmp_dir, &final_dir)?;
        Ok(info)
    })();
    if result.is_err() {
        let _ = remove_path(&tmp_dir);
    }
    result
}

/// Replace Claude's sign-in with the one in `snapshot_dir`, or with nothing (signed out) for None.
fn apply(data_dir: &Path, snapshot_dir: Option<&Path>) -> AppResult<()> {
    let auth: Map<String, Value> = match snapshot_dir {
        Some(dir) => serde_json::from_slice(&fs::read(dir.join(AUTH_FILE))?)?,
        None => Map::new(),
    };

    for name in STORAGE_PATHS {
        let live = data_dir.join(name);
        match snapshot_dir.map(|dir| dir.join(name)).filter(|saved| saved.exists()) {
            Some(saved) => replace_with_copy(&saved, &live)?,
            None => remove_path(&live)?,
        }
    }
    // Patch only the sign-in keys so the rest of Claude's settings stay as they are.
    let mut config = read_config(data_dir)?;
    for key in CONFIG_KEYS {
        match auth.get(*key) {
            Some(v) => config.insert(key.to_string(), v.clone()),
            None => config.remove(*key),
        };
    }
    write_atomic(&data_dir.join("config.json"), &serde_json::to_vec_pretty(&Value::Object(config))?)
}

/// Save the current login, then apply `target`. Nothing changes if the save fails, and the
/// saved login is put back if applying the target fails halfway.
fn save_then_apply(data_dir: &Path, snapshots_dir: &Path, target: Option<&Path>) -> AppResult<()> {
    let saved = match active_login(data_dir)? {
        Some(_) => Some(save_current(data_dir, snapshots_dir)?),
        None => None,
    };
    apply(data_dir, target).map_err(|e| match saved.map(|s| apply(data_dir, Some(&snapshots_dir.join(s.account_id)))) {
        Some(Err(undo)) => AppError::Invalid(format!(
            "the login could not be swapped ({e}) and the previous one could not be put back ({undo}); it is still saved, so switch to it again"
        )),
        _ => e,
    })
}

fn saved_dir(snapshots_dir: &Path, account: &str) -> AppResult<PathBuf> {
    Uuid::parse_str(account).map_err(|_| AppError::Invalid(format!("account id '{account}'")))?;
    let dir = snapshots_dir.join(account);
    if !dir.join(META_FILE).is_file() {
        return Err(AppError::NotFound(format!("a saved login for account {account}; sign in to it once and click Save login")));
    }
    Ok(dir)
}

/// Switch Claude to `target_account`, saving the current login first. Caller must close Claude first.
pub fn switch_to(data_dir: &Path, snapshots_dir: &Path, target_account: &str) -> AppResult<()> {
    let target_dir = saved_dir(snapshots_dir, target_account)?;
    if active_login(data_dir)?.is_some_and(|a| a.account_id == target_account) {
        return Err(AppError::Conflict("that account is already active".into()));
    }
    save_then_apply(data_dir, snapshots_dir, Some(&target_dir))
}

/// Save the current login and leave Claude signed out, ready for another account to sign in.
/// Unlike signing out inside Claude, this does not cancel the saved login. Caller must close Claude first.
pub fn sign_out_locally(data_dir: &Path, snapshots_dir: &Path) -> AppResult<()> {
    save_then_apply(data_dir, snapshots_dir, None)
}

/// Holds the `saved_at` of the snapshot a window's login came from. While it still matches the
/// snapshot, the window has the newest tokens; when it does not, the snapshot is newer.
const WINDOW_LOGIN_FILE: &str = "ccm-login.json";

fn window_has_newest(window_dir: &Path, snapshot_dir: &Path, account: &str) -> AppResult<bool> {
    let Ok(stamp) = fs::read(window_dir.join(WINDOW_LOGIN_FILE)) else { return Ok(false) };
    let saved: SnapshotInfo = serde_json::from_slice(&fs::read(snapshot_dir.join(META_FILE))?)?;
    Ok(serde_json::from_slice::<u64>(&stamp)? == saved.saved_at
        && active_login(window_dir)?.is_some_and(|a| a.account_id == account))
}

fn mark_window(window_dir: &Path, saved_at: u64) -> AppResult<()> {
    write_atomic(&window_dir.join(WINDOW_LOGIN_FILE), &serde_json::to_vec(&saved_at)?)
}

/// Get `window_dir` ready to open as `account`: signed in, and showing the same conversations as
/// the main app. The window must be closed.
pub fn prepare_window(main_dir: &Path, snapshots_dir: &Path, window_dir: &Path, account: &str) -> AppResult<()> {
    if active_login(main_dir)?.is_some_and(|a| a.account_id == account) {
        return Err(AppError::Conflict("that account is already open in the main window".into()));
    }
    let snapshot_dir = saved_dir(snapshots_dir, account)?;
    fs::create_dir_all(window_dir)?;

    if !window_dir.join("config.json").exists() {
        write_atomic(&window_dir.join("config.json"), b"{}")?;
        // Same settings and MCP servers as the main app to start with.
        // Windows keeps the key that decrypts the login in Local State; on macOS it is in the Keychain.
        for name in ["claude_desktop_config.json", "Local State"] {
            let from = main_dir.join(name);
            if from.is_file() {
                fs::copy(&from, window_dir.join(name))?;
            }
        }
    }
    let sessions = main_dir.join(SESSIONS_DIR);
    fs::create_dir_all(&sessions)?;
    link_dir(&sessions, &window_dir.join(SESSIONS_DIR))?;

    if !window_has_newest(window_dir, &snapshot_dir, account)? {
        apply(window_dir, Some(&snapshot_dir))?;
        let saved: SnapshotInfo = serde_json::from_slice(&fs::read(snapshot_dir.join(META_FILE))?)?;
        mark_window(window_dir, saved.saved_at)?;
    }
    Ok(())
}

/// Save the login of a closed window if it is newer than the snapshot, so that the main app
/// can switch to the account without an outdated token.
pub fn save_window(snapshots_dir: &Path, window_dir: &Path, account: &str) -> AppResult<()> {
    let snapshot_dir = snapshots_dir.join(account);
    if snapshot_dir.join(META_FILE).is_file() && window_has_newest(window_dir, &snapshot_dir, account)? {
        mark_window(window_dir, save_current(window_dir, snapshots_dir)?.saved_at)?;
    }
    Ok(())
}
