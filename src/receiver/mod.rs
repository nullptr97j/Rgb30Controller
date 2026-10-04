use std::{
    net::SocketAddr,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::Context;
use tokio::{net::UdpSocket, time::MissedTickBehavior};

use crate::{
    HEARTBEAT_MS, back::{
        gamepad::GamepadDevice,
        keyboard_mouse::{KeyboardMouseDevice, Mappings as KeyboardMouseMappings}
    }, rgb30
};

mod gamepad;
mod keyboard;
mod nintendo;
mod mouse;
mod keyboard_mouse;
mod sony_remote;

use sony_remote::{SonyRemoteDevice, SonyRemoteMappings};

const AXIS_CHANGE_THRESHOLD: i16 = 4;
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
const PORT: u16 = 4040;

/// Only log packet loss every N occurrences to avoid flooding stderr
const LOSS_LOG_THROTTLE: u64 = 32;

pub trait InputVirtualDevice: Sized {
    type Builder: Clone;

    fn build(b: Self::Builder) -> anyhow::Result<Self>;
    fn sync_keys(&mut self, old_keys: rgb30::KeySet, new_keys: rgb30::KeySet)
    -> anyhow::Result<()>;
    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()>;
    fn flush(&mut self) -> anyhow::Result<()>;

    /// Called at a high rate by the receiver to emit time-based motion.
    /// Default is a no-op for devices that don't need it.
    fn tick_motion(&mut self, _dt_micros: u32) -> anyhow::Result<()> {
        Ok(())
    }

    /// Called when the active client disconnects. Devices that maintain
    /// cross-packet state (motion accumulators, stored stick positions)
    /// should reset it here so a stale value doesn't keep driving output.
    fn on_client_disconnect(&mut self) {}
}

struct VirtualGamepad<V: InputVirtualDevice> {
    device: V,
    last_report: rgb30::ControllerReport,
    axis_changed: bool,
}

impl<V: InputVirtualDevice> VirtualGamepad<V> {
    fn new(device: V) -> anyhow::Result<Self> {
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

        let changed_buttons = self.last_report.buttons.diff(report.buttons);

        if changed_buttons.into_raw() != 0 {
            self.device
                .sync_keys(self.last_report.buttons, report.buttons)?;
        }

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

        self.device.flush()?;
        self.last_report = *report;
        Ok(())
    }
}

struct Client<V: InputVirtualDevice> {
    gamepad: VirtualGamepad<V>,
    connected_at: Instant,
    last_seen: Instant,
    packets_received: u64,
    packets_lost: u64,
    last_seq: u16,
    addr: SocketAddr,
}

impl<V: InputVirtualDevice> Client<V> {
    fn new(addr: SocketAddr, device: V) -> anyhow::Result<Self> {
        Ok(Self {
            gamepad: VirtualGamepad::new(device)?,
            connected_at: Instant::now(),
            last_seen: Instant::now(),
            packets_received: 0,
            packets_lost: 0,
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

        let delta = report.seq.wrapping_sub(self.last_seq);

        // Duplicate (same seq as last)
        if delta == 0 && self.packets_received > 0 {
            return Ok(());
        }

        // Out of order (old packet arriving late)
        // A forward distance > 32768 means it's actually a backward step in the 16-bit space
        if delta > 32768 && self.packets_received > 0 {
            self.packets_lost += 1;
            return Ok(());
        }

        const MAX_PLUS_1: u32 = (u16::MAX as u32) + 1;

        let expected = self.last_seq.wrapping_add(1);
        if report.seq != expected && self.packets_received > 1 {
            let lost = if report.seq > expected {
                (report.seq - expected) as u32
            } else {
                MAX_PLUS_1 - expected as u32 + report.seq as u32
            };
            if lost < 256 {
                self.packets_lost += lost as u64;

                if lost > 16 {
                    eprintln!("⚠️  Lost {} packets", lost);
                }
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
}

impl ReceiverStats {
    pub fn new() -> Self {
        Self {
            total_packets: 0,
            total_errors: 0,
        }
    }
}

impl<V: InputVirtualDevice> Receiver<V> {
    async fn new() -> anyhow::Result<Self> {
        let socket = UdpSocket::bind(format!("0.0.0.0:{}", PORT)).await?;

        eprintln!("🎮 Receiver listening on port {}", PORT);
        eprintln!("📡 Waiting for RGB30 controller...");

        Ok(Self {
            socket,
            client: None,
            stats: ReceiverStats::new(),
        })
    }

    async fn run(&mut self, device_builder: V::Builder) -> anyhow::Result<()> {
        const REPORT_SIZE: usize = core::mem::size_of::<rgb30::ControllerReport>();
        let mut buf = [0u8; REPORT_SIZE];

        let mut cleanup_interval = tokio::time::interval(Duration::from_secs(1));
        cleanup_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut stats_interval = tokio::time::interval(Duration::from_secs(10));
        stats_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        // Lower frequency: 500ms instead of 100ms. Receiver already has
        // a 5s client timeout as a backstop, so this is plenty.
        let mut heartbeat_interval =
            tokio::time::interval(Duration::from_millis(HEARTBEAT_MS.max(500)));
        heartbeat_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut motion_tick = tokio::time::interval(Duration::from_millis(4));
        motion_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut last_motion_tick = Instant::now();

        loop {
            tokio::select! {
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

                _ = cleanup_interval.tick() => {
                    self.cleanup_stale_clients(Instant::now());
                }

                _ = stats_interval.tick() => {
                    if self.client.is_some() {
                        self.print_stats();
                    }
                }

                _ = motion_tick.tick() => {
                    let now = Instant::now();
                    let dt = now.duration_since(last_motion_tick).as_micros() as u32;
                    last_motion_tick = now;
                    if let Some(client) = &mut self.client {
                        client.gamepad.device.tick_motion(dt)?;
                    }
                }
            }
        }
    }

    async fn handle_packet(
        &mut self,
        buf: &[u8; core::mem::size_of::<rgb30::ControllerReport>()],
        src: std::net::SocketAddr,
        device_builder: &V::Builder,
    ) -> anyhow::Result<()> {
        self.stats.total_packets += 1;

        let report: &rgb30::ControllerReport = bytemuck::from_bytes(buf);

        let is_new = match &self.client {
            None => true,
            Some(cur_client) => cur_client.addr != src,
        };

        if is_new {
            eprintln!("🟢 New controller connected from {}", src);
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

        if let Some(client) = &mut self.client {
            if let Err(e) = client.update(report) {
                eprintln!("Error updating client {}: {}", src, e);
                self.stats.total_errors += 1;
            }
        }

        // Reply immediately to every packet — this doubles as the heartbeat.
        // Cheap, no extra state, and can't be starved by select!.
        let _ = self.socket.send_to(b"OKAY", src).await;

        Ok(())
    }

    fn cleanup_stale_clients(&mut self, now: Instant) {
        let keep = if let Some(client) = &mut self.client {
            let keep = now.duration_since(client.last_seen) < CLIENT_TIMEOUT;
            if !keep {
                eprintln!("🔴 Controller {} disconnected (timeout)", client.addr);
                client.gamepad.device.on_client_disconnect();
            }
            keep
        } else {
            true
        };

        if !keep {
            self.client = None
        }
    }

    fn print_stats(&self) {
        if let Some(client) = &self.client {
            let uptime = client.connected_at.elapsed();
            let rate = self.stats.total_packets as f64 / uptime.as_secs_f64();

            eprintln!("\n📊 Receiver Statistics");
            eprintln!("   Uptime: {:.1} minutes", uptime.as_secs_f64() / 60.0);
            eprintln!("   Total packets: {}", self.stats.total_packets);
            eprintln!("   Errors: {}", self.stats.total_errors);
            eprintln!("   Control active: {}", self.client.is_some());
            eprintln!("   Avg rate: {:.1} Hz", rate);

            let client_uptime = client.last_seen.elapsed();
            eprintln!(
                "   └─ {}: {} recv, {} lost, {:.1}s ago",
                client.addr,
                client.packets_received,
                client.packets_lost,
                client_uptime.as_secs_f64()
            );
        }
        eprintln!();
    }
}

pub async fn run() -> anyhow::Result<()> {
    'try_config: {
        if let Some(config_path) = std::env::args().nth(1) {
            let path = PathBuf::from(&config_path);

            // Peek at the first line to detect the config type.
            let header = std::fs::read_to_string(&path)
                .ok()
                .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
                .unwrap_or_default();

            if header == "#CRT_REMOTE" {
                let mappings = match SonyRemoteMappings::from_config_file(path) {
                    Ok(m) => m,
                    Err(err) => {
                        eprintln!(
                            "Error opening sony remote config: {:#}\nfalling back to gamepad",
                            err
                        );
                        break 'try_config;
                    }
                };
                let mut receiver = Receiver::<SonyRemoteDevice>::new().await?;
                return receiver.run(mappings).await;
            }

            // Otherwise, existing keyboard/mouse path.
            let mappings = match KeyboardMouseMappings::from_config_file(path) {
                Ok(m) => m,
                Err(err) => {
                    eprintln!(
                        "Error opening config file: {:#}\ntrying gamepad emulation instead..",
                        err
                    );
                    break 'try_config;
                }
            };
            let mut receiver = Receiver::<KeyboardMouseDevice>::new().await?;
            return receiver.run(mappings).await;
        }
    };
    let mut receiver = Receiver::<GamepadDevice>::new().await?;
    receiver.run(()).await
}