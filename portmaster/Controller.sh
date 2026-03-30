#/bin/bash

XDG_DATA_HOME=${XDG_DATA_HOME:-$HOME/.local/share}
GAMEDIR="/roms/ports/controller"
CONFDIR="$GAMEDIR/conf/"

> "$GAMEDIR/log.txt" && exec > >(tee "$GAMEDIR/log.txt") 2>&1

cd $GAMEDIR
BINARY=$GAMEDIR/controller
$ESUDO chmod +x $BINARY

# Replace with your address
./controller