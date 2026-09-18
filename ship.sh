#/bin/bash
RSYNC_FLAGS="--progress --partial --inplace --no-whole-file --no-compress --no-perms --no-owner --no-group"
export RUSTFLAGS="-C target-cpu=cortex-a55 -C link-arg=-Wl,--gc-sections -C link-arg=-Wl,--as-needed"
IS_SENDER=1 cargo build --release --no-default-features --features=sender --target=aarch64-unknown-linux-gnu

if [ $? -eq 0 ]; then
    rsync -avz $RSYNC_FLAGS ./target/aarch64-unknown-linux-gnu/release/controller ark@$HANDHELD_IP:/roms2/ports/controller
    scp -C ./portmaster/Controller.sh ark@$HANDHELD_IP:/roms2/ports
fi