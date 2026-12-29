//! Where Findstow and the other Stow apps keep their data.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn local_data() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// An app's data folder: `%LOCALAPPDATA%\<App>`, or the folder in `<APP>_HOME` (portable use, tests).
fn app_home(var: &str, name: &str) -> PathBuf {
    match std::env::var_os(var).filter(|h| !h.is_empty()) {
        Some(h) => PathBuf::from(h),
        None => local_data().join(name),
    }
}

/// Findstow's own folder (its index of notes and songs).
pub fn data_dir() -> PathBuf {
    let dir = app_home("FINDSTOW_HOME", "Findstow");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn index_db() -> PathBuf {
    data_dir().join("findstow.db")
}

pub fn reelstow_home() -> PathBuf {
    app_home("REELSTOW_HOME", "Reelstow")
}

pub fn sitestow_home() -> PathBuf {
    app_home("SITESTOW_HOME", "Sitestow")
}

pub fn libstow_home() -> PathBuf {
    app_home("LIBSTOW_HOME", "Libstow")
}

pub fn talestow_home() -> PathBuf {
    app_home("TALESTOW_HOME", "Talestow")
}

/// The installed program of a Stow app, when it is installed.
pub fn app_exe(name: &str) -> Option<PathBuf> {
    let exe = local_data()
        .join("Programs")
        .join(name)
        .join(format!("{}.exe", name.to_lowercase()));
    exe.is_file().then_some(exe)
}

pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Milliseconds since 1970 of a file's last change.
pub fn modified_millis(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Open a database of another app for reading only, without waiting long when it is busy.
pub fn open_read_only(path: &Path) -> Option<rusqlite::Connection> {
    if !path.is_file() {
        return None;
    }
    use rusqlite::OpenFlags;
    let conn = rusqlite::Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI,
    )
    .ok()?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(1500));
    Some(conn)
}

/// A program run without a console window.
pub fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}
