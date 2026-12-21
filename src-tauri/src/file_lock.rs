//! Machine-wide locks for store files. Every browser process on this computer (one per profile)
//! and every thread in it takes the same named mutex before touching a file, so a
//! read-modify-write in one process cannot interleave with a write from another.
//!
//! A named mutex rather than a `.lock` file: a lock file inside the sync folder would be uploaded
//! to the other computers and could be left behind by a crash.

use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::PCWSTR;

const WAIT: Duration = Duration::from_secs(10);

/// Held until dropped. A Windows mutex belongs to the thread that took it, so the guard is not
/// `Send` (its `HANDLE` is a raw pointer). The same thread may lock the same file again.
pub struct FileLock {
    handle: HANDLE,
}

impl Drop for FileLock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.handle);
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Locks one file, identified by its absolute path with case folded.
pub fn lock(path: &Path) -> Result<FileLock, String> {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let key = absolute.to_string_lossy().replace('/', "\\").to_lowercase();
    let digest = Sha256::digest(key.as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    acquire(
        &format!("Local\\ce-automator-store-{hex}"),
        &absolute.display().to_string(),
    )
}

/// Locks a fixed name shared by every process, such as the sync bookkeeping gate.
pub fn named(name: &str) -> Result<FileLock, String> {
    acquire(&format!("Local\\ce-automator-{name}"), name)
}

fn acquire(name: &str, label: &str) -> Result<FileLock, String> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
        .map_err(|error| format!("Could not lock {label}: {error}"))?;
    let result = unsafe { WaitForSingleObject(handle, WAIT.as_millis() as u32) };
    if result == WAIT_OBJECT_0 || result == WAIT_ABANDONED {
        return Ok(FileLock { handle });
    }
    unsafe {
        let _ = CloseHandle(handle);
    }
    if result == WAIT_TIMEOUT {
        Err(format!("{label} is busy in another window. Try again."))
    } else {
        Err(format!(
            "Could not lock {label}: {}",
            std::io::Error::last_os_error()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn the_same_thread_can_lock_a_file_twice() {
        let path = std::env::temp_dir().join("ce-lock-reentrant.json");
        let outer = lock(&path).unwrap();
        let inner = lock(&path).unwrap();
        drop(inner);
        drop(outer);
    }

    #[test]
    fn only_one_thread_holds_a_file_at_a_time() {
        let path = std::env::temp_dir().join("ce-lock-exclusive.json");
        let inside = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                let inside = inside.clone();
                std::thread::spawn(move || {
                    for _ in 0..20 {
                        let _guard = lock(&path).unwrap();
                        assert_eq!(inside.fetch_add(1, Ordering::SeqCst), 0);
                        std::thread::sleep(Duration::from_micros(200));
                        inside.fetch_sub(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
    }

    #[test]
    fn case_and_slashes_name_the_same_lock() {
        let dir = std::env::temp_dir();
        let lower = dir.join("ce-lock-case.json");
        let upper = dir.join("CE-LOCK-CASE.JSON");
        let held = lock(&lower).unwrap();
        let other = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let _guard = lock(&upper).unwrap();
            started.elapsed()
        });
        std::thread::sleep(Duration::from_millis(150));
        drop(held);
        assert!(other.join().unwrap() >= Duration::from_millis(100));
    }
}
