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
use std::path::{Path, PathBuf};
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

/// Data folder of an account's own Claude window.
/// On Windows it must be outside AppData: the Claude package sees a private copy of anything in there.
fn window_dir(app: &AppHandle, account_id: &str) -> AppResult<PathBuf> {
    uuid::Uuid::parse_str(account_id).map_err(|_| AppError::Invalid(format!("account id '{account_id}'")))?;
    let root = if cfg!(windows) {
        app.path().home_dir().map(|d| d.join(".claude-conversation-manager"))
    } else {
        app.path().app_data_dir()
    };
    Ok(root.map_err(|e| AppError::NotFound(format!("a folder for account windows ({e})")))?.join("windows").join(account_id))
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
    /// Accounts that are open in their own Claude window right now.
    open_windows: Vec<String>,
}

#[tauri::command(async)]
fn overview(app: AppHandle) -> AppResult<Overview> {
    let nicknames = match std::fs::read(settings_file(&app)?) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
        Err(e) => return Err(e.into()),
    };
    let snapshots = snapshot::list(&app_dir(&app, "snapshots")?)?;
    let copies: Vec<_> = claude::running_copies()?.into_iter().map(|(_, dir)| dir).collect();
    let mut open_windows = vec![];
    for s in &snapshots {
        if copies.contains(&Some(window_dir(&app, &s.account_id)?)) {
            open_windows.push(s.account_id.clone());
        }
    }
    Ok(Overview {
        workspaces: sessions::list_workspaces()?,
        active: snapshot::active_login(&claude::desktop_data_dir()?)?,
        snapshots,
        nicknames,
        claude_running: copies.contains(&None),
        open_windows,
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
        // Every copy of Claude that may hold these accounts' lists in memory.
        let windows = [window_dir(&app, &from.account_id)?, window_dir(&app, &to.account_id)?];
        let copies = [None, Some(windows[0].as_path()), Some(windows[1].as_path())];
        let copies = if from.account_id == to.account_id { &copies[..2] } else { &copies[..] };
        claude::with_closed(copies, || Ok(sessions::transfer_many(&from, &session_ids, &to, mode, &backups, stamp)))
    })
}

#[tauri::command(async)]
fn save_login(app: AppHandle) -> AppResult<SnapshotInfo> {
    exclusive(|| {
        let dir = app_dir(&app, "snapshots")?;
        claude::with_closed(&[None], || snapshot::save_current(&claude::desktop_data_dir()?, &dir))
    })
}

#[tauri::command(async)]
fn switch_account(app: AppHandle, account_id: String) -> AppResult<()> {
    exclusive(|| {
        let dir = app_dir(&app, "snapshots")?;
        let window = window_dir(&app, &account_id)?;
        if claude::is_running(Some(&window))? {
            return Err(AppError::Conflict("that account is open in its own window; close that window first".into()));
        }
        snapshot::save_window(&dir, &window, &account_id)?;
        claude::with_closed(&[None], || snapshot::switch_to(&claude::desktop_data_dir()?, &dir, &account_id))
    })
}

/// Leaves Claude open on its sign-in screen, whether or not it was running before.
#[tauri::command(async)]
fn add_account(app: AppHandle) -> AppResult<()> {
    exclusive(|| {
        let dir = app_dir(&app, "snapshots")?;
        let was_running = claude::is_running(None)?;
        claude::with_closed(&[None], || snapshot::sign_out_locally(&claude::desktop_data_dir()?, &dir))?;
        if was_running { Ok(()) } else { claude::launch(None) }
    })
}

/// Open an account in its own Claude window next to the main one, or bring that window to the front.
#[tauri::command(async)]
fn open_window(app: AppHandle, account_id: String) -> AppResult<()> {
    exclusive(|| {
        let window: &Path = &window_dir(&app, &account_id)?;
        if !claude::is_running(Some(window))? {
            let snapshots = app_dir(&app, "snapshots")?;
            snapshot::prepare_window(&claude::desktop_data_dir()?, &snapshots, window, &account_id)?;
        }
        claude::launch(Some(window))
    })
}

#[tauri::command(async)]
fn close_window(app: AppHandle, account_id: String) -> AppResult<()> {
    exclusive(|| {
        let window = window_dir(&app, &account_id)?;
        claude::quit(Some(&window))?;
        snapshot::save_window(&app_dir(&app, "snapshots")?, &window, &account_id)
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![overview, set_nickname, transfer, save_login, switch_account, add_account, open_window, close_window])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

// The end-to-end test points HOME at a temp folder; Windows ignores HOME for these paths.
#[cfg(all(test, unix))]
mod tests;
