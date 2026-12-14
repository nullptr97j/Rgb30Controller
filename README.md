# RGB30 Controller

***Turn your Powkiddy RGB30 handheld into a wireless PC controller.***

[![Demo Video](https://img.youtube.com/vi/0FFkKP6MmiA/0.jpg)](https://www.youtube.com/watch?v=0FFkKP6MmiA)

### What it Does

This Rust project turns a Linux-based handheld (currently only the RGB30 is supported using the Rocknix OS, other devices may be supported but I have no way to test them) into a wireless controller for PC gaming. The handheld runs a client and sends button presses and analog stick movements over an UDP server to your local PC, which then emulates either:

- A **Nintendo Switch Pro Controller**
- An **Xbox Controller**
- A **virtual keyboard and mouse** (mapping any button to any key using config files)
- A **Sony Remote** (made for controlling the Sony Trinitron I own with my handheld using an Arduino, configurable too)

The connection is **authenticated** using a shared secret (`CONTROLLER_SECRET`) with BLAKE3-based message authentication, and includes a TCP control channel (port 4041) for on-device menu navigation.

### Getting Started

Once you have Rust installed on a Linux machine, run the receiver on the PC you want to play on:

```
./run.sh
```

Then, to ship the sender to your RGB30 handheld:

```
PC_ADDR="YOUR_PC_ADDR:4040" \
HANDHELD_IP="YOUR_HANDHELD_IP" \
CONTROLLER_SECRET="your-secret-16-chars-min" \
./ship.sh
```

(If you get errors, you may need to install the `aarch64-unknown-linux-gnu` target: `rustup target add aarch64-unknown-linux-gnu`)

The script builds the sender for ARM64, copies the binary to your handheld's ports folder (`/roms2/ports` by default, override with `PORTS_FOLDER`), and installs the PortMaster launch script.

Once done, you'll see a small status square in your handheld's menu. If the PC receiver is running, it should connect automatically.

Press **Select + Start** on the handheld to open the on-device menu and switch configurations. Press **Select + Start** again to exit back to the frontend.

### Configuration

Configuration files live in `./confs/` on the PC. The sender reads them at startup and presents them in the on-device menu.

**Format:** `BUTTON = ACTION` (one per line, `#` for comments)

**Button names:** `A`, `B`, `X`, `Y`, `L1`, `L2`, `L3`, `R1`, `R2`, `R3`, `START`, `SELECT`, `UP`, `DOWN`, `LEFT`, `RIGHT`, `LEFT_ANALOG_UP`, `LEFT_ANALOG_DOWN`, `LEFT_ANALOG_LEFT`, `LEFT_ANALOG_RIGHT`, `RIGHT_ANALOG_UP`, `RIGHT_ANALOG_DOWN`, `RIGHT_ANALOG_LEFT`, `RIGHT_ANALOG_RIGHT`

**Actions:**
- **Gamepad mode (default):** `DPAD_UP`, `DPAD_DOWN`, `DPAD_LEFT`, `DPAD_RIGHT`, `BUTTON_SOUTH`, `BUTTON_EAST`, `BUTTON_WEST`, `BUTTON_NORTH`, `LEFT_SHOULDER`, `RIGHT_SHOULDER`, `LEFT_TRIGGER`, `RIGHT_TRIGGER`, `LEFT_THUMB`, `RIGHT_THUMB`, `START`, `SELECT`, `HOME`, `CAPTURE`, `L_STICK_*` / `R_STICK_*` for analog
- **Keyboard/Mouse:** `KEY_<name>` (e.g., `KEY_W`, `KEY_SPACE`, `KEY_LEFTSHIFT`), `MOUSE_X`, `MOUSE_Y`, `MOUSE_LEFT`, `MOUSE_RIGHT`, `MOUSE_SCROLL_UP`, `MOUSE_SCROLL_DOWN`
- **Sony CRT Remote (`#CRT_REMOTE` header):** `PREV`, `NEXT`, `DECREASE`, `INCREASE`, `CENTER`, `DISPLAY`, `MENU`, `MODULE`, `VOLUME_UP`, `VOLUME_DOWN`, `ENTER`, `POWER`, `UP`, `DOWN`, `LEFT`, `RIGHT`
- **Xbox mode:** Similar to gamepad with Xbox button names

See `./confs/` for examples:

- `alex.conf` — keyboard/mouse for a specific game
- `undertale.conf` — keyboard mapping for Undertale
- `sony.conf` — Sony Trinitron remote control via Arduino
- `raldi.conf` — another game-specific config

### Architecture

- **Sender (handheld):** `cargo build --features=sender` — reads inputs from `/dev/input/*`, renders a tiny status overlay on the framebuffer (`/dev/fb0`), sends UDP packets to `PC_ADDR:4040`, and maintains a TCP control channel on port 4041 for menu interaction.
- **Receiver (PC):** `cargo run --features=receiver` — creates virtual input devices via `uinput` (Linux), receives authenticated UDP packets, and emits corresponding events.

Authentication uses BLAKE3 keyed hashing with a shared secret (min 16 chars) derived via `blake3::derive_key("rgb30-controller v1", secret)`. Each UDP packet carries an 8-byte authentication tag.

Note: This provides authentication, not encryption. For hostile networks, tunnel this over WireGuard or Tailscale.)

### Requirements

**PC (Receiver):**
- Linux with `uinput` kernel module (`sudo modprobe uinput`)
- User in `input` group or run with `sudo` (for virtual device creation)

**Handheld (Sender):**
- Rocknix OS on RGB30 (or compatible Linux handheld)
- Framebuffer access (`/dev/fb0`)
- Input device access (`/dev/input/event*`)
- Network connectivity to PC

### License

MIT License — see `LICENSE` file.