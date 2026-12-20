//! Free disk and RAM figures (sysinfo) for the pre-pull check (§7.3) and the RAM gates (§7.4).

use std::path::{Path, PathBuf};

use sysinfo::{DiskRefreshKind, Disks, MemoryRefreshKind, System};

/// Free bytes on the volume holding `path` (sysinfo `Disks`, longest matching mount point), for the pre-pull check.
/// `None` if no disk matches. `path` need not exist yet (a models folder about to be created): its nearest existing
/// ancestor decides.
pub fn free_disk_bytes(path: &Path) -> Option<u64> {
    let target = comparable(&existing_ancestor(path)?);
    let disks = Disks::new_with_refreshed_list_specifics(DiskRefreshKind::nothing().with_storage())
        .inspect_err(|err| tracing::warn!(%err, "cannot list disks"))
        .ok()?;
    disks
        .iter()
        .filter_map(|disk| {
            let mount = comparable(disk.mount_point());
            let mount_dir = if mount.ends_with(std::path::MAIN_SEPARATOR) {
                mount.clone()
            } else {
                format!("{mount}{}", std::path::MAIN_SEPARATOR)
            };
            (target == mount || target.starts_with(&mount_dir))
                .then_some((mount.len(), disk.available_space()))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, free)| free)
}

/// Available physical memory in bytes (0 if it cannot be read, so RAM gates refuse rather than overcommit).
pub fn free_ram_bytes() -> u64 {
    match System::new() {
        Ok(mut system) => {
            system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
            system.available_memory()
        }
        Err(err) => {
            tracing::warn!(%err, "cannot read free memory");
            0
        }
    }
}

/// All physical memory in bytes (0 if it cannot be read).
#[must_use]
pub fn total_ram_bytes() -> u64 {
    System::new().map_or(0, |mut system| {
        system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        system.total_memory()
    })
}

/// The nearest existing ancestor of `path` (itself included), made absolute without a `\\?\` prefix.
fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(path).ok()?;
    absolute
        .ancestors()
        .find(|p| p.exists())
        .map(Path::to_path_buf)
}

/// A case-folded string form for prefix comparison (Windows paths are case-insensitive).
fn comparable(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    if cfg!(windows) {
        text.replace('/', "\\").to_lowercase()
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_temp_folder_is_on_a_disk_with_free_space() {
        let dir = tempfile::tempdir().unwrap();
        let free = free_disk_bytes(dir.path()).expect("the temp folder's volume is listed");
        assert!(free > 0);
        // A folder that does not exist yet is judged by its nearest existing ancestor.
        let future = dir.path().join("not").join("yet");
        assert_eq!(free_disk_bytes(&future).map(|f| f > 0), Some(true));
    }

    #[test]
    fn free_ram_is_reported() {
        assert!(free_ram_bytes() > 0);
    }

    #[test]
    fn comparable_folds_case_and_prefix() {
        if cfg!(windows) {
            assert_eq!(comparable(Path::new(r"\\?\C:\Users\X")), r"c:\users\x");
            assert_eq!(comparable(Path::new("C:/Users/X")), r"c:\users\x");
        }
    }
}
