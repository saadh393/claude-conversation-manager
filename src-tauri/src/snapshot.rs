//! Login snapshots: save the Claude desktop app's sign-in state per account and swap it back in.
//!
//! The sign-in lives in the app's Chromium storage (cookies, local/session storage, IndexedDB)
//! plus encrypted token entries in config.json. The encryption key is per machine (Keychain on
//! macOS, DPAPI on Windows), so a snapshot only works on the machine that saved it.
//! Unofficial: a Claude update that moves the sign-in elsewhere will need changes here.

use crate::claude::desktop_data_dir;
use crate::error::{AppError, AppResult};
use crate::fsutil::{remove_path, replace_with_copy, write_atomic};
use serde::Serialize;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const STORAGE_PATHS: &[&str] = &["Cookies", "Cookies-journal", "Local Storage", "Session Storage", "IndexedDB"];
const CONFIG_KEYS: &[&str] = &["oauth:tokenCache", "oauth:tokenCacheV2", "lastKnownAccountUuid", "lastActiveOrgUuid"];
const AUTH_FILE: &str = "auth.json";
const META_FILE: &str = "meta.json";

#[derive(Debug, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotInfo {
    pub account_id: String,
    pub saved_at: u64,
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

/// The account Claude is signed in to right now, per its config.json.
pub fn active_account() -> AppResult<Option<String>> {
    let config = read_config(&desktop_data_dir()?)?;
    Ok(config
        .get("lastKnownAccountUuid")
        .and_then(Value::as_str)
        .filter(|id| Uuid::parse_str(id).is_ok())
        .map(str::to_string))
}

pub fn list(snapshots_dir: &Path) -> AppResult<Vec<SnapshotInfo>> {
    if !snapshots_dir.is_dir() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for entry in fs::read_dir(snapshots_dir)? {
        let meta = entry?.path().join(META_FILE);
        if let Ok(bytes) = fs::read(&meta) {
            out.push(serde_json::from_slice(&bytes)?);
        }
    }
    Ok(out)
}

/// Save the current sign-in as the snapshot for the active account. Caller must close Claude first.
pub fn save_current(snapshots_dir: &Path) -> AppResult<SnapshotInfo> {
    let data_dir = desktop_data_dir()?;
    let config = read_config(&data_dir)?;
    let account_id = active_account()?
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
        let info = SnapshotInfo { account_id: account_id.clone(), saved_at: now_ms() };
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

fn restore(snapshot_dir: &Path) -> AppResult<()> {
    let data_dir = desktop_data_dir()?;
    let auth: Map<String, Value> = serde_json::from_slice(&fs::read(snapshot_dir.join(AUTH_FILE))?)?;

    for name in STORAGE_PATHS {
        let saved = snapshot_dir.join(name);
        let live = data_dir.join(name);
        if saved.exists() {
            replace_with_copy(&saved, &live)?;
        } else {
            remove_path(&live)?;
        }
    }
    // Patch only the sign-in keys so the rest of Claude's settings stay as they are.
    let mut config = read_config(&data_dir)?;
    for key in CONFIG_KEYS {
        match auth.get(*key) {
            Some(v) => config.insert(key.to_string(), v.clone()),
            None => config.remove(*key),
        };
    }
    write_atomic(&data_dir.join("config.json"), &serde_json::to_vec_pretty(&Value::Object(config))?)
}

/// Switch Claude to `target_account`. Caller must close Claude first.
/// The current account is saved first: it keeps its snapshot fresh (sign-in tokens rotate)
/// and doubles as the backup if the restore fails.
pub fn switch_to(snapshots_dir: &Path, target_account: &str) -> AppResult<()> {
    Uuid::parse_str(target_account)
        .map_err(|_| AppError::Invalid(format!("account id '{target_account}'")))?;
    let target_dir: PathBuf = snapshots_dir.join(target_account);
    if !target_dir.join(META_FILE).is_file() {
        return Err(AppError::NotFound(format!(
            "a saved login for account {target_account}; sign in to it once and click Save login"
        )));
    }
    let current = active_account()?;
    if current.as_deref() == Some(target_account) {
        return Err(AppError::Conflict("that account is already active".into()));
    }
    if current.is_some() {
        save_current(snapshots_dir)?;
    }
    restore(&target_dir)
}
