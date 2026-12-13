use crate::{back::{gamepad::GamepadDevice, keyboard_mouse::{KeyboardMouseDevice, Mappings}, sony_remote::{SonyRemoteDevice, SonyRemoteMappings}}, rgb30};

pub trait InputVirtualDevice: Sized {
    type Builder: Clone + 'static;

    fn build(b: Self::Builder) -> anyhow::Result<Self>;
    fn sync_keys(&mut self, old_keys: rgb30::KeySet, new_keys: rgb30::KeySet)
    -> anyhow::Result<()>;
    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()>;
    fn flush(&mut self) -> anyhow::Result<()>;

    /// Called at a high rate by the receiver to emit time-based motion.
    /// Default is a no-op for devices that don't need it.
    fn tick_motion(&mut self, _dt_micros: u32) -> anyhow::Result<()> {
        Ok(())
    }

    /// Called when the active client disconnects. Devices that maintain
    /// cross-packet state (motion accumulators, stored stick positions)
    /// should reset it here so a stale value doesn't keep driving output.
    fn on_client_disconnect(&mut self) {}
}

#[derive(Clone)]
pub enum DeviceConfig {
    Gamepad,
    KeyboardMouse(Mappings),
    SonyRemote(SonyRemoteMappings)
}

pub enum AnyVirtualDevice {
    Gamepad(GamepadDevice),
    KeyboardMouse(KeyboardMouseDevice),
    SonyRemote(SonyRemoteDevice),
}

impl InputVirtualDevice for AnyVirtualDevice {
    type Builder = DeviceConfig;

    fn build(cfg: DeviceConfig) -> anyhow::Result<Self> {
        match cfg {
            DeviceConfig::Gamepad => Ok(Self::Gamepad(GamepadDevice::build(())?)),
            DeviceConfig::KeyboardMouse(m) => Ok(Self::KeyboardMouse(KeyboardMouseDevice::build(m)?)),
            DeviceConfig::SonyRemote(m) => Ok(Self::SonyRemote(SonyRemoteDevice::build(m)?)),
        }
    }

    fn sync_keys(&mut self, old: rgb30::KeySet, new: rgb30::KeySet) -> anyhow::Result<()> {
        match self {
            Self::Gamepad(d) => d.sync_keys(old, new),
            Self::KeyboardMouse(d) => d.sync_keys(old, new),
            Self::SonyRemote(d) => d.sync_keys(old, new),
        }
    }

    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()> {
        match self {
            Self::Gamepad(d) => d.sync_analog(idx, x, y),
            Self::KeyboardMouse(d) => d.sync_analog(idx, x, y),
            Self::SonyRemote(d) => d.sync_analog(idx, x, y),
        }
    }

    fn flush(&mut self) -> anyhow::Result<()> {
        match self {
            Self::Gamepad(d) => d.flush(),
            Self::KeyboardMouse(d) => d.flush(),
            Self::SonyRemote(d) => d.flush()
        }
    }

    fn tick_motion(&mut self, dt_micros: u32) -> anyhow::Result<()> {
        match self {
            Self::Gamepad(d) => d.tick_motion(dt_micros),
            Self::KeyboardMouse(d) => d.tick_motion(dt_micros),
            Self::SonyRemote(d) => d.tick_motion(dt_micros)
        }
    }

    fn on_client_disconnect(&mut self) {
        match self {
            Self::Gamepad(d) => d.on_client_disconnect(),
            Self::KeyboardMouse(d) => d.on_client_disconnect(),
            Self::SonyRemote(d) => d.on_client_disconnect(),
        }
    }
}