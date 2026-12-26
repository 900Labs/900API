use super::*;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};

const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
const CREATE_NEW: u32 = 1;
const GENERIC_WRITE: u32 = 0x4000_0000;

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[derive(Default)]
#[repr(C)]
struct FileInformation {
    attributes: u32,
    creation_time: [u32; 2],
    access_time: [u32; 2],
    write_time: [u32; 2],
    volume: u32,
    size_high: u32,
    size_low: u32,
    link_count: u32,
    index_high: u32,
    index_low: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const SecurityAttributes,
        disposition: u32,
        flags: u32,
        template: RawHandle,
    ) -> RawHandle;
    fn GetFileInformationByHandle(handle: RawHandle, result: *mut FileInformation) -> i32;
    fn GetVolumeInformationByHandleW(
        handle: RawHandle,
        volume_name: *mut u16,
        volume_name_len: u32,
        serial: *mut u32,
        max_component_len: *mut u32,
        filesystem_flags: *mut u32,
        filesystem_name: *mut u16,
        filesystem_name_len: u32,
    ) -> i32;
    fn LocalFree(handle: *mut c_void) -> *mut c_void;
    fn MoveFileExW(source: *const u16, destination: *const u16, flags: u32) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn no_reparse(file: File) -> io::Result<File> {
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other(
            "Symbolic links and reparse points are unsupported.",
        ));
    }
    Ok(file)
}

fn identity(file: &File) -> io::Result<(u32, u32, u32)> {
    let mut information = FileInformation::default();
    // SAFETY: the live file handle and writable repr(C) output are valid for the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        information.volume,
        information.index_high,
        information.index_low,
    ))
}

pub(super) struct Directory {
    path: PathBuf,
    file: File,
    _ancestors: Vec<File>,
}

fn lock_directory(path: &Path) -> io::Result<File> {
    let file = no_reparse(
        fs::OpenOptions::new()
            .read(true)
            // A live directory handle excludes deletion or rename of the selected folder.
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?,
    )?;
    if !file.metadata()?.is_dir() {
        return Err(io::Error::other("Choose a directory."));
    }
    Ok(file)
}

impl Directory {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        // Retain every ancestor handle so none of the path components can be
        // renamed or replaced while the selected directory is in use.
        let mut paths: Vec<_> = path.ancestors().skip(1).collect();
        paths.reverse();
        let ancestors = paths
            .into_iter()
            .map(lock_directory)
            .collect::<io::Result<_>>()?;
        let file = lock_directory(path)?;
        Ok(Self {
            path: path.into(),
            file,
            _ancestors: ancestors,
        })
    }

    pub(super) fn identity(&self) -> io::Result<[u64; 3]> {
        let (volume, index_high, index_low) = identity(&self.file)?;
        Ok([
            u64::from(volume),
            u64::from(index_high),
            u64::from(index_low),
        ])
    }

    pub(super) fn still_at(&self, path: &Path) -> io::Result<bool> {
        Ok(identity(&self.file)? == identity(&lock_directory(path)?)?)
    }

    pub(super) fn open_read(&self, name: &OsStr) -> io::Result<File> {
        if !self.still_at(&self.path)? {
            return Err(io::Error::other(CHANGED));
        }
        let file = no_reparse(
            fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(self.path.join(name))?,
        )?;
        if !self.still_at(&self.path)? {
            return Err(io::Error::other(CHANGED));
        }
        Ok(file)
    }

    pub(super) fn create_new(&self, name: &OsStr) -> io::Result<File> {
        if !self.still_at(&self.path)? {
            return Err(io::Error::other(CHANGED));
        }
        let mut filesystem_flags = 0;
        // SAFETY: the live directory handle and flag output are valid for this call.
        if unsafe {
            GetVolumeInformationByHandleW(
                self.file.as_raw_handle(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut filesystem_flags,
                std::ptr::null_mut(),
                0,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        const FILE_PERSISTENT_ACLS: u32 = 0x8;
        if filesystem_flags & FILE_PERSISTENT_ACLS == 0 {
            return Err(io::Error::other(
                "Choose a destination that supports private file permissions.",
            ));
        }
        let mut descriptor = std::ptr::null_mut();
        // Protected DACL with a single allow ACE for the file's owner.
        let sddl: Vec<_> = "D:P(A;;GA;;;OW)".encode_utf16().chain(Some(0)).collect();
        // SAFETY: the SDDL string is NUL-terminated and the descriptor output is writable.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let security = SecurityAttributes {
            length: std::mem::size_of::<SecurityAttributes>() as u32,
            descriptor,
            inherit: 0,
        };
        let path = wide(&self.path.join(name));
        // SAFETY: path and security descriptor are valid for the call.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ,
                &security,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        let result = if handle as isize == -1 {
            Err(io::Error::last_os_error())
        } else {
            // SAFETY: CreateFileW returned a newly opened handle.
            Ok(unsafe { File::from_raw_handle(handle) })
        };
        // SAFETY: the successful descriptor conversion allocated with LocalAlloc.
        unsafe {
            LocalFree(descriptor);
        }
        result
    }

    pub(super) fn matches_file(&self, name: &OsStr, expected: &File) -> io::Result<bool> {
        let current = no_reparse(
            fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(self.path.join(name))?,
        )?;
        Ok(current.metadata()?.is_file() && identity(&current)? == identity(expected)?)
    }

    pub(super) fn publish(&self, source: &OsStr, destination: &OsStr) -> io::Result<()> {
        let source = wide(&self.path.join(source));
        let destination = wide(&self.path.join(destination));
        // SAFETY: the absolute paths are NUL-terminated. Zero flags forbids destination replacement.
        if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(super) fn remove(&self, name: &OsStr) {
        let _ = fs::remove_file(self.path.join(name));
    }
}
