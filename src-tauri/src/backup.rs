use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

use crate::commands::{validate_user_file_path, with_db};
use crate::db::backup::{BackupCounts, WorkspaceBackup, MAX_BACKUP_BYTES, SIZE_ERROR};
use crate::AppState;

#[tauri::command]
pub(crate) async fn export_workspace_backup(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<BackupCounts, String> {
    let target = validate_user_file_path(&path)?;
    let backup = with_db(&state, |db| db.workspace_backup())?;
    let counts = backup.counts();
    tokio::task::spawn_blocking(move || write_backup(&target, &backup))
        .await
        .map_err(|error| format!("Backup export task failed: {error}"))??;
    Ok(counts)
}

#[tauri::command]
pub(crate) async fn restore_workspace_backup(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<BackupCounts, String> {
    let source = validate_user_file_path(&path)?;
    let backup = tokio::task::spawn_blocking(move || read_backup(&source))
        .await
        .map_err(|error| format!("Backup restore task failed: {error}"))??;
    with_db(&state, |db| db.restore_workspace_copies(&backup))
}

fn read_backup(path: &Path) -> Result<WorkspaceBackup, String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|error| format!("Could not open backup: {error}"))?;
    if !metadata.is_file() {
        return Err("Workspace backup must be a regular file".into());
    }
    if metadata.len() > MAX_BACKUP_BYTES {
        return Err(SIZE_ERROR.into());
    }
    let file = File::open(path).map_err(|error| format!("Could not open backup: {error}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_BACKUP_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read backup: {error}"))?;
    if bytes.len() as u64 > MAX_BACKUP_BYTES {
        return Err(SIZE_ERROR.into());
    }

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

fn write_backup(path: &Path, backup: &WorkspaceBackup) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            read_backup(path).map_err(|_| {
                "Choose a new file name or select a valid 900API workspace backup to replace"
                    .to_string()
            })?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Could not inspect the backup destination: {error}")),
    }

    let temporary = path.with_file_name(format!(".900api-backup-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let file = options
        .open(&temporary)
        .map_err(|error| format!("Could not create backup: {error}"))?;
    let result = (|| {
        let mut writer = SizeLimitedWriter {
            inner: io::BufWriter::new(file),
            remaining: MAX_BACKUP_BYTES,
        };
        serde_json::to_writer(&mut writer, backup)
            .map_err(|error| format!("Could not write backup: {error}"))?;
        let file = writer
            .inner
            .into_inner()
            .map_err(|error| format!("Could not flush backup: {error}"))?;
        file.sync_all()
            .map_err(|error| format!("Could not sync backup: {error}"))?;
        drop(file);
        fs::rename(&temporary, path).map_err(|error| format!("Could not save backup: {error}"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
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
    use std::path::PathBuf;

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
        write_backup(&path, &backup).unwrap();
        write_backup(&path, &backup).unwrap();
        let backup = read_backup(&path).unwrap();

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
        assert!(read_backup(&path).is_err());
        assert!(write_backup(&path, &backup).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"unrelated file");

        let mut future = serde_json::to_value(&backup).unwrap();
        future["version"] = serde_json::json!(999);
        fs::write(&path, serde_json::to_vec(&future).unwrap()).unwrap();
        let error = read_backup(&path).unwrap_err();
        assert!(error.contains("unsupported format or version"));

        let file = File::create(&path).unwrap();
        file.set_len(MAX_BACKUP_BYTES + 1).unwrap();
        drop(file);
        assert_eq!(read_backup(&path).unwrap_err(), SIZE_ERROR);

        let mut writer = SizeLimitedWriter {
            inner: Vec::new(),
            remaining: 3,
        };
        writer.write_all(b"abc").unwrap();
        assert!(writer.write_all(b"d").is_err());
        assert_eq!(writer.inner, b"abc");
    }
}
