use std::time::Duration;

use anyhow::Context;
use compact_str::CompactString;

pub struct SenderConfig {
    pub server_addr: CompactString,
    pub send_rate_hz: u64,
    pub reconnect_interval: Duration,
    pub stats_print_interval: Duration,
    pub secret: String,
}

impl SenderConfig {
    pub fn new() -> anyhow::Result<Self> {
        let send_rate_hz = std::env::var("SEND_RATE_HZ")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(65);
        let send_rate_hz = send_rate_hz.clamp(30, 200);

        let secret = std::env::var("CONTROLLER_SECRET")
            .ok()
            .or_else(|| option_env!("CONTROLLER_SECRET").map(String::from))
            .context("CONTROLLER_SECRET not found at compile time or runtime")?;

        Ok(Self {
            server_addr: {
                let pc_addr =
                    std::env::var("PC_ADDR").map(|addr| CompactString::from_string_buffer(addr));
                match pc_addr {
                    Ok(pc_addr) => pc_addr,
                    Err(err) => {
                        let pc_addr = option_env!("PC_ADDR");
                        if let Some(pc_addr) = pc_addr {
                            CompactString::const_new(pc_addr)
                        } else {
                            return Err(err).with_context(|| {
                                "Unable to find PC_ADDR envvar at either compile time and runtime."
                            });
                        }
                    }
                }
            },
            send_rate_hz,
            reconnect_interval: Duration::from_secs(2),
            stats_print_interval: Duration::from_secs(5),
            secret,
        })
    }
}