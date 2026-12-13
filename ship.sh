#!/usr/bin/env bash
set -euo pipefail

: "${PC_ADDR:?Set PC_ADDR, e.g. 192.168.1.10:4040}"
: "${HANDHELD_IP:?Set HANDHELD_IP}"
: "${CONTROLLER_SECRET:?Set CONTROLLER_SECRET (16+ chars, same value on the PC)}"
PORTS_FOLDER="${PORTS_FOLDER:-/roms2/ports}"
TARGET=aarch64-unknown-linux-gnu
REMOTE="ark@${HANDHELD_IP}"

export RUSTFLAGS="-C target-cpu=cortex-a55 -C link-arg=-Wl,--gc-sections -C link-arg=-Wl,--as-needed"
cargo build --release --no-default-features --features=sender --target="$TARGET"

ssh "$REMOTE" "mkdir -p '${PORTS_FOLDER}/controller'"
rsync -a --progress --partial --inplace --no-whole-file --no-compress \
  --no-perms --no-owner --no-group \
  "target/${TARGET}/release/controller" "${REMOTE}:${PORTS_FOLDER}/controller/controller"
scp -C portmaster/Controller.sh "${REMOTE}:${PORTS_FOLDER}/"