//! Where the Claude desktop app keeps its data, and how to quit / relaunch it.
//!
//! Several copies of Claude can run at once when each has its own data folder
//! (`--user-data-dir`). A copy is named by that folder; `None` is the main app.

use crate::error::{AppError, AppResult};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const QUIT_TIMEOUT: Duration = Duration::from_secs(20);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(10);
const DATA_DIR_FLAG: &str = "--user-data-dir=";

/// Folders the main app may use, per install type.
#[cfg(windows)]
fn data_dir_candidates() -> Vec<PathBuf> {
    // The MSIX package redirects AppData to a private folder, and newer versions use Claude-Data.
    const PACKAGES: [&str; 2] = ["Claude_pzs8sxrjxfjjc", "AnthropicPBC.Claude_fnn82j28hfe8t"];
    let mut dirs: Vec<PathBuf> = dirs::config_dir().map(|d| d.join("Claude")).into_iter().collect();
    if let Some(local) = dirs::data_local_dir() {
        dirs.push(local.join("Claude-Data"));
        for package in PACKAGES {
            dirs.push(local.join("Claude-Data").join(package));
            dirs.push(local.join("Packages").join(package).join("LocalCache/Roaming/Claude"));
        }
    }
    dirs
}

/// macOS: ~/Library/Application Support/Claude, Linux: ~/.config/Claude
#[cfg(not(windows))]
fn data_dir_candidates() -> Vec<PathBuf> {
    dirs::config_dir().map(|d| d.join("Claude")).into_iter().collect()
}

/// The main app's data folder. An update can leave an old one behind, so the one written last wins.
pub fn desktop_data_dir() -> AppResult<PathBuf> {
    data_dir_candidates()
        .into_iter()
        .filter(|d| d.is_dir())
        .max_by_key(|d| d.join("config.json").metadata().and_then(|m| m.modified()).ok())
        .ok_or_else(|| AppError::NotFound("the Claude desktop data folder; open Claude once first".into()))
}

pub const SESSIONS_DIR: &str = "claude-code-sessions";

pub fn sessions_root() -> AppResult<PathBuf> {
    Ok(desktop_data_dir()?.join(SESSIONS_DIR))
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

/// Is this the Claude desktop app, and not a helper or the Claude Code command line (also claude.exe)?
#[cfg(target_os = "macos")]
fn is_desktop_exe(exe: &Path) -> bool {
    exe.ends_with("Claude.app/Contents/MacOS/Claude")
}

#[cfg(any(windows, test))]
fn is_windows_desktop_exe(exe: &str) -> bool {
    let exe = exe.to_lowercase().replace('/', "\\");
    let packaged = exe.split_once("\\windowsapps\\").is_some_and(|(_, rest)| {
        rest.starts_with("claude_") || rest.starts_with("anthropicpbc.claude_")
    });
    exe.ends_with("\\claude.exe") && (packaged || exe.contains("\\anthropicclaude\\")) && !exe.contains("\\claude-code\\")
}

#[cfg(windows)]
fn is_desktop_exe(exe: &Path) -> bool {
    is_windows_desktop_exe(&exe.to_string_lossy())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn is_desktop_exe(_exe: &Path) -> bool {
    false
}

/// Every running copy of Claude: its main process and the data folder it was given (None for the main app).
pub fn running_copies() -> AppResult<Vec<(Pid, Option<PathBuf>)>> {
    let mut system = System::new().map_err(|e| AppError::Process(format!("could not list running apps ({e})")))?;
    let what = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always).with_cmd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
    let copies = system
        .processes()
        .values()
        .filter(|p| p.exe().is_some_and(is_desktop_exe))
        .filter_map(|p| {
            let args: Vec<_> = p.cmd().iter().map(|a| a.to_string_lossy()).collect();
            let helper = args.iter().any(|a| a.starts_with("--type="));
            let dir = args.iter().find_map(|a| a.strip_prefix(DATA_DIR_FLAG)).map(PathBuf::from);
            (!helper).then_some((p.pid(), dir))
        })
        .collect();
    Ok(copies)
}

fn find(data_dir: Option<&Path>) -> AppResult<Vec<Pid>> {
    Ok(running_copies()?.into_iter().filter(|(_, dir)| dir.as_deref() == data_dir).map(|(pid, _)| pid).collect())
}

pub fn is_running(data_dir: Option<&Path>) -> AppResult<bool> {
    Ok(!find(data_dir)?.is_empty())
}

#[cfg(target_os = "macos")]
const BUNDLE_ID: &str = "com.anthropic.claudefordesktop";

/// Same as choosing Quit in that copy's menu. By process id, because every copy has the same bundle id.
#[cfg(target_os = "macos")]
fn request_quit(pid: Pid, _force: bool) -> AppResult<()> {
    let script = format!(
        "ObjC.import('AppKit'); $.NSRunningApplication.runningApplicationWithProcessIdentifier({pid}).terminate"
    );
    // Its exit code is not checked: it also fails when the app has just quit by itself, and
    // `quit` reports an app that stays open.
    Command::new("osascript").args(["-l", "JavaScript", "-e", &script]).output()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn start(data_dir: Option<&Path>) -> AppResult<()> {
    // -n, or macOS would only bring another running copy to the front.
    let mut open = Command::new("open");
    open.args(["-n", "-b", BUNDLE_ID]);
    if let Some(dir) = data_dir {
        open.arg("--args").arg(format!("{DATA_DIR_FLAG}{}", dir.display()));
    }
    if !open.status()?.success() {
        return Err(AppError::Process("could not open the Claude app".into()));
    }
    Ok(())
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn request_quit(pid: Pid, force: bool) -> AppResult<()> {
    use std::os::windows::process::CommandExt;
    let mut taskkill = Command::new("taskkill");
    taskkill.args(["/PID", &pid.to_string(), "/T"]);
    if force {
        taskkill.arg("/F");
    }
    taskkill.creation_flags(CREATE_NO_WINDOW).status()?;
    Ok(())
}

/// Start menu id of the MSIX package, or None when Claude is not installed that way.
#[cfg(windows)]
fn package_app_id() -> AppResult<Option<String>> {
    use std::os::windows::process::CommandExt;
    let script = "(Get-StartApps | Where-Object { $_.AppID -match '^(AnthropicPBC\\.)?Claude_[a-z0-9]+!' } | Select-Object -First 1).AppID";
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!id.is_empty()).then_some(id))
}

#[cfg(windows)]
fn start(data_dir: Option<&Path>) -> AppResult<()> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    use windows::Win32::UI::Shell::{ApplicationActivationManager, IApplicationActivationManager, AO_NONE};

    if let Some(app_id) = package_app_id()? {
        // A packaged app takes arguments only through this call, not from its Start menu entry.
        let args = data_dir.map(|d| format!("{DATA_DIR_FLAG}\"{}\"", d.display())).unwrap_or_default();
        let opened = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED); // fails harmlessly if already set up
            CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, CLSCTX_ALL)
                .and_then(|m| m.ActivateApplication(&HSTRING::from(app_id), &HSTRING::from(args), AO_NONE))
        };
        return opened.map(|_| ()).map_err(|e| AppError::Process(format!("could not open the Claude app ({e})")));
    }
    let exe = dirs::data_local_dir()
        .map(|d| d.join("AnthropicClaude").join("claude.exe"))
        .filter(|p| p.is_file())
        .ok_or_else(|| AppError::NotFound("the Claude desktop app; is it installed?".into()))?;
    Command::new(exe).args(data_dir.map(|d| format!("{DATA_DIR_FLAG}{}", d.display()))).spawn()?;
    Ok(())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn request_quit(_pid: Pid, _force: bool) -> AppResult<()> {
    Err(AppError::Unsupported)
}
#[cfg(not(any(target_os = "macos", windows)))]
fn start(_data_dir: Option<&Path>) -> AppResult<()> {
    Err(AppError::Unsupported)
}

fn wait_until(running: bool, data_dir: Option<&Path>, timeout: Duration) -> AppResult<bool> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if is_running(data_dir)? == running {
            return Ok(true);
        }
        sleep(Duration::from_millis(300));
    }
    Ok(false)
}

/// Open the copy that uses `data_dir`. If it is already open, Claude brings its window to the front.
pub fn launch(data_dir: Option<&Path>) -> AppResult<()> {
    start(data_dir)?;
    if !wait_until(true, data_dir, LAUNCH_TIMEOUT)? {
        return Err(AppError::Process("Claude did not open".into()));
    }
    Ok(())
}

/// Quit one copy gracefully. On Windows the app may hide in the tray instead of
/// exiting, so a forced kill follows the graceful attempt there.
pub fn quit(data_dir: Option<&Path>) -> AppResult<()> {
    let attempts: &[(bool, Duration)] =
        if cfg!(windows) { &[(false, QUIT_TIMEOUT), (true, Duration::from_secs(5))] } else { &[(false, QUIT_TIMEOUT)] };
    for (force, timeout) in attempts {
        for pid in find(data_dir)? {
            request_quit(pid, *force)?;
        }
        if wait_until(false, data_dir, *timeout)? {
            // Give Electron a moment to release file locks after the process exits.
            sleep(Duration::from_millis(500));
            return Ok(());
        }
    }
    Err(AppError::Process("Claude did not quit in time; close it yourself and try again".into()))
}

/// Run `op` with the given copies of Claude closed, then reopen the ones that were open.
/// Claude rewrites its session and login files while running, so every
/// change to them must happen while it is closed.
pub fn with_closed<T>(copies: &[Option<&Path>], op: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    let mut open = vec![];
    for copy in copies {
        if is_running(*copy)? {
            open.push(*copy);
        }
    }
    let result = open.iter().try_for_each(|c| quit(*c)).and_then(|()| op());
    // Reopen even when something failed so the user is never left without Claude.
    let reopened: Vec<_> = open
        .iter()
        .map(|c| if is_running(*c)? { Ok(()) } else { launch(*c) })
        .collect();
    let value = result?;
    reopened.into_iter().collect::<AppResult<()>>()?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_windows_desktop_app_from_the_command_line() {
        for exe in [
            r"C:\Program Files\WindowsApps\Claude_1.40609.1.0_x64__pzs8sxrjxfjjc\app\Claude.exe",
            r"C:\Users\a\AppData\Local\AnthropicClaude\app-1.2.3\claude.exe",
        ] {
            assert!(is_windows_desktop_exe(exe), "{exe}");
        }
        for exe in [
            r"C:\Users\a\.local\bin\claude.exe",
            r"C:\Users\a\AppData\Roaming\Claude\claude-code\2.1.0\claude.exe",
            r"C:\Program Files\WindowsApps\Other_1.0_x64__abc\claude.exe",
        ] {
            assert!(!is_windows_desktop_exe(exe), "{exe}");
        }
    }

    /// Opens a real, signed-out Claude window for a moment, so it only runs when asked for:
    /// `cargo test -- --ignored`
    #[test]
    #[ignore]
    #[cfg(target_os = "macos")]
    fn opens_and_quits_a_second_copy() {
        let dir = std::env::temp_dir().join(format!("ccm second copy {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let main_before = find(None).unwrap();
        launch(Some(&dir)).unwrap();
        let first = find(Some(&dir)).unwrap();
        sleep(Duration::from_secs(4));
        launch(Some(&dir)).unwrap();
        // Claude locks its data folder: the extra copy hands over to the open one and exits.
        let start = Instant::now();
        while find(Some(&dir)).unwrap() != first {
            assert!(start.elapsed() < Duration::from_secs(20), "opening again must reuse the open copy");
            sleep(Duration::from_millis(500));
        }
        with_closed(&[Some(&dir)], || {
            assert!(!is_running(Some(&dir)).unwrap());
            Ok(())
        })
        .unwrap();
        assert!(is_running(Some(&dir)).unwrap(), "reopened");
        sleep(Duration::from_secs(4));
        quit(Some(&dir)).unwrap();
        assert_eq!(find(None).unwrap(), main_before, "the main app is left alone");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
