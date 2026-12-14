//! Starts the installer's own uninstaller, so the app can be removed from its settings.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};

/// The uninstaller the installer wrote next to `exe`. A copy built from source has none.
pub fn uninstaller(exe: &Path) -> Option<PathBuf> {
    let path = exe.parent()?.join("uninstall.exe");
    path.is_file().then_some(path)
}

/// Runs it outside this process's console and group, so it outlives the exit that follows.
pub fn start(path: &Path) -> io::Result<()> {
    Command::new(path)
        .creation_flags(DETACHED_PROCESS.0 | CREATE_NEW_PROCESS_GROUP.0)
        // A running process's working directory can't be deleted, so it must not be the
        // install folder.
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crystoleum-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_the_uninstaller_next_to_the_exe() {
        let dir = folder("installed");
        std::fs::write(dir.join("uninstall.exe"), b"").unwrap();
        assert_eq!(
            uninstaller(&dir.join("crystoleum.exe")),
            Some(dir.join("uninstall.exe"))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_built_copy_has_none() {
        let dir = folder("built");
        assert_eq!(uninstaller(&dir.join("crystoleum.exe")), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
