use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};

use tauri_plugin_dialog::DialogExt;

const EXISTS: &str = "The destination already exists. Choose a new file name.";
const CHANGED: &str = "The selected directory changed. Select the destination again.";

pub(crate) const MAX_IMPORT_BYTES: u64 = 64 * 1024 * 1024;

static PICKER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

pub(crate) async fn choose_open(
    window: &tauri::WebviewWindow,
    title: &str,
    extensions: &[&str],
) -> Result<Option<Selection>, String> {
    let _picker = PICKER
        .try_acquire()
        .map_err(|_| "A file picker is already open.")?;
    let (send, receive) = tokio::sync::oneshot::channel();
    dialog(window, title, extensions).pick_file(move |path| {
        let _ = send.send(path);
    });
    accept_selection(
        receive
            .await
            .map_err(|_| "Could not open the file picker.")?,
    )
    .await
}

pub(crate) async fn choose_save(
    window: &tauri::WebviewWindow,
    title: &str,
    extensions: &[&str],
    suggestion: &str,
) -> Result<Option<Selection>, String> {
    let _picker = PICKER
        .try_acquire()
        .map_err(|_| "A file picker is already open.")?;
    let (send, receive) = tokio::sync::oneshot::channel();
    dialog(window, title, extensions)
        .set_file_name(safe_suggestion(suggestion))
        .save_file(move |path| {
            let _ = send.send(path);
        });
    accept_selection(
        receive
            .await
            .map_err(|_| "Could not open the file picker.")?,
    )
    .await
}

async fn accept_selection(
    file: Option<tauri_plugin_dialog::FilePath>,
) -> Result<Option<Selection>, String> {
    let Some(file) = file else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|_| "Choose a local file.")?;
    tokio::task::spawn_blocking(move || selection(&path))
        .await
        .map_err(|error| error.to_string())?
        .map(Some)
}

fn dialog(
    window: &tauri::WebviewWindow,
    title: &str,
    extensions: &[&str],
) -> tauri_plugin_dialog::FileDialogBuilder<tauri::Wry> {
    let builder = window
        .dialog()
        .file()
        .set_title(title)
        .add_filter(title, extensions);
    #[cfg(desktop)]
    let builder = builder.set_parent(window);
    builder
}

fn safe_suggestion(value: &str) -> String {
    let name: String = value
        .chars()
        .take(120)
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() {
        "900api-export".into()
    } else {
        name.into()
    }
}

pub(crate) fn selection(path: &Path) -> Result<Selection, String> {
    let home = dirs::home_dir().ok_or("Could not locate your home directory.")?;
    selection_in(path, &home)
}

pub(crate) fn selection_in(path: &Path, home: &Path) -> Result<Selection, String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err("Choose an absolute file path.".into());
    }
    let leaf = path.file_name().ok_or("Choose a file name.")?;
    #[cfg(windows)]
    if leaf.to_string_lossy().contains(':') {
        return Err("Alternate data streams are unsupported.".into());
    }
    let home = home.canonicalize().map_err(|error| error.to_string())?;
    let parent = path
        .parent()
        .ok_or("Choose a destination directory.")?
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !parent.starts_with(home) {
        return Err("Choose a file inside your home folder.".into());
    }
    let directory = platform::Directory::open(&parent).map_err(|error| error.to_string())?;
    Ok(Selection {
        path: parent.join(leaf),
        directory,
    })
}

pub(crate) fn directory_identity(path: &Path) -> io::Result<[u64; 3]> {
    platform::Directory::open(path)?.identity()
}

pub(crate) struct Selection {
    path: PathBuf,
    directory: platform::Directory,
}

impl Selection {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn directory_identity(&self) -> io::Result<[u64; 3]> {
        self.directory.identity()
    }

    pub(crate) fn read(&self, limit: u64, size_error: &str) -> Result<Vec<u8>, String> {
        let leaf = self.path.file_name().ok_or("Choose a file name.")?;
        let parent = self
            .path
            .parent()
            .ok_or("Choose a destination directory.")?;
        if !self
            .directory
            .still_at(parent)
            .map_err(|error| error.to_string())?
        {
            return Err(CHANGED.into());
        }
        let file = self
            .directory
            .open_read(leaf)
            .map_err(|error| format!("Could not open the selected file: {error}"))?;
        let before = file.metadata().map_err(|error| error.to_string())?;
        if !before.is_file() {
            return Err("Choose a regular file.".into());
        }
        if before.len() > limit {
            return Err(size_error.into());
        }
        let mut bytes = Vec::new();
        (&file)
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > limit {
            return Err(size_error.into());
        }
        let after = file.metadata().map_err(|error| error.to_string())?;
        if before.len() != after.len()
            || before.modified().ok() != after.modified().ok()
            || !self
                .directory
                .still_at(parent)
                .map_err(|error| error.to_string())?
            || !self
                .directory
                .matches_file(leaf, &file)
                .map_err(|error| error.to_string())?
        {
            return Err(
                "The selected file changed while it was being read. Select it again.".into(),
            );
        }
        Ok(bytes)
    }

    pub(crate) fn publish(
        &self,
        write: impl FnOnce(&mut dyn Write) -> Result<(), String>,
    ) -> Result<String, String> {
        let leaf = self.path.file_name().ok_or("Choose a file name.")?;
        match fs::symlink_metadata(&self.path) {
            Ok(_) => return Err(EXISTS.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        let temporary = format!(".900api-{}.tmp", uuid::Uuid::new_v4());
        let temporary = OsStr::new(&temporary);
        let file = self
            .directory
            .create_new(temporary)
            .map_err(|error| error.to_string())?;
        let result = (|| {
            #[cfg(target_os = "macos")]
            platform::discard_inherited_acl(&file).map_err(|error| error.to_string())?;
            let mut writer = BufWriter::new(file);
            write(&mut writer)?;
            let file = writer.into_inner().map_err(|error| error.to_string())?;
            file.sync_all().map_err(|error| error.to_string())?;
            if !self
                .directory
                .still_at(self.path.parent().unwrap())
                .map_err(|error| error.to_string())?
                || !self
                    .directory
                    .matches_file(temporary, &file)
                    .map_err(|error| error.to_string())?
            {
                return Err(CHANGED.into());
            }
            // Windows must close the temporary file before publishing its new name.
            drop(file);
            self.directory.publish(temporary, leaf).map_err(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    EXISTS.into()
                } else {
                    format!("Could not save the selected file: {error}")
                }
            })?;
            Ok(self.path.to_string_lossy().into_owned())
        })();
        self.directory.remove(temporary);
        result
    }
}

pub(crate) async fn publish_bytes(selection: Selection, content: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        selection.publish(|writer| {
            writer
                .write_all(content.as_bytes())
                .map_err(|error| error.to_string())
        })
    })
    .await
    .map_err(|error| format!("Export task failed: {error}"))?
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TextExportKind {
    Markdown,
    Html,
    ResponseJson,
    ResponseHtml,
    ResponseXml,
    ResponseText,
}

#[tauri::command]
pub(crate) async fn save_text_export(
    window: tauri::WebviewWindow,
    kind: TextExportKind,
    suggested_name: String,
    content: String,
) -> Result<Option<String>, String> {
    let (title, extension) = match kind {
        TextExportKind::Markdown => ("Export Markdown documentation", "md"),
        TextExportKind::Html => ("Export HTML documentation", "html"),
        TextExportKind::ResponseJson => ("Save response body", "json"),
        TextExportKind::ResponseHtml => ("Save response body", "html"),
        TextExportKind::ResponseXml => ("Save response body", "xml"),
        TextExportKind::ResponseText => ("Save response body", "txt"),
    };
    let Some(path) = choose_save(&window, title, &[extension], &suggested_name).await? else {
        return Ok(None);
    };
    publish_bytes(path, content).await.map(Some)
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    pub(super) struct Directory(File);

    fn c_name(name: &OsStr) -> io::Result<CString> {
        CString::new(name.as_bytes()).map_err(io::Error::other)
    }

    fn open_at(directory: &File, name: &OsStr, flags: i32, mode: libc::mode_t) -> io::Result<File> {
        let name = c_name(name)?;
        // SAFETY: name is a valid C string and directory is open for the duration of the call.
        let fd = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                name.as_ptr(),
                flags | libc::O_CLOEXEC,
                mode as libc::c_uint,
            )
        };
        if fd < 0 {
            Err(io::Error::last_os_error())
        } else {
            // SAFETY: openat returned a new descriptor owned by this call.
            Ok(unsafe { File::from_raw_fd(fd) })
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn discard_inherited_acl(file: &File) -> io::Result<()> {
        extern "C" {
            fn acl_init(count: libc::c_int) -> *mut libc::c_void;
            fn acl_set_fd_np(
                fd: libc::c_int,
                acl: *mut libc::c_void,
                kind: libc::c_uint,
            ) -> libc::c_int;
            fn acl_free(acl: *mut libc::c_void) -> libc::c_int;
        }

        // SAFETY: zero entries requests a valid empty extended ACL from libSystem.
        let acl = unsafe { acl_init(0) };
        if acl.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the ACL and open file are valid. 0x100 is ACL_TYPE_EXTENDED.
        let result = unsafe { acl_set_fd_np(file.as_raw_fd(), acl, 0x100) };
        let status = if result == 0 {
            Ok(())
        } else {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ENOTSUP) {
                Ok(())
            } else {
                Err(error)
            }
        };
        // SAFETY: acl_init allocated the ACL, and acl_set_fd_np does not take ownership.
        unsafe {
            acl_free(acl);
        }
        status
    }

    fn same(a: &fs::Metadata, b: &fs::Metadata) -> bool {
        (a.dev(), a.ino()) == (b.dev(), b.ino())
    }

    impl Directory {
        pub(super) fn open(path: &Path) -> io::Result<Self> {
            let mut directory = File::open("/")?;
            for component in path.components() {
                if let Component::Normal(name) = component {
                    directory = open_at(
                        &directory,
                        name,
                        libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_RDONLY,
                        0,
                    )?;
                }
            }
            Ok(Self(directory))
        }

        pub(super) fn identity(&self) -> io::Result<[u64; 3]> {
            let metadata = self.0.metadata()?;
            Ok([metadata.dev(), metadata.ino(), 0])
        }

        pub(super) fn still_at(&self, path: &Path) -> io::Result<bool> {
            Ok(same(&self.0.metadata()?, &Self::open(path)?.0.metadata()?))
        }

        pub(super) fn open_read(&self, name: &OsStr) -> io::Result<File> {
            open_at(
                &self.0,
                name,
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK,
                0,
            )
        }

        pub(super) fn create_new(&self, name: &OsStr) -> io::Result<File> {
            open_at(
                &self.0,
                name,
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW,
                0o600,
            )
        }

        pub(super) fn matches_file(&self, name: &OsStr, expected: &File) -> io::Result<bool> {
            Ok(same(
                &self.open_read(name)?.metadata()?,
                &expected.metadata()?,
            ))
        }

        pub(super) fn publish(&self, source: &OsStr, destination: &OsStr) -> io::Result<()> {
            let source = c_name(source)?;
            let destination = c_name(destination)?;
            let fd = self.0.as_raw_fd();
            // SAFETY: the names are valid C strings relative to a live directory descriptor.
            let result = unsafe { libc::linkat(fd, source.as_ptr(), fd, destination.as_ptr(), 0) };
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }

        pub(super) fn remove(&self, name: &OsStr) {
            if let Ok(name) = c_name(name) {
                // SAFETY: the name is a valid C string relative to a live directory descriptor.
                unsafe {
                    libc::unlinkat(self.0.as_raw_fd(), name.as_ptr(), 0);
                }
            }
        }
    }
}

#[cfg(windows)]
mod platform;

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("900api-file-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn choose(&self, name: &str) -> Selection {
            selection_in(&self.0.join(name), &self.0).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn writes_only_new_files_and_cleans_up_temporary_exports() {
        let fixture = Fixture::new();
        let selection = fixture.choose("chosen.json");
        let path = selection
            .publish(|file| file.write_all(b"first").map_err(|error| error.to_string()))
            .unwrap();
        assert_eq!(fs::read(path).unwrap(), b"first");
        assert_eq!(selection.publish(|_| Ok(())).unwrap_err(), EXISTS);
        assert_eq!(fs::read(fixture.0.join("chosen.json")).unwrap(), b"first");
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    }

    #[test]
    fn preserves_file_created_while_export_is_prepared() {
        let fixture = Fixture::new();
        let path = fixture.0.join("chosen.txt");
        let selection = fixture.choose("chosen.txt");
        let error = selection
            .publish(|file| {
                fs::write(&path, "from a second process").unwrap();
                file.write_all(b"export data").unwrap();
                Ok(())
            })
            .unwrap_err();
        assert_eq!(error, EXISTS);
        assert_eq!(fs::read_to_string(path).unwrap(), "from a second process");
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    }

    #[test]
    fn requires_a_selected_regular_file_and_applies_size_limit() {
        let fixture = Fixture::new();
        fs::create_dir(fixture.0.join("directory")).unwrap();
        assert!(fixture.choose("directory").read(32, "too large").is_err());
        fs::write(fixture.0.join("file"), b"small").unwrap();
        assert_eq!(
            fixture.choose("file").read(4, "too large").unwrap_err(),
            "too large"
        );
        assert_eq!(
            fixture.choose("file").read(5, "too large").unwrap(),
            b"small"
        );
        assert!(selection_in(&fixture.0.join("../outside-file"), &fixture.0).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_io_if_the_selected_directory_was_replaced() {
        let fixture = Fixture::new();
        let parent = fixture.0.join("chosen");
        let retired = fixture.0.join("retired");
        fs::create_dir(&parent).unwrap();
        fs::write(parent.join("input"), "original").unwrap();
        let input = selection_in(&parent.join("input"), &fixture.0).unwrap();
        let output = selection_in(&parent.join("output"), &fixture.0).unwrap();
        fs::rename(&parent, &retired).unwrap();
        fs::create_dir(&parent).unwrap();
        fs::write(parent.join("input"), "replacement").unwrap();

        assert_eq!(input.read(64, "too large").unwrap_err(), CHANGED);
        assert_eq!(output.publish(|_| Ok(())).unwrap_err(), CHANGED);
        assert!(!retired.join("output").exists());
        assert!(!parent.join("output").exists());
        assert_eq!(fs::read_dir(retired).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_and_fifos_do_not_open_and_exports_are_owner_only() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let fixture = Fixture::new();
        let actual = fixture.0.join("actual");
        fs::write(&actual, b"private").unwrap();
        symlink(&actual, fixture.0.join("link")).unwrap();
        assert!(fixture.choose("link").read(32, "too large").is_err());
        assert_eq!(
            fixture.choose("link").publish(|_| Ok(())).unwrap_err(),
            EXISTS
        );
        assert_eq!(fs::read(actual).unwrap(), b"private");

        let fifo = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(
            fixture.0.join("fifo").as_os_str(),
        ))
        .unwrap();
        // SAFETY: fixture path is a NUL-terminated C string.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert!(fixture.choose("fifo").read(32, "too large").is_err());

        let result = fixture.choose("export").publish(|_| Ok(())).unwrap();
        assert_eq!(
            fs::metadata(result).unwrap().permissions().mode() & 0o077,
            0
        );
    }
}
