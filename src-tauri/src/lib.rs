mod claude;
mod error;
mod fsutil;
mod sessions;
mod snapshot;

use error::{AppError, AppResult};
use serde::Serialize;
use sessions::{TransferMode, TransferReport, Workspace, WorkspaceListing};
use snapshot::{ActiveLogin, SnapshotInfo};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

/// Only one change to Claude's files at a time; a second click while one runs gets `Busy`.
static BUSY: Mutex<()> = Mutex::new(());

fn exclusive<T>(op: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    let _guard = BUSY.try_lock().map_err(|_| AppError::Busy)?;
    op()
}

fn app_dir(app: &AppHandle, sub: &str) -> AppResult<PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::NotFound(format!("app data folder ({e})")))?
        .join(sub);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn settings_file(app: &AppHandle) -> AppResult<PathBuf> {
    Ok(app_dir(app, "")?.join("nicknames.json"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Overview {
    workspaces: Vec<WorkspaceListing>,
    active: Option<ActiveLogin>,
    snapshots: Vec<SnapshotInfo>,
    nicknames: HashMap<String, String>,
    claude_running: bool,
}

#[tauri::command(async)]
fn overview(app: AppHandle) -> AppResult<Overview> {
    let nicknames = match std::fs::read(settings_file(&app)?) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
        Err(e) => return Err(e.into()),
    };
    Ok(Overview {
        workspaces: sessions::list_workspaces()?,
        active: snapshot::active_login()?,
        snapshots: snapshot::list(&app_dir(&app, "snapshots")?)?,
        nicknames,
        claude_running: claude::is_running()?,
    })
}

#[tauri::command(async)]
fn set_nickname(app: AppHandle, account_id: String, nickname: String) -> AppResult<()> {
    exclusive(|| {
        let path = settings_file(&app)?;
        let mut names: HashMap<String, String> = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(_) => HashMap::new(),
        };
        match nickname.trim() {
            "" => names.remove(&account_id),
            name => names.insert(account_id, name.to_string()),
        };
        fsutil::write_atomic(&path, &serde_json::to_vec_pretty(&names)?)
    })
}

#[tauri::command(async)]
fn transfer(
    app: AppHandle,
    from: Workspace,
    session_ids: Vec<String>,
    to: Workspace,
    mode: TransferMode,
) -> AppResult<TransferReport> {
    exclusive(|| {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let backups = app_dir(&app, "backups")?;
        claude::with_claude_closed(|| Ok(sessions::transfer_many(&from, &session_ids, &to, mode, &backups, stamp)))
    })
}

#[tauri::command(async)]
fn save_login(app: AppHandle) -> AppResult<SnapshotInfo> {
    exclusive(|| {
        let dir = app_dir(&app, "snapshots")?;
        claude::with_claude_closed(|| snapshot::save_current(&dir))
    })
}

#[tauri::command(async)]
fn switch_account(app: AppHandle, account_id: String) -> AppResult<()> {
    exclusive(|| {
        let dir = app_dir(&app, "snapshots")?;
        claude::with_claude_closed(|| snapshot::switch_to(&dir, &account_id))
    })
}

/// Leaves Claude open on its sign-in screen, whether or not it was running before.
#[tauri::command(async)]
fn add_account(app: AppHandle) -> AppResult<()> {
    exclusive(|| {
        let dir = app_dir(&app, "snapshots")?;
        let was_running = claude::is_running()?;
        claude::with_claude_closed(|| snapshot::sign_out_locally(&dir))?;
        if was_running { Ok(()) } else { claude::launch() }
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![overview, set_nickname, transfer, save_login, switch_account, add_account])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

// The end-to-end test points HOME at a temp folder; Windows ignores HOME for these paths.
#[cfg(all(test, unix))]
mod tests;
