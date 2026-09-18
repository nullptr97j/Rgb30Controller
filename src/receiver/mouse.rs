use anyhow::Context;
use evdev::{
    AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode,
    uinput::VirtualDevice,
};

/// Standard Linux mouse button codes.
pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;

pub struct MouseDevice {
    device: VirtualDevice,
    events: Vec<InputEvent>,
}

impl MouseDevice {
    /// Build a mouse device. The provided buttons are declared with uinput;
    /// the X/Y motion axes and both wheel axes are always declared since the
    /// cost of declaring an unused axis is zero.
    pub fn build(buttons: impl IntoIterator<Item = u16>) -> anyhow::Result<Self> {
        let mut btn_set = AttributeSet::<KeyCode>::new();
        for b in buttons {
            btn_set.insert(KeyCode::new(b));
        }

        let rel_axes: AttributeSet<RelativeAxisCode> = [
            RelativeAxisCode::REL_X,
            RelativeAxisCode::REL_Y,
            RelativeAxisCode::REL_WHEEL,
            RelativeAxisCode::REL_HWHEEL,
        ]
        .into_iter()
        .collect();

        let device = VirtualDevice::builder()
            .with_context(|| "Error creating virtual mouse device")?
            .name("RGB30 Virtual Mouse")
            .with_keys(&btn_set)
            .with_context(|| "Error adding buttons to virtual mouse")?
            .with_relative_axes(&rel_axes)
            .with_context(|| "Error adding relative axes to virtual mouse")?
            .build()
            .with_context(|| "Error building virtual mouse device")?;

        Ok(Self {
            device,
            events: Vec::with_capacity(16),
        })
    }

    pub fn queue_button(&mut self, code: u16, pressed: bool) {
        self.events.push(InputEvent::new(
            EventType::KEY.0,
            code,
            pressed as i32,
        ));
    }

    pub fn queue_motion(&mut self, dx: i32, dy: i32) {
        if dx != 0 {
            self.events.push(InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_X.0,
                dx,
            ));
        }
        if dy != 0 {
            self.events.push(InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_Y.0,
                dy,
            ));
        }
    }

    /// Queue a vertical wheel click. `+1` scrolls up, `-1` scrolls down.
    pub fn queue_wheel(&mut self, clicks: i32) {
        if clicks != 0 {
            self.events.push(InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_WHEEL.0,
                clicks,
            ));
        }
    }

    /// Queue a horizontal wheel click. `+1` scrolls right, `-1` scrolls left.
    pub fn queue_hwheel(&mut self, clicks: i32) {
        if clicks != 0 {
            self.events.push(InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_HWHEEL.0,
                clicks,
            ));
        }
    }

    pub fn has_queued_events(&self) -> bool {
        !self.events.is_empty()
    }

    pub fn flush(&mut self) -> anyhow::Result<()> {
        if !self.events.is_empty() {
            self.device.emit(&self.events)?;
            self.events.clear();
        }
        Ok(())
    }
}