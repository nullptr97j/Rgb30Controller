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

#[repr(C)]
#[derive(Default, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ControllerReport {
    pub seq: u8,
    pub buttons: KeySet,
    pub axis: [i8;AXIS_COUNT]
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