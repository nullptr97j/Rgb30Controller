# RGB30 controller

***Turn your Powkiddy RGB30 handheld into a wireless PC controller.***

[![Demo Video](https://img.youtube.com/vi/0FFkKP6MmiA/0.jpg)](https://www.youtube.com/watch?v=0FFkKP6MmiA)

### What it Does
This Rust project turns a Linux-based handheld (currently only the RGB30 is supported using the Rocknix OS, other devices may be supported but I have no way to test them) into a wireless controller for PC gaming. The handheld runs a client and sends button presses and analog stick movements over an UDP server to your local PC, which then emulates either:

- A **Nintendo Switch Pro Controller**
- A **virtual keyboard** (mapping any button to any key using config files)

When I bought the RGB30 I was pretty dissapointed when I saw there was no officially supported way to turn it onto a PC controller, so I made one! Now my little cousins and I can play CO-OP games in my PC!

### How It works:
- **Sender** (runs in handheld): Reads '/dev/input/event2', captures button/axis events, and sends UDP packets at a fix interval (by default 80Hz).
- **Receiver** (runs on PC): Creates a virtual input device, either a controller or keyboard, maps input based on a config file.

## Features
- **Hot-pluggable**: Automatically connects when handheld is on network.
- **Packet loss detection**: Auto-reconnects and handles dropped packets.
- **Two modes**: Virtual Nintendo Switch controller or custom keyboard mapping
- **80Hz update rate**: With <1ms processing overhead, being modifiable.
- **Configurable key mappings**: Use the provided configs or make your own.

## Prerequisites
### For ARM64 Cross-Compilation (RGB30 / Powkiddy)
To build the sender for the handheld, you'll need:
**1. Add the ARM64 target to Rust:**
```bash
rustup target add aarch64-unknown-linux-gnu
```

**2. Install the ARM64 C toolchain:**
On Ubuntu/Debian:
```bash
sudo apt-get install gcc-aarch64-linux-gnu
```

**3. Deployment tools over Wi-Fi:**
On Ubuntu/Debian:
```bash
sudo apt-get install rsync openssh-client
```

## How to use
- **For the Handheld**:
  1. Make sure you're using Rocknix and have Portmaster installed in your RGB30. Portmaster will be used to run the SDL2 application which you can access on the Emulation station menu.
 
  2. Place both 'libasound.so' and 'libSDL2.so' to the libs/ folder. This will allow cross compilation, make sure you to get the libs from your handheld if possible for full compatibility.

  3. Set the Handheld's IP address
  ```bash
  export 
HANDHELD_IP="YOUR_ADDRESS"
  ```
  
  4. Set the PC's IP address
  (The port is hardcoded to 4040 in the sender)
  ```bash
  export PC_ADDR="YOUR_ADDRESS:4040"
  ```

  5. Build and ship the sender binary to the handheld:
  (Make sure both devices share the same WiFi connection and the handheld is turned on). You might need to input a password, if you don't know what the password is visit: https://rocknix.org/faqs/#how-do-i-log-in-over-ssh-or-samba
  ```bash
  sudo chmod +x ./ship.sh && ./ship.sh
  ```
  
  6. Go to the Handheld's emulation station menu, find "Portmaster" and you should see the 'Controller port' there. Press A to launch it.

- **For the linux PC**:
  1. Make sure all the dependencies from **Prerequisites** are installed.
  
  2. Once they're all installed, you should be able to just run the receiver:
  ```bash
  sudo chmod +x ./run.sh && ./run.sh 
  ```

  3. If it builds and runs correctly, and you followed the above steps on the handheld. You should be able to see the connection working!

## Troubleshooting

**Connection not working**
- Verify both devices are on the same WiFi network
- Check the IP address with `ip addr` on both devices
- Ensure no firewall is blocking UDP port 4040

**Build fails with linker errors**
- Make sure `gcc-aarch64-linux-gnu` is installed
- Verify `.cargo/config.toml` exists with the linker configuration

**Sender crashes**
- Check on the handheld's /roms/ports/controller/log.txt for details.

## Acknowledgments

- Built with [Rust](https://www.rust-lang.org/) and [SDL2](https://www.libsdl.org/)
- Thanks to the [Rocknix](https://rocknix.org/) community for making the RGB30 such a hackable device
- Special thanks to my cousins for playtesting (and demanding co-op games!)