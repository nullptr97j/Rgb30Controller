mod key;
mod analog;

pub use key::*;
pub use analog::*;

use evdev::AbsInfo;

#[derive(Clone, Copy, Default)]
#[repr(u8)]
pub enum KeyState {
    #[default]
    Released,
    Pressed,
}

use crate::bitset::PackedBitset as Bitset;

pub const JOY_RANGE: i16 = 1800;
pub const KEY_COUNT: usize = 16;
pub const AXIS_COUNT: usize = 4;

pub type KeySet = Bitset<u16>;
pub type ScaledAnalog = [i16;2];

pub const DPAD_MASK: KeySet = {
    let mut mask = 0u16;
    mask |= 1 << Key::Up as u16;
    mask |= 1 << Key::Down as u16;
    mask |= 1 << Key::Left as u16;
    mask |= 1 << Key::Right as u16;
    KeySet::from_bytes(mask.to_le_bytes())
};

#[repr(C)]
#[derive(Default, Clone, Copy, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ControllerReport {
    pub seq: u16,
    pub buttons: KeySet,
    pub axis: [i8; AXIS_COUNT]
}

pub fn build_abs_info() -> AbsInfo {
    AbsInfo::new(
        0,        // value - initial position (center)
        -JOY_RANGE as i32,    // minimum - matches RGB30 range
        JOY_RANGE as i32,     // maximum - matches RGB30 range
        8,        // fuzz - small noise filtering
        256,      // flat - dead zone (±256 around center)
        0         // resolution - not needed for joystick
    )
}