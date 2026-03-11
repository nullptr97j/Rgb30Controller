use std::{io::Read, path::PathBuf, str::FromStr};

use anyhow::Context;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode, uinput::VirtualDevice};
use crate::{back::InputVirtualDevice, rgb30};

pub struct KeyboardDevice {
    keyboard: VirtualDevice,
    mappings: Mappings,
    events: Vec<InputEvent>,
    prev_analog_states: [Option<(i8, i8)>;2]
}

impl InputVirtualDevice for KeyboardDevice {
    type Builder = Mappings;

    /// Build a new virtual keyboard device from the provided mappings
    fn build(mappings: Self::Builder) -> anyhow::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();

        // Collect all keys that will be used
        let mut add_mapping = |mapping: KeyCode| {
            if mapping != KeyCode::KEY_RESERVED {
                keys.insert(mapping);
            }
        };
        mappings.keys.iter().copied().for_each(&mut add_mapping);
        mappings.analogs.iter().copied().for_each(&mut add_mapping);

        // Build the virtual device
        let device = VirtualDevice::builder()
            .with_context(|| "Error creating virtual keyboard device")?
            .name("RGB30 Virtual Keyboard")
            .with_keys(&keys)
            .with_context(|| "Error adding keys to virtual keyboard device")?
            .build()
            .with_context(|| "Error building virtual keyboard device")?;

        Ok(Self {
            keyboard: device,
            mappings,
            events: Vec::new(),
            prev_analog_states: [None,None]
        })
    }

    /// Synchronize key states with the virtual device
    /// 
    /// This method maps RGB30 button presses to their configured keyboard keys.
    /// It uses the diff between old and new states to send only changed keys.
    fn sync_keys(
        &mut self,
        old_keys: rgb30::KeySet,
        new_keys: rgb30::KeySet
    ) -> anyhow::Result<()> {
        let changed = old_keys.diff(new_keys);
        
        for key_idx in changed.iter_set() {
            let key = rgb30::Key::from_u4(key_idx);
            let pressed = new_keys.contains(key as _);
            let mapped_key = self.mappings.keys[key as usize];
            
            if mapped_key != KeyCode::KEY_RESERVED {
                self.events.push(InputEvent::new(
                    EventType::KEY.0,
                    mapped_key.0,
                    pressed as i32
                ));
            }
        }
        
        self.flush_events()?;
        Ok(())
    }

    /// Synchronize analog stick positions with the virtual device
    /// 
    /// Since this is a keyboard device, analog sticks are converted to digital
    /// key presses. Each axis is split into two directions (e.g., left/right),
    /// and keys are pressed/released based on the stick position and dead zone.
fn sync_analog(
    &mut self,
    idx: u8,
    x: i8, 
    y: i8
) -> anyhow::Result<()> {
    // Check if this stick actually changed
    let prev = self.prev_analog_states[idx as usize];
    if prev == Some((x, y)) {
        return Ok(()); // No change, skip processing
    }
    self.prev_analog_states[idx as usize] = Some((x, y));

    // Get the four directions for this stick
    let (left_dir, right_dir, up_dir, down_dir) = if idx == 0 {
        // Left stick
        (
            rgb30::Analog::LeftAnalogLeft,
            rgb30::Analog::LeftAnalogRight,
            rgb30::Analog::LeftAnalogUp,
            rgb30::Analog::LeftAnalogDown,
        )
    } else {
        // Right stick
        (
            rgb30::Analog::RightAnalogLeft,
            rgb30::Analog::RightAnalogRight,
            rgb30::Analog::RightAnalogUp,
            rgb30::Analog::RightAnalogDown,
        )
    };
    
    let left_idx = left_dir as usize;
    let right_idx = right_dir as usize;
    let up_idx = up_dir as usize;
    let down_idx = down_dir as usize;
    
    // Handle X axis (left/right)
    if x < -self.mappings.dead_zone as i8 {
        // Negative direction (left)
        self.set_key_state(left_idx, true)?;
        self.set_key_state(right_idx, false)?;
    } else if x > self.mappings.dead_zone as i8 {
        // Positive direction (right)
        self.set_key_state(right_idx, true)?;
        self.set_key_state(left_idx, false)?;
    } else {
        // Neutral - release both
        self.set_key_state(left_idx, false)?;
        self.set_key_state(right_idx, false)?;
    }
    
    // Handle Y axis (up/down)
    if y < -self.mappings.dead_zone as i8 {
        // Negative direction (up) - note: up is typically negative in evdev
        self.set_key_state(up_idx, true)?;
        self.set_key_state(down_idx, false)?;
    } else if y > self.mappings.dead_zone as i8 {
        // Positive direction (down)
        self.set_key_state(down_idx, true)?;
        self.set_key_state(up_idx, false)?;
    } else {
        // Neutral - release both
        self.set_key_state(up_idx, false)?;
        self.set_key_state(down_idx, false)?;
    }
    
    self.flush_events()?;
    Ok(())
}
}

impl KeyboardDevice {
    /// Helper method to set the state of a mapped key
    fn set_key_state(&mut self, idx: usize, pressed: bool) -> anyhow::Result<()> {
        if let Some(&key) = self.mappings.analogs.get(idx) {
            if key != KeyCode::KEY_RESERVED {
                self.events.push(InputEvent::new(
                    EventType::KEY.0,
                    key.0,
                    pressed as i32
                ));
            }
        }
        Ok(())
    }

    /// Helper method to flush all pending events to the virtual device
    fn flush_events(&mut self) -> anyhow::Result<()> {
        if !self.events.is_empty() {
            self.keyboard.emit(&self.events)?;
            self.events.clear();
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
pub struct Mappings {
    keys: [KeyCode; rgb30::KEY_COUNT],
    analogs: [KeyCode; rgb30::ANALOG_COUNT],
    dead_zone: i16
}

impl Mappings {
    pub fn from_config_file(config_path: PathBuf) -> anyhow::Result<Self> {
        let mut conf_file = std::fs::File::open(&config_path)
            .with_context(|| format!("Error opening config file at: {}", config_path.display()))?;

        let mut buf = Vec::with_capacity(conf_file.metadata()?.len() as usize);
        conf_file
            .read_to_end(&mut buf)
            .with_context(|| format!("Error reading config file"))?;

        parse_config(
            std::str::from_utf8(&buf)
                .with_context(|| format!("Config file is not a valied UTF8 file"))?,
        )
    }
}

fn parse_config(content: &str) -> anyhow::Result<Mappings> {
    let mut mappings = Mappings {
        keys: [KeyCode::KEY_RESERVED; rgb30::KEY_COUNT],
        analogs: [KeyCode::KEY_RESERVED; rgb30::ANALOG_COUNT],
        dead_zone: rgb30::JOY_RANGE / 3
    };
    let mut line_idx = 0;

    for line in content.lines() {
        line_idx += 1;

        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue; // Skip empty lines and comments
        }

        if let Some(equals_pos) = line.find('=') {
            let btn_name = line[..equals_pos].trim().to_uppercase();
            let mut key_name = line[equals_pos + 1..].trim().to_uppercase();
            key_name.insert_str(0, "KEY_");

            let key = KeyCode::from_str(&key_name).map_err(|_| {
                anyhow::anyhow!(
                    "Error in line: {}, '{}' is not a valid keyboard key",
                    line_idx,
                    btn_name
                )
            })?;

            if btn_name.starts_with("LEFT_ANALOG_") || btn_name.starts_with("RIGHT_ANALOG_") {
                let analog = rgb30::Analog::from_str(&btn_name)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "Error in line: {}, '{}' is not a valid analog direction",
                            line_idx,
                            btn_name
                        )
                    })?;
                mappings.analogs[analog as usize] = key;
                continue;
            }

            let btn = rgb30::Key::from_str(&btn_name).ok_or_else(|| {
                anyhow::anyhow!(
                    "Error in line: {}, '{}' is not a valid gamepad key",
                    line_idx,
                    btn_name
                )
            })?;
            mappings.keys[btn as usize] = key;
        }
    }

    println!("Parsed file succesfully");
    Ok(mappings)
}