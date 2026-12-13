#![allow(unsafe_op_in_unsafe_fn, dead_code)]

const HEARTBEAT_MS: u64 = 100;
const MAX_HEARTBEAR_FAILURES: i32 = 128;

mod rgb30;
mod bitset;
mod protocol;
mod auth;

#[cfg(all(feature = "sender", feature = "receiver"))]
compile_error!("Can't be both 'sender' and 'receiver'.");

#[cfg(feature = "sender")]
#[path = "sender/mod.rs"]
mod back;
#[cfg(feature = "receiver")]
#[path = "receiver/mod.rs"]
mod back;

#[cfg(feature = "receiver")]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    back::run().await
}

#[cfg(feature = "sender")]
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    back::run().await
}