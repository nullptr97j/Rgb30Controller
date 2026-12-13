#!/usr/bin/env bash
exec cargo run --release --no-default-features --features=receiver -- "$@"