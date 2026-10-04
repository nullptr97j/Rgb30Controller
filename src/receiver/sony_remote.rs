use std::{io::Write, path::PathBuf};

use anyhow::Context;
use serialport::SerialPort;

use crate::{back::InputVirtualDevice, rgb30};

/// A single IR command that can be triggered from the RGB30.
#[derive(Clone, Copy, Debug)]
pub enum RemoteAction {
    // Destructive actions — kept in the enum for completeness, but
    // deliberately NOT bound in the default config.
    ServiceMenu,
    Save,
    Reset,

    // Safe navigation and adjustment actions
    Prev,
    Center,
    Module,
    Decrease,
    Next,
    Increase,
    Up,
    Down,
    Left,
    Right,
    Enter,
    Menu,
    Power,
    VolumeUp,
    VolumeDown,
    Display,
}

impl RemoteAction {
    pub fn to_char(self) -> u8 {
        match self {
            Self::ServiceMenu => b's',
            Self::Center => b'c',
            Self::Save => b'S',
            Self::Reset => b'R',
            Self::Prev => b'4',
            Self::Module => b'2',
            Self::Decrease => b'6',
            Self::Next => b'1',
            Self::Increase => b'3',
            Self::Up => b'u',
            Self::Down => b'd',
            Self::Left => b'l',
            Self::Right => b'r',
            Self::Enter => b'e',
            Self::Menu => b'm',
            Self::Power => b'p',
            Self::VolumeUp => b'+',
            Self::VolumeDown => b'-',
            Self::Display => b'h',
        }
    }

    pub fn from_str(name: &str) -> Option<Self> {
        match name.to_uppercase().as_str() {
            "SERVICE_MENU" | "SERVICE" => Some(Self::ServiceMenu),
            "SAVE" => Some(Self::Save),
            "RESET" => Some(Self::Reset),

            "CENTER" => Some(Self::Center),
            "PREV" | "PREVIOUS" => Some(Self::Prev),
            "MODULE" => Some(Self::Module),
            "DECREASE" | "DEC" => Some(Self::Decrease),
            "NEXT" => Some(Self::Next),
            "INCREASE" | "INC" => Some(Self::Increase),
            "UP" => Some(Self::Up),
            "DOWN" => Some(Self::Down),
            "LEFT" => Some(Self::Left),
            "RIGHT" => Some(Self::Right),
            "ENTER" | "OK" => Some(Self::Enter),
            "MENU" => Some(Self::Menu),
            "POWER" => Some(Self::Power),
            "VOLUME_UP" | "VOL_UP" => Some(Self::VolumeUp),
            "VOLUME_DOWN" | "VOL_DOWN" => Some(Self::VolumeDown),
            "DISPLAY" | "INFO" => Some(Self::Display),
            _ => None,
        }
    }
}

/// Analog-to-digital mapping: a stick direction fires a remote action once
/// when the stick crosses the deadzone.
#[derive(Clone, Copy, Debug)]
pub enum AnalogRemoteMapping {
    None,
    Action(RemoteAction),
}

#[derive(Clone)]
pub struct SonyRemoteMappings {
    pub keys: [Option<RemoteAction>; rgb30::KEY_COUNT],
    pub analogs: [AnalogRemoteMapping; rgb30::ANALOG_COUNT],
    pub dead_zone: i16,
    pub port: String,
    pub baud: u32,
}

impl SonyRemoteMappings {
    pub fn from_config_file(path: PathBuf) -> anyhow::Result<Self> {
        let content = std::fs::read_to_string(&path)
            .with_context(|| format!("Error reading {}", path.display()))?;
        parse_config(&content)
    }
}

fn parse_config(content: &str) -> anyhow::Result<SonyRemoteMappings> {
    let mut keys: [Option<RemoteAction>; rgb30::KEY_COUNT] = [None; rgb30::KEY_COUNT];
    let mut analogs: [AnalogRemoteMapping; rgb30::ANALOG_COUNT] =
        [AnalogRemoteMapping::None; rgb30::ANALOG_COUNT];
    let mut dead_zone = rgb30::JOY_RANGE / 3;
    let mut port = String::from("/dev/ttyACM0");
    let mut baud: u32 = 115200;
    let mut line_idx = 0;

    for line in content.lines() {
        line_idx += 1;
        let line = line.trim();

        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if let Some(rest) = line.strip_prefix("@port") {
            port = rest.trim().to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix("@baud") {
            baud = rest
                .trim()
                .parse()
                .with_context(|| format!("Line {}: invalid baud rate", line_idx))?;
            continue;
        }
        if let Some(rest) = line.strip_prefix("@deadzone") {
            dead_zone = rest
                .trim()
                .parse()
                .with_context(|| format!("Line {}: invalid deadzone", line_idx))?;
            continue;
        }

        let Some(equals_pos) = line.find('=') else {
            continue;
        };
        let btn_name = line[..equals_pos].trim().to_uppercase();
        let value = line[equals_pos + 1..].trim();

        if value.eq_ignore_ascii_case("NONE") {
            continue;
        }

        // Analog directions go through the analog parser
        if btn_name.starts_with("LEFT_ANALOG_") || btn_name.starts_with("RIGHT_ANALOG_") {
            let analog = rgb30::Analog::from_str(&btn_name).ok_or_else(|| {
                anyhow::anyhow!(
                    "Line {}: '{}' is not a valid analog direction",
                    line_idx, btn_name
                )
            })?;
            let action = RemoteAction::from_str(value).ok_or_else(|| {
                anyhow::anyhow!(
                    "Line {}: '{}' is not a valid remote action",
                    line_idx, value
                )
            })?;
            analogs[analog as usize] = AnalogRemoteMapping::Action(action);
            continue;
        }

        let key = rgb30::Key::from_str(&btn_name).ok_or_else(|| {
            anyhow::anyhow!(
                "Line {}: '{}' is not a valid gamepad key",
                line_idx, btn_name
            )
        })?;

        let action = RemoteAction::from_str(value).ok_or_else(|| {
            anyhow::anyhow!(
                "Line {}: '{}' is not a valid remote action",
                line_idx, value
            )
        })?;

        keys[key as usize] = Some(action);
    }

    eprintln!(
        "[sony_remote] Parsed config: {} button bindings, {} analog bindings, \
         port={}, baud={}, deadzone={}",
        keys.iter().filter(|a| a.is_some()).count(),
        analogs.iter().filter(|a| !matches!(a, AnalogRemoteMapping::None)).count(),
        port,
        baud,
        dead_zone
    );

    Ok(SonyRemoteMappings {
        keys,
        analogs,
        dead_zone,
        port,
        baud,
    })
}

pub struct SonyRemoteDevice {
    port: Box<dyn SerialPort>,
    mappings: SonyRemoteMappings,
    prev_analog_states: [Option<(i8, i8)>; 2],
}

impl InputVirtualDevice for SonyRemoteDevice {
    type Builder = SonyRemoteMappings;

    fn build(mappings: Self::Builder) -> anyhow::Result<Self> {
        let port = serialport::new(&mappings.port, mappings.baud)
            .timeout(std::time::Duration::from_millis(100))
            .open()
            .with_context(|| {
                format!(
                    "Failed to open serial port {} at {} baud. \
                    Is the ESP32 plugged in, and is anything else using the port?",
                    mappings.port, mappings.baud
                )
            })?;

        eprintln!(
            "[sony_remote] Serial port {} opened at {} baud",
            mappings.port, mappings.baud
        );

        Ok(Self {
            port,
            mappings,
            prev_analog_states: [None, None],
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

            if !pressed {
                continue;
            }

            if let Some(action) = self.mappings.keys[key as usize] {
                self.send_action(action)?;
            }
        }

        Ok(())
    }

    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()> {
        // Dedup: skip if the stick position is unchanged
        let prev = self.prev_analog_states[idx as usize];
        if prev == Some((x, y)) {
            return Ok(());
        }
        self.prev_analog_states[idx as usize] = Some((x, y));

        // Resolve the four direction slots for this stick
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

        // X axis: fire on crossing the deadzone from neutral
        if let AnalogRemoteMapping::Action(action) = self.mappings.analogs[left_idx] {
            if x < -dz {
                self.send_action(action)?;
            }
        }
        if let AnalogRemoteMapping::Action(action) = self.mappings.analogs[right_idx] {
            if x > dz {
                self.send_action(action)?;
            }
        }

        // Y axis
        if let AnalogRemoteMapping::Action(action) = self.mappings.analogs[up_idx] {
            if y < -dz {
                self.send_action(action)?;
            }
        }
        if let AnalogRemoteMapping::Action(action) = self.mappings.analogs[down_idx] {
            if y > dz {
                self.send_action(action)?;
            }
        }

        Ok(())
    }

    fn flush(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

impl SonyRemoteDevice {
    fn send_action(&mut self, action: RemoteAction) -> anyhow::Result<()> {
        let byte = action.to_char();
        self.port.write_all(&[byte])?;
        self.port.flush()?;
        eprintln!("[sony_remote] sent '{}' ({:?})", byte as char, action);
        Ok(())
    }
}