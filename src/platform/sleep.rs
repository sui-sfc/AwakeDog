use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};

use windows_sys::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};

use crate::core::coordinator::SleepPreventer;

/// Controls Windows sleep prevention via `SetThreadExecutionState` on a dedicated
/// OS thread so `ES_CONTINUOUS` thread affinity is strictly preserved.
pub struct WindowsSleepPreventer {
    preventing_sleep: AtomicBool,
    preventing_display: AtomicBool,
    sender: Mutex<Option<Sender<(bool, bool)>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl WindowsSleepPreventer {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<(bool, bool)>();
        let handle = thread::Builder::new()
            .name("awakedog-sleep".to_string())
            .spawn(move || {
                for (prevent_system, prevent_display) in rx {
                    apply_execution_state(prevent_system, prevent_display);
                }
                // Always clear sleep prevention on the owning thread before exiting.
                apply_execution_state(false, false);
            })
            .expect("failed to spawn sleep worker thread");

        Self {
            preventing_sleep: AtomicBool::new(false),
            preventing_display: AtomicBool::new(false),
            sender: Mutex::new(Some(tx)),
            worker: Mutex::new(Some(handle)),
        }
    }
}

impl SleepPreventer for WindowsSleepPreventer {
    fn is_preventing_sleep(&self) -> bool {
        self.preventing_sleep.load(Ordering::SeqCst)
    }

    fn is_preventing_display_sleep(&self) -> bool {
        self.preventing_display.load(Ordering::SeqCst)
    }

    fn set_sleep_prevention(&self, prevent_system: bool, prevent_display: bool) {
        let effective_display = prevent_system && prevent_display;
        self.preventing_sleep
            .store(prevent_system, Ordering::SeqCst);
        self.preventing_display
            .store(effective_display, Ordering::SeqCst);

        if let Ok(guard) = self.sender.lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send((prevent_system, effective_display));
            }
        }
    }
}

impl Drop for WindowsSleepPreventer {
    fn drop(&mut self) {
        self.preventing_sleep.store(false, Ordering::SeqCst);
        self.preventing_display.store(false, Ordering::SeqCst);

        if let Ok(mut guard) = self.sender.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send((false, false));
                drop(tx);
            }
        }

        if let Ok(mut guard) = self.worker.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

fn apply_execution_state(prevent_system: bool, prevent_display: bool) {
    let mut flags = ES_CONTINUOUS;
    if prevent_system {
        flags |= ES_SYSTEM_REQUIRED;
        if prevent_display {
            flags |= ES_DISPLAY_REQUIRED;
        }
    }
    unsafe {
        let _ = SetThreadExecutionState(flags);
    }
}
