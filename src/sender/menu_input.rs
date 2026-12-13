use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Copy)]
pub enum MenuInput {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Cancel,
    Quit,
}

pub struct MenuShared {
    /// True while the menu is open. The event thread reads this to decide
    /// whether to publish input reports or queue menu events.
    pub in_menu: AtomicBool,
    /// True after Select+Start has been detected but before both buttons
    /// have been released. When both are released, the event thread sets
    /// `in_menu = true` and publishes a clean report.
    pub pending_entry: AtomicBool,
    /// Queue of navigation events from the event thread, drained by the
    /// main loop while the menu is open.
    pub events: Mutex<VecDeque<MenuInput>>,
    /// Set by the main loop when the user chose Quit. The event thread
    /// reads this and exits its loop.
    pub quit_requested: AtomicBool,
}

impl MenuShared {
    pub fn new() -> Self {
        Self {
            in_menu: AtomicBool::new(false),
            pending_entry: AtomicBool::new(false),
            events: Mutex::new(VecDeque::with_capacity(16)),
            quit_requested: AtomicBool::new(false),
        }
    }

    pub fn push_event(&self, ev: MenuInput) {
        if let Ok(mut q) = self.events.lock() {
            // Cap the queue so a stuck key can't grow it unboundedly.
            if q.len() < 32 {
                q.push_back(ev);
            }
        }
    }

    pub fn pop_event(&self) -> Option<MenuInput> {
        self.events.lock().ok().and_then(|mut q| q.pop_front())
    }

    pub fn drain_events(&self) -> Vec<MenuInput> {
        self.events
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default()
    }
}