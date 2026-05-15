use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::Context;
use compact_str::CompactString;
use evdev::{EventStream, EventSummary};
use sdl2::pixels::Color;
use tokio::{net::UdpSocket, time::MissedTickBehavior};

use crate::rgb30;

pub struct ControllerSender {
    socket: Option<UdpSocket>,
    server_addr: CompactString,
    stats: SenderStats,
    config: SenderConfig,
}

pub struct SenderConfig {
    server_addr: CompactString,
    send_rate_hz: u64,              // 100Hz default
    reconnect_interval: Duration,   // 2 seconds
    stats_print_interval: Duration, // 5 seconds
}

#[derive(Default)]
struct SenderStats {
    packets_sent: u64,
    packets_failed: u64,
    reconnections: u64,
    last_packet_time: Option<Instant>,
}

impl SenderConfig {
    fn new() -> anyhow::Result<Self> {
        let send_rate_hz = std::env::var("SEND_RATE_HZ")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(80); // Default to 80Hz for better battery life

        // Clamp to reasonable range (30-200Hz) to prevent crazy values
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
                            return Err(err)
                                .with_context(|| {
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
}
impl InputSender {
    fn check_exit_combo(&self) -> bool {
        // Check if Select (bit 8) and Start (bit 9) are both pressed
        const SELECT_MASK: u16 = 1 << 8;
        const START_MASK: u16 = 1 << 9;
        const EXIT_MASK: u16 = SELECT_MASK | START_MASK;

        (self.state.buttons.into_raw() & EXIT_MASK) == EXIT_MASK
    }

    #[inline]
    pub fn send_state(&mut self) {
        *self.input.input_buffer_mut() = self.state;
        self.input.publish();
    }

    pub async fn run(mut self) {
        while let Ok(event) = self.event_stream.next_event().await {
            match event.destructure() {
                EventSummary::Key(_, key_type, value) => {
                    if let Some(key) = rgb30::Key::from_keycode(key_type) {
                        self.state.buttons.set(key as usize, value == 1);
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

        eprintln!("Device error, exiting...");
        self.quit_requested.store(true, Ordering::SeqCst);
    }
}

impl ControllerSender {
    pub fn new(config: SenderConfig) -> anyhow::Result<Self> {
        Ok(Self {
            socket: None,
            server_addr: config.server_addr.clone(),
            //state: rgb30::ControllerReport::default(),
            stats: SenderStats::default(),
            config,
        })
    }

    pub async fn run(&mut self, device_path: &str) -> anyhow::Result<()> {
        println!("🎮 RGB30 Controller Sender (Async)");
        println!("📡 Target: {}", self.config.server_addr);
        println!("📊 Send rate: {} Hz", self.config.send_rate_hz);
        println!("🔌 Press Select+Start to exit");

        let event_stream = evdev::Device::open(device_path)?.into_event_stream()?;
        let quit_requested = Arc::new(AtomicBool::new(false));
        let (input, mut output) = triple_buffer::triple_buffer(&rgb30::ControllerReport::default());
        let thread_quit_requested = quit_requested.clone();

        let event_thread = tokio::spawn((async move || {
            let input_sender = InputSender {
                input,
                quit_requested: thread_quit_requested,
                state: rgb30::ControllerReport::default(),
                event_stream,
            };
            input_sender.run().await
        })());

        // Create a precise 100Hz timer
        let mut send_interval =
            tokio::time::interval(Duration::from_micros(1_000_000 / self.config.send_rate_hz));
        send_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut reconnect_interval = tokio::time::interval(self.config.reconnect_interval);
        reconnect_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut stats_interval = tokio::time::interval(self.config.stats_print_interval);
        let mut check_exit = tokio::time::interval(Duration::from_millis(100));

        let mut seq: u16 = 0;
        let mut consecutive_failures = 0;

        'main_loop: loop {
            tokio::select! {
                // Timer tick - send report at 100Hz
                _ = send_interval.tick() => {
                    output.update();

                    seq = seq.wrapping_add(1);
                    let report = self.create_report(
                        *output.output_buffer(),
                        seq
                    );

                    if let Some(socket) = &self.socket {
                        match socket.send(bytemuck::bytes_of(&report)).await {
                            Ok(_) => {
                                self.stats.packets_sent += 1;
                                consecutive_failures = 0;
                            }
                            Err(e) => {
                                self.stats.packets_failed += 1;
                                consecutive_failures += 1;

                                if consecutive_failures >= 10 {
                                    eprintln!("🔌 Too many failures, reconnecting...");
                                    self.socket = None;
                                    consecutive_failures = 0;
                                } else if consecutive_failures == 1 {
                                    eprintln!("Send failed: {}", e);
                                }
                            }
                        }
                    } else {
                        self.stats.packets_failed += 1;
                    }
                }

                // Reconnection timer
                _ = reconnect_interval.tick(), if self.socket.is_none() => {
                    self.try_connect(
                        *output.output_buffer(),
                    ).await;
                }

                // Stats printing
                _ = stats_interval.tick() => {
                    //self.print_stats();
                }

                // Check exit
                _ = check_exit.tick() => {
                    if quit_requested.load(Ordering::SeqCst) {
                        break 'main_loop;
                    }
                }
            }
        }
        event_thread.await?;
        Ok(())
    }

    /*fn print_stats(&self) {
        let total = self.stats.packets_sent + self.stats.packets_failed;
        let success_rate = if total > 0 {
            (self.stats.packets_sent as f64 / total as f64) * 100.0
        } else {
            0.0
        };

        let status = if self.socket.is_some() {
            "🟢 CONNECTED"
        } else {
            "🔴 DISCONNECTED"
        };

        println!("\n📊 {} | Sent: {} | Failed: {} | Rate: {:.1}% | Reconnects: {}",
            status,
            self.stats.packets_sent,
            self.stats.packets_failed,
            success_rate,
            self.stats.reconnections
        );

        // Optional: Show button state
        /*if self.stats.packets_sent % 500 == 0 {
            println!("🎮 Button state: {:016b}", self.state.buttons.into_raw());
        }*/
    }*/

    async fn try_connect(&mut self, report: rgb30::ControllerReport) {
        match UdpSocket::bind("0.0.0.0:0").await {
            Ok(socket) => {
                // Try to connect (this just sets default destination)
                if socket.connect(&*self.config.server_addr).await.is_ok() {
                    // Set non-blocking mode
                    //let _ = socket.set_nonblocking(true);

                    println!("✅ Connected to {}", self.config.server_addr);
                    self.socket = Some(socket);
                    self.stats.reconnections += 1;

                    // Send initial state immediately
                    if let Some(socket) = &self.socket {
                        let report = self.create_report(report, 0);
                        let _ = socket.send(bytemuck::bytes_of(&report));
                    }
                }
            }
            Err(e) => {
                eprintln!("❌ Failed to create socket: {}", e);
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
    let sdl_context = sdl2::init().unwrap();
    let video_subsystem = sdl_context.video().unwrap();

    let window = video_subsystem
        .window("controller", 720, 720)
        .position_centered()
        .build()
        .unwrap();

    let mut canvas = window.into_canvas().build().unwrap();

    canvas.set_draw_color(Color::RGB(25, 25, 25));
    canvas.clear();
    canvas.present();

    let mut controller_sender = ControllerSender::new(SenderConfig::new()?)
        .with_context(|| "Error opening controller sender")?;

    controller_sender.run("/dev/input/event2").await
}