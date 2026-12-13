# RGB30 controller

***Turn your Powkiddy RGB30 handheld into a wireless PC controller.***

[![Demo Video](https://img.youtube.com/vi/0FFkKP6MmiA/0.jpg)](https://www.youtube.com/watch?v=0FFkKP6MmiA)

### What it Does
This Rust project turns a Linux-based handheld (currently only the RGB30 is supported using the Rocknix OS, other devices may be supported but I have no way to test them) into a wireless controller for PC gaming. The handheld runs a client and sends button presses and analog stick movements over an UDP server to your local PC, which then emulates either:

- An **Nintendo Switch Pro Controller**
- A **virtual keyboard and mouse** (mapping any button to any key using config files)
- A **Sony Remote** (made for controlling the Sony Trinitron I own with my handheld using an arduino, configurable too)

### Getting started
Once you have Rust installed in a Linux machine, you can do:
```
./run.sh
```
to run the receiver on the PC you want to play in.

Then, to ship to your RGB30 handheld, you must do:

```
PC_ADDR="YOUR_PC_ADDR:4040" HANDHELD_IP="YOUR_HANDHELD_IP" ./ship.sh
```

(ps. if you get any errors, you might need to install the aarch64-unknown-linux-gnu architecture.)

And it will ship it to your ports folder so you can run it via Emulation Station.
Worth noting you migth need to change the PORTS_FOLDER envvar to point to your ports folder

Once done, you should be met with a small square status in your menu. This is good, and if your PC is running the receiver, it means it should be connected, of course considering they use the same connection.

You can now enjoy and play games with it as if it's a controller!

### Going further
By pressing "Select+Start" at the same time, you'll be sent to the menu in your handheld where you can select a configuration. You can select any of the config files you placed in the ./confs/ folder back in your PC. That allows you to switch from different configurations if you do not want the default gamepad emulation.

There are example configuration files inside this repo's ./confs/ directory. Take a look and learn what it does.

Pressing "Select+Start" once more allows you to exit back to your handheld's front-end.
