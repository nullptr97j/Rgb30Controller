use anyhow::Context;
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode,
    UinputAbsSetup,
};

use crate::back::InputVirtualDevice;
use crate::rgb30;

/// Xbox One-style virtual controller.
/// Matches inputtino's Xbox backend: analog triggers on ABS_Z/ABS_RZ,
/// physical-position face buttons, no capture button.
pub struct XboxController {
    device: evdev::uinput::VirtualDevice,
    events: Vec<InputEvent>,
    last_analog: [Option<(i8, i8)>; 2],
    // Remember trigger state so we only emit on change
    last_triggers: [bool; 2],
}

const SCALE_FACTOR: i32 = 32767 / 127;
const SCALED_VALUES: [i16; 256] = {
    let mut values = [0; 256];
    let mut i = 0;
    while i < 256 {
        let val = (i as i8) as i32;
        let scaled = val * SCALE_FACTOR;
        values[i] = if scaled < -32768 {
            -32768
        } else if scaled > 32767 {
            32767
        } else {
            scaled
        } as i16;
        i += 1;
    }
    values
};

impl InputVirtualDevice for XboxController {
    type Builder = ();

    fn build(_b: Self::Builder) -> anyhow::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();

        // Face buttons (physical positions; no swap)
        keys.insert(KeyCode::BTN_SOUTH); // A = bottom
        keys.insert(KeyCode::BTN_EAST);  // B = right
        keys.insert(KeyCode::BTN_NORTH); // X = top
        keys.insert(KeyCode::BTN_WEST);  // Y = left

        // Shoulders
        keys.insert(KeyCode::BTN_TL);
        keys.insert(KeyCode::BTN_TR);

        // Stick clicks
        keys.insert(KeyCode::BTN_THUMBL);
        keys.insert(KeyCode::BTN_THUMBR);

        // Menu
        keys.insert(KeyCode::BTN_START);
        keys.insert(KeyCode::BTN_SELECT);
        keys.insert(KeyCode::BTN_MODE); // Guide

        // NOTE: L2/R2 are NOT buttons on Xbox. They're analog axes.

        // Stick range matches inputtino's Xbox backend: min, max, fuzz=16, flat=128
        let stick_info = AbsInfo::new(0, -32768, 32767, 16, 128, 0);
        let dpad_info = AbsInfo::new(0, -1, 1, 0, 0, 0);
        // Triggers: 0..255, flat/fuzz 0
        let trigger_info = AbsInfo::new(0, 0, 255, 0, 0, 0);

        let device = VirtualDevice::builder()?
            .name("RGB30 Xbox controller")
            .input_id(InputId::new(
                BusType::BUS_USB,
                0x045e, // Microsoft
                0x02ea, // Xbox One S controller (Bluetooth-capable wired)
                0x0403,
            ))
            .with_keys(&keys)
            .with_context(|| anyhow::Error::msg("failed to add keys"))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_X, stick_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Y, stick_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RX, stick_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RY, stick_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Z, trigger_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RZ, trigger_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_HAT0X, dpad_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_HAT0Y, dpad_info))?
            .build()?;

        Ok(Self {
            device,
            events: Vec::with_capacity(32),
            last_analog: [None, None],
            last_triggers: [false, false],
        })
    }

    fn sync_keys(
        &mut self,
        old_keys: rgb30::KeySet,
        new_keys: rgb30::KeySet,
    ) -> anyhow::Result<()> {
        let changed = old_keys.diff(new_keys);
        if changed.into_raw() == 0 {
            return Ok(());
        }

        // D-pad
        if changed.contains_any(rgb30::DPAD_MASK) {
            let up = new_keys.contains(rgb30::Key::Up as _);
            let down = new_keys.contains(rgb30::Key::Down as _);
            let left = new_keys.contains(rgb30::Key::Left as _);
            let right = new_keys.contains(rgb30::Key::Right as _);

            let y_value = if up { -1 } else if down { 1 } else { 0 };
            self.events.push(InputEvent::new(
                EventType::ABSOLUTE.0,
                AbsoluteAxisCode::ABS_HAT0Y.0,
                y_value,
            ));
            let x_value = if left { -1 } else if right { 1 } else { 0 };
            self.events.push(InputEvent::new(
                EventType::ABSOLUTE.0,
                AbsoluteAxisCode::ABS_HAT0X.0,
                x_value,
            ));
        }

        use rgb30::Key;

        macro_rules! handle_button {
            ($key:expr, $code:expr) => {
                if changed.contains($key as _) {
                    let pressed = new_keys.contains($key as _);
                    self.events.push(InputEvent::new(
                        EventType::KEY.0,
                        $code.0,
                        pressed as i32,
                    ));
                }
            };
        }

        // Face buttons — Xbox physical layout (no swap)
        handle_button!(Key::A, KeyCode::BTN_SOUTH); // A = bottom
        handle_button!(Key::B, KeyCode::BTN_EAST);  // B = right
        handle_button!(Key::X, KeyCode::BTN_NORTH); // X = top
        handle_button!(Key::Y, KeyCode::BTN_WEST);  // Y = left

        // Shoulders / stick clicks / menu
        handle_button!(Key::L1, KeyCode::BTN_TL);
        handle_button!(Key::R1, KeyCode::BTN_TR);
        handle_button!(Key::L3, KeyCode::BTN_THUMBL);
        handle_button!(Key::R3, KeyCode::BTN_THUMBR);
        handle_button!(Key::Select, KeyCode::BTN_SELECT);
        handle_button!(Key::Start, KeyCode::BTN_START);

        // L2/R2 → analog triggers. Only emit on edge change.
        if changed.contains(Key::L2 as _) {
            let pressed = new_keys.contains(Key::L2 as _);
            if self.last_triggers[0] != pressed {
                self.last_triggers[0] = pressed;
                self.events.push(InputEvent::new(
                    EventType::ABSOLUTE.0,
                    AbsoluteAxisCode::ABS_Z.0,
                    if pressed { 255 } else { 0 },
                ));
            }
        }
        if changed.contains(Key::R2 as _) {
            let pressed = new_keys.contains(Key::R2 as _);
            if self.last_triggers[1] != pressed {
                self.last_triggers[1] = pressed;
                self.events.push(InputEvent::new(
                    EventType::ABSOLUTE.0,
                    AbsoluteAxisCode::ABS_RZ.0,
                    if pressed { 255 } else { 0 },
                ));
            }
        }

        Ok(())
    }

    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()> {
        let idx_usize = idx as usize;
        if self.last_analog[idx_usize] == Some((x, y)) {
            return Ok(());
        }
        self.last_analog[idx_usize] = Some((x, y));

        let (x_code, y_code) = if idx == 0 {
            (AbsoluteAxisCode::ABS_X, AbsoluteAxisCode::ABS_Y)
        } else {
            (AbsoluteAxisCode::ABS_RX, AbsoluteAxisCode::ABS_RY)
        };

        self.events.push(InputEvent::new(
            EventType::ABSOLUTE.0,
            x_code.0,
            SCALED_VALUES[x as u8 as usize] as i32,
        ));
        self.events.push(InputEvent::new(
            EventType::ABSOLUTE.0,
            y_code.0,
            SCALED_VALUES[y as u8 as usize] as i32, // no negation
        ));

        Ok(())
    }
    fn flush(&mut self) -> anyhow::Result<()> {
        if !self.events.is_empty() {
            self.device.emit(&self.events)?;
            self.events.clear();
        }
        Ok(())
    }
}