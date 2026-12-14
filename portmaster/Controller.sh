#!/bin/bash
XDG_DATA_HOME=${XDG_DATA_HOME:-$HOME/.local/share}

# Find the PortMaster control folder
if [ -d "/opt/system/Tools/PortMaster/" ]; then
  controlfolder="/opt/system/Tools/PortMaster"
elif [ -d "/opt/tools/PortMaster/" ]; then
  controlfolder="/opt/tools/PortMaster"
elif [ -d "$XDG_DATA_HOME/PortMaster/" ]; then
  controlfolder="$XDG_DATA_HOME/PortMaster"
else
  controlfolder="/roms/ports/PortMaster"
fi

[ -f "$controlfolder/control.txt" ] && source "$controlfolder/control.txt"
[ -f "$controlfolder/device_info.txt" ] && source "$controlfolder/device_info.txt"
[ -f "${controlfolder}/mod_${CFW_NAME}.txt" ] && source "${controlfolder}/mod_${CFW_NAME}.txt"

GAMEDIR="/$directory/ports/controller"
BINARY=controller

mkdir -p "$GAMEDIR"
exec > >(tee "$GAMEDIR/log.txt") 2>&1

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

# Set performance governor on all cores
for f in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do
    echo performance > "$f" 2>/dev/null || true
done
echo "[controller] Governor set to performance (was: $OLD_GOV)"

# Execute program
get_controls
cd "$GAMEDIR"

$ESUDO chmod +x "$BINARY"
./$BINARY
