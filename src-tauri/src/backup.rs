use std::io::{self, Write};
use std::sync::{atomic::Ordering, Mutex};
use std::time::{Duration, Instant};

use tauri::Manager;

use crate::commands::with_db;
use crate::db::backup::{BackupCounts, WorkspaceBackup, MAX_BACKUP_BYTES, SIZE_ERROR};
use crate::{user_files, AppState};

const RESTORE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub(crate) struct PendingRestore(Mutex<Option<RestoreSelection>>);

struct RestoreSelection {
    token: String,
    window: String,
    expires_at: Instant,
    generation: u64,
    backup: WorkspaceBackup,
}

impl PendingRestore {
    pub(crate) fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
    }

    fn set(&self, selection: RestoreSelection) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = Some(selection);
    }

    fn discard(&self, token: &str, window: &str) {
        let mut pending = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if pending
            .as_ref()
            .is_some_and(|entry| entry.token == token && entry.window == window)
        {
            pending.take();
        }
    }

    fn take(&self, token: &str, window: &str, generation: u64) -> Result<WorkspaceBackup, String> {
        let mut pending = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if pending.as_ref().is_some_and(|entry| {
            entry.token == token
                && entry.window == window
                && entry.generation == generation
                && entry.expires_at > Instant::now()
        }) {
            return Ok(pending
                .take()
                .expect("restore selection was verified")
                .backup);
        }
        Err("The backup selection expired or was already used. Select the backup again.".into())
    }
}

#[derive(serde::Serialize)]
pub(crate) struct SavedBackup {
    #[serde(flatten)]
    counts: BackupCounts,
    path: String,
}

#[derive(serde::Serialize)]
pub(crate) struct ChosenBackup {
    token: String,
    path: String,
}

#[tauri::command]
pub(crate) async fn export_workspace_backup(
    state: tauri::State<'_, AppState>,
    window: tauri::WebviewWindow,
) -> Result<Option<SavedBackup>, String> {
    let Some(path) = user_files::choose_save(
        &window,
        "Save workspace backup",
        &["json"],
        "900api-backup.json",
    )
    .await?
    else {
        return Ok(None);
    };
    let backup = with_db(&state, |db| db.workspace_backup())?;
    let counts = backup.counts();
    let path = tokio::task::spawn_blocking(move || write_backup(&path, &backup))
        .await
        .map_err(|error| format!("Backup export task failed: {error}"))??;
    Ok(Some(SavedBackup { counts, path }))
}

#[tauri::command]
pub(crate) async fn choose_workspace_backup(
    state: tauri::State<'_, AppState>,
    window: tauri::WebviewWindow,
) -> Result<Option<ChosenBackup>, String> {
    let generation = state.history_generation.load(Ordering::Acquire);
    let Some(path) =
        user_files::choose_open(&window, "Choose workspace backup to restore", &["json"]).await?
    else {
        return Ok(None);
    };
    let display = path.path().to_string_lossy().into_owned();
    let backup = tokio::task::spawn_blocking(move || read_backup(&path))
        .await
        .map_err(|error| format!("Backup restore task failed: {error}"))??;
    let token = uuid::Uuid::new_v4().to_string();
    let window_label = window.label().to_owned();
    {
        let _guard = state.db.lock().unwrap_or_else(|error| error.into_inner());
        if state.history_generation.load(Ordering::Acquire) != generation {
            return Err("The session was reset. Select the backup again.".into());
        }
        state.pending_backup_restore.set(RestoreSelection {
            token: token.clone(),
            window: window_label.clone(),
            expires_at: Instant::now() + RESTORE_TIMEOUT,
            generation,
            backup,
        });
    }
    let app = window.app_handle().clone();
    let expiring_token = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(RESTORE_TIMEOUT).await;
        app.state::<AppState>()
            .pending_backup_restore
            .discard(&expiring_token, &window_label);
    });
    Ok(Some(ChosenBackup {
        token,
        path: display,
    }))
}

#[tauri::command]
pub(crate) fn discard_workspace_backup(
    state: tauri::State<'_, AppState>,
    window: tauri::WebviewWindow,
    token: String,
) {
    state.pending_backup_restore.discard(&token, window.label());
}

#[tauri::command]
pub(crate) async fn restore_workspace_backup(
    state: tauri::State<'_, AppState>,
    window: tauri::WebviewWindow,
    token: String,
) -> Result<BackupCounts, String> {
    let guard = state.db.lock().unwrap_or_else(|error| error.into_inner());
    let db = guard.as_ref().ok_or("Database not initialized")?;
    let generation = state.history_generation.load(Ordering::Acquire);
    let backup = state
        .pending_backup_restore
        .take(&token, window.label(), generation)?;
    db.restore_workspace_copies(&backup)
        .map_err(|error| error.to_string())
}

fn read_backup(selection: &user_files::Selection) -> Result<WorkspaceBackup, String> {
    let bytes = selection.read(MAX_BACKUP_BYTES, SIZE_ERROR)?;
    let backup: WorkspaceBackup = serde_json::from_slice(&bytes).map_err(|error| {
        format!(
            "Invalid workspace backup JSON at line {}, column {}",
            error.line(),
            error.column()
        )
    })?;
    backup.validate().map_err(|error| error.to_string())?;
    Ok(backup)
}

fn write_backup(
    selection: &user_files::Selection,
    backup: &WorkspaceBackup,
) -> Result<String, String> {
    selection.publish(|file| {
        let mut writer = SizeLimitedWriter {
            inner: file,
            remaining: MAX_BACKUP_BYTES,
        };
        serde_json::to_writer(&mut writer, backup)
            .map_err(|error| format!("Could not write backup: {error}"))
    })
}

struct SizeLimitedWriter<W> {
    inner: W,
    remaining: u64,
}

impl<W: Write> Write for SizeLimitedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.remaining {
            return Err(io::Error::other(SIZE_ERROR));
        }
        let written = self.inner.write(bytes)?;
        self.remaining -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn create() -> Self {
            let path =
                std::env::temp_dir().join(format!("900api-backup-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn restore_token_is_bound_to_window_epoch_and_one_use() {
        let pending = PendingRestore::default();
        let db = Database::open(Path::new(":memory:")).unwrap();
        let stage = |expires_at| {
            pending.set(RestoreSelection {
                token: "chosen".into(),
                window: "main".into(),
                expires_at,
                generation: 1,
                backup: db.workspace_backup().unwrap(),
            })
        };
        stage(Instant::now() + RESTORE_TIMEOUT);
        assert!(pending.take("fabricated", "main", 1).is_err());
        assert!(pending.take("chosen", "other", 1).is_err());
        assert!(pending.take("chosen", "main", 2).is_err());
        assert!(pending.take("chosen", "main", 1).is_ok());
        assert!(pending.take("chosen", "main", 1).is_err());

        stage(Instant::now());
        assert!(pending.take("chosen", "main", 1).is_err());
        stage(Instant::now() + RESTORE_TIMEOUT);
        pending.clear();
        assert!(pending.take("chosen", "main", 1).is_err());
    }

    #[test]
    fn workspace_backup_file_round_trips_as_copies() {
        let directory = TestDirectory::create();
        let path = directory.0.join("workspace.json");
        let source = Database::open(Path::new(":memory:")).unwrap();
        let root = source.create_collection("Project", Some("Notes")).unwrap();
        let folder = source
            .create_collection_with_parent("Folder", None, Some(&root.id))
            .unwrap();
        let nested = source
            .create_collection_with_parent("Nested", None, Some(&folder.id))
            .unwrap();
        let request = source
            .create_request_with_settings(
                &nested.id,
                "Request",
                "POST",
                "https://example.invalid",
                "[]",
                "[]",
                "raw",
                "text",
                "bearer",
                r#"{"bearer_token":"token"}"#,
                "console.log('before')",
                "console.log('after')",
                r#"{"timeout_ms":1000}"#,
            )
            .unwrap();
        let example = source
            .create_response_example(&request.id, "Saved", 201, "Created", "{}", "response", 7, 8)
            .unwrap();
        let environment = source.create_environment("Local").unwrap();
        let variables = r#"[{"key":"example","value":"synthetic"}]"#;
        source
            .update_environment(&environment.id, variables)
            .unwrap();
        source
            .add_history("GET", "https://history.invalid", 200, 1, 1)
            .unwrap();
        let backup = source.workspace_backup().unwrap();
        let selected = user_files::selection_in(&path, &directory.0).unwrap();
        write_backup(&selected, &backup).unwrap();
        assert!(write_backup(&selected, &backup).is_err());
        let backup = read_backup(&selected).unwrap();

        let destination = Database::open(Path::new(":memory:")).unwrap();
        let existing_root = destination
            .create_collection("Project", Some("Existing"))
            .unwrap();
        let existing_environment = destination.create_environment("Local").unwrap();
        let manifest = serde_json::to_value(&backup).unwrap();
        for (group, field, invalid) in [
            ("requests", "headers", "[null]"),
            ("requests", "params", "{}"),
            ("requests", "auth_config", r#"{"token":null}"#),
            ("requests", "settings", r#"{"timeout_ms":"fast"}"#),
            ("examples", "headers", r#"{"Content-Type":12}"#),
            ("environments", "variables", r#"[["name","value"]]"#),
        ] {
            let mut corrupted = manifest.clone();
            corrupted[group][0][field] = serde_json::json!(invalid);
            let malformed: WorkspaceBackup = serde_json::from_value(corrupted).unwrap();
            assert!(
                destination.restore_workspace_copies(&malformed).is_err(),
                "{group}.{field}"
            );
        }
        assert_eq!(destination.list_collections().unwrap().len(), 1);
        assert_eq!(destination.list_environments().unwrap().len(), 1);
        let counts = destination.restore_workspace_copies(&backup).unwrap();
        assert_eq!(
            serde_json::to_value(counts).unwrap(),
            serde_json::json!({
                "collections": 3, "requests": 1, "examples": 1, "environments": 1
            })
        );
        destination.restore_workspace_copies(&backup).unwrap();

        let collections = destination.list_collections().unwrap();
        let copied_root = collections
            .iter()
            .find(|row| row.name == "Project (restored)")
            .unwrap();
        assert_ne!(copied_root.id, root.id);
        assert_eq!(copied_root.description, root.description);
        assert_eq!(copied_root.sort_order, root.sort_order);
        assert_eq!(copied_root.updated_at, root.updated_at);
        assert_eq!(
            destination
                .get_collection(&existing_root.id)
                .unwrap()
                .description
                .as_deref(),
            Some("Existing")
        );
        assert!(collections
            .iter()
            .any(|row| row.name == "Project (restored 2)"));
        let copied_folder = collections
            .iter()
            .find(|row| row.parent_id.as_ref() == Some(&copied_root.id))
            .unwrap();
        let copied_nested = collections
            .iter()
            .find(|row| row.parent_id.as_ref() == Some(&copied_folder.id))
            .unwrap();
        let copied_request = destination
            .list_requests(&copied_nested.id)
            .unwrap()
            .pop()
            .unwrap();
        let copied_example = destination
            .list_response_examples(&copied_request.id)
            .unwrap()
            .pop()
            .unwrap();
        let mut expected = serde_json::to_value(request).unwrap();
        assert_ne!(expected["id"], copied_request.id);
        expected["id"] = serde_json::json!(copied_request.id);
        expected["collection_id"] = serde_json::json!(copied_nested.id);
        assert_eq!(serde_json::to_value(&copied_request).unwrap(), expected);

        let mut expected = serde_json::to_value(example).unwrap();
        assert_ne!(expected["id"], copied_example.id);
        expected["id"] = serde_json::json!(copied_example.id);
        expected["request_id"] = serde_json::json!(copied_request.id);
        assert_eq!(serde_json::to_value(copied_example).unwrap(), expected);

        let environments = destination.list_environments().unwrap();
        let copied_environment = environments
            .iter()
            .find(|row| row.name == "Local (restored)")
            .unwrap();
        assert_ne!(copied_environment.id, environment.id);
        assert_eq!(copied_environment.variables, variables);
        assert_eq!(
            environments
                .iter()
                .find(|row| row.id == existing_environment.id)
                .unwrap()
                .variables,
            "[]"
        );
        assert!(environments
            .iter()
            .any(|row| row.name == "Local (restored 2)"));
        assert!(destination.list_history(10).unwrap().is_empty());
    }

    #[test]
    fn workspace_backup_rejects_bad_files_and_preserves_existing_destination() {
        let directory = TestDirectory::create();
        let path = directory.0.join("invalid.json");
        let source = Database::open(Path::new(":memory:")).unwrap();
        let backup = source.workspace_backup().unwrap();

        fs::write(&path, b"unrelated file").unwrap();
        assert!(
            read_backup(&user_files::selection_in(&path, path.parent().unwrap()).unwrap()).is_err()
        );
        assert!(write_backup(
            &user_files::selection_in(&path, path.parent().unwrap()).unwrap(),
            &backup
        )
        .is_err());
        assert_eq!(fs::read(&path).unwrap(), b"unrelated file");

        let mut future = serde_json::to_value(&backup).unwrap();
        future["version"] = serde_json::json!(999);
        fs::write(&path, serde_json::to_vec(&future).unwrap()).unwrap();
        let error = read_backup(&user_files::selection_in(&path, path.parent().unwrap()).unwrap())
            .unwrap_err();
        assert!(error.contains("unsupported format or version"));

        let file = File::create(&path).unwrap();
        file.set_len(MAX_BACKUP_BYTES + 1).unwrap();
        drop(file);
        assert_eq!(
            read_backup(&user_files::selection_in(&path, path.parent().unwrap()).unwrap())
                .unwrap_err(),
            SIZE_ERROR
        );

        let mut writer = SizeLimitedWriter {
            inner: Vec::new(),
            remaining: 3,
        };
        writer.write_all(b"abc").unwrap();
        assert!(writer.write_all(b"d").is_err());
        assert_eq!(writer.inner, b"abc");
    }
}
