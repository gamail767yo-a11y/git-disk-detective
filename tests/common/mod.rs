//! Translate the path handed to the synthetic POSIX-shell fixture only.
//! Application path validation and repository inputs remain native paths.
use std::{ffi::OsString, path::{Path, PathBuf}};

pub fn shell_fixture_path(path: &Path) -> OsString {
    #[cfg(windows)]
    {
        let path = path.to_str().expect("synthetic CI path is UTF-8");
        // Rust canonicalize returns verbatim drive paths on Windows.
        // Git for Windows' POSIX shell needs /<drive>/... rather than \\?\C:\...
        let ordinary = path.strip_prefix(r"\\?\").unwrap_or(path);
        let normalized = ordinary.replace('\\', "/");
        let (drive, rest) = normalized.split_once(":/").expect("CI fixture uses a local drive");
        assert!(drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic());
        OsString::from(format!("/{}/{}", drive.to_ascii_lowercase(), rest))
    }
    #[cfg(not(windows))]
    {
        path.as_os_str().to_owned()
    }
}

/// Use the host's physical Unix test parent to avoid incidental /var symlinks.
/// On Windows, create synthetic fixtures under the ordinary native TEMP path.
/// Verbatim namespace paths are not substituted for ordinary user CLI paths.
pub fn test_temp_parent() -> PathBuf {
    let native = std::env::temp_dir();
    #[cfg(unix)]
    let native = native.canonicalize().expect("physical test temporary parent");
    native
}
