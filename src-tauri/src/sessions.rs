//! Reading and transferring Claude desktop Code sessions between accounts.
//!
//! Layout: claude-code-sessions/<accountId>/<orgId>/local_<uuid>.json
//! Each file points (cliSessionId) at a transcript in ~/.claude/projects/<dir>/<cliSessionId>.jsonl.

use crate::claude::{cli_projects_dir, sessions_root};
use crate::error::{AppError, AppResult};
use crate::fsutil::{copy_dir, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const ARCHIVE_INDEX: &str = "archived-sessions.idx";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub account_id: String,
    pub org_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub created_at: i64,
    pub last_activity_at: i64,
    pub archived: bool,
    pub has_transcript: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceListing {
    #[serde(flatten)]
    pub workspace: Workspace,
    pub sessions: Vec<SessionSummary>,
    /// Session files that could not be parsed; shown so nothing disappears silently.
    pub unreadable: Vec<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferMode {
    Copy,
    Move,
}

fn check_uuid(value: &str, what: &str) -> AppResult<()> {
    Uuid::parse_str(value)
        .map(|_| ())
        .map_err(|_| AppError::Invalid(format!("{what} '{value}' is not a valid id")))
}

fn check_session_id(id: &str) -> AppResult<()> {
    let uuid = id
        .strip_prefix("local_")
        .ok_or_else(|| AppError::Invalid(format!("session id '{id}' must start with local_")))?;
    check_uuid(uuid, "session id")
}

impl Workspace {
    fn dir(&self) -> AppResult<PathBuf> {
        check_uuid(&self.account_id, "account id")?;
        check_uuid(&self.org_id, "organization id")?;
        Ok(sessions_root()?.join(&self.account_id).join(&self.org_id))
    }
}

fn read_json(path: &Path) -> AppResult<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn archived_ids(dir: &Path) -> Vec<String> {
    read_json(&dir.join(ARCHIVE_INDEX))
        .ok()
        .and_then(|v| serde_json::from_value(v["archived"].clone()).ok())
        .unwrap_or_default()
}

/// Add or remove `session_id` in a workspace's archive index, keeping any other fields.
fn set_archived(dir: &Path, session_id: &str, archived: bool) -> AppResult<()> {
    let path = dir.join(ARCHIVE_INDEX);
    let mut index = if path.exists() { read_json(&path)? } else { json!({ "v": 1, "archived": [] }) };
    let mut ids: Vec<String> = serde_json::from_value(index["archived"].clone()).unwrap_or_default();
    ids.retain(|id| id != session_id);
    if archived {
        ids.push(session_id.to_string());
    }
    index["archived"] = json!(ids);
    write_atomic(&path, &serde_json::to_vec(&index)?)
}

fn find_transcript(cli_session_id: &str) -> AppResult<Option<PathBuf>> {
    let projects = cli_projects_dir()?;
    if !projects.is_dir() {
        return Ok(None);
    }
    let file_name = format!("{cli_session_id}.jsonl");
    for entry in fs::read_dir(projects)? {
        let candidate = entry?.path().join(&file_name);
        if candidate.is_file() {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

fn summarize(path: &Path, archived_index: &[String]) -> AppResult<SessionSummary> {
    let v = read_json(path)?;
    let id = v["sessionId"]
        .as_str()
        .ok_or_else(|| AppError::Invalid("missing sessionId".into()))?
        .to_string();
    let has_transcript = match v["cliSessionId"].as_str() {
        Some(cli) => find_transcript(cli)?.is_some(),
        None => false,
    };
    Ok(SessionSummary {
        archived: v["isArchived"].as_bool().unwrap_or(false) || archived_index.contains(&id),
        title: v["title"].as_str().unwrap_or("Untitled").to_string(),
        cwd: v["cwd"].as_str().unwrap_or_default().to_string(),
        created_at: v["createdAt"].as_i64().unwrap_or(0),
        last_activity_at: v["lastActivityAt"].as_i64().unwrap_or(0),
        has_transcript,
        id,
    })
}

fn is_uuid_dir(path: &Path) -> bool {
    path.is_dir()
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| Uuid::parse_str(n).is_ok())
}

pub fn list_workspaces() -> AppResult<Vec<WorkspaceListing>> {
    let root = sessions_root()?;
    if !root.is_dir() {
        return Ok(vec![]);
    }
    let mut listings = vec![];
    for account in fs::read_dir(&root)? {
        let account = account?.path();
        if !is_uuid_dir(&account) {
            continue;
        }
        for org in fs::read_dir(&account)? {
            let org = org?.path();
            if !is_uuid_dir(&org) {
                continue;
            }
            let archived_index = archived_ids(&org);
            let mut sessions = vec![];
            let mut unreadable = vec![];
            for entry in fs::read_dir(&org)? {
                let path = entry?.path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                if !(name.starts_with("local_") && name.ends_with(".json")) {
                    continue;
                }
                match summarize(&path, &archived_index) {
                    Ok(s) => sessions.push(s),
                    Err(e) => unreadable.push(format!("{name}: {e}")),
                }
            }
            sessions.sort_by_key(|s| std::cmp::Reverse(s.last_activity_at));
            let name_of = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
            listings.push(WorkspaceListing {
                workspace: Workspace { account_id: name_of(&account), org_id: name_of(&org) },
                sessions,
                unreadable,
            });
        }
    }
    listings.sort_by_key(|l| l.workspace.account_id.clone());
    Ok(listings)
}

/// Copy every file this transfer will change, so it can be undone by hand.
fn backup(backup_dir: &Path, files: &[PathBuf]) -> AppResult<()> {
    fs::create_dir_all(backup_dir)?;
    for (i, file) in files.iter().enumerate().filter(|(_, f)| f.exists()) {
        let name = file.file_name().unwrap().to_string_lossy();
        fs::copy(file, backup_dir.join(format!("{i}-{name}")))?;
    }
    write_atomic(
        &backup_dir.join("sources.json"),
        &serde_json::to_vec_pretty(&files)?,
    )
}

/// Duplicate the transcript under a new CLI session id, so the copy and the
/// original can each be continued without writing into the same history.
/// Returns the new id and the paths created, for cleanup if a later step fails.
fn duplicate_transcript(old_cli: &str) -> AppResult<(String, Vec<PathBuf>)> {
    let transcript = find_transcript(old_cli)?.ok_or_else(|| {
        AppError::NotFound(format!("transcript {old_cli}.jsonl in the Claude projects folder"))
    })?;
    let project_dir = transcript.parent().unwrap();
    let new_cli = Uuid::new_v4().to_string();
    let mut created = vec![];

    let new_transcript = project_dir.join(format!("{new_cli}.jsonl"));
    let text = fs::read_to_string(&transcript)?;
    write_atomic(&new_transcript, text.replace(old_cli, &new_cli).as_bytes())?;
    created.push(new_transcript);

    // Sibling folder with subagent transcripts and large tool results.
    let side_dir = project_dir.join(old_cli);
    if side_dir.is_dir() {
        let new_side_dir = project_dir.join(&new_cli);
        created.push(new_side_dir.clone());
        if let Err(e) = copy_dir(&side_dir, &new_side_dir) {
            remove_all(&created);
            return Err(e);
        }
    }
    Ok((new_cli, created))
}

fn remove_all(paths: &[PathBuf]) {
    for p in paths {
        let _ = if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) };
    }
}

/// Fields tied to the original's CLI history or archive state; meaningless on a fresh copy.
const COPY_DROPPED_FIELDS: &[&str] = &[
    "priorCliSessionIds",
    "priorCliSessionLeftAt",
    "cliSessionIdsLeftSinceAnswer",
    "archiveSetAtMs",
];

fn copy_session(src_file: &Path, dst_dir: &Path) -> AppResult<String> {
    let mut v = read_json(src_file)?;
    let new_id = format!("local_{}", Uuid::new_v4());
    let mut created = vec![];

    if let Some(old_cli) = v["cliSessionId"].as_str().map(str::to_string) {
        let (new_cli, paths) = duplicate_transcript(&old_cli)?;
        created = paths;
        v["cliSessionId"] = json!(new_cli);
        if v["lastAssistantCliSessionId"].as_str() == Some(old_cli.as_str()) {
            v["lastAssistantCliSessionId"] = json!(new_cli);
        }
    }
    let obj = v
        .as_object_mut()
        .ok_or_else(|| AppError::Invalid("session file is not a JSON object".into()))?;
    for key in COPY_DROPPED_FIELDS {
        obj.remove(*key);
    }
    obj.insert("sessionId".into(), json!(new_id));
    obj.insert("isArchived".into(), json!(false));

    let dst_file = dst_dir.join(format!("{new_id}.json"));
    if let Err(e) = write_atomic(&dst_file, &serde_json::to_vec(&v)?) {
        remove_all(&created);
        return Err(e);
    }
    Ok(new_id)
}

fn move_session(src_dir: &Path, session_id: &str, dst_dir: &Path, backup_dir: &Path) -> AppResult<String> {
    let file_name = format!("{session_id}.json");
    let src_file = src_dir.join(&file_name);
    let dst_file = dst_dir.join(&file_name);
    if dst_file.exists() {
        return Err(AppError::Conflict(format!("{session_id} already exists in the target account")));
    }
    let uuid = session_id.trim_start_matches("local_");
    // A deletion marker for this id in the target would hide the moved session.
    let deleted_marker = dst_dir.join(format!("deleted_{uuid}"));
    backup(
        backup_dir,
        &[src_file.clone(), src_dir.join(ARCHIVE_INDEX), dst_dir.join(ARCHIVE_INDEX), deleted_marker.clone()],
    )?;

    let archived = archived_ids(src_dir).iter().any(|id| id == session_id);
    if archived {
        set_archived(dst_dir, session_id, true)?;
    }
    fs::rename(&src_file, &dst_file)?;
    if archived {
        set_archived(src_dir, session_id, false)?;
    }
    if deleted_marker.exists() {
        fs::remove_file(&deleted_marker)?;
    }
    Ok(session_id.to_string())
}

/// Copy or move one session to another workspace. Caller must make sure Claude is closed.
/// Returns the session id in the target workspace.
pub fn transfer(
    from: &Workspace,
    session_id: &str,
    to: &Workspace,
    mode: TransferMode,
    backup_dir: &Path,
) -> AppResult<String> {
    check_session_id(session_id)?;
    if from == to {
        return Err(AppError::Invalid("source and target account are the same".into()));
    }
    let src_dir = from.dir()?;
    let dst_dir = to.dir()?;
    let src_file = src_dir.join(format!("{session_id}.json"));
    if !src_file.is_file() {
        return Err(AppError::NotFound(format!("session {session_id}")));
    }
    fs::create_dir_all(&dst_dir)?;
    match mode {
        TransferMode::Copy => copy_session(&src_file, &dst_dir),
        TransferMode::Move => move_session(&src_dir, session_id, &dst_dir, backup_dir),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferFailure {
    pub session_id: String,
    pub error: AppError,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferReport {
    pub done: Vec<String>,
    pub failed: Vec<TransferFailure>,
}

/// Transfer several sessions. One failure does not stop the rest; the report says which failed and why.
/// `backup_root` gets one `<stamp>-<sessionId>` folder per moved session.
pub fn transfer_many(
    from: &Workspace,
    session_ids: &[String],
    to: &Workspace,
    mode: TransferMode,
    backup_root: &Path,
    stamp: u128,
) -> TransferReport {
    let mut report = TransferReport { done: vec![], failed: vec![] };
    let mut seen = HashSet::new();
    for id in session_ids.iter().filter(|id| seen.insert(*id)) {
        match transfer(from, id, to, mode, &backup_root.join(format!("{stamp}-{id}"))) {
            Ok(_) => report.done.push(id.clone()),
            Err(error) => report.failed.push(TransferFailure { session_id: id.clone(), error }),
        }
    }
    report
}
