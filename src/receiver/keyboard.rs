use std::{io::Read, path::PathBuf, str::FromStr};

use anyhow::Context;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode, uinput::VirtualDevice};
use crate::{back::InputVirtualDevice, rgb30};

pub struct KeyboardDevice {
    keyboard: VirtualDevice,
    mappings: Mappings,
    events: Vec<InputEvent>
}

impl InputVirtualDevice for KeyboardDevice {
    type Builder = Mappings;

    fn build(mappings: Self::Builder) -> anyhow::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();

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
            events: Vec::new()
        })
    }

    /*fn send_key(&mut self, key: rgb30::Key, pressed: bool) -> anyhow::Result<()> {
        let idx = key as usize;
        let mapped_key = self.mappings.keys[idx];

        if mapped_key == KeyCode::KEY_RESERVED { return Ok(()); }
        let event = InputEvent::new(
            EventType::KEY.0,
            mapped_key.0,
            pressed as i32
        );

        self.events.push(event);
        Ok(())
    }

    fn send_axis(&mut self, axis_idx: usize, value: i8) -> anyhow::Result<()> {
    // Convert axis_idx to actual axis type
    let axis = match axis_idx {
        0 => rgb30::Axis::LX,
        1 => rgb30::Axis::LY,
        2 => rgb30::Axis::RX,
        3 => rgb30::Axis::RY,
        _ => return Ok(()),
    };
    
    // Get the two directions for this axis
    let (neg_dir, pos_dir) = match axis {
        rgb30::Axis::LX => (rgb30::Analog::LeftAnalogLeft, rgb30::Analog::LeftAnalogRight),
        rgb30::Axis::LY => (rgb30::Analog::LeftAnalogUp, rgb30::Analog::LeftAnalogDown),  // Note: Up is usually negative Y!
        rgb30::Axis::RX => (rgb30::Analog::RightAnalogLeft, rgb30::Analog::RightAnalogRight),
        rgb30::Axis::RY => (rgb30::Analog::RightAnalogUp, rgb30::Analog::RightAnalogDown),
    };
    
    let neg_idx = neg_dir as usize;
    let pos_idx = pos_dir as usize;
    
    if value < -self.mappings.dead_zone as i8 {
        // Negative direction (left or up)
        if let Some(&key) = self.mappings.analogs.get(neg_idx) {
            self.events.push(InputEvent::new(EventType::KEY.0, key.0, 1));
        }
        if let Some(&key) = self.mappings.analogs.get(pos_idx) {
            self.events.push(InputEvent::new(EventType::KEY.0, key.0, 0));
        }
    } else if value > self.mappings.dead_zone as i8 {
        // Positive direction (right or down)
        if let Some(&key) = self.mappings.analogs.get(pos_idx) {
            self.events.push(InputEvent::new(EventType::KEY.0, key.0, 1));
        }
        if let Some(&key) = self.mappings.analogs.get(neg_idx) {
            self.events.push(InputEvent::new(EventType::KEY.0, key.0, 0));
        }
    } else {
        // Neutral - release both
        if let Some(&key) = self.mappings.analogs.get(neg_idx) {
            self.events.push(InputEvent::new(EventType::KEY.0, key.0, 0));
        }
        if let Some(&key) = self.mappings.analogs.get(pos_idx) {
            self.events.push(InputEvent::new(EventType::KEY.0, key.0, 0));
        }
    }
     
    Ok(())    }

    fn send_sync(&mut self) -> anyhow::Result<()> {
        self.keyboard.emit(&self.events)?;
        self.events.clear();
        Ok(())
    }*/

    fn sync_keys(
        &mut self,
        _old_keys: rgb30::KeySet,
        _new_keys: rgb30::KeySet
    ) -> anyhow::Result<()> {
        Ok(())
    }

    fn sync_analog(
        &mut self,
        _idx: u8,
        _scaled_axis: rgb30::ScaledAnalog
    ) -> anyhow::Result<()> {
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