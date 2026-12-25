//! File system operations with safety guarantees
//! Follows: Defensive Programming, Fail-Fast, Error Handling

use std::path::{Path, PathBuf};

/// File metadata
#[derive(Debug, Clone)]
pub struct FileMetadata {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub is_directory: bool,
    pub is_hidden: bool,
    pub modified: u64,
}

/// File operation result
pub type FileResult<T> = Result<T, FileError>;

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("File not found: {0}")]
    NotFound(String),
    #[error("Permission denied: {0}")]
    PermissionDenied(String),
    #[error("Validation error: {0}")]
    Validation(String),
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
}

/// Planned single-file rename entry for batch renaming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchRenameEntry {
    pub source_name: String,
    pub target_name: String,
    pub applied: bool,
}

/// Plan or execute deterministic batch file renaming inside `dir`,
/// rejecting path traversal and target filename collisions (`--dry-run` safe).
pub fn plan_batch_rename(
    dir: &Path,
    filenames: &[String],
    find: &str,
    replace: &str,
    dry_run: bool,
) -> FileResult<Vec<BatchRenameEntry>> {
    if find.is_empty() {
        return Err(FileError::Validation("find pattern cannot be empty".into()));
    }
    let mut seen_targets = std::collections::BTreeSet::new();
    let mut plan = Vec::with_capacity(filenames.len());

    for raw in filenames {
        if raw.contains('/') || raw.contains('\\') || raw.contains("..") || raw.is_empty() {
            return Err(FileError::Validation(format!("unsafe filename '{raw}'")));
        }
        let src_path = dir.join(raw);
        if !src_path.exists() {
            return Err(FileError::NotFound(raw.clone()));
        }
        let target_name = raw.replace(find, replace);
        if target_name.is_empty()
            || target_name.contains('/')
            || target_name.contains('\\')
            || target_name.contains("..")
        {
            return Err(FileError::Validation(format!(
                "unsafe target filename '{target_name}'"
            )));
        }
        if !seen_targets.insert(target_name.clone()) {
            return Err(FileError::Validation(format!(
                "batch rename collision on target '{target_name}'"
            )));
        }
        plan.push(BatchRenameEntry {
            source_name: raw.clone(),
            target_name,
            applied: false,
        });
    }

    if !dry_run {
        for entry in &mut plan {
            if entry.source_name != entry.target_name {
                let dst = dir.join(&entry.target_name);
                if dst.exists() {
                    return Err(FileError::Validation(format!(
                        "destination already exists: '{}'",
                        entry.target_name
                    )));
                }
                std::fs::rename(dir.join(&entry.source_name), dst)?;
                entry.applied = true;
            }
        }
    }

    Ok(plan)
}

/// File manager
pub struct FileManager {
    current_path: PathBuf,
}

impl FileManager {
    pub fn new(path: PathBuf) -> Self {
        FileManager { current_path: path }
    }

    pub fn current_path(&self) -> &Path {
        &self.current_path
    }

    pub fn change_directory(&mut self, path: &Path) -> FileResult<()> {
        if !path.exists() {
            return Err(FileError::NotFound(path.display().to_string()));
        }
        if !path.is_dir() {
            return Err(FileError::NotFound("Not a directory".to_string()));
        }
        self.current_path = path.to_path_buf();
        Ok(())
    }

    pub fn list_directory(&self) -> FileResult<Vec<FileMetadata>> {
        let entries = std::fs::read_dir(&self.current_path)?;
        let mut files = Vec::new();

        for entry in entries {
            let entry = entry?;
            let metadata = entry.metadata()?;
            let name = entry.file_name().to_string_lossy().to_string();
            let is_hidden = name.starts_with('.');

            let file_meta = FileMetadata {
                name: name.clone(),
                path: entry.path(),
                size: metadata.len(),
                is_directory: metadata.is_dir(),
                is_hidden,
                modified: metadata
                    .modified()
                    .unwrap()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            };

            files.push(file_meta);
        }

        Ok(files)
    }

    pub fn create_directory(&self, name: &str) -> FileResult<()> {
        let path = self.current_path.join(name);
        std::fs::create_dir(&path)?;
        Ok(())
    }

    pub fn delete_file(&self, name: &str) -> FileResult<()> {
        let path = self.current_path.join(name);
        if !path.exists() {
            return Err(FileError::NotFound(name.to_string()));
        }
        std::fs::remove_file(&path)?;
        Ok(())
    }
}

impl Default for FileManager {
    fn default() -> Self {
        Self::new(std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_file_manager() {
        let fm = FileManager::default();
        let path = fm.current_path();
        assert!(path.exists());
    }

    #[test]
    fn batch_rename_dry_run_apply_and_collision_guard() {
        // Arrange
        let dir = std::env::temp_dir().join(format!("sigmaos_fm_batch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("draft_01.txt"), b"a").unwrap();
        std::fs::write(dir.join("draft_02.txt"), b"b").unwrap();
        let files = vec!["draft_01.txt".to_string(), "draft_02.txt".to_string()];

        // Act
        let dry = plan_batch_rename(&dir, &files, "draft_", "final_", true).unwrap();
        let dry_target_exists = dir.join("final_01.txt").exists();
        let applied = plan_batch_rename(&dir, &files, "draft_", "final_", false).unwrap();
        let final_exists = dir.join("final_01.txt").exists() && dir.join("final_02.txt").exists();
        let trav_err = plan_batch_rename(&dir, &["../x".into()], "x", "y", true).unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);

        // Assert
        assert!(!dry[0].applied);
        assert!(!dry_target_exists);
        assert!(applied[0].applied);
        assert!(final_exists);
        assert!(matches!(trav_err, FileError::Validation(_)));
    }
}
