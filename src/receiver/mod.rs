use std::{
    net::SocketAddr,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::Context;
use tokio::{net::UdpSocket, time::MissedTickBehavior};

use crate::{
    back::{
        gamepad::GamepadDevice,
        keyboard::{KeyboardDevice, Mappings},
    },
    rgb30,
};

mod gamepad;
mod keyboard;
mod nintendo;

const AXIS_CHANGE_THRESHOLD: i16 = 4; // About 3% change
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
const PORT: u16 = 4040;

pub trait InputVirtualDevice: Sized {
    type Builder: Clone;

    fn build(b: Self::Builder) -> anyhow::Result<Self>;
    fn sync_keys(&mut self, old_keys: rgb30::KeySet, new_keys: rgb30::KeySet)
    -> anyhow::Result<()>;

    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()>;
}

struct VirtualGamepad<V: InputVirtualDevice> {
    device: V,
    last_report: rgb30::ControllerReport,
    axis_changed: bool,
}

impl<V: InputVirtualDevice> VirtualGamepad<V> {
    fn new(device: V) -> anyhow::Result<Self> {
        //let device = create_virtual_gamepad()?;

        Ok(Self {
            device,
            last_report: rgb30::ControllerReport::default(),
            axis_changed: false,
        })
    }

    fn update_from_report(
        &mut self,
        report: &rgb30::ControllerReport,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.axis_changed = false;

        // 🔥 Your elegant diff method in action!
        let changed_buttons = self.last_report.buttons.diff(report.buttons);

        // Process changed buttons
        // Send sync if anything changed
        if changed_buttons.into_raw() != 0 {
            self.device
                .sync_keys(self.last_report.buttons, report.buttons)?;
        }

        // Process axes with threshold
        let mut report_axis_iter = report.axis.iter();

        for (i, analog) in self.last_report.clone().axis.chunks(2).enumerate() {
            for old_axis in analog.iter().copied() {
                let new_axis = *report_axis_iter.next().unwrap();

                if (new_axis as i16 - old_axis as i16).abs() > AXIS_CHANGE_THRESHOLD {
                    self.axis_changed = true;
                }
            }

            self.device.sync_analog(i as u8, analog[0], analog[1])?;
        }

        self.last_report = *report;
        Ok(())
    }
}

struct Client<V: InputVirtualDevice> {
    gamepad: VirtualGamepad<V>,
    last_seen: Instant,
    packets_received: u64,
    last_seq: u16,
    addr: SocketAddr,
}

impl<V: InputVirtualDevice> Client<V> {
    fn new(addr: SocketAddr, device: V) -> anyhow::Result<Self> {
        Ok(Self {
            gamepad: VirtualGamepad::new(device)?,
            last_seen: Instant::now(),
            packets_received: 0,
            last_seq: 0,
            addr,
        })
    }

    fn update(
        &mut self,
        report: &rgb30::ControllerReport,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.packets_received += 1;
        self.last_seen = Instant::now();

        const MAX_PLUS_1: u32 = (u16::MAX as u32) + 1;

        // Optional: Detect packet loss
        let expected = self.last_seq.wrapping_add(1);
        if report.seq != expected && self.packets_received > 1 {
            let lost = if report.seq > expected {
                (report.seq - expected) as u32
            } else {
                MAX_PLUS_1 - expected as u32 + report.seq as u32
            };
            if lost < 256 {
                // Don't spam on wraparound
                println!(
                    "⚠️  Lost {} packets (seq {} -> {})",
                    lost, expected, report.seq
                );
            }
        }
        self.last_seq = report.seq;

        self.gamepad.update_from_report(report)
    }
}

struct Receiver<V: InputVirtualDevice> {
    socket: UdpSocket,
    client: Option<Client<V>>,
    stats: ReceiverStats,
}

struct ReceiverStats {
    total_packets: u64,
    total_errors: u64,
    start_time: Instant,
}

impl ReceiverStats {
    pub fn new() -> Self {
        Self {
            total_packets: 0,
            total_errors: 0,
            start_time: Instant::now()
        }
    }
}

impl<V: InputVirtualDevice> Receiver<V> {
    async fn new() -> anyhow::Result<Self> {
        let socket = UdpSocket::bind(format!("0.0.0.0:{}", PORT)).await?;

        println!("🎮 Receiver listening on port {}", PORT);
        println!("📡 Waiting for RGB30 controller...");

        Ok(Self {
            socket,
            client: None,
            stats: ReceiverStats::new()
        })
    }

    async fn run(&mut self, device_builder: V::Builder) -> anyhow::Result<()> {
        const REPORT_SIZE: usize = core::mem::size_of::<rgb30::ControllerReport>();
        let mut buf = [0u8; REPORT_SIZE];

        // Create interval timers
        let mut cleanup_interval = tokio::time::interval(Duration::from_secs(1));
        cleanup_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut stats_interval = tokio::time::interval(Duration::from_secs(10));
        stats_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                // Handle incoming packets
                recv_result = self.socket.recv_from(&mut buf) => {
                    match recv_result {
                        Ok((size, src)) if size == REPORT_SIZE => {
                            self.handle_packet(&buf, src, &device_builder).await?;
                        }
                        Ok((size, src)) => {
                            eprintln!("Invalid packet size {} from {}", size, src);
                            self.stats.total_errors += 1;
                        }
                        Err(e) => {
                            eprintln!("Socket error: {}", e);
                            self.stats.total_errors += 1;
                        }
                    }
                }

                // Periodic cleanup
                _ = cleanup_interval.tick() => {
                    self.cleanup_stale_clients(Instant::now());
                }

                // Periodic stats printing
                _ = stats_interval.tick() => {
                    if self.client.is_some() {
                        self.print_stats();
                    }
                }
            }
        }
    }

    // Helper method to handle packets (keeps the select! block clean)
    async fn handle_packet(
        &mut self,
        buf: &[u8; core::mem::size_of::<rgb30::ControllerReport>()],
        src: std::net::SocketAddr,
        device_builder: &V::Builder,
    ) -> anyhow::Result<()> {
        self.stats.total_packets += 1;

        // Parse report (zero-copy!)
        let report: &rgb30::ControllerReport = bytemuck::from_bytes(buf);

        // Check if this is a new client
        let is_new = match &self.client {
            None => true,
            Some(cur_client) => cur_client.addr != src,
        };

        if is_new {
            println!("🟢 New controller connected from {}", src);
            self.stats = ReceiverStats::new();

            match Client::new(
                src,
                V::build(device_builder.clone())
                    .with_context(|| anyhow::Error::msg("Error creating device"))?,
            ) {
                Ok(client) => self.client = Some(client),
                Err(e) => {
                    eprintln!("Failed to create client for {}: {}", src, e);
                    self.stats.total_errors += 1;
                    return Ok(());
                }
            }
        }

        // Update the client
        if let Some(client) = &mut self.client {
            if let Err(e) = client.update(report) {
                eprintln!("Error updating client {}: {}", src, e);
                self.stats.total_errors += 1;
            }
        }

        Ok(())
    }

    fn cleanup_stale_clients(&mut self, now: Instant) {
        let keep = if let Some(client) = &self.client {
            let keep = now.duration_since(client.last_seen) < CLIENT_TIMEOUT;
            if !keep {
                println!("🔴 Controller {} disconnected (timeout)", client.addr);
                self.client = None;
            }
            keep
        } else {
            true
        };

        if !keep {
            self.client = None;
        }
    }

    fn print_stats(&self) {
        let uptime = self.stats.start_time.elapsed();
        let rate = self.stats.total_packets as f64 / uptime.as_secs_f64();

        println!("\n📊 Receiver Statistics");
        println!("   Uptime: {:.1} minutes", uptime.as_secs_f64() / 60.0);
        println!("   Total packets: {}", self.stats.total_packets);
        println!("   Errors: {}", self.stats.total_errors);
        println!("   Control active: {}", self.client.is_some());
        println!("   Avg rate: {:.1} Hz", rate);

        // Show per-client stats
        if let Some(client) = &self.client {
            let client_uptime = client.last_seen.elapsed();
            println!(
                "   └─ {}: {} packets, {:.1}s ago",
                client.addr,
                client.packets_received,
                client_uptime.as_secs_f64()
            );
        }
        println!();
    }
}

pub async fn run() -> anyhow::Result<()> {
    // Normal receiver mode
    'try_keyboard: {
        if let Some(config_path) = std::env::args().nth(1) {
            let mappings = match Mappings::from_config_file(PathBuf::from(config_path)) {
                Ok(mappings) => mappings,
                Err(err) => {
                    eprintln!(
                        "Error while opening config file: {:#} \ntrying gamepad emulation instead..",
                        err
                    );
                    break 'try_keyboard;
                }
            };
            let mut receiver = Receiver::<KeyboardDevice>::new().await?;
            return receiver.run(mappings).await;
        }
    };
    let mut receiver = Receiver::<GamepadDevice>::new().await?;
    receiver.run(()).await
}