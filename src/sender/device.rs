use std::path::PathBuf;

use anyhow::Context;

pub fn find_gamepad_device() -> anyhow::Result<PathBuf> {
    let entries = std::fs::read_dir("/dev/input").context("Failed to read /dev/input directory")?;

    for entry in entries {
        let entry = entry?;
        let path = entry.path();

        if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
            if file_name.starts_with("event") {
                if let Ok(device) = evdev::Device::open(&path) {
                    if let Some(name) = device.name() {
                        let name_lower = name.to_lowercase();
                        if name_lower.contains("joystick")
                            || name_lower.contains("joypad")
                            || name_lower.contains("gamepad")
                            || name_lower.contains("adc-jack")
                        {
                            eprintln!(
                                "🎯 Dynamically found gamepad: {} ({})",
                                name,
                                path.display()
                            );
                            return Ok(path);
                        }
                    }
                }
            }
        }
    }

    Err(anyhow::anyhow!(
        "No matching gamepad device found in /dev/input/"
    ))
}