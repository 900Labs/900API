use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{oneshot, watch, Semaphore};

use crate::models::EnvironmentVariable;
use crate::AppState;

const MAX_SEND_BYTES: usize = 16 * 1024 * 1024;
const MAX_SEND_FILES: usize = 8;
const MAX_STORE_BYTES: usize = 64 * 1024 * 1024;
const MAX_STORE_FILES: usize = 64;
const STALE_FILE: &str = "The selected file is no longer available. Choose it again.";

pub(crate) struct UploadStore {
    state: Mutex<StoreState>,
    picker: Semaphore,
}

struct StoreState {
    files: HashMap<String, SelectedFile>,
    total_bytes: usize,
    generation: watch::Sender<u64>,
}

impl Default for UploadStore {
    fn default() -> Self {
        Self {
            state: Mutex::new(StoreState {
                files: HashMap::new(),
                total_bytes: 0,
                generation: watch::channel(0).0,
            }),
            picker: Semaphore::new(1),
        }
    }
}

struct SelectedFile {
    name: String,
    bytes: Bytes,
}

#[derive(Serialize)]
pub(crate) struct UploadSelection {
    token: String,
    name: String,
    size: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UploadInput {
    pub(crate) mode: UploadMode,
    files: Vec<UploadReference>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UploadMode {
    Binary,
    Multipart,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadReference {
    token: String,
    field: String,
}

pub(crate) struct UploadPart {
    pub(crate) field: String,
    pub(crate) name: String,
    pub(crate) bytes: Bytes,
}

pub(crate) enum UploadBody {
    Binary(Bytes),
    Multipart(Vec<UploadPart>),
}

pub(crate) struct PreparedUpload {
    pub(crate) body: UploadBody,
    pub(crate) reset: watch::Receiver<u64>,
}

impl UploadStore {
    fn generation(&self) -> u64 {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let generation = *state.generation.borrow();
        generation
    }

    pub(crate) fn reset(&self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.files.clear();
        state.total_bytes = 0;
        state
            .generation
            .send_modify(|current| *current = current.wrapping_add(1));
    }

    fn insert(&self, generation: u64, file: SelectedFile) -> Result<UploadSelection, String> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if *state.generation.borrow() != generation {
            return Err(STALE_FILE.into());
        }
        let size = file.bytes.len();
        if size > MAX_SEND_BYTES {
            return Err("Each selected file must be at most 16 MiB.".into());
        }
        if state.files.len() >= MAX_STORE_FILES || state.total_bytes + size > MAX_STORE_BYTES {
            return Err(
                "The session file limit was reached. Remove an attachment before choosing another."
                    .into(),
            );
        }
        let token = uuid::Uuid::new_v4().to_string();
        let name = file.name.clone();
        state.total_bytes += size;
        state.files.insert(token.clone(), file);
        Ok(UploadSelection { token, name, size })
    }

    fn release(&self, token: &str) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(file) = state.files.remove(token) {
            state.total_bytes -= file.bytes.len();
            return true;
        }
        false
    }

    pub(crate) fn resolve(
        &self,
        input: UploadInput,
        variables: &[EnvironmentVariable],
    ) -> Result<PreparedUpload, String> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let body = match input.mode {
            UploadMode::Binary => {
                let [file] = input.files.as_slice() else {
                    return Err("Binary upload requires one file.".into());
                };
                if !file.field.is_empty() {
                    return Err("Binary upload does not accept a form field name.".into());
                }
                let selected = state.files.get(&file.token).ok_or(STALE_FILE)?;
                UploadBody::Binary(selected.bytes.clone())
            }
            UploadMode::Multipart => {
                if input.files.is_empty() || input.files.len() > MAX_SEND_FILES {
                    return Err("Multipart upload requires between one and eight files.".into());
                }
                let mut total_bytes = 0;
                let mut parts = Vec::with_capacity(input.files.len());
                let mut resolver = crate::http::variables::Resolver::new(variables);
                for file in input.files {
                    let field = resolver.resolve(&file.field)?;
                    if !safe_field_name(&field) {
                        return Err("Multipart file field names must be nonblank and contain no control characters.".into());
                    }
                    let selected = state.files.get(&file.token).ok_or(STALE_FILE)?;
                    total_bytes += selected.bytes.len();
                    if total_bytes > MAX_SEND_BYTES {
                        return Err("Attached files exceed the 16 MiB total per request.".into());
                    }
                    parts.push(UploadPart {
                        field,
                        name: selected.name.clone(),
                        bytes: selected.bytes.clone(),
                    });
                }
                UploadBody::Multipart(parts)
            }
        };
        Ok(PreparedUpload {
            body,
            reset: state.generation.subscribe(),
        })
    }
}

pub(crate) fn safe_field_name(field: &str) -> bool {
    !field.trim().is_empty() && field.len() <= 1024 && !field.chars().any(char::is_control)
}

fn read_file(path: &Path) -> Result<SelectedFile, String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Unsupported file name.")?;
    if name.chars().any(char::is_control) {
        return Err("File names containing control characters are unsupported.".into());
    }
    let file_error = "Choose a readable regular file. Symbolic links are unsupported.";
    let selected = fs::symlink_metadata(path).map_err(|_| file_error)?;
    if !selected.is_file() {
        return Err(file_error.into());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Reject a substituted symlink at open time and avoid waiting on a substituted FIFO.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(|_| file_error)?;
    let opened = file.metadata().map_err(|_| file_error)?;
    if !opened.is_file() {
        return Err(file_error.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (opened.dev(), opened.ino()) != (selected.dev(), selected.ino()) {
            return Err(file_error.into());
        }
    }
    if opened.len() > MAX_SEND_BYTES as u64 {
        return Err("Each selected file must be at most 16 MiB.".into());
    }

    let mut bytes = Vec::with_capacity(opened.len() as usize);
    file.take(MAX_SEND_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| file_error)?;
    if bytes.len() > MAX_SEND_BYTES {
        return Err("Each selected file must be at most 16 MiB.".into());
    }
    Ok(SelectedFile {
        name: name.into(),
        bytes: bytes.into(),
    })
}

#[tauri::command]
pub(crate) async fn choose_upload_file(
    state: tauri::State<'_, AppState>,
    window: tauri::WebviewWindow,
) -> Result<Option<UploadSelection>, String> {
    let _picker = state
        .uploads
        .picker
        .try_acquire()
        .map_err(|_| "A file picker is already open.")?;
    let generation = state.uploads.generation();
    let (send, receive) = oneshot::channel();
    let picker = window.dialog().file();
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    let picker = picker.set_parent(&window);
    picker.pick_file(move |file| {
        let _ = send.send(file);
    });
    let Some(file) = receive
        .await
        .map_err(|_| "Could not open the file picker.")?
    else {
        return Ok(None);
    };
    if generation != state.uploads.generation() {
        return Err(STALE_FILE.into());
    }
    let path = file
        .into_path()
        .map_err(|_| "Choose a file on this computer.")?;
    let selected = tokio::task::spawn_blocking(move || read_file(&path))
        .await
        .map_err(|_| "Could not read the selected file.")??;
    state.uploads.insert(generation, selected).map(Some)
}

#[tauri::command]
pub(crate) fn release_upload_file(state: tauri::State<'_, AppState>, token: String) -> bool {
    state.uploads.release(&token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn select(store: &UploadStore, bytes: Bytes) -> UploadSelection {
        store
            .insert(
                store.generation(),
                SelectedFile {
                    name: "test.bin".into(),
                    bytes,
                },
            )
            .unwrap()
    }

    fn input(mode: &str, files: &[(&str, &str)]) -> UploadInput {
        serde_json::from_value(json!({
            "mode": mode,
            "files": files.iter().map(|(token, field)| json!({ "token": token, "field": field })).collect::<Vec<_>>(),
        })).unwrap()
    }

    #[tokio::test]
    async fn upload_tokens_survive_sends_until_release_or_reset() {
        let store = UploadStore::default();
        let selection = select(&store, Bytes::from_static(&[0x00, 0xFE, 0xFF]));
        for _ in 0..2 {
            let prepared = store
                .resolve(input("binary", &[(&selection.token, "")]), &[])
                .unwrap();
            assert!(
                matches!(prepared.body, UploadBody::Binary(bytes) if bytes.as_ref() == [0x00, 0xFE, 0xFF])
            );
        }
        assert!(store.release(&selection.token));
        assert!(!store.release(&selection.token));
        assert!(store
            .resolve(input("binary", &[(&selection.token, "")]), &[])
            .is_err());

        let picked_before_reset = store.generation();
        let selection = select(&store, Bytes::new());
        let mut prepared = store
            .resolve(input("binary", &[(&selection.token, "")]), &[])
            .unwrap();
        store.reset();
        prepared.reset.changed().await.unwrap();
        assert!(store
            .insert(
                picked_before_reset,
                SelectedFile {
                    name: "stale.bin".into(),
                    bytes: Bytes::new()
                }
            )
            .is_err());
        assert!(store
            .resolve(input("binary", &[(&selection.token, "")]), &[])
            .is_err());
    }

    #[test]
    fn upload_limits_and_invalid_references_are_rejected() {
        let store = UploadStore::default();
        let large = Bytes::from(vec![0; MAX_SEND_BYTES]);
        let selection = select(&store, large.clone());
        assert!(store
            .resolve(
                input(
                    "multipart",
                    &[(&selection.token, "one"), (&selection.token, "two")]
                ),
                &[]
            )
            .is_err());
        assert!(store
            .resolve(input("binary", &[(&selection.token, "field")]), &[])
            .is_err());
        assert!(store
            .resolve(input("multipart", &[(&selection.token, " \t")]), &[])
            .is_err());
        assert!(store
            .resolve(
                input("multipart", &[(&selection.token, "line\nbreak")]),
                &[]
            )
            .is_err());
        assert!(store
            .resolve(
                input(
                    "multipart",
                    &[(selection.token.as_str(), "file"); MAX_SEND_FILES + 1]
                ),
                &[]
            )
            .is_err());
        for _ in 0..3 {
            select(&store, large.clone());
        }
        assert!(store
            .insert(
                store.generation(),
                SelectedFile {
                    name: "extra".into(),
                    bytes: Bytes::from_static(b"x")
                }
            )
            .is_err());
        store.reset();
        for _ in 0..MAX_STORE_FILES {
            select(&store, Bytes::new());
        }
        assert!(store
            .insert(
                store.generation(),
                SelectedFile {
                    name: "extra".into(),
                    bytes: Bytes::new()
                }
            )
            .is_err());
    }

    #[test]
    fn upload_file_reader_returns_basename_and_rejects_nonregular_or_oversized_files() {
        let directory =
            std::env::temp_dir().join(format!("900api-upload-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("fixture.bin");
        fs::write(&path, [1, 0, 255]).unwrap();
        let selected = read_file(&path).unwrap();
        assert_eq!(selected.name, "fixture.bin");
        assert_eq!(selected.bytes.as_ref(), [1, 0, 255]);
        assert!(read_file(&directory).is_err());
        #[cfg(unix)]
        {
            let link = directory.join("symbolic.bin");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(read_file(&link).is_err());
        }
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_SEND_BYTES as u64 + 1)
            .unwrap();
        assert!(read_file(&path).is_err());
        fs::remove_dir_all(directory).unwrap();
    }
}
