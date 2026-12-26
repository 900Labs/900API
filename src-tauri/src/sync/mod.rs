use api900_core::format::{parse_collection, to_pretty_json, CollectionFile};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("Sync error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("Collection format error: {0}")]
    Format(#[from] api900_core::format::FormatError),
    #[error("No sync directory configured")]
    NoSyncDir,
    #[error("Git error: {0}")]
    Git(String),
    #[error("Select and trust the sync directory in this session first")]
    Untrusted,
    #[error("Unsafe sync directory or collection file")]
    UnsafePath,
    #[error("Sync file error: {0}")]
    File(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SyncConfig {
    pub directory: String,
    pub auto_sync: bool,
    pub author_name: String,
    pub author_email: String,
}

pub struct SyncManager {
    config: Mutex<Option<SyncConfig>>,
    storage_path: Mutex<Option<PathBuf>>,
    trusted: Mutex<Option<(PathBuf, [u64; 3])>>,
    trust_generation: std::sync::atomic::AtomicU64,
}

impl SyncManager {
    pub fn new() -> Self {
        Self {
            config: Mutex::new(None),
            storage_path: Mutex::new(None),
            trusted: Mutex::new(None),
            trust_generation: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub fn set_storage_path(&self, path: PathBuf) -> Result<(), SyncError> {
        let config: Option<SyncConfig> = crate::persistence::load_json_or_default(&path)?;
        *self.config.lock().unwrap_or_else(|e| e.into_inner()) = config;
        *self.storage_path.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
        Ok(())
    }

    fn persist_config(&self, config: &SyncConfig) -> Result<(), SyncError> {
        let path = self
            .storage_path
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(path) = path {
            let json = serde_json::to_string_pretty(config)?;
            crate::persistence::atomic_write(&path, json.as_bytes())?;
        }
        Ok(())
    }

    pub fn revoke_trust(&self) {
        let mut trusted = self.trusted.lock().unwrap_or_else(|e| e.into_inner());
        self.trust_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        *trusted = None;
    }

    pub fn trust_generation(&self) -> u64 {
        self.trust_generation
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    #[cfg(test)]
    pub fn trust_directory(&self, path: &Path) -> Result<PathBuf, SyncError> {
        self.trust_directory_if_current(path, self.trust_generation())
    }

    pub fn trust_directory_if_current(
        &self,
        path: &Path,
        generation: u64,
    ) -> Result<PathBuf, SyncError> {
        let canonical = std::fs::canonicalize(path)?;
        let home = dirs::home_dir().and_then(|p| std::fs::canonicalize(p).ok());
        if !canonical.is_dir()
            || canonical.parent().is_none()
            || home.as_ref() == Some(&canonical)
            || canonical.file_name().is_some_and(|n| n == ".git")
        {
            return Err(SyncError::UnsafePath);
        }
        let git = canonical.join(".git");
        if let Ok(meta) = std::fs::symlink_metadata(git) {
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return Err(SyncError::UnsafePath);
            }
        }
        let identity = crate::user_files::directory_identity(&canonical)?;
        let mut trusted = self.trusted.lock().unwrap_or_else(|e| e.into_inner());
        if self.trust_generation() != generation {
            return Err(SyncError::Untrusted);
        }
        *trusted = Some((canonical.clone(), identity));
        Ok(canonical)
    }

    fn checked_dir(&self) -> Result<PathBuf, SyncError> {
        let config = self.get_config().ok_or(SyncError::NoSyncDir)?;
        let trusted = self.trusted.lock().unwrap_or_else(|e| e.into_inner());
        let (path, identity) = trusted.as_ref().ok_or(SyncError::Untrusted)?;
        if Path::new(&config.directory) != path || std::fs::canonicalize(path)? != *path {
            return Err(SyncError::Untrusted);
        }
        if crate::user_files::directory_identity(path)? != *identity {
            return Err(SyncError::Untrusted);
        }
        let git = path.join(".git");
        if let Ok(meta) = std::fs::symlink_metadata(git) {
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return Err(SyncError::UnsafePath);
            }
        }
        Ok(path.clone())
    }

    fn selected_file(
        &self,
        dir: &Path,
        path: &Path,
    ) -> Result<crate::user_files::Selection, SyncError> {
        let selection = crate::user_files::selection_in(path, dir).map_err(SyncError::File)?;
        let trusted = self.trusted.lock().unwrap_or_else(|e| e.into_inner());
        let (_, identity) = trusted.as_ref().ok_or(SyncError::Untrusted)?;
        if selection.directory_identity()? != *identity {
            return Err(SyncError::Untrusted);
        }
        Ok(selection)
    }

    pub fn set_config(&self, config: SyncConfig) -> Result<(), SyncError> {
        let trusted = self.trusted.lock().unwrap_or_else(|e| e.into_inner());
        if trusted.as_ref().map(|(p, _)| p.as_path()) != Some(Path::new(&config.directory)) {
            return Err(SyncError::Untrusted);
        }
        self.persist_config(&config)?;
        *self.config.lock().unwrap_or_else(|e| e.into_inner()) = Some(config);
        Ok(())
    }

    pub fn get_config(&self) -> Option<SyncConfig> {
        self.config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn export_collection(&self, collection: &CollectionFile) -> Result<PathBuf, SyncError> {
        for request in &collection.requests {
            if request.auth_type == "api_key" {
                if let Some(location) = request.auth_config.get("api_key_in") {
                    if !matches!(location.as_str(), Some("header" | "query")) {
                        return Err(SyncError::File(
                            "Choose an API key location before exporting this collection".into(),
                        ));
                    }
                }
            }
        }
        let dir = self.checked_dir()?;
        // The selected directory must already exist and remain trusted.

        let safe_name = collection
            .name
            .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
        let stable_id = collection
            .id
            .as_deref()
            .unwrap_or("collection")
            .chars()
            .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
            .take(12)
            .collect::<String>();
        let file_path = dir.join(format!(
            "{}-{}--{}.json",
            safe_name,
            stable_id,
            uuid::Uuid::new_v4()
        ));

        let json = to_pretty_json(collection)?;
        let selected = self.selected_file(&dir, &file_path)?;
        selected
            .publish(|writer| writer.write_all(json.as_bytes()).map_err(|e| e.to_string()))
            .map_err(SyncError::File)?;

        Ok(file_path)
    }

    pub fn import_collection(&self, name: &str) -> Result<CollectionFile, SyncError> {
        if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
            return Err(SyncError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid synced collection name",
            )));
        }
        let dir = self.checked_dir()?;
        let file_path = dir.join(format!("{}.json", name));
        let selected = self.selected_file(&dir, &file_path)?;
        let bytes = selected
            .read(
                crate::user_files::MAX_IMPORT_BYTES,
                "Sync file is too large",
            )
            .map_err(SyncError::File)?;
        let content = String::from_utf8(bytes)
            .map_err(|_| SyncError::File("Sync file must be UTF-8".into()))?;
        Ok(parse_collection(&content)?)
    }

    pub fn list_collections(&self) -> Result<Vec<String>, SyncError> {
        let dir = self.checked_dir()?;
        if !dir.exists() {
            return Ok(Vec::new());
        }

        let mut files = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_file() && path.extension().is_some_and(|ext| ext == "json") {
                if let Some(name) = path.file_stem().and_then(|s| s.to_str()) {
                    files.push(name.to_string());
                }
            }
        }
        files.sort();
        Ok(files)
    }

    pub fn git_init(&self) -> Result<(), SyncError> {
        let dir = self.checked_dir()?;
        // The selected directory must already exist and remain trusted.

        let output = git_command(&dir)
            .arg("init")
            .current_dir(&dir)
            .run_bounded()
            .map_err(|e| SyncError::Git(e.to_string()))?;

        if !output.status.success() {
            return Err(SyncError::Git(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ));
        }

        Ok(())
    }

    pub fn git_status(&self) -> Result<GitStatus, SyncError> {
        let dir = self.checked_dir()?;

        if !dir.exists() {
            return Ok(GitStatus {
                is_repo: false,
                changed_files: Vec::new(),
            });
        }

        if !dir.join(".git").is_dir() {
            return Ok(GitStatus {
                is_repo: false,
                changed_files: Vec::new(),
            });
        }
        let output = git_command(&dir)
            .args(["status", "--porcelain"])
            .current_dir(&dir)
            .run_bounded()
            .map_err(|e| SyncError::Git(e.to_string()))?;

        if !output.status.success() {
            return Err(SyncError::Git(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let changed: Vec<String> = stdout
            .lines()
            .map(|line| line.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();

        let is_repo = !changed.is_empty() || {
            let check = git_command(&dir)
                .args(["rev-parse", "--is-inside-work-tree"])
                .current_dir(&dir)
                .run_bounded()
                .map_err(|e| SyncError::Git(e.to_string()))?;
            check.status.success()
        };

        Ok(GitStatus {
            is_repo,
            changed_files: changed,
        })
    }

    pub fn git_commit(&self, message: &str) -> Result<(), SyncError> {
        let dir = self.checked_dir()?;
        let config = self.get_config().ok_or(SyncError::NoSyncDir)?;

        let mut files = Vec::new();
        for name in self.list_collections()? {
            let item = match self.import_collection(&name) {
                Ok(item) => item,
                Err(_) => continue,
            };
            let Some(id) = item.id.as_deref() else {
                continue;
            };
            let safe_name = item
                .name
                .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
            let stable_id: String = id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .take(12)
                .collect();
            let base = format!("{safe_name}-{stable_id}");
            let is_snapshot = name
                .strip_prefix(&format!("{base}--"))
                .is_some_and(|suffix| uuid::Uuid::parse_str(suffix).is_ok());
            if name == base || is_snapshot {
                files.push(format!("{name}.json"));
            }
        }
        if files.is_empty() {
            return Ok(());
        }
        let add_output = git_command(&dir)
            .args(["--literal-pathspecs", "add", "--"])
            .args(&files)
            .current_dir(&dir)
            .run_bounded()
            .map_err(|e| SyncError::Git(e.to_string()))?;
        if !add_output.status.success() {
            return Err(SyncError::Git(
                String::from_utf8_lossy(&add_output.stderr).to_string(),
            ));
        }
        let mut command = git_command(&dir);
        if !config.author_name.is_empty() {
            command
                .env("GIT_AUTHOR_NAME", &config.author_name)
                .env("GIT_COMMITTER_NAME", &config.author_name);
        }
        if !config.author_email.is_empty() {
            command
                .env("GIT_AUTHOR_EMAIL", &config.author_email)
                .env("GIT_COMMITTER_EMAIL", &config.author_email);
        }
        let commit_output = command
            .args([
                "--literal-pathspecs",
                "commit",
                "--only",
                "-m",
                message,
                "--",
            ])
            .args(&files)
            .current_dir(&dir)
            .run_bounded()
            .map_err(|e| SyncError::Git(e.to_string()))?;

        if !commit_output.status.success() {
            let stderr = String::from_utf8_lossy(&commit_output.stderr);
            let stdout = String::from_utf8_lossy(&commit_output.stdout);
            // "nothing to commit" is not an error
            if stderr.contains("nothing to commit") || stdout.contains("nothing to commit") {
                return Ok(());
            }
            return Err(SyncError::Git(stderr.to_string()));
        }

        Ok(())
    }

    pub fn git_pull(&self) -> Result<String, SyncError> {
        let dir = self.checked_dir()?;

        let output = git_command(&dir)
            .args(["pull", "--rebase"])
            .current_dir(&dir)
            .run_bounded()
            .map_err(|e| SyncError::Git(e.to_string()))?;

        if !output.status.success() {
            return Err(SyncError::Git(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ));
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    pub fn git_push(&self) -> Result<String, SyncError> {
        let dir = self.checked_dir()?;

        let output = git_command(&dir)
            .args(["push"])
            .current_dir(&dir)
            .run_bounded()
            .map_err(|e| SyncError::Git(e.to_string()))?;

        if !output.status.success() {
            return Err(SyncError::Git(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ));
        }

        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }
}

fn git_command(dir: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("git");
    command
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "credential.interactive=never",
        ])
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes")
        .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap_or(dir))
        .stdin(std::process::Stdio::null());
    command
}

trait BoundedCommand {
    fn run_bounded(&mut self) -> std::io::Result<std::process::Output>;
}

impl BoundedCommand for std::process::Command {
    fn run_bounded(&mut self) -> std::io::Result<std::process::Output> {
        run_with_limits(self, Duration::from_secs(30), 1024 * 1024)
    }
}

fn run_with_limits(
    command: &mut std::process::Command,
    timeout: Duration,
    limit: usize,
) -> std::io::Result<std::process::Output> {
    use std::io::Read;
    use std::sync::mpsc;

    let mut child = command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let (sender, receiver) = mpsc::channel();
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    for (index, pipe) in [
        (0, Box::new(stdout) as Box<dyn Read + Send>),
        (1, Box::new(stderr) as Box<dyn Read + Send>),
    ] {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut output = Vec::new();
            let result = pipe
                .take(limit as u64 + 1)
                .read_to_end(&mut output)
                .and_then(|_| {
                    if output.len() > limit {
                        Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "Git output exceeded the limit",
                        ))
                    } else {
                        Ok(output)
                    }
                });
            let _ = sender.send((index, result));
        });
    }
    drop(sender);
    let start = Instant::now();
    let mut status = None;
    let mut output = [None, None];
    loop {
        while let Ok((index, result)) = receiver.try_recv() {
            match result {
                Ok(bytes) => output[index] = Some(bytes),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            }
        }
        if status.is_none() {
            status = child.try_wait()?;
        }
        if let (Some(status), [Some(stdout), Some(stderr)]) = (status, &output) {
            return Ok(std::process::Output {
                status,
                stdout: stdout.clone(),
                stderr: stderr.clone(),
            });
        }
        if start.elapsed() >= timeout {
            if status.is_none() {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Git operation timed out",
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitStatus {
    pub is_repo: bool,
    pub changed_files: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn bounded_git_output_rejects_large_streams_and_times_out_open_pipe() {
        let mut oversized = std::process::Command::new("sh");
        oversized.args(["-c", "printf 123456789"]);
        assert_eq!(
            run_with_limits(&mut oversized, Duration::from_secs(2), 8)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidData
        );
        let mut stderr = std::process::Command::new("sh");
        stderr.args(["-c", "printf 123456789 >&2"]);
        assert_eq!(
            run_with_limits(&mut stderr, Duration::from_secs(2), 8)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidData
        );
        let mut held_pipe = std::process::Command::new("sh");
        held_pipe.args(["-c", "sleep 1 &"]);
        let started = Instant::now();
        assert_eq!(
            run_with_limits(&mut held_pipe, Duration::from_millis(100), 1024)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::TimedOut
        );
        assert!(started.elapsed() < Duration::from_millis(800));
    }

    #[test]
    fn trust_is_session_only_and_git_stays_in_selected_directory() {
        let parent =
            std::env::temp_dir().join(format!("900api-sync-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&parent).unwrap();
        let dir = parent.join("dedicated");
        std::fs::create_dir(&dir).unwrap();
        let manager = SyncManager::new();
        let config_path = parent.join("config.json");
        manager.set_storage_path(config_path.clone()).unwrap();
        let mut config = SyncConfig {
            directory: dir.to_string_lossy().to_string(),
            ..Default::default()
        };
        assert!(matches!(
            manager.set_config(config.clone()),
            Err(SyncError::Untrusted)
        ));
        config.directory = manager
            .trust_directory(&dir)
            .unwrap()
            .to_string_lossy()
            .to_string();
        manager.set_config(config).unwrap();
        assert!(!manager.git_status().unwrap().is_repo);
        manager.git_init().unwrap();
        assert!(manager.git_status().unwrap().is_repo);
        let restarted = SyncManager::new();
        restarted.set_storage_path(config_path).unwrap();
        assert!(matches!(restarted.git_status(), Err(SyncError::Untrusted)));
        manager.revoke_trust();
        assert!(matches!(manager.git_status(), Err(SyncError::Untrusted)));
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn commit_stages_only_matching_collection_files() {
        let dir = std::env::temp_dir().join(format!("900api-sync-commit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let manager = SyncManager::new();
        let path = manager.trust_directory(&dir).unwrap();
        manager
            .set_config(SyncConfig {
                directory: path.to_string_lossy().into(),
                author_name: "Test".into(),
                author_email: "test@example.com".into(),
                ..Default::default()
            })
            .unwrap();
        manager.git_init().unwrap();
        let collection = CollectionFile {
            schema: api900_core::format::COLLECTION_SCHEMA.into(),
            id: Some("abc123".into()),
            name: "My API".into(),
            description: None,
            parent_id: None,
            sort_order: 0,
            requests: vec![],
            exported_at: None,
        };
        let first = manager.export_collection(&collection).unwrap();
        let mut updated = collection.clone();
        updated.description = Some("second snapshot".into());
        let second = manager.export_collection(&updated).unwrap();
        assert_ne!(first, second);
        let name = second.file_stem().unwrap().to_str().unwrap();
        assert_eq!(
            manager
                .import_collection(name)
                .unwrap()
                .description
                .as_deref(),
            Some("second snapshot")
        );
        std::fs::write(dir.join("unrelated.json"), "{}").unwrap();
        manager.git_commit("sync").unwrap();
        let status = manager.git_status().unwrap();
        assert!(status
            .changed_files
            .iter()
            .any(|entry| entry.contains("unrelated.json")));
        assert!(!status
            .changed_files
            .iter()
            .any(|entry| entry.contains("My API-abc123--")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reset_invalidates_pending_approval_and_export_does_not_clobber() {
        let dir = std::env::temp_dir().join(format!("900api-sync-safe-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let manager = SyncManager::new();
        let generation = manager.trust_generation();
        manager.revoke_trust();
        assert!(matches!(
            manager.trust_directory_if_current(&dir, generation),
            Err(SyncError::Untrusted)
        ));
        let path = manager.trust_directory(&dir).unwrap();
        manager
            .set_config(SyncConfig {
                directory: path.to_string_lossy().into(),
                ..Default::default()
            })
            .unwrap();
        let collection = CollectionFile {
            schema: api900_core::format::COLLECTION_SCHEMA.into(),
            id: Some("abc123".into()),
            name: "My API".into(),
            description: None,
            parent_id: None,
            sort_order: 0,
            requests: vec![],
            exported_at: None,
        };
        let target = dir.join("My API-abc123.json");
        std::fs::write(&target, "unrelated").unwrap();
        let snapshot = manager.export_collection(&collection).unwrap();
        assert_ne!(snapshot, target);
        assert_eq!(std::fs::read_to_string(target).unwrap(), "unrelated");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn swapped_directory_is_rejected() {
        use std::os::unix::fs::symlink;
        let parent =
            std::env::temp_dir().join(format!("900api-sync-swap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&parent).unwrap();
        let dir = parent.join("sync");
        let other = parent.join("other");
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(&other).unwrap();
        let manager = SyncManager::new();
        let path = manager.trust_directory(&dir).unwrap();
        manager
            .set_config(SyncConfig {
                directory: path.to_string_lossy().into(),
                ..Default::default()
            })
            .unwrap();
        std::fs::write(other.join("secret"), "not a collection").unwrap();
        symlink(other.join("secret"), dir.join("linked.json")).unwrap();
        assert!(manager.import_collection("linked").is_err());
        assert!(manager.import_collection("../secret").is_err());
        std::fs::rename(&dir, parent.join("old")).unwrap();
        symlink(&other, &dir).unwrap();
        assert!(matches!(manager.git_status(), Err(SyncError::Untrusted)));
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn test_sync_manager_new() {
        let manager = SyncManager::new();
        assert!(manager.get_config().is_none());
    }

    #[test]
    fn test_sync_manager_set_get_config() {
        let manager = SyncManager::new();
        let config = SyncConfig {
            directory: "/tmp/test-sync".to_string(),
            auto_sync: false,
            author_name: "Test".to_string(),
            author_email: "test@test.com".to_string(),
        };
        let dir = std::env::temp_dir().join(format!("sync-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let mut config = config;
        config.directory = manager
            .trust_directory(&dir)
            .unwrap()
            .to_string_lossy()
            .to_string();
        manager.set_config(config.clone()).unwrap();
        let retrieved = manager.get_config().unwrap();
        assert_eq!(retrieved.directory, config.directory);
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn test_export_collection_serialization() {
        let collection = CollectionFile {
            schema: api900_core::format::COLLECTION_SCHEMA.to_string(),
            id: None,
            name: "Test API".to_string(),
            description: Some("Test description".to_string()),
            parent_id: None,
            sort_order: 0,
            requests: vec![],
            exported_at: Some("2024-01-01T00:00:00Z".to_string()),
        };
        let json = serde_json::to_string(&collection).unwrap();
        let deserialized: CollectionFile = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.name, "Test API");
    }

    #[test]
    fn test_no_sync_dir_error() {
        let manager = SyncManager::new();
        let result = manager.list_collections();
        assert!(matches!(result, Err(SyncError::NoSyncDir)));
    }

    #[test]
    fn malformed_config_is_backed_up_without_blocking_initialization() {
        let path =
            std::env::temp_dir().join(format!("900api-sync-config-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&path, "{broken").unwrap();

        let manager = SyncManager::new();
        manager.set_storage_path(path.clone()).unwrap();

        assert!(manager.get_config().is_none());
        assert!(!path.exists());
        let prefix = format!("{}.", path.file_name().unwrap().to_string_lossy());
        let backups = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
            .collect::<Vec<_>>();
        assert_eq!(backups.len(), 1);
        for backup in backups {
            let _ = std::fs::remove_file(backup.path());
        }
    }
}
