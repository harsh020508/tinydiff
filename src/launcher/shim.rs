use std::path::{Path, PathBuf};
use std::process::Command;

// ---------------------------------------------------------------------------
// `tinydiff run -- <agent>` PATH git shim

/// A temporary directory holding a `git` wrapper prepended to the child PATH.
/// Dropping it removes the directory, so an agent never inherits stale shims.
#[derive(Debug)]
pub struct PathShim {
    dir: PathBuf,
}

impl PathShim {
    /// PATH value with the shim directory first.
    pub fn prefixed_path(&self, current: Option<&std::ffi::OsStr>) -> std::ffi::OsString {
        let mut paths = vec![self.dir.clone()];
        if let Some(current) = current {
            paths.extend(std::env::split_paths(current));
        }
        std::env::join_paths(paths).unwrap_or_else(|_| current.unwrap_or_default().to_os_string())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Apply the shim to a child command.
    pub fn apply(&self, command: &mut Command) {
        let current = std::env::var_os("PATH").or_else(|| std::env::var_os("Path"));
        command.env("PATH", self.prefixed_path(current.as_deref()));
    }
}

impl Drop for PathShim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn real_git_path() -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH").or_else(|| std::env::var_os("Path"))?;
    let names: &[&str] = if cfg!(windows) {
        &["git.exe", "git.cmd", "git.bat"]
    } else {
        &["git"]
    };
    std::env::split_paths(&path_var).find_map(|dir| {
        names
            .iter()
            .map(|name| dir.join(name))
            .find(|candidate| candidate.is_file())
    })
}

/// Single-quote a value for a POSIX shell: nothing inside expands.
pub(super) fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Install a temp `git` shim for `tinydiff run -- <agent>`.
///
/// The shim asks `tinydiff guard push` about the invocation while Push Lock is
/// ON, then delegates to the real git with its own directory removed from PATH
/// to prevent recursion. Returns `None` when no real git is on PATH.
#[cfg(unix)]
pub fn install_git_shim(binary: &Path) -> Option<PathShim> {
    let real = real_git_path()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("tinydiff-shim-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    // `-- "$@"` keeps one argument per array entry, so `git -C "my dir" push`
    // reaches the guard as a `-C` with the value `my dir` instead of a
    // flattened string the guard would misread as `-C my dir`.
    let script = format!(
        "#!/bin/sh\n# tinydiff-managed git shim\n\
         if {binary} guard push --agent shim -- \"$@\" >/dev/null 2>&1; then :; else\n\
           {binary} guard push --agent shim -- \"$@\" >&2\n\
           exit 1\n\
         fi\n\
         shim_dir=$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\n\
         PATH=$(printf '%s' \"$PATH\" | tr ':' '\\n' | grep -v -F -x \"$shim_dir\" | paste -sd ':' -)\n\
         export PATH\n\
         exec {real} \"$@\"\n",
        binary = shell_quote(&binary.to_string_lossy()),
        real = shell_quote(&real.to_string_lossy()),
    );
    let path = dir.join("git");
    std::fs::write(&path, script).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).ok()?;
    }
    Some(PathShim { dir })
}

/// Install a temp `git.cmd` shim for `tinydiff run -- <agent>` on Windows.
#[cfg(windows)]
pub fn install_git_shim(binary: &Path) -> Option<PathShim> {
    let real = real_git_path()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("tinydiff-shim-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let dir_text = dir.to_string_lossy().into_owned();
    // `%*` is the raw tail of the command line, so quotes the caller wrote
    // survive (`-C "my dir"`); wrapping it in `--command "git %*"` would
    // flatten them and let a path with spaces slip through.
    let script = format!(
        "@echo off\r\n\
         rem tinydiff-managed git shim\r\n\
         \"{bin}\" guard push --agent shim -- %* >nul 2>&1\r\n\
         if errorlevel 2 (\r\n\
           \"{bin}\" guard push --agent shim -- %* 1>&2\r\n\
           exit /b 1\r\n\
         )\r\n\
         set \"PATH=%PATH:{dir};=%\"\r\n\
         \"{real}\" %*\r\n",
        bin = binary.display(),
        dir = dir_text,
        real = real.display(),
    );
    std::fs::write(dir.join("git.cmd"), script).ok()?;
    std::fs::write(dir.join("git.bat"), "@echo off\r\n\"%~dp0git.cmd\" %*\r\n").ok()?;
    Some(PathShim { dir })
}

pub(super) fn sh_join(parts: &[String]) -> String {
    parts
        .iter()
        .map(|part| shell_quote(part))
        .collect::<Vec<_>>()
        .join(" ")
}
