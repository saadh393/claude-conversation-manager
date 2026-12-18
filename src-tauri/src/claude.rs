//! Where the Claude desktop app keeps its data, and how to quit / relaunch it.

use crate::error::{AppError, AppResult};
use std::path::PathBuf;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

const QUIT_TIMEOUT: Duration = Duration::from_secs(20);

/// macOS: ~/Library/Application Support/Claude, Windows: %APPDATA%\Claude, Linux: ~/.config/Claude
pub fn desktop_data_dir() -> AppResult<PathBuf> {
    let dir = dirs::config_dir()
        .ok_or_else(|| AppError::NotFound("system config directory".into()))?
        .join("Claude");
    if !dir.is_dir() {
        return Err(AppError::NotFound(format!(
            "Claude desktop data folder at {}",
            dir.display()
        )));
    }
    Ok(dir)
}

pub fn sessions_root() -> AppResult<PathBuf> {
    Ok(desktop_data_dir()?.join("claude-code-sessions"))
}

/// Folder holding CLI transcripts: $CLAUDE_CONFIG_DIR/projects or ~/.claude/projects.
pub fn cli_projects_dir() -> AppResult<PathBuf> {
    let base = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => dirs::home_dir()
            .ok_or_else(|| AppError::NotFound("home directory".into()))?
            .join(".claude"),
    };
    Ok(base.join("projects"))
}

#[cfg(target_os = "macos")]
const BUNDLE_ID: &str = "com.anthropic.claudefordesktop";

#[cfg(target_os = "macos")]
pub fn is_running() -> AppResult<bool> {
    let out = Command::new("osascript")
        .args(["-e", &format!("application id \"{BUNDLE_ID}\" is running")])
        .output()?;
    if !out.status.success() {
        return Err(AppError::Process(String::from_utf8_lossy(&out.stderr).into()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim() == "true")
}

#[cfg(target_os = "macos")]
fn request_quit(_force: bool) -> AppResult<()> {
    Command::new("osascript")
        .args(["-e", &format!("tell application id \"{BUNDLE_ID}\" to quit")])
        .status()?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn launch() -> AppResult<()> {
    let status = Command::new("open").args(["-b", BUNDLE_ID]).status()?;
    if !status.success() {
        return Err(AppError::Process("could not open the Claude app".into()));
    }
    Ok(())
}

#[cfg(windows)]
pub fn is_running() -> AppResult<bool> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq claude.exe", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .to_lowercase()
        .contains("claude.exe"))
}

#[cfg(windows)]
fn request_quit(force: bool) -> AppResult<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut args = vec!["/IM", "claude.exe", "/T"];
    if force {
        args.push("/F");
    }
    Command::new("taskkill")
        .args(&args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    Ok(())
}

#[cfg(windows)]
pub fn launch() -> AppResult<()> {
    let exe = dirs::data_local_dir()
        .map(|d| d.join("AnthropicClaude").join("claude.exe"))
        .filter(|p| p.is_file())
        .ok_or_else(|| {
            AppError::NotFound("claude.exe in %LOCALAPPDATA%\\AnthropicClaude".into())
        })?;
    Command::new(exe).spawn()?;
    Ok(())
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn is_running() -> AppResult<bool> {
    Err(AppError::Unsupported)
}
#[cfg(not(any(target_os = "macos", windows)))]
fn request_quit(_force: bool) -> AppResult<()> {
    Err(AppError::Unsupported)
}
#[cfg(not(any(target_os = "macos", windows)))]
pub fn launch() -> AppResult<()> {
    Err(AppError::Unsupported)
}

fn wait_until_closed(timeout: Duration) -> AppResult<bool> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if !is_running()? {
            // Give Electron a moment to release file locks after the process exits.
            sleep(Duration::from_millis(500));
            return Ok(true);
        }
        sleep(Duration::from_millis(300));
    }
    Ok(false)
}

/// Quit Claude gracefully. On Windows the app may hide in the tray instead of
/// exiting, so a forced kill follows the graceful attempt there.
pub fn quit() -> AppResult<()> {
    request_quit(false)?;
    if wait_until_closed(QUIT_TIMEOUT)? {
        return Ok(());
    }
    if cfg!(windows) {
        request_quit(true)?;
        if wait_until_closed(Duration::from_secs(5))? {
            return Ok(());
        }
    }
    Err(AppError::Process(
        "Claude did not quit in time; close it yourself and try again".into(),
    ))
}

/// Run `op` with Claude closed, then reopen Claude if it was open before.
/// Claude rewrites its session and login files while running, so every
/// change to them must happen while it is closed.
pub fn with_claude_closed<T>(op: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    let was_running = is_running()?;
    if was_running {
        quit()?;
    }
    let result = op();
    if was_running {
        // Reopen even when `op` failed so the user is never left without Claude.
        let relaunch = launch();
        let value = result?;
        relaunch?;
        return Ok(value);
    }
    result
}
