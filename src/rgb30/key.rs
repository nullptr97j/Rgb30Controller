use evdev::KeyCode;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Key {
    B = 0,
    A = 1,
    Y = 2,
    X = 3,

    L1 = 4,
    R1 = 5,
    L2 = 6,
    R2 = 7,
    Select = 8,
    Start = 9,

    Up    = 10,
    Down  = 11,
    Left  = 12,
    Right = 13,

    L3    = 14,
    R3    = 15,
}

pub const KEY_COUNT: usize = 16;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum JoypadTrigger {
    Left,
    Right
}

impl Key {
    #[inline]
    pub fn from_u4(c: usize) -> Key {
        unsafe {
            core::mem::transmute((c & 0xF) as u8 )
        }
    }

    pub fn from_str(uppercase_name: &str) -> Option<Self> {
        match uppercase_name {
            "B" => Some(Self::B),
            "A" => Some(Self::A),
            "Y" => Some(Self::Y),
            "X" => Some(Self::X),

            "L1" => Some(Self::L1),
            "R1" => Some(Self::R1),
            "L2" => Some(Self::L2),
            "R2" => Some(Self::R2),

            "SELECT" => Some(Self::Select),
            "START"  => Some(Self::Start),

            "UP"    => Some(Self::Up),
            "DOWN"  => Some(Self::Down),
            "LEFT"  => Some(Self::Left),
            "RIGHT" => Some(Self::Right),

            "L3" => Some(Self::L3),
            "R3" => Some(Self::R3),

            _ => None
        }
    }

    pub fn to_keycode(self: Self) -> Option<KeyCode> {
        match self {
            Self::B => Some(KeyCode::BTN_SOUTH),
            Self::A => Some(KeyCode::BTN_EAST),
            Self::X => Some(KeyCode::BTN_NORTH),
            Self::Y => Some(KeyCode::BTN_WEST),
            Self::L1 => Some(KeyCode::BTN_TL),
            Self::R1 => Some(KeyCode::BTN_TR),
            Self::L2 => Some(KeyCode::BTN_TL2),
            Self::R2 => Some(KeyCode::BTN_TR2),
            Self::L3 => Some(KeyCode::BTN_THUMBL),
            Self::R3 => Some(KeyCode::BTN_THUMBR),
            Self::Select => Some(KeyCode::BTN_SELECT),
            Self::Start => Some(KeyCode::BTN_START),
            Self::Up => Some(KeyCode::BTN_DPAD_UP),
            Self::Down => Some(KeyCode::BTN_DPAD_DOWN),
            Self::Left => Some(KeyCode::BTN_DPAD_LEFT),
            Self::Right => Some(KeyCode::BTN_DPAD_RIGHT),
        }
    }

    pub fn from_keycode(code: KeyCode) -> Option<Key> {
        match code {
            KeyCode::BTN_SOUTH  => Some(Key::B),
            KeyCode::BTN_EAST   => Some(Key::A),
            KeyCode::BTN_NORTH  => Some(Key::X),
            KeyCode::BTN_WEST   => Some(Key::Y),

            KeyCode::BTN_TL  => Some(Key::L1),
            KeyCode::BTN_TR  => Some(Key::R1),
            KeyCode::BTN_TL2 => Some(Key::L2),
            KeyCode::BTN_TR2 => Some(Key::R2),
            KeyCode::BTN_THUMBL => Some(Key::L3),
            KeyCode::BTN_THUMBR => Some(Key::R3),

            KeyCode::BTN_SELECT => Some(Key::Select),
            KeyCode::BTN_START  => Some(Key::Start),

            KeyCode::BTN_DPAD_UP    => Some(Key::Up),
            KeyCode::BTN_DPAD_DOWN  => Some(Key::Down),
            KeyCode::BTN_DPAD_LEFT  => Some(Key::Left),
            KeyCode::BTN_DPAD_RIGHT => Some(Key::Right),
            _ => None
        }
    }
}
