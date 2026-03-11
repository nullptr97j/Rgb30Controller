#/bin/bash
RSYNC_FLAGS="--progress --partial --inplace --no-whole-file --no-compress --no-perms --no-owner --no-group"
IS_SENDER=1 cargo build --release --no-default-features --features=sender --target=aarch64-unknown-linux-gnu

if [ $? -eq 0 ]; then
    rsync -avz $RSYNC_FLAGS ./target/aarch64-unknown-linux-gnu/release/controller root@$HANDHELD_IP:/roms/ports/controller
    #scp -C ./portmaster/Controller.sh root@$HANDHELD_IP:/roms/ports
fi