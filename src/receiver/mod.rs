use std::{
    net::SocketAddr,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::Context;
use tokio::{
    net::UdpSocket,
    sync::mpsc,
    time::MissedTickBehavior,
};

use crate::{
    HEARTBEAT_MS,
    auth::{Auth, PACKET_LEN},
    back::keyboard_mouse::Mappings as KeyboardMouseMappings,
    rgb30,
};

mod control;
mod gamepad;
mod keyboard;
mod keyboard_mouse;
mod mouse;

mod nintendo;
mod xbox;

#[cfg(feature = "crt_remote")]
mod sony_remote;

use control::{ControlEvent, ServerMessage};
use keyboard_mouse::KeyboardMouseDevice;

#[cfg(feature = "crt_remote")]
use sony_remote::{SonyRemoteDevice, SonyRemoteMappings};

const AXIS_CHANGE_THRESHOLD: i16 = 4;
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
const UDP_PORT: u16 = 4040;
const CONTROL_PORT: u16 = 4041;
const CONFIG_DIR: &str = "./confs";

/// Only log packet loss every N occurrences to avoid flooding stderr.
const LOSS_LOG_THROTTLE: u64 = 32;

// --- Trait -------------------------------------------------------------

pub trait InputVirtualDevice: Sized {
    type Builder: Clone + 'static;

    fn build(b: Self::Builder) -> anyhow::Result<Self>;
    fn sync_keys(&mut self, old_keys: rgb30::KeySet, new_keys: rgb30::KeySet)
    -> anyhow::Result<()>;
    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()>;
    fn flush(&mut self) -> anyhow::Result<()>;

    /// Called at a high rate by the receiver to emit time-based motion.
    fn tick_motion(&mut self, _dt_micros: u32) -> anyhow::Result<()> {
        Ok(())
    }

    /// Called when the active client disconnects.
    fn on_client_disconnect(&mut self) {}
}

// --- Device wrapper ----------------------------------------------------

#[derive(Clone)]
pub enum DeviceConfig {
    Gamepad,
    KeyboardMouse(KeyboardMouseMappings),
    #[cfg(feature = "crt_remote")]
    SonyRemote(SonyRemoteMappings),
}

pub enum AnyVirtualDevice {
    Gamepad(xbox::XboxController),
    KeyboardMouse(KeyboardMouseDevice),
    #[cfg(feature = "crt_remote")]
    SonyRemote(SonyRemoteDevice),
}

impl InputVirtualDevice for AnyVirtualDevice {
    type Builder = DeviceConfig;

    fn build(cfg: DeviceConfig) -> anyhow::Result<Self> {
        match cfg {
            DeviceConfig::Gamepad => {
                Ok(Self::Gamepad(xbox::XboxController::build(())?))
            }
            DeviceConfig::KeyboardMouse(m) => {
                Ok(Self::KeyboardMouse(KeyboardMouseDevice::build(m)?))
            }
            #[cfg(feature = "crt_remote")]
            DeviceConfig::SonyRemote(m) => {
                Ok(Self::SonyRemote(SonyRemoteDevice::build(m)?))
            }
        }
    }

    fn sync_keys(&mut self, old: rgb30::KeySet, new: rgb30::KeySet) -> anyhow::Result<()> {
        match self {
            Self::Gamepad(d) => d.sync_keys(old, new),
            Self::KeyboardMouse(d) => d.sync_keys(old, new),
            #[cfg(feature = "crt_remote")]
            Self::SonyRemote(d) => d.sync_keys(old, new),
        }
    }

    fn sync_analog(&mut self, idx: u8, x: i8, y: i8) -> anyhow::Result<()> {
        match self {
            Self::Gamepad(d) => d.sync_analog(idx, x, y),
            Self::KeyboardMouse(d) => d.sync_analog(idx, x, y),
            #[cfg(feature = "crt_remote")]
            Self::SonyRemote(d) => d.sync_analog(idx, x, y),
        }
    }

    fn flush(&mut self) -> anyhow::Result<()> {
        match self {
            Self::Gamepad(d) => d.flush(),
            Self::KeyboardMouse(d) => d.flush(),
            #[cfg(feature = "crt_remote")]
            Self::SonyRemote(d) => d.flush(),
        }
    }

    fn tick_motion(&mut self, dt_micros: u32) -> anyhow::Result<()> {
        match self {
            Self::Gamepad(d) => d.tick_motion(dt_micros),
            Self::KeyboardMouse(d) => d.tick_motion(dt_micros),
            #[cfg(feature = "crt_remote")]
            Self::SonyRemote(d) => d.tick_motion(dt_micros),
        }
    }

    fn on_client_disconnect(&mut self) {
        match self {
            Self::Gamepad(d) => d.on_client_disconnect(),
            Self::KeyboardMouse(d) => d.on_client_disconnect(),
            #[cfg(feature = "crt_remote")]
            Self::SonyRemote(d) => d.on_client_disconnect(),
        }
    }
}

// --- Config loading ----------------------------------------------------

/// A menu entry: the display name and the config it activates.
#[derive(Clone)]
struct MenuEntry {
    /// Display name sent to the sender. Entry 0 is always "(default gamepad)".
    display_name: String,
    config: DeviceConfig,
}

/// Scan `./confs/` and build the menu list. The first entry is always
/// the synthetic "(default gamepad)" that maps to plain gamepad emulation.
fn build_menu() -> Vec<MenuEntry> {
    let mut entries = vec![MenuEntry {
        display_name: "(default gamepad)".to_string(),
        config: DeviceConfig::Gamepad,
    }];

    let dir = PathBuf::from(CONFIG_DIR);
    let names = match control::scan_config_names(&dir) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("[menu] failed to scan {}: {}", CONFIG_DIR, e);
            return entries;
        }
    };

    for name in names {
        let path = dir.join(&name);
        match load_config(&path) {
            Ok(config) => entries.push(MenuEntry {
                display_name: name,
                config,
            }),
            Err(e) => {
                eprintln!("[menu] skipping {}: {}", name, e);
            }
        }
    }

    entries
}

/// Load a config file and dispatch to the correct parser based on the
/// first-line header marker.
fn load_config(path: &PathBuf) -> anyhow::Result<DeviceConfig> {
    let header = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .unwrap_or_default();

    if header == "#CRT_REMOTE" {
        #[cfg(feature = "crt_remote")] {
            let m = SonyRemoteMappings::from_config_file(path.clone())?;
            Ok(DeviceConfig::SonyRemote(m))
        }
        #[cfg(not(feature = "crt_remote"))] {
            anyhow::bail!("'crt_remote' feature not enabled, the '{}' configuration file cannot be used as a remote", path.display())
        }
    } else {
        let m = KeyboardMouseMappings::from_config_file(path.clone())?;
        Ok(DeviceConfig::KeyboardMouse(m))
    }
}

// --- Virtual gamepad / client ------------------------------------------

struct VirtualGamepad {
    device: AnyVirtualDevice,
    last_report: rgb30::ControllerReport,
    axis_changed: bool,
}

impl VirtualGamepad {
    fn new(device: AnyVirtualDevice) -> anyhow::Result<Self> {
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
        let mut axis_changed = false;
        for (i, (new, old)) in report
            .axis
            .chunks_exact(2)
            .zip(self.last_report.axis.chunks_exact(2))
            .enumerate()
        {
            axis_changed |= (new[0] as i16 - old[0] as i16).abs() > AXIS_CHANGE_THRESHOLD
                || (new[1] as i16 - old[1] as i16).abs() > AXIS_CHANGE_THRESHOLD;
            self.device.sync_analog(i as u8, new[0], new[1])?;
        }
        self.axis_changed = axis_changed;

        let changed_buttons = self.last_report.buttons.diff(report.buttons);
        if changed_buttons.into_raw() != 0 {
            self.device
                .sync_keys(self.last_report.buttons, report.buttons)?;
        }

        self.device.flush()?;
        self.last_report = *report;
        Ok(())
    }
}

struct Client {
    gamepad: VirtualGamepad,
    config: DeviceConfig,
    connected_at: Instant,
    last_seen: Instant,
    packets_received: u64,
    packets_lost: u64,
    last_seq: u16,
    addr: SocketAddr,
}

impl Client {
    fn new(addr: SocketAddr, config: DeviceConfig) -> anyhow::Result<Self> {
        let device = AnyVirtualDevice::build(config.clone())
            .with_context(|| "Failed to build device")?;

        Ok(Self {
            gamepad: VirtualGamepad::new(device)?,
            config,
            connected_at: Instant::now(),
            last_seen: Instant::now(),
            packets_received: 0,
            packets_lost: 0,
            last_seq: 0,
            addr,
        })
    }

    /// Swap to a different device without dropping the client. This is
    /// used by the menu system when a new config is selected.
    fn switch_device(&mut self, config: DeviceConfig) -> anyhow::Result<()> {
        let device = AnyVirtualDevice::build(config.clone())
            .with_context(|| "Failed to build new device")?;

        // Reset the virtual gamepad state so the new device starts clean.
        self.gamepad = VirtualGamepad::new(device)?;
        self.config = config;

        eprintln!("[client] switched device");
        Ok(())
    }

    fn update(
        &mut self,
        report: &rgb30::ControllerReport,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.packets_received += 1;
        self.last_seen = Instant::now();

        let delta = report.seq.wrapping_sub(self.last_seq);

        if delta == 0 && self.packets_received > 0 {
            return Ok(());
        }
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

// --- Receiver ----------------------------------------------------------

struct Receiver {
    socket: UdpSocket,
    client: Option<Client>,
    stats: ReceiverStats,
    /// Current menu (scanned at startup and refreshed on MENU_OPEN).
    menu: Vec<MenuEntry>,
    /// Which menu index is currently active. None means default gamepad.
    current_index: Option<usize>,
    auth: Auth,
}

struct ReceiverStats {
    total_packets: u64,
    total_errors: u64,
}

impl ReceiverStats {
    fn new() -> Self {
        Self {
            total_packets: 0,
            total_errors: 0,
        }
    }
}

impl Receiver {
    async fn new(menu: Vec<MenuEntry>, auth: Auth) -> anyhow::Result<Self> {
        let socket = UdpSocket::bind(format!("0.0.0.0:{}", UDP_PORT)).await?;

        eprintln!("🎮 Receiver listening on UDP {}", UDP_PORT);

        Ok(Self {
            socket,
            client: None,
            stats: ReceiverStats::new(),
            menu,
            current_index: None,
            auth,
        })
    }

    async fn run(&mut self) -> anyhow::Result<()> {
        let mut buf = [0u8; PACKET_LEN];

        let mut cleanup_interval = tokio::time::interval(Duration::from_secs(1));
        cleanup_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut stats_interval = tokio::time::interval(Duration::from_secs(10));
        stats_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut heartbeat_interval =
            tokio::time::interval(Duration::from_millis(HEARTBEAT_MS.max(500)));
        heartbeat_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut motion_tick = tokio::time::interval(Duration::from_millis(4));
        motion_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut last_motion_tick = Instant::now();

        // Spawn the control listener; events arrive on ctrl_rx.
        let (ctrl_tx, mut ctrl_rx) = mpsc::channel::<ControlEvent>(16);
        let bind_addr = format!("0.0.0.0:{}", CONTROL_PORT);
        let ctrl_auth = self.auth.clone();
        tokio::spawn(async move {
            if let Err(e) = control::control_listener(&bind_addr, ctrl_tx, ctrl_auth).await {
                eprintln!("[control] listener exited: {}", e);
            }
        });

        loop {
            tokio::select! {
                // --- UDP input ---
                recv_result = self.socket.recv_from(&mut buf) => {
                    match recv_result {
                        Ok((size, src)) if size == PACKET_LEN => {
                            self.handle_packet(&buf, src).await?;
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

                // --- Control channel ---
                Some(event) = ctrl_rx.recv() => {
                    self.handle_control(event).await;
                }

                // --- Periodic tasks ---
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
                        if let Err(e) = client.gamepad.device.tick_motion(dt) {
                            eprintln!("Motion tick error: {}", e);
                        }
                    }
                }

                _ = heartbeat_interval.tick() => {
                    // Nothing scheduled here for now; UDP replies are
                    // sent per-packet in handle_packet. Reserved for future.
                }
            }
        }
    }

    async fn handle_packet(&mut self, buf: &[u8], src: SocketAddr) -> anyhow::Result<()> {
        let Some(report) = self.auth.open(buf) else {
            self.stats.total_errors += 1;
            return Ok(()); // unauthenticated: no log spam, no reply
        };
        self.stats.total_packets += 1;

        let is_new = match &self.client {
            None => true,
            Some(cur) => cur.addr != src,
        };

        if is_new {
            eprintln!("🟢 New controller connected from {}", src);
            self.stats = ReceiverStats::new();

            // Build the device from whichever config is currently active.
            let config = self
                .current_index
                .and_then(|i| self.menu.get(i).map(|e| e.config.clone()))
                .unwrap_or(DeviceConfig::Gamepad);

            match Client::new(src, config) {
                Ok(client) => self.client = Some(client),
                Err(e) => {
                    eprintln!("Failed to create client for {}: {}", src, e);
                    self.stats.total_errors += 1;
                    return Ok(());
                }
            }
        }

        if let Some(client) = &mut self.client {
            if let Err(e) = client.update(&report) {
                eprintln!("Error updating client {}: {}", src, e);
                self.stats.total_errors += 1;
            }
        }

        let _ = self.socket.send_to(b"OKAY", src).await;
        Ok(())
    }

    async fn handle_control(&mut self, event: ControlEvent) {
        match event {
            ControlEvent::MenuOpen { reply } => {
                // Rescan the config directory so newly added files appear.
                self.menu = build_menu();
                let names: Vec<String> = self
                    .menu
                    .iter()
                    .map(|e| e.display_name.clone())
                    .collect();
                eprintln!("[control] sending menu with {} entries", names.len());
                if reply.send(ServerMessage::MenuList(names)).await.is_err() {
                    eprintln!("[control] reply channel closed before MENU_LIST");
                }
            }

            ControlEvent::MenuClose => {
                eprintln!("[control] menu closed without selection");
            }

            ControlEvent::MenuSelect { index, reply } => {
                let entry = match self.menu.get(index as usize) {
                    Some(e) => e.clone(),
                    None => {
                        eprintln!("[control] invalid menu index {}", index);
                        let _ = reply
                            .send(ServerMessage::MenuError(format!(
                                "invalid index {}",
                                index
                            )))
                            .await;
                        return;
                    }
                };

                eprintln!(
                    "[control] selecting config '{}'",
                    entry.display_name
                );

                match &mut self.client {
                    Some(client) => {
                        match client.switch_device(entry.config.clone()) {
                            Ok(()) => {
                                self.current_index = Some(index as usize);
                                let _ = reply
                                    .send(ServerMessage::MenuConfirmed(index))
                                    .await;
                            }
                            Err(e) => {
                                eprintln!("[control] switch failed: {}", e);
                                let _ = reply
                                    .send(ServerMessage::MenuError(format!(
                                        "switch failed: {}",
                                        e
                                    )))
                                    .await;
                            }
                        }
                    }
                    None => {
                        // No client yet; just store the choice so the next
                        // client connects with the right device.
                        self.current_index = Some(index as usize);
                        eprintln!(
                            "[control] no client connected; will use '{}' on next connect",
                            entry.display_name
                        );
                        let _ = reply
                            .send(ServerMessage::MenuConfirmed(index))
                            .await;
                    }
                }
            }

            ControlEvent::AppExit => {
                eprintln!("[control] APP_EXIT requested");
                eprintln!("[control] sender requested exit; dropping client, receiver stays up");
                if let Some(client) = &mut self.client {
                    client.gamepad.device.on_client_disconnect();
                }
                self.client = None;
            }
        }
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
            self.client = None;
        }
    }

    fn print_stats(&self) {
        if let Some(client) = &self.client {
            let uptime = client.connected_at.elapsed();
            let rate = self.stats.total_packets as f64 / uptime.as_secs_f64();

            let device_kind = match client.config {
                DeviceConfig::Gamepad => "gamepad",
                DeviceConfig::KeyboardMouse(_) => "keyboard+mouse",
                #[cfg(feature = "crt_remote")]
                DeviceConfig::SonyRemote(_) => "sony-remote",
            };

            eprintln!("\n📊 Receiver Statistics");
            eprintln!("   Uptime: {:.1} minutes", uptime.as_secs_f64() / 60.0);
            eprintln!("   Device: {}", device_kind);
            eprintln!("   Total packets: {}", self.stats.total_packets);
            eprintln!("   Errors: {}", self.stats.total_errors);
            eprintln!("   Avg rate: {:.1} Hz", rate);
            eprintln!(
                "   └─ {}: {} recv, {} lost, {:.1}s ago",
                client.addr,
                client.packets_received,
                client.packets_lost,
                client.last_seen.elapsed().as_secs_f64()
            );
            eprintln!();
        }
    }
}

// --- Entry point -------------------------------------------------------

pub async fn run() -> anyhow::Result<()> {
    let secret = std::env::var("CONTROLLER_SECRET")
        .context("Set CONTROLLER_SECRET (same value on the PC and the handheld)")?;
    let auth = Auth::from_secret(&secret)?;

    let menu = build_menu();
    eprintln!("[menu] {} entries loaded from {}", menu.len(), CONFIG_DIR);
    for (i, entry) in menu.iter().enumerate() {
        eprintln!("[menu]   [{}] {}", i, entry.display_name);
    }

    let mut receiver = Receiver::new(menu, auth).await?;
    receiver.run().await
}