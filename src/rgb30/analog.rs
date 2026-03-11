use evdev::AbsoluteAxisCode;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Analog {
    LeftAnalogUp,
    LeftAnalogDown,
    LeftAnalogLeft,
    LeftAnalogRight,

    RightAnalogUp,
    RightAnalogDown,
    RightAnalogLeft,
    RightAnalogRight,
}

pub const ANALOG_COUNT: usize = 8;

impl Analog {
    pub fn from_axis(axis: Axis, positive: bool) -> Analog {
        match axis {
            Axis::LX => if positive { Self::LeftAnalogRight } else { Self::LeftAnalogLeft },
            Axis::LY => if positive { Self::LeftAnalogUp } else { Self::LeftAnalogDown },

            Axis::RX => if positive { Self::RightAnalogRight } else { Self::RightAnalogLeft },
            Axis::RY => if positive { Self::RightAnalogUp } else { Self::RightAnalogDown },
            _ => unreachable!()
        }
    }

    pub fn from_str(uppercase_name: &str) -> Option<Self> {
        match uppercase_name {
            "LEFT_ANALOG_UP"    => Some(Self::LeftAnalogUp),
            "LEFT_ANALOG_DOWN"  => Some(Self::LeftAnalogDown),
            "LEFT_ANALOG_LEFT"  => Some(Self::LeftAnalogLeft),
            "LEFT_ANALOG_RIGHT" => Some(Self::LeftAnalogRight),

            "RIGHT_ANALOG_UP"    => Some(Self::RightAnalogUp),
            "RIGHT_ANALOG_DOWN"  => Some(Self::RightAnalogDown),
            "RIGHT_ANALOG_LEFT"  => Some(Self::RightAnalogLeft),
            "RIGHT_ANALOG_RIGHT" => Some(Self::RightAnalogRight),
            _ => None
        }
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Axis {
    LX,
    LY,

    RX,
    RY
}

impl Axis {
    pub fn to_axis_code(self: Self) -> Option<AbsoluteAxisCode> {
        match self {
            Self::LX => Some(AbsoluteAxisCode::ABS_X),
            Self::LY => Some(AbsoluteAxisCode::ABS_Y),
            Self::RX => Some(AbsoluteAxisCode::ABS_RX),
            Self::RY => Some(AbsoluteAxisCode::ABS_RY),
        }
    }

    pub fn from_axis_code(code: AbsoluteAxisCode) -> Option<Axis> {
        match code {
            AbsoluteAxisCode::ABS_X  => Some(Axis::LX),
            AbsoluteAxisCode::ABS_Y  => Some(Axis::LY),
            AbsoluteAxisCode::ABS_RX => Some(Axis::RX),
            AbsoluteAxisCode::ABS_RY => Some(Axis::RY),
            _ => None
        }
    }
}