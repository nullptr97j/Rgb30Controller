use std::{io::Read, path::PathBuf, str::FromStr};

use anyhow::Context;
use evdev::KeyCode;

use crate::{
    back::InputVirtualDevice,
    back::keyboard::KeyboardDevice,
    back::mouse::MouseDevice,
    rgb30,
};

/// Maximum cursor velocity in pixels per second at full stick deflection.
const MAX_VELOCITY: f32 = 400.0;

/// Maximum scroll rate in discrete wheel clicks per second at full deflection.
const MAX_SCROLL_RATE: f32 = 10.0;

/// Fractional accumulator precision: 8 bits of sub-pixel / sub-click resolution.
const FRAC_BITS: i32 = 8;
const FRAC_ONE: i32 = 1 << FRAC_BITS;

// --- Mappings ---

#[derive(Clone, Copy)]
pub enum ButtonMapping {
    None,
    Key(KeyCode),
    Mouse(u16),
    /// Vertical wheel click. `+1` = up, `-1` = down.
    Wheel(i32),
    /// Horizontal wheel click. `+1` = right, `-1` = left.
    HWheel(i32),
}

#[derive(Clone, Copy)]
pub enum AnalogMapping {
    None,
    /// Digital direction key, pressed when the stick passes the deadzone.
    Key(KeyCode),
    /// This stick's axis drives cursor motion.
    MotionX,
    MotionY,
    /// This stick's axis drives discrete scroll clicks.
    ScrollX,
    ScrollY,
}

#[derive(Clone, Copy)]
pub struct Mappings {
    pub keys: [ButtonMapping; rgb30::KEY_COUNT],
    pub analogs: [AnalogMapping; rgb30::ANALOG_COUNT],
    pub dead_zone: i16,
}

impl Mappings {
    pub fn from_config_file(config_path: PathBuf) -> anyhow::Result<Self> {
        let mut conf_file = std::fs::File::open(&config_path)
            .with_context(|| format!("Error opening config file at: {}", config_path.display()))?;

        let mut buf = Vec::with_capacity(conf_file.metadata()?.len() as usize);
        conf_file
            .read_to_end(&mut buf)
            .with_context(|| "Error reading config file")?;

        let mappings = parse_config(
            std::str::from_utf8(&buf)
                .with_context(|| "Config file is not a valid UTF-8 file")?,
        )?;

        mappings.validate()?;
        Ok(mappings)
    }

    /// Validate the parsed mappings. At most one stick may drive cursor motion.
    /// Scroll is unrestricted — any number of sticks and buttons may drive it.
    fn validate(&self) -> anyhow::Result<()> {
        let is_motion = |m: AnalogMapping| {
            matches!(m, AnalogMapping::MotionX | AnalogMapping::MotionY)
        };

        let left_is_cursor = is_motion(self.analogs[rgb30::Analog::LeftAnalogLeft as usize])
            || is_motion(self.analogs[rgb30::Analog::LeftAnalogRight as usize]);
        let right_is_cursor = is_motion(self.analogs[rgb30::Analog::RightAnalogLeft as usize])
            || is_motion(self.analogs[rgb30::Analog::RightAnalogRight as usize]);

        if left_is_cursor && right_is_cursor {
            return Err(anyhow::anyhow!(
                "Config error: both analog sticks are mapped to cursor motion \
                 (MOUSE_X / MOUSE_Y). Only one stick may drive the cursor. \
                 Use MOUSE_SCROLL_X / MOUSE_SCROLL_Y for the other stick."
            ));
        }

        Ok(())
    }
}

// --- Device ---

pub struct KeyboardMouseDevice {
    keyboard: KeyboardDevice,
    /// Present only if at least one mapping targets the mouse.
    mouse: Option<MouseDevice>,
    mappings: Mappings,
    prev_analog_states: [Option<(i8, i8)>; 2],
    /// Current stick positions, updated by `sync_analog` and read by `tick_motion`.
    stick_direction: [(i8, i8); 2],
    /// Sub-pixel accumulators for cursor motion.
    motion_accumulator: (i32, i32),
    /// Sub-click accumulators for scroll wheel events.
    scroll_accumulator: (i32, i32),
}

impl InputVirtualDevice for KeyboardMouseDevice {
    type Builder = Mappings;

    fn build(mappings: Mappings) -> anyhow::Result<Self> {
        // Collect keyboard keys used by any mapping
        let mut keys = Vec::new();
        for m in &mappings.keys {
            if let ButtonMapping::Key(k) = m {
                keys.push(*k);
            }
        }
        for m in &mappings.analogs {
            if let AnalogMapping::Key(k) = m {
                keys.push(*k);
            }
        }

        let keyboard = KeyboardDevice::build(keys)?;

        // Determine whether we need a mouse device at all
        let mut mouse_buttons = Vec::new();
        let mut needs_mouse = false;

        for m in &mappings.keys {
            match m {
                ButtonMapping::Mouse(code) => {
                    mouse_buttons.push(*code);
                    needs_mouse = true;
                }
                ButtonMapping::Wheel(_) => {
                    needs_mouse = true;
                }
                _ => {}
            }
        }

        let has_motion_or_scroll = mappings.analogs.iter().any(|m| {
            matches!(
                m,
                AnalogMapping::MotionX
                    | AnalogMapping::MotionY
                    | AnalogMapping::ScrollX
                    | AnalogMapping::ScrollY
            )
        });

        if has_motion_or_scroll {
            needs_mouse = true;
        }

        let mouse = if needs_mouse {
            Some(MouseDevice::build(mouse_buttons)?)
        } else {
            None
        };

        Ok(Self {
            keyboard,
            mouse,
            mappings,
            prev_analog_states: [None, None],
            stick_direction: [(0, 0), (0, 0)],
            motion_accumulator: (0, 0),
            scroll_accumulator: (0, 0),
        })
    }

    fn sync_keys(
        &mut self,
        old_keys: rgb30::KeySet,
        new_keys: rgb30::KeySet,
    ) -> anyhow::Result<()> {
        let changed = old_keys.diff(new_keys);

        for key_idx in changed.iter_set() {
            let key = rgb30::Key::from_u4(key_idx);
            let pressed = new_keys.contains(key as _);
            let mapping = self.mappings.keys[key as usize];

            match mapping {
                ButtonMapping::None => {}
                ButtonMapping::Key(code) => self.keyboard.queue_key(code, pressed),
                ButtonMapping::Mouse(code) => {
                    if let Some(mouse) = &mut self.mouse {
                        mouse.queue_button(code, pressed);
                    }
                }
                ButtonMapping::Wheel(direction) => {
                    if pressed {
                        if let Some(mouse) = &mut self.mouse {
                            mouse.queue_wheel(direction);
                        }
                    }
                }
                ButtonMapping::HWheel(direction) => {
                    println!("Ok what: {}", direction);
                    if pressed {
                        if let Some(mouse) = &mut self.mouse {
                            mouse.queue_hwheel(direction);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()> {
        // Always store the raw stick position. `tick_motion` reads this at
        // a high rate to produce smooth cursor and scroll output.
        self.stick_direction[idx as usize] = (x, y);

        // Digital direction keys still need dedup — we don't want to spam
        // press events every packet for a held direction.
        let prev = self.prev_analog_states[idx as usize];
        if prev == Some((x, y)) {
            return Ok(());
        }
        self.prev_analog_states[idx as usize] = Some((x, y));

        let (left_idx, right_idx, up_idx, down_idx) = if idx == 0 {
            (
                rgb30::Analog::LeftAnalogLeft as usize,
                rgb30::Analog::LeftAnalogRight as usize,
                rgb30::Analog::LeftAnalogUp as usize,
                rgb30::Analog::LeftAnalogDown as usize,
            )
        } else {
            (
                rgb30::Analog::RightAnalogLeft as usize,
                rgb30::Analog::RightAnalogRight as usize,
                rgb30::Analog::RightAnalogUp as usize,
                rgb30::Analog::RightAnalogDown as usize,
            )
        };

        let dz = self.mappings.dead_zone as i8;

        if matches!(self.mappings.analogs[left_idx], AnalogMapping::Key(_)) {
            self.queue_direction(left_idx, x < -dz);
            self.queue_direction(right_idx, x > dz);
        }
        if matches!(self.mappings.analogs[up_idx], AnalogMapping::Key(_)) {
            self.queue_direction(up_idx, y < -dz);
            self.queue_direction(down_idx, y > dz);
        }

        Ok(())
    }

    fn flush(&mut self) -> anyhow::Result<()> {
        self.keyboard.flush()?;
        if let Some(mouse) = &mut self.mouse {
            mouse.flush()?;
        }
        Ok(())
    }

    fn on_client_disconnect(&mut self) {
        self.stick_direction = [(0, 0), (0, 0)];
        self.motion_accumulator = (0, 0);
        self.scroll_accumulator = (0, 0);
    }

    fn tick_motion(&mut self, dt_micros: u32) -> anyhow::Result<()> {
        let Some(mouse) = &mut self.mouse else { return Ok(()) };

        let dt_sec = dt_micros as f32 / 1_000_000.0;

        let mut px_x = 0.0f32;
        let mut px_y = 0.0f32;
        let mut scroll_x = 0.0f32;
        let mut scroll_y = 0.0f32;

        for (idx, (x, y)) in self.stick_direction.iter().enumerate() {
            let (left_idx, up_idx) = if idx == 0 {
                (
                    rgb30::Analog::LeftAnalogLeft as usize,
                    rgb30::Analog::LeftAnalogUp as usize,
                )
            } else {
                (
                    rgb30::Analog::RightAnalogLeft as usize,
                    rgb30::Analog::RightAnalogUp as usize,
                )
            };

            match self.mappings.analogs[left_idx] {
                AnalogMapping::MotionX | AnalogMapping::MotionY => {
                    px_x += (*x as f32 / 127.0) * MAX_VELOCITY * dt_sec;
                }
                AnalogMapping::ScrollX | AnalogMapping::ScrollY => {
                    scroll_x += (*x as f32 / 127.0) * MAX_SCROLL_RATE * dt_sec;
                }
                _ => {}
            }

            match self.mappings.analogs[up_idx] {
                AnalogMapping::MotionX | AnalogMapping::MotionY => {
                    px_y += (*y as f32 / 127.0) * MAX_VELOCITY * dt_sec;
                }
                AnalogMapping::ScrollX | AnalogMapping::ScrollY => {
                    // evdev: +1 = scroll up. Stick-up is negative y.
                    scroll_y += (-*y as f32 / 127.0) * MAX_SCROLL_RATE * dt_sec;
                }
                _ => {}
            }
        }

        // --- Cursor motion: accumulate sub-pixel, emit integers ---
        self.motion_accumulator.0 += (px_x * FRAC_ONE as f32) as i32;
        self.motion_accumulator.1 += (px_y * FRAC_ONE as f32) as i32;

        let emit_x = self.motion_accumulator.0 >> FRAC_BITS;
        let emit_y = self.motion_accumulator.1 >> FRAC_BITS;
        self.motion_accumulator.0 -= emit_x << FRAC_BITS;
        self.motion_accumulator.1 -= emit_y << FRAC_BITS;

        if emit_x != 0 || emit_y != 0 {
            mouse.queue_motion(emit_x, emit_y);
        }

        // --- Scroll: accumulate sub-click, emit discrete wheel events ---
        self.scroll_accumulator.0 += (scroll_x * FRAC_ONE as f32) as i32;
        self.scroll_accumulator.1 += (scroll_y * FRAC_ONE as f32) as i32;

        let emit_hwheel = self.scroll_accumulator.0 >> FRAC_BITS;
        let emit_wheel = self.scroll_accumulator.1 >> FRAC_BITS;
        self.scroll_accumulator.0 -= emit_hwheel << FRAC_BITS;
        self.scroll_accumulator.1 -= emit_wheel << FRAC_BITS;

        if emit_wheel != 0 {
            mouse.queue_wheel(emit_wheel);
        }
        if emit_hwheel != 0 {
            mouse.queue_hwheel(emit_hwheel);
        }

        if mouse.has_queued_events() {
            mouse.flush()?;
        }

        Ok(())
    }
}

impl KeyboardMouseDevice {
    fn queue_direction(&mut self, idx: usize, pressed: bool) {
        if let AnalogMapping::Key(code) = self.mappings.analogs[idx] {
            self.keyboard.queue_key(code, pressed);
        }
    }

    /// Zero the stored stick direction so a stale position doesn't keep
    /// moving the cursor after the sender disconnects.
    pub fn reset_stick_state(&mut self) {
        self.stick_direction = [(0, 0), (0, 0)];
        self.motion_accumulator = (0, 0);
        self.scroll_accumulator = (0, 0);
    }
}

// --- Config parsing ---

fn parse_config(content: &str) -> anyhow::Result<Mappings> {
    let mut mappings = Mappings {
        keys: [ButtonMapping::None; rgb30::KEY_COUNT],
        analogs: [AnalogMapping::None; rgb30::ANALOG_COUNT],
        dead_zone: rgb30::JOY_RANGE / 3,
    };
    let mut line_idx = 0;

    for line in content.lines() {
        line_idx += 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let Some(equals_pos) = line.find('=') else { continue };
        let btn_name = line[..equals_pos].trim().to_uppercase();
        let value = line[equals_pos + 1..].trim().to_uppercase();

        if btn_name.starts_with("LEFT_ANALOG_") || btn_name.starts_with("RIGHT_ANALOG_") {
            let analog = rgb30::Analog::from_str(&btn_name).ok_or_else(|| {
                anyhow::anyhow!(
                    "Line {}: '{}' is not a valid analog direction",
                    line_idx, btn_name
                )
            })?;
            mappings.analogs[analog as usize] = parse_analog_value(&value, line_idx)?;
        } else {
            let btn = rgb30::Key::from_str(&btn_name).ok_or_else(|| {
                anyhow::anyhow!(
                    "Line {}: '{}' is not a valid gamepad key",
                    line_idx, btn_name
                )
            })?;
            mappings.keys[btn as usize] = parse_button_value(&value, line_idx)?;
        }
    }

    eprintln!("[keyboard_mouse] Parsed config successfully");
    Ok(mappings)
}

fn parse_button_value(value: &str, line_idx: usize) -> anyhow::Result<ButtonMapping> {
    if value.is_empty() || value == "NONE" {
        return Ok(ButtonMapping::None);
    }

    if let Some(mouse) = value.strip_prefix("MOUSE_") {
        return match mouse {
            "LEFT" => Ok(ButtonMapping::Mouse(0x110)),
            "RIGHT" => Ok(ButtonMapping::Mouse(0x111)),
            "MIDDLE" => Ok(ButtonMapping::Mouse(0x112)),
            "SCROLL_UP" => Ok(ButtonMapping::Wheel(1)),
            "SCROLL_DOWN" => Ok(ButtonMapping::Wheel(-1)),
            "SCROLL_LEFT" => Ok(ButtonMapping::HWheel(-1)), // <-- new
            "SCROLL_RIGHT" => Ok(ButtonMapping::HWheel(1)), // <-- new
            _ => Err(anyhow::anyhow!(
                "Line {}: '{}' is not a valid mouse mapping",
                line_idx,
                mouse
            )),
        };
    }

    let mut name = value.to_string();
    if !name.starts_with("KEY_") {
        name.insert_str(0, "KEY_");
    }
    let code = KeyCode::from_str(&name)
        .map_err(|_| anyhow::anyhow!("Line {}: '{}' is not a valid key", line_idx, value))?;
    Ok(ButtonMapping::Key(code))
}

fn parse_analog_value(value: &str, line_idx: usize) -> anyhow::Result<AnalogMapping> {
    if value.is_empty() || value == "NONE" {
        return Ok(AnalogMapping::None);
    }

    match value {
        "MOUSE_X" => return Ok(AnalogMapping::MotionX),
        "MOUSE_Y" => return Ok(AnalogMapping::MotionY),
        "MOUSE_SCROLL_X" => return Ok(AnalogMapping::ScrollX),
        "MOUSE_SCROLL_Y" => return Ok(AnalogMapping::ScrollY),
        _ => {}
    }

    let mut name = value.to_string();
    if !name.starts_with("KEY_") {
        name.insert_str(0, "KEY_");
    }
    let code = KeyCode::from_str(&name).map_err(|_| {
        anyhow::anyhow!(
            "Line {}: '{}' is not a valid analog mapping",
            line_idx, value
        )
    })?;
    Ok(AnalogMapping::Key(code))
}