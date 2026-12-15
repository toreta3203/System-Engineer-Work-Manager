use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, Metadata},
    io,
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    volume: u64,
    object: u64,
    modified_seconds: u64,
    modified_nanos: u32,
    size: u64,
    pub directory: bool,
    tree_hash: Option<String>,
}

impl Stamp {
    pub fn read(path: &Path) -> Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        ensure!(
            !is_link_at(path, &metadata),
            "링크 또는 재분석 지점: {}",
            path.display()
        );
        ensure!(
            metadata.is_file() || metadata.is_dir(),
            "지원하지 않는 파일 유형"
        );
        let (volume, object) = file_id(path, &metadata)?;
        let time = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .context("1970년 이전 수정 시각")?;
        Ok(Self {
            volume,
            object,
            modified_seconds: time.as_secs(),
            modified_nanos: time.subsec_nanos(),
            size: if metadata.is_dir() { 0 } else { metadata.len() },
            directory: metadata.is_dir(),
            tree_hash: None,
        })
    }

    pub fn same_object(&self, other: &Self) -> bool {
        self.volume == other.volume
            && self.object == other.object
            && self.directory == other.directory
    }

    pub fn snapshot(path: &Path) -> Result<(Self, std::time::SystemTime)> {
        let mut stamp = Self::read(path)?;
        let mut modified = fs::symlink_metadata(path)?.modified()?;
        if stamp.directory {
            let mut hash = Sha256::new();
            fingerprint_tree(path, path, &mut hash, &mut modified)?;
            stamp.tree_hash = Some(format!("{:x}", hash.finalize()));
        }
        Ok((stamp, modified))
    }
}

#[cfg(unix)]
fn file_id(_path: &Path, metadata: &Metadata) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn file_id(path: &Path, _metadata: &Metadata) -> io::Result<(u64, u64)> {
    use std::{
        fs::OpenOptions,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, GetFileInformationByHandle,
    };
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The handle remains live and the API initializes the output on success.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let info = unsafe { info.assume_init() };
    Ok((
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

pub fn validate_relative(path: &Path) -> Result<()> {
    ensure!(
        !path.as_os_str().is_empty()
            && path.components().all(|c| matches!(c, Component::Normal(_))),
        "OneDrive 아래의 상대 경로가 필요합니다: {}",
        path.display()
    );
    Ok(())
}

pub fn is_link(metadata: &Metadata) -> bool {
    if metadata.is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // OneDrive placeholders have the reparse attribute with a cloud tag.
        // Junctions also expose a link target, checked by validate_chain.
        if metadata.file_attributes() & 0x400 != 0 && !metadata.is_dir() && !metadata.is_file() {
            return true;
        }
    }
    false
}

pub fn is_link_at(path: &Path, metadata: &Metadata) -> bool {
    is_link(metadata) || (cfg!(windows) && fs::read_link(path).is_ok())
}

pub fn validate_chain(root: &Path, relative: &Path) -> Result<PathBuf> {
    validate_relative(relative)?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) if is_link_at(&current, &meta) => {
                bail!("링크를 통과할 수 없습니다: {}", current.display())
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("경로 확인: {}", current.display()));
            }
        }
    }
    Ok(current)
}

pub fn create_chain(root: &Path, relative: &Path) -> Result<PathBuf> {
    let absolute = validate_chain(root, relative)?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component);
        match fs::create_dir(&current) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => {
                return Err(err).with_context(|| format!("폴더 생성: {}", current.display()));
            }
        }
        let meta = fs::symlink_metadata(&current)?;
        ensure!(
            meta.is_dir() && !is_link_at(&current, &meta),
            "일반 폴더가 아닙니다: {}",
            current.display()
        );
    }
    Ok(absolute)
}

pub fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err).with_context(|| format!("파일 확인: {}", path.display())),
    }
}

fn fingerprint_tree(
    base: &Path,
    directory: &Path,
    hash: &mut Sha256,
    modified: &mut std::time::SystemTime,
) -> Result<()> {
    let mut children = fs::read_dir(directory)?.collect::<io::Result<Vec<_>>>()?;
    children.sort_by_key(|entry| entry.file_name());
    for entry in children {
        let path = entry.path();
        let stamp =
            Stamp::read(&path).with_context(|| format!("하위 경로 확인: {}", path.display()))?;
        let line = serde_json::to_vec(&(path.strip_prefix(base)?, &stamp))?;
        hash.update((line.len() as u64).to_le_bytes());
        hash.update(line);
        let time =
            UNIX_EPOCH + std::time::Duration::new(stamp.modified_seconds, stamp.modified_nanos);
        *modified = (*modified).max(time);
        if stamp.directory {
            fingerprint_tree(base, &path, hash, modified)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
pub fn rename_exclusive(source: &Path, destination: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let source = CString::new(source.as_os_str().as_bytes())?;
    let destination = CString::new(destination.as_os_str().as_bytes())?;
    // Both paths are NUL terminated. The kernel atomically refuses an existing target.
    #[cfg(target_os = "macos")]
    let result = unsafe {
        libc::renameatx_np(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            destination.as_ptr(),
            libc::RENAME_EXCL,
        )
    };
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    compile_error!("This Unix target needs an exclusive rename implementation.");
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
pub fn rename_exclusive(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let encode = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let source = encode(source);
    let destination = encode(destination);
    // REPLACE_EXISTING and COPY_ALLOWED are deliberately absent.
    let result = unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(unix)]
pub fn sync_parent(path: &Path) -> Result<()> {
    let parent = path.parent().context("부모 경로가 없습니다")?;
    fs::File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(windows)]
pub fn sync_parent(_path: &Path) -> Result<()> {
    // MoveFileExW is called with WRITE_THROUGH.
    Ok(())
}
