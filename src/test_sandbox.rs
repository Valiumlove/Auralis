//! Test-only substitutes for user data locations and Windows theme preferences.
//!
//! Detection is shared with the logger because binary and integration tests link
//! the ordinary library, where `cfg(test)` is not set. Production calls preserve
//! the original environment lookup and never use these temporary locations.

use std::cell::Cell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::OnceLock;

pub fn is_active() -> bool {
    crate::logger::is_test_sandbox_mode()
        || std::env::var_os("AM_LIGHT_TEST_SANDBOX").is_some()
}

fn process_root() -> &'static PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "auralis-tests-{}-{nonce}",
            std::process::id()
        ))
    })
}

thread_local! {
    static DATA_ROOT: PathBuf = process_root().join(format!(
        "thread-{:?}", std::thread::current().id()
    ));
    static SYSTEM_IS_LIGHT: Cell<bool> = const { Cell::new(false) };
    static MESH_BAKE_TIME: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
}

/// Wall-clock time in production; a scoped, thread-local clock in renderer tests.
pub fn mesh_bake_now() -> std::time::Instant {
    if is_active() {
        if let Some(now) = MESH_BAKE_TIME.with(Cell::get) {
            return now;
        }
    }
    std::time::Instant::now()
}

/// Keeps cache-throttle tests independent of GPU stalls and test scheduling.
/// Public because the binary tests link the ordinary library without cfg(test).
#[doc(hidden)]
pub fn with_mesh_bake_time<T>(now: std::time::Instant, action: impl FnOnce() -> T) -> T {
    assert!(is_active(), "fake mesh clocks are restricted to tests");
    struct Restore(Option<std::time::Instant>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MESH_BAKE_TIME.with(|value| value.set(self.0));
        }
    }
    let _restore = Restore(MESH_BAKE_TIME.with(|value| value.replace(Some(now))));
    action()
}

/// Resolves only user-data variables through a private per-test-thread directory.
/// No process environment mutation is needed, including during parallel tests.
pub fn data_env(key: &str) -> Option<OsString> {
    if is_active() && matches!(key, "APPDATA" | "LOCALAPPDATA" | "USERPROFILE" | "ProgramData") {
        return Some(DATA_ROOT.with(|root| {
            let dir = root.join(key);
            let _ = std::fs::create_dir_all(&dir);
            dir.into_os_string()
        }));
    }
    std::env::var_os(key)
}

pub fn system_uses_light_theme() -> bool {
    SYSTEM_IS_LIGHT.with(Cell::get)
}

/// Injects a preference for one test thread and restores it even after a panic.
#[cfg(test)]
pub fn with_system_theme<T>(is_light: bool, action: impl FnOnce() -> T) -> T {
    assert!(is_active(), "fake system themes are restricted to tests");
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SYSTEM_IS_LIGHT.with(|value| value.set(self.0));
        }
    }
    let _restore = Restore(SYSTEM_IS_LIGHT.with(|value| value.replace(is_light)));
    action()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_data_is_temporary_and_private_to_each_test_thread() {
        let mine = PathBuf::from(data_env("APPDATA").unwrap());
        assert!(mine.starts_with(std::env::temp_dir()));
        assert_ne!(Some(mine.clone().into_os_string()), std::env::var_os("APPDATA"));
        std::fs::write(mine.join("private-fixture"), b"fixture").unwrap();
        let other = std::thread::spawn(|| PathBuf::from(data_env("APPDATA").unwrap()))
            .join().unwrap();
        assert_ne!(mine, other);
        assert!(!other.join("private-fixture").exists());
        assert_eq!(data_env("SystemRoot"), std::env::var_os("SystemRoot"));
    }

    #[test]
    fn injected_system_theme_is_nested_and_thread_local() {
        let frozen = std::time::Instant::now() - std::time::Duration::from_secs(60);
        with_mesh_bake_time(frozen, || {
            assert_eq!(mesh_bake_now(), frozen);
            with_mesh_bake_time(frozen + std::time::Duration::from_millis(34), || {
                assert_eq!(mesh_bake_now().duration_since(frozen).as_millis(), 34);
            });
            assert_eq!(mesh_bake_now(), frozen);
            assert!(std::thread::spawn(mesh_bake_now).join().unwrap() > frozen);
        });
        assert!(mesh_bake_now() > frozen);
        assert!(!system_uses_light_theme());
        with_system_theme(true, || {
            assert!(system_uses_light_theme());
            with_system_theme(false, || assert!(!system_uses_light_theme()));
            assert!(system_uses_light_theme());
            assert!(!std::thread::spawn(system_uses_light_theme).join().unwrap());
        });
        assert!(!system_uses_light_theme());
    }
}
