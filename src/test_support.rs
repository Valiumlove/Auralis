//! Locks only tests that exercise the process-wide player/UI/watchdog runtime.
//! Pure tests remain parallel; production code never acquires this mutex.
use std::sync::{Mutex, MutexGuard};

static RUNTIME: Mutex<()> = Mutex::new(());

pub(crate) fn lock_runtime() -> MutexGuard<'static, ()> {
    RUNTIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
