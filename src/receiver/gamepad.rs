use evdev::{AbsoluteAxisCode, AttributeSet, EventType, InputEvent, KeyCode, PropType, UinputAbsSetup, uinput::VirtualDevice};
//use inputtino::{DeviceDefinition, JoypadStickPosition, SwitchJoypad};

use crate::rgb30;

use super::InputVirtualDevice;

pub struct GamepadDevice {
    //joypad: SwitchJoypad,
    device: VirtualDevice,
    events: Vec<InputEvent>
}

impl InputVirtualDevice for GamepadDevice {
    type Builder = ();

    /*fn build(_: Self::Builder) -> anyhow::Result<Self> {
        let device = DeviceDefinition::new(
            "RGB30 Wireless Controller",
            // https://github.com/torvalds/linux/blob/master/drivers/hid/hid-ids.h
            0x057e,
            0x2009,
            0x8111,
            "00:11:22:33:44",
            "00:11:22:33:44",
        );

        let joypad = SwitchJoypad::new(&device)
            .with_context(|| "Error creating wireless device")?;
    
        Ok(Self {
            joypad,
        })
    }*/

    fn build(_: Self::Builder) -> anyhow::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();
    
        // Add all gamepad buttons
        keys.insert(KeyCode::BTN_SOUTH);
        keys.insert(KeyCode::BTN_EAST);
        keys.insert(KeyCode::BTN_NORTH);
        keys.insert(KeyCode::BTN_WEST);
        keys.insert(KeyCode::BTN_TL);
        keys.insert(KeyCode::BTN_TR);
        keys.insert(KeyCode::BTN_TL2);
        keys.insert(KeyCode::BTN_TR2);
        keys.insert(KeyCode::BTN_SELECT);
        keys.insert(KeyCode::BTN_START);
        keys.insert(KeyCode::BTN_THUMBL);
        keys.insert(KeyCode::BTN_THUMBR);
        keys.insert(KeyCode::BTN_DPAD_UP);
        keys.insert(KeyCode::BTN_DPAD_DOWN);
        keys.insert(KeyCode::BTN_DPAD_LEFT);
        keys.insert(KeyCode::BTN_DPAD_RIGHT);
    
        // Create abs info for axes
        let abs_info = rgb30::build_abs_info();

        let device = VirtualDevice::builder()?
            .name("RGB30 Wireless Controller")
            .with_keys(&keys)?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_X, abs_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Y, abs_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RX, abs_info))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RY, abs_info))?
            .build()?;
    
        Ok(Self {
            device,
            events: Vec::new()
        })
    }
    
    fn sync_keys(
        &mut self,
        old_keys: rgb30::KeySet,
        new_keys: rgb30::KeySet
    ) -> anyhow::Result<()> {
        let diff = old_keys.diff(new_keys);

        for key_idx in diff.iter_set() {
            let key = rgb30::Key::from_u4(key_idx);

            if let Some(keycode) = key.to_keycode() {
                let pressed = unsafe {
                    new_keys.get_unchecked(key_idx)
                };
                let event = InputEvent::new(
                    EventType::KEY.0,
                    keycode.0,
                    pressed as i32
                );
                self.events.push(event);
            }
        }

        self.device.emit(&self.events)?;
        self.events.clear();

        /*let mut triggers: [i16;2] = [0,0];
        let mut joypad_keyset: i32 = 0;

        for key_idx in new_keys.iter_set() {
            let key = rgb30::Key::from_u4(key_idx);

            match key.to_joypad_input() {
                rgb30::JoypadInput::Button(btn) => {
                    joypad_keyset |= btn as i32;
                },
                rgb30::JoypadInput::Trigger(trigger) => {
                    triggers[trigger as usize] = 1;
                }
            }
        }

        println!("{}", joypad_keyset);
        self.joypad.set_pressed(joypad_keyset);

        if triggers[0] != 0 || triggers[1] != 0 {
            self.joypad.set_triggers(
                triggers[0],
                triggers[1]
            );
        }*/
        Ok(())
    }

    fn sync_analog(
        &mut self,
        idx: u8,
        scaled_axis: rgb30::ScaledAnalog
    ) -> anyhow::Result<()> {
        let (left_event, right_event): (AbsoluteAxisCode, AbsoluteAxisCode) = match idx {
            0 => (
                AbsoluteAxisCode::ABS_X,
                AbsoluteAxisCode::ABS_Y,
            ),
            1 => (
                AbsoluteAxisCode::ABS_RX,
                AbsoluteAxisCode::ABS_RY,
            ),
            _ => return Ok(())
        };

        self.device.emit(&[
            InputEvent::new(
                EventType::ABSOLUTE.0,
                left_event.0,
                scaled_axis[0] as i32
            ),

            InputEvent::new(
                EventType::ABSOLUTE.0,
                right_event.0,
                scaled_axis[1] as i32
            )
        ])?;

        /*self.joypad.set_stick(
            pos,
            scaled_axis[0],
            scaled_axis[1]
        );*/
        Ok(())
    }
}