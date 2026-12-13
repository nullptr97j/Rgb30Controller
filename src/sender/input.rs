use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use evdev::{EventStream, EventSummary};
use tokio::time::MissedTickBehavior;

use crate::{
    back::menu_input::{MenuInput, MenuShared},
    rgb30,
};

use super::KEEPALIVE_INTERVAL;

use triple_buffer::Input as TbInput;

pub struct InputSender {
    input: TbInput<rgb30::ControllerReport>,
    state: rgb30::ControllerReport,
    menu: Arc<MenuShared>,
    event_stream: EventStream,
    publish_counter: Arc<AtomicU64>,
}

impl InputSender {
    pub fn new(
        input: TbInput<rgb30::ControllerReport>,
        menu: Arc<MenuShared>,
        event_stream: EventStream,
        publish_counter: Arc<AtomicU64>,
    ) -> Self {
        Self {
            input,
            state: rgb30::ControllerReport::default(),
            menu,
            event_stream,
            publish_counter,
        }
    }

    fn combo_held(&self) -> bool {
        const SELECT_MASK: u16 = 1 << 8;
        const START_MASK: u16 = 1 << 9;
        const COMBO: u16 = SELECT_MASK | START_MASK;
        (self.state.buttons.into_raw() & COMBO) == COMBO
    }

    #[inline]
    pub fn send_state(&mut self) {
        *self.input.input_buffer_mut() = self.state;
        self.input.publish();
        self.publish_counter.fetch_add(1, Ordering::Relaxed);
    }

    fn push_clean_state(&mut self) {
        self.state = rgb30::ControllerReport::default();
        self.send_state();
    }

    /// Handle a key event while the menu is open.
    ///
    /// Single-button presses map to MenuInput variants. The Select+Start
    /// combo maps to a Quit request. Pressing B maps to a Cancel.
    fn handle_menu_key(&mut self, key: rgb30::Key, pressed: bool) {
        // Always update the state to track held/released accurately.
        self.state.buttons.set(key as usize, pressed);

        // Only fire actions on press, not release.
        if !pressed {
            return;
        }

        let select_held = self.state.buttons.contains(rgb30::Key::Select as _);
        let start_held = self.state.buttons.contains(rgb30::Key::Start as _);

        if select_held && start_held {
            eprintln!("[menu] Select+Start pressed, requesting exit");
            self.menu.push_event(MenuInput::Quit);
            return;
        }

        let ev = match key {
            rgb30::Key::Up => Some(MenuInput::Up),
            rgb30::Key::Down => Some(MenuInput::Down),
            rgb30::Key::Left => Some(MenuInput::Left),
            rgb30::Key::Right => Some(MenuInput::Right),
            rgb30::Key::A => Some(MenuInput::Confirm),
            rgb30::Key::B => Some(MenuInput::Cancel),
            _ => None,
        };
        if let Some(ev) = ev {
            self.menu.push_event(ev);
        }
    }

    /// Handle a key event in normal (non-menu) mode.
    ///
    /// Publishes the updated state and manages the pending-entry state
    /// machine that opens the menu once the combo is released.
    fn handle_normal_key(&mut self, key: rgb30::Key, pressed: bool) {
        // If we're already shutting down, ignore input.
        if self.menu.quit_requested.load(Ordering::SeqCst) {
            return;
        }

        self.state.buttons.set(key as usize, pressed);
        self.send_state();

        if self.combo_held() {
            if !self.menu.pending_entry.swap(true, Ordering::SeqCst) {
                eprintln!("[menu] combo held, waiting for release");
            }
        } else if self.menu.pending_entry.load(Ordering::Relaxed) {
            eprintln!("[menu] entering menu mode");
            self.push_clean_state();
            self.menu.in_menu.store(true, Ordering::SeqCst);
            self.menu.pending_entry.store(false, Ordering::SeqCst);
        }
    }

    pub async fn run(mut self) {
        let mut keepalive = tokio::time::interval(KEEPALIVE_INTERVAL);
        keepalive.set_missed_tick_behavior(MissedTickBehavior::Skip);
        keepalive.tick().await;

        loop {
            tokio::select! {
                biased;

                event = self.event_stream.next_event() => {
                    // Exit if the main loop has requested shutdown.
                    if self.menu.quit_requested.load(Ordering::SeqCst) {
                        return;
                    }

                    let Ok(event) = event else {
                        eprintln!("Device error, exiting...");
                        self.menu.quit_requested.store(true, Ordering::SeqCst);
                        return;
                    };

                    let in_menu = self.menu.in_menu.load(Ordering::Relaxed);

                    match event.destructure() {
                        EventSummary::Key(_, key_type, value) => {
                            let Some(key) = rgb30::Key::from_keycode(key_type) else {
                                continue;
                            };
                            let pressed = value != 0;

                            if in_menu {
                                self.handle_menu_key(key, pressed);
                            } else {
                                self.handle_normal_key(key, pressed);
                            }
                        }
                        EventSummary::AbsoluteAxis(_, axis_type, value) => {
                            if in_menu {
                                continue;
                            }
                            if let Some(axis) = rgb30::Axis::from_axis_code(axis_type) {
                                self.state.axis[axis as usize] =
                                    (value as f32 / rgb30::JOY_RANGE as f32 * 127.0) as i8;
                                self.send_state();
                            }
                        }
                        _ => {}
                    }
                }

                _ = keepalive.tick() => {
                    // Exit if the main loop has requested shutdown.
                    if self.menu.quit_requested.load(Ordering::SeqCst) {
                        return;
                    }
                    if !self.menu.in_menu.load(Ordering::Relaxed) {
                        self.send_state();
                    }
                }
            }
        }
    }
}