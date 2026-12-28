use anyhow::{Context as _, Result, ensure};
use std::{
    fs::{File, OpenOptions},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};
pub(super) fn checked_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.contains([':', '/', '\\', '\0'])
        && !name.ends_with(['.', ' '])
        && !matches!(
            stem.as_str(),
            "NUL" | "CON" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        )
        && !(stem.len() == 4 && stem.starts_with("COM") && stem.as_bytes()[3].is_ascii_digit())
        && !(stem.len() == 4 && stem.starts_with("LPT") && stem.as_bytes()[3].is_ascii_digit())
}

// Keep each parent open without FILE_SHARE_DELETE while inspecting descendants.
// Open the reparse point itself, so a concurrent link swap cannot redirect reads.
pub(super) struct Checked {
    pub(super) file: File,
    _parents: Vec<File>,
}
pub(super) fn checked(path: &Path, directory: bool) -> Result<Checked> {
    ensure!(
        path.is_absolute()
            && matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)|Prefix::UNC(..))),
        "invalid_path"
    );
    let mut parents = vec![];
    let mut current = PathBuf::new();
    let mut iter = path.components().peekable();
    while let Some(c) = iter.next() {
        current.push(c.as_os_str());
        match c {
            Component::Prefix(_) => continue,
            Component::RootDir if iter.peek().is_some() => continue,
            Component::RootDir => (),
            Component::Normal(name) if name.to_str().is_some_and(checked_name) => (),
            _ => anyhow::bail!("invalid_path"),
        }
        let last = iter.peek().is_none();
        let dir = !last || directory;
        let mut opts = OpenOptions::new();
        opts.read(true)
            .share_mode(if dir {
                FILE_SHARE_READ | FILE_SHARE_WRITE
            } else {
                FILE_SHARE_READ
            })
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
        if dir {
            opts.access_mode(0x80);
        }
        let file = opts.open(&current).context("reference_unavailable")?;
        let info = file.metadata()?;
        ensure!(
            info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "reparse_point"
        );
        ensure!(
            if dir { info.is_dir() } else { info.is_file() },
            "wrong_file_type"
        );
        if last {
            return Ok(Checked {
                file,
                _parents: parents,
            });
        }
        parents.push(file);
    }
    anyhow::bail!("invalid_path")
}
