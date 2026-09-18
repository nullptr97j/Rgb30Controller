use anyhow::Context;
use evdev::uinput::VirtualDevice;
use evdev::{AbsInfo, InputId};
use evdev::{
    AbsoluteAxisCode, AttributeSet, BusType, EventType, InputEvent, KeyCode, UinputAbsSetup,
};

use crate::back::InputVirtualDevice;
use crate::rgb30;

pub struct NintendoController {
    device: evdev::uinput::VirtualDevice,
    events: Vec<InputEvent>,
    last_analog: [Option<(i8, i8)>; 2],
}

// Pre-calculate scaling factors
const SCALE_FACTOR: i32 = 32767 / 127; // ≈ 258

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

impl InputVirtualDevice for NintendoController {
    type Builder = ();

    fn build(_b: Self::Builder) -> anyhow::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();

        keys.insert(KeyCode::BTN_WEST);
        keys.insert(KeyCode::BTN_EAST);
        keys.insert(KeyCode::BTN_NORTH);
        keys.insert(KeyCode::BTN_SOUTH);
        keys.insert(KeyCode::BTN_THUMBL);
        keys.insert(KeyCode::BTN_THUMBR);
        keys.insert(KeyCode::BTN_TR);
        keys.insert(KeyCode::BTN_TL);
        keys.insert(KeyCode::BTN_TR2);
        keys.insert(KeyCode::BTN_TL2);
        keys.insert(KeyCode::BTN_Z);
        keys.insert(KeyCode::BTN_SELECT);
        keys.insert(KeyCode::BTN_MODE);
        keys.insert(KeyCode::BTN_START);

        let stick_info = AbsInfo::new(0, -32768, 32767, 250, 500, 0);
        let dpad_info = AbsInfo::new(0, -1, 1, 0, 0, 0);

        let device = VirtualDevice::builder()?
            .name("RGB30 wireless controller")
            .input_id(InputId::new(BusType::BUS_USB, 0x057e, 0x2009, 0x8111))
            .with_keys(&keys)
            .with_context(|| anyhow::Error::msg("kys"))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_X, stick_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Y, stick_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RX, stick_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RY, stick_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_HAT0X, dpad_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_HAT0Y, dpad_info))?
            .build()?;

        Ok(Self {
            device,
            // Pre-allocate room for all button + axis events in one report:
            // 16 buttons + 2 dpad axes + 4 stick axes = 22 events worst case
            events: Vec::with_capacity(32),
            last_analog: [None, None],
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

        // D-pad as axes
        let dpad_changed = changed.contains_any(rgb30::DPAD_MASK);
        if dpad_changed {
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

        handle_button!(Key::A, KeyCode::BTN_EAST);
        handle_button!(Key::B, KeyCode::BTN_SOUTH);
        handle_button!(Key::X, KeyCode::BTN_NORTH);
        handle_button!(Key::Y, KeyCode::BTN_WEST);
        handle_button!(Key::L1, KeyCode::BTN_TL);
        handle_button!(Key::R1, KeyCode::BTN_TR);
        handle_button!(Key::L2, KeyCode::BTN_TL2);
        handle_button!(Key::R2, KeyCode::BTN_TR2);
        handle_button!(Key::L3, KeyCode::BTN_THUMBL);
        handle_button!(Key::R3, KeyCode::BTN_THUMBR);
        handle_button!(Key::Select, KeyCode::BTN_SELECT);
        handle_button!(Key::Start, KeyCode::BTN_START);

        // No emit here — flushed once per report by update_from_report
        Ok(())
    }

    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()> {
        // Skip if unchanged since last send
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
            SCALED_VALUES[y as u8 as usize] as i32,
        ));

        // No emit here — flushed once per report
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