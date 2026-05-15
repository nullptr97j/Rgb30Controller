#![allow(unsafe_op_in_unsafe_fn, dead_code)]

mod rgb30;

mod bitset;

#[cfg(all(feature = "sender", feature = "receiver"))]
compile_error!("Can't be both 'sender' and 'receiver'.");

#[cfg(feature = "sender")]
#[path = "sender.rs"]
mod back;
#[cfg(feature = "receiver")]
#[path = "receiver/mod.rs"]
mod back;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    back::run().await
}
