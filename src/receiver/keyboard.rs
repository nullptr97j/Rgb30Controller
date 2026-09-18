use anyhow::Context;
use evdev::{
    AttributeSet, EventType, InputEvent, KeyCode, uinput::VirtualDevice,
};

pub struct KeyboardDevice {
    device: VirtualDevice,
    events: Vec<InputEvent>,
}

impl KeyboardDevice {
    /// Build a keyboard device that declares the given keys.
    /// Only non-KEY_RESERVED keys are registered with uinput.
    pub fn build(keys: impl IntoIterator<Item = KeyCode>) -> anyhow::Result<Self> {
        let mut key_set = AttributeSet::<KeyCode>::new();
        for k in keys {
            if k != KeyCode::KEY_RESERVED {
                key_set.insert(k);
            }
        }

        let device = VirtualDevice::builder()
            .with_context(|| "Error creating virtual keyboard device")?
            .name("RGB30 Virtual Keyboard")
            .with_keys(&key_set)
            .with_context(|| "Error adding keys to virtual keyboard device")?
            .build()
            .with_context(|| "Error building virtual keyboard device")?;

        Ok(Self {
            device,
            events: Vec::with_capacity(16),
        })
    }

    pub fn queue_key(&mut self, code: KeyCode, pressed: bool) {
        if code == KeyCode::KEY_RESERVED {
            return;
        }
        self.events.push(InputEvent::new(
            EventType::KEY.0,
            code.0,
            pressed as i32,
        ));
    }

    pub fn flush(&mut self) -> anyhow::Result<()> {
        if !self.events.is_empty() {
            self.device.emit(&self.events)?;
            self.events.clear();
        }
        Ok(())
    }
}