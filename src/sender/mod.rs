use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::Context;
use compact_str::CompactString;
use evdev::{EventStream, EventSummary};
use tokio::{net::UdpSocket, time::MissedTickBehavior};

mod fb;
mod text;

use crate::{HEARTBEAT_MS, MAX_HEARTBEAR_FAILURES, rgb30};

const STALE_INPUT_TIMEOUT: Duration = Duration::from_millis(250);
const KEEPALIVE_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    #[default]
    Waiting,
    Connected,
    Disconnected,
}

impl ConnectionState {
    fn color(self) -> (u8, u8, u8) {
        match self {
            Self::Waiting => (200, 140, 0),     // amber
            Self::Connected => (0, 200, 0),     // green
            Self::Disconnected => (200, 0, 0),  // red
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Waiting => "WAITING",
            Self::Connected => "CONNECTED",
            Self::Disconnected => "DISCONNECTED",
        }
    }
}

// --- Sender ------------------------------------------------------------

pub struct ControllerSender {
    socket: Option<UdpSocket>,
    server_addr: CompactString,
    stats: SenderStats,
    config: SenderConfig,
    state: Option<ConnectionState>,
    fb: Option<fb::Framebuffer>,
}

pub struct SenderConfig {
    server_addr: CompactString,
    send_rate_hz: u64,
    reconnect_interval: Duration,
    stats_print_interval: Duration,
}

#[derive(Default)]
struct SenderStats {
    packets_sent: u64,
    packets_failed: u64,
    reconnections: u64,
    last_packet_time: Option<Instant>,
}

fn find_gamepad_device() -> anyhow::Result<PathBuf> {
    let entries = std::fs::read_dir("/dev/input").context("Failed to read /dev/input directory")?;

    for entry in entries {
        let entry = entry?;
        let path = entry.path();

        if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
            if file_name.starts_with("event") {
                if let Ok(device) = evdev::Device::open(&path) {
                    if let Some(name) = device.name() {
                        let name_lower = name.to_lowercase();
                        if name_lower.contains("joystick")
                            || name_lower.contains("joypad")
                            || name_lower.contains("gamepad")
                            || name_lower.contains("adc-jack")
                        {
                            eprintln!(
                                "🎯 Dynamically found gamepad: {} ({})",
                                name,
                                path.display()
                            );
                            return Ok(path);
                        }
                    }
                }
            }
        }
    }

    Err(anyhow::anyhow!(
        "No matching gamepad device found in /dev/input/"
    ))
}

impl SenderConfig {
    fn new() -> anyhow::Result<Self> {
        let send_rate_hz = std::env::var("SEND_RATE_HZ")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(65);
        let send_rate_hz = send_rate_hz.clamp(30, 200);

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
        })
    }
}

use triple_buffer::Input as TbInput;
pub struct InputSender {
    input: TbInput<rgb30::ControllerReport>,
    state: rgb30::ControllerReport,
    quit_requested: Arc<AtomicBool>,
    event_stream: EventStream,
    publish_counter: Arc<AtomicU64>,
}

impl InputSender {
    fn check_exit_combo(&self) -> bool {
        const SELECT_MASK: u16 = 1 << 8;
        const START_MASK: u16 = 1 << 9;
        const EXIT_MASK: u16 = SELECT_MASK | START_MASK;
        (self.state.buttons.into_raw() & EXIT_MASK) == EXIT_MASK
    }

    #[inline]
    pub fn send_state(&mut self) {
        *self.input.input_buffer_mut() = self.state;
        self.input.publish();
        self.publish_counter.fetch_add(1, Ordering::Relaxed);
    }

    pub async fn run(mut self) {
        let mut keepalive = tokio::time::interval(KEEPALIVE_INTERVAL);
        keepalive.set_missed_tick_behavior(MissedTickBehavior::Skip);
        keepalive.tick().await;

        loop {
            tokio::select! {
                biased;

                event = self.event_stream.next_event() => {
                    let Ok(event) = event else {
                        eprintln!("Device error, exiting...");
                        self.quit_requested.store(true, Ordering::SeqCst);
                        return;
                    };

                    match event.destructure() {
                        EventSummary::Key(_, key_type, value) => {
                            if let Some(key) = rgb30::Key::from_keycode(key_type) {
                                self.state.buttons.set(key as usize, value != 0);
                                self.send_state();

                                if self.check_exit_combo() {
                                    eprintln!("Exit combo hit, exiting...");
                                    self.quit_requested.store(true, Ordering::SeqCst);
                                    return;
                                }
                            }
                        }
                        EventSummary::AbsoluteAxis(_, axis_type, value) => {
                            if let Some(axis) = rgb30::Axis::from_axis_code(axis_type) {
                                self.state.axis[axis as usize] =
                                    (value as f32 / rgb30::JOY_RANGE as f32 * 127.0) as i8;
                                self.send_state();
                            }
                        }
                        _ => {}
                    }
                }

                _ = keepalive.tick() => {
                    self.send_state();
                }
            }
        }
    }
}

impl ControllerSender {
    pub fn new(config: SenderConfig) -> anyhow::Result<Self> {
        let fb = match fb::Framebuffer::open() {
            Err(err) => {
                eprintln!(
                    "⚠️  Framebuffer not available, error message: {} — running headless",
                    err
                );
                None
            }
            Ok(fb) => Some(fb),
        };

        Ok(Self {
            socket: None,
            server_addr: config.server_addr.clone(),
            stats: SenderStats::default(),
            config,
            state: None,
            fb,
        })
    }

    pub async fn run(&mut self, device_path: &str) -> anyhow::Result<()> {
        eprintln!("🎮 RGB30 Controller Sender (framebuffer)");
        eprintln!("📡 Target: {}", self.config.server_addr);
        eprintln!("📊 Send rate: {} Hz", self.config.send_rate_hz);
        eprintln!("🔌 Press Select+Start to exit");

        let event_stream = evdev::Device::open(device_path)?.into_event_stream()?;
        let quit_requested = Arc::new(AtomicBool::new(false));
        let publish_counter = Arc::new(AtomicU64::new(0));
        let (input, mut output) = triple_buffer::triple_buffer(&rgb30::ControllerReport::default());

        let thread_quit_requested = quit_requested.clone();
        let thread_publish_counter = publish_counter.clone();

        let event_thread = tokio::spawn(async move {
            let input_sender = InputSender {
                input,
                quit_requested: thread_quit_requested,
                state: rgb30::ControllerReport::default(),
                event_stream,
                publish_counter: thread_publish_counter,
            };
            input_sender.run().await
        });

        let period = Duration::from_micros(1_000_000 / self.config.send_rate_hz);
        let start = tokio::time::Instant::now() + period;
        let mut send_interval = tokio::time::interval_at(start, period);
        send_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut reconnect_interval = tokio::time::interval(self.config.reconnect_interval);
        reconnect_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut heartbeat_interval = tokio::time::interval(Duration::from_millis(HEARTBEAT_MS));

        let mut seq: u16 = 0;
        let mut consecutive_failures = 0;
        let mut heartbeat_failures = 0;

        let mut last_publish_count = publish_counter.load(Ordering::Relaxed);
        let mut last_fresh_publish = Instant::now();

        let mut heartbeat_buf = [0; 4];

        'main_loop: loop {
            tokio::select! {
                _ = send_interval.tick() => {
                    output.update();
                    let current = *output.output_buffer();

                    let count = publish_counter.load(Ordering::Relaxed);
                    if count != last_publish_count {
                        last_publish_count = count;
                        last_fresh_publish = Instant::now();
                    }

                    let stale = last_fresh_publish.elapsed() > STALE_INPUT_TIMEOUT;
                    let to_send = if stale {
                        rgb30::ControllerReport::default()
                    } else {
                        current
                    };

                    seq = seq.wrapping_add(1);
                    let report = self.create_report(to_send, seq);

                    if let Some(socket) = &self.socket {
                        match socket.send(bytemuck::bytes_of(&report)).await {
                            Ok(_) => {
                                self.stats.packets_sent += 1;
                                consecutive_failures = 0;
                            }
                            Err(_) => {
                                self.stats.packets_failed += 1;
                                consecutive_failures += 1;

                                if consecutive_failures >= MAX_HEARTBEAR_FAILURES {
                                    eprintln!("🔌 Too many send failures, reconnecting...");
                                    self.socket = None;
                                    consecutive_failures = 0;
                                }
                            }
                        }
                    } else {
                        self.stats.packets_failed += 1;
                    }
                }

                _ = heartbeat_interval.tick() => {
                    if let Some(socket) = &self.socket {
                        let mut got_reply = false;
                        while socket.try_recv_from(&mut heartbeat_buf).is_ok() {
                            got_reply = true;
                        }

                        if got_reply {
                            heartbeat_failures = 0;
                            // Any successful reply confirms the link.
                            if self.state != Some(ConnectionState::Connected) {
                                eprintln!("✅ Connected to {}", self.config.server_addr);
                                self.switch_state(ConnectionState::Connected);
                            }
                        } else {
                            heartbeat_failures += 1;

                            if heartbeat_failures >= MAX_HEARTBEAR_FAILURES {
                                match self.state {
                                    Some(ConnectionState::Connected) => {
                                        eprintln!("🔴 Too many heartbeat failures, disconnecting...");
                                        self.socket = None;
                                        self.switch_state(ConnectionState::Disconnected);
                                    }
                                    Some(ConnectionState::Waiting) => {
                                        // Never confirmed a link; just retry.
                                        self.socket = None;
                                    }
                                    _ => {
                                        self.socket = None;
                                    }
                                }
                                heartbeat_failures = 0;
                            }
                        }
                    }

                    if quit_requested.load(Ordering::SeqCst) {
                        break 'main_loop;
                    }
                }

                _ = reconnect_interval.tick(), if self.socket.is_none() => {
                    self.try_connect(*output.output_buffer()).await;
                }
            }
        }
        event_thread.await?;

        // Blank the screen on exit
        if let Some(fb) = &mut self.fb {
            fb.clear();
        }

        Ok(())
    }

    fn switch_state(&mut self, new_state: ConnectionState) {
        if Some(new_state) == self.state {
            return;
        }

        eprintln!("[state] {:?}", new_state);
        self.state = Some(new_state);

        match &mut self.fb {
            Some(fb) => {
                let (r, g, b) = new_state.color();
                let label = new_state.label();
                if let Err(e) = fb.draw_status(r, g, b, label) {
                    eprintln!("⚠️  Framebuffer draw failed: {}", e);
                }
            }
            None => {
                // Headless mode; state is already in the log.
            }
        }
    }

    async fn try_connect(&mut self, report: rgb30::ControllerReport) {
        // Actively reconnecting means we're in the "trying" state.
        // Only skip this if we somehow already think we're connected.
        if self.state != Some(ConnectionState::Connected) {
            self.switch_state(ConnectionState::Waiting);
        }

        match UdpSocket::bind("0.0.0.0:0").await {
            Ok(socket) => {
                if socket.connect(&*self.config.server_addr).await.is_ok() {
                    self.socket = Some(socket);
                    self.stats.reconnections += 1;

                    if let Some(socket) = &self.socket {
                        let report = self.create_report(report, 0);
                        let _ = socket.send(bytemuck::bytes_of(&report));
                    }
                }
            }
            Err(e) => {
                eprintln!("❌ Failed to create socket: {}", e);
                self.switch_state(ConnectionState::Waiting);
            }
        }
    }

    fn create_report(&self, report: rgb30::ControllerReport, seq: u16) -> rgb30::ControllerReport {
        rgb30::ControllerReport {
            seq,
            buttons: report.buttons,
            axis: report.axis,
        }
    }
}

pub async fn run() -> anyhow::Result<()> {
    let mut controller_sender = ControllerSender::new(SenderConfig::new()?)
        .with_context(|| "Error opening controller sender")?;
    controller_sender.switch_state(ConnectionState::Waiting);

    let device_path = find_gamepad_device()?;
    controller_sender.run(device_path.to_str().unwrap()).await
}