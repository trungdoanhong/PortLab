//! Small filesystem helpers shared by the config module.

use crate::error::{Error, Result};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `path` atomically: write a sibling temp file, fsync it,
/// then rename it over the target. Readers see either the old or the new file,
/// never a truncated one. The temp file is removed on failure.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let file_name = path
        .file_name()
        .ok_or_else(|| Error::invalid_input(format!("not a file path: {}", path.display())))?;
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let tmp = dir.join(format!(
        ".{}.tmp-{}-{}",
        file_name.to_string_lossy(),
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(io_error(e, path));
    }
    // Persist the rename itself (best effort; not supported on every platform).
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(&dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Moves a corrupt file aside as `<name>.corrupt-<YYYYMMDD-HHMMSS>` so the user
/// can recover it, and returns the new path. Failure is logged, not fatal.
pub(crate) fn quarantine(path: &Path) -> Option<PathBuf> {
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = path.file_name()?.to_string_lossy().into_owned();
    let mut target = path.with_file_name(format!("{name}.corrupt-{ts}"));
    let mut n = 1;
    while target.exists() {
        target = path.with_file_name(format!("{name}.corrupt-{ts}-{n}"));
        n += 1;
    }
    match fs::rename(path, &target) {
        Ok(()) => {
            tracing::warn!(
                "corrupt config file {} moved to {}",
                path.display(),
                target.display()
            );
            Some(target)
        }
        Err(e) => {
            tracing::error!("could not move corrupt file {}: {e}", path.display());
            None
        }
    }
}

/// Converts an I/O error into [`Error`], keeping its code and naming the file.
pub(crate) fn io_error(e: std::io::Error, path: &Path) -> Error {
    let base = Error::from(e);
    Error::new(base.code, format!("{}: {}", path.display(), base.message))
}

/// Strips a UTF-8 byte-order mark (some Windows editors add one).
pub(crate) fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}
