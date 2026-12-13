#!/bin/bash

# 1. Define directories first
XDG_DATA_HOME=${XDG_DATA_HOME:-$HOME/.local/share}
GAMEDIR="/roms2/ports/controller"
CONFDIR="$GAMEDIR/conf/"
BINARY=controller

# 2. Ensure log directory exists and start logging IMMEDIATELY
mkdir -p "$GAMEDIR"
exec > >(tee "$GAMEDIR/log.txt") 2>&1

# 3. Find the PortMaster control folder
if [ -d "/opt/system/Tools/PortMaster/" ]; then
  controlfolder="/opt/system/Tools/PortMaster"
elif [ -d "/opt/tools/PortMaster/" ]; then
  controlfolder="/opt/tools/PortMaster"
elif [ -d "$XDG_DATA_HOME/PortMaster/" ]; then
  controlfolder="$XDG_DATA_HOME/PortMaster"
else
  controlfolder="/roms/ports/PortMaster"
fi

# 4. Safely source files (now errors will be logged if they fail)
[ -f "$controlfolder/control.txt" ] && source "$controlfolder/control.txt"
[ -f "$controlfolder/device_info.txt" ] && source "$controlfolder/device_info.txt"
[ -f "${controlfolder}/mod_${CFW_NAME}.txt" ] && source "${controlfolder}/mod_${CFW_NAME}.txt"

# 5. Save the current CPU governor so we can restore it later
OLD_GOV=$(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null || echo "")

restore_governor() {
    if [ -n "$OLD_GOV" ]; then
        for f in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
            echo "$OLD_GOV" > "$f" 2>/dev/null || true
        done
        echo "[controller] Restored governor to $OLD_GOV"
    fi
}

# Ensure the governor is restored even if the script is interrupted
trap restore_governor EXIT INT TERM

# 6. Set performance governor on all cores
for f in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    echo performance > "$f" 2>/dev/null || true
done
echo "[controller] Governor set to performance (was: $OLD_GOV)"

# 7. Execute game
get_controls
cd "$GAMEDIR"

$ESUDO chmod +x "$BINARY"
SEND_RATE_HZ=80 ./$BINARY
