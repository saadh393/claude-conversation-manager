use crate::error::AppResult;
use std::fs;
use std::path::Path;

/// Write to a temp file next to `path`, then rename over it, so readers never see half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> AppResult<()> {
    let tmp = path.with_extension(format!("ccm-tmp-{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

pub fn copy_dir(from: &Path, to: &Path) -> AppResult<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Copy a file or folder to `to`, replacing whatever is there.
pub fn replace_with_copy(from: &Path, to: &Path) -> AppResult<()> {
    remove_path(to)?;
    if from.is_dir() {
        copy_dir(from, to)
    } else {
        fs::copy(from, to)?;
        Ok(())
    }
}

pub fn remove_path(path: &Path) -> AppResult<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)?;
    } else if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}
