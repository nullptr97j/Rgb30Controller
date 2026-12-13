use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::Context;
use tokio::{net::UdpSocket, time::MissedTickBehavior};
use crate::{auth::Auth, protocol};

mod config;
mod device;
mod fb;
mod input;
mod menu;
mod menu_input;
mod state;
mod text;

use crate::{
    HEARTBEAT_MS, MAX_HEARTBEAR_FAILURES,
    back::menu_input::MenuShared,
    rgb30,
};

use config::SenderConfig;
use device::find_gamepad_device;
use input::InputSender;
use menu::{MenuAction, MenuState};
use state::ConnectionState;

const STALE_INPUT_TIMEOUT: Duration = Duration::from_millis(250);
pub(crate) const KEEPALIVE_INTERVAL: Duration = Duration::from_millis(50);

// --- Stats -------------------------------------------------------------

#[derive(Default)]
struct SenderStats {
    packets_sent: u64,
    packets_failed: u64,
    reconnections: u64,
    last_packet_time: Option<Instant>,
}

// --- Controller sender (main loop) -------------------------------------

pub struct ControllerSender {
    socket: Option<UdpSocket>,
    server_addr: compact_str::CompactString,
    stats: SenderStats,
    config: SenderConfig,
    state: Option<ConnectionState>,
    fb: Option<fb::Framebuffer>,
    auth: Auth,
}

impl ControllerSender {
    pub fn new(config: SenderConfig) -> anyhow::Result<Self> {
        let auth = Auth::from_secret(&config.secret)?;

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
            auth,
        })
    }

    async fn run_menu(
        &mut self,
        menu: &Arc<MenuShared>,
        send_interval: &mut tokio::time::Interval,
        output: &mut triple_buffer::Output<rgb30::ControllerReport>,
        seq: &mut u16,
    ) -> anyhow::Result<()> {
        let host = self
            .config
            .server_addr
            .split(':')
            .next()
            .unwrap_or("127.0.0.1");
        let control_addr = format!("{}:{}", host, protocol::CONTROL_PORT);

        eprintln!("[menu] connecting to {}", control_addr);

        // Try to connect. On failure, fall through to an "offline menu"
        // that only supports cancel and quit.
        let connect_result = tokio::net::TcpStream::connect(&control_addr).await;

        let mut stream = match connect_result {
            Ok(mut s) => match protocol::client_handshake(&mut s, &self.auth).await {
                Ok(()) => Some(s),
                Err(e) => {
                    eprintln!("[menu] handshake failed: {:#}", e);
                    None
                }
            },
            Err(e) => {
                eprintln!("[menu] connect failed: {}", e);
                None
            }
        };

        // If we connected, do the MENU_OPEN / MENU_LIST exchange.
        let names: Vec<String> = if let Some(s) = &mut stream {
            match protocol::write_frame(s, protocol::TYPE_MENU_OPEN, &[]).await {
                Ok(()) => match protocol::read_frame(s).await {
                    Ok(Some((type_byte, payload))) if type_byte == protocol::TYPE_MENU_LIST => {
                        match protocol::decode_menu_list(&payload) {
                            Ok(names) => names,
                            Err(e) => {
                                eprintln!("[menu] decode failed: {:#}", e);
                                vec!["(invalid MENU_LIST)".to_string()]
                            }
                        }
                    }
                    Ok(Some((type_byte, _))) => {
                        eprintln!("[menu] unexpected response 0x{:02X}", type_byte);
                        vec!["(unexpected response)".to_string()]
                    }
                    Ok(None) => vec!["(connection closed)".to_string()],
                    Err(e) => {
                        eprintln!("[menu] read failed: {:#}", e);
                        vec!["(read failed)".to_string()]
                    }
                },
                Err(e) => {
                    eprintln!("[menu] write failed: {:#}", e);
                    vec!["(write failed)".to_string()]
                }
            }
        } else {
            vec!["No connection to receiver".to_string()]
        };

        let online = stream.is_some();
        let mut state = MenuState::new(names);

        // If we're offline, mark the entries as non-selectable by removing
        // the cursor's ability to do anything on confirm.
        self.draw_menu(&state);

        loop {
            if let Some(ev) = menu.pop_event() {
                match state.handle(ev) {
                    MenuAction::None => {}
                    MenuAction::Redraw => self.draw_menu(&state),
                    MenuAction::Confirm(idx) => {
                        if online {
                            // Existing MENU_SELECT logic.
                            if let Some(s) = &mut stream {
                                eprintln!("[menu] selecting index {}", idx);
                                protocol::write_frame(s, protocol::TYPE_MENU_SELECT, &[idx as u8])
                                    .await?;

                                let (type_byte, payload) = protocol::read_frame(s)
                                    .await?
                                    .ok_or_else(|| anyhow::anyhow!("receiver closed"))?;

                                match type_byte {
                                    protocol::TYPE_MENU_CONFIRMED => {
                                        eprintln!("[menu] confirmed {}", payload[0]);
                                    }
                                    protocol::TYPE_MENU_ERROR => {
                                        let msg = protocol::decode_menu_error(&payload)
                                            .unwrap_or_else(|_| "unknown".into());
                                        eprintln!("[menu] error: {}", msg);
                                    }
                                    other => eprintln!("[menu] unexpected 0x{:02X}", other),
                                }
                            }
                        } else {
                            eprintln!("[menu] confirm ignored: offline");
                        }
                        menu.in_menu.store(false, Ordering::SeqCst);
                        return Ok(());
                    }
                    MenuAction::Cancel => {
                        eprintln!("[menu] cancel");
                        if let Some(s) = &mut stream {
                            let _ = protocol::write_frame(s, protocol::TYPE_MENU_CLOSE, &[]).await;
                        }
                        menu.in_menu.store(false, Ordering::SeqCst);
                        return Ok(());
                    }
                    MenuAction::Quit => {
                        eprintln!("[menu] quit");
                        if let Some(s) = &mut stream {
                            let _ = protocol::write_frame(s, protocol::TYPE_APP_EXIT, &[]).await;
                        }
                        menu.quit_requested.store(true, Ordering::SeqCst);
                        menu.in_menu.store(false, Ordering::SeqCst);
                        return Ok(());
                    }
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(20)) => {}
                _ = send_interval.tick() => {
                    output.update();
                    *seq = seq.wrapping_add(1);
                    let report = self.create_report(
                        rgb30::ControllerReport::default(),
                        *seq,
                    );
                    if let Some(socket) = &self.socket {
                        let _ = socket.send(&self.auth.seal(&report)).await;
                    }
                }
            }
        }
    }

    fn draw_menu(&mut self, state: &MenuState) {
        if let Some(fb) = &mut self.fb {
            let _ = fb.draw_menu(&state.names, state.cursor);
        }
    }

    pub async fn run(&mut self, device_path: &str) -> anyhow::Result<()> {
        eprintln!("🎮 RGB30 Controller Sender (framebuffer)");
        eprintln!("📡 Target: {}", self.config.server_addr);
        eprintln!("📊 Send rate: {} Hz", self.config.send_rate_hz);
        eprintln!("🔌 Press Select+Start to open the menu");

        let event_stream = evdev::Device::open(device_path)?.into_event_stream()?;
        let menu = Arc::new(MenuShared::new());
        let publish_counter = Arc::new(AtomicU64::new(0));
        let (input, mut output) = triple_buffer::triple_buffer(&rgb30::ControllerReport::default());

        let thread_menu = menu.clone();
        let thread_publish_counter = publish_counter.clone();

        let event_thread = tokio::spawn(async move {
            let input_sender =
                InputSender::new(input, thread_menu, event_stream, thread_publish_counter);
            input_sender.run().await
        });

        let period = Duration::from_micros(1_000_000 / self.config.send_rate_hz);
        let start = tokio::time::Instant::now() + period;
        let mut send_interval = tokio::time::interval_at(start, period);
        send_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut reconnect_interval = tokio::time::interval(self.config.reconnect_interval);
        reconnect_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut heartbeat_interval = tokio::time::interval(Duration::from_millis(HEARTBEAT_MS));

        let mut menu_check = tokio::time::interval(Duration::from_millis(50));
        menu_check.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut last_in_menu = false;
        let mut menu_state: Option<MenuState> = None;

        let mut seq: u16 = 0;
        let mut consecutive_failures = 0;
        let mut heartbeat_failures = 0;

        let mut last_publish_count = publish_counter.load(Ordering::Relaxed);
        let mut last_fresh_publish = Instant::now();

        let mut heartbeat_buf = [0; 4];

        'main_loop: loop {
            // Fast shutdown check between iterations.
            if menu.quit_requested.load(Ordering::SeqCst) {
                eprintln!("[main] shutting down");
                break 'main_loop;
            }

            tokio::select! {
                // --- Send interval ---
                _ = send_interval.tick() => {
                    output.update();
                    let current = *output.output_buffer();

                    let count = publish_counter.load(Ordering::Relaxed);
                    if count != last_publish_count {
                        last_publish_count = count;
                        last_fresh_publish = Instant::now();
                    }

                    // Send a neutral report when the menu is open OR when
                    // the input is stale. This keeps the receiver's client
                    // timeout from firing while avoiding stale held input.
                    let in_menu = menu.in_menu.load(Ordering::Relaxed);
                    let stale = last_fresh_publish.elapsed() > STALE_INPUT_TIMEOUT;
                    let to_send = if in_menu || stale {
                        rgb30::ControllerReport::default()
                    } else {
                        current
                    };

                    seq = seq.wrapping_add(1);
                    let report = self.create_report(to_send, seq);

                    if let Some(socket) = &self.socket {
                        match socket.send(&self.auth.seal(&report)).await {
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

                // --- Menu check ---
                _ = menu_check.tick() => {
                    let in_menu = menu.in_menu.load(Ordering::Relaxed);

                    if in_menu && !last_in_menu {
                        eprintln!("[main] entering menu mode");

                        // Show a placeholder while connecting.
                        if let Some(fb) = &mut self.fb {
                            let _ = fb.draw_menu(&["Connecting...".to_string()], 0);
                        }

                        if let Err(e) = self
                            .run_menu(&menu, &mut send_interval, &mut output, &mut seq)
                            .await
                        {
                            eprintln!("[menu] error: {:#}", e);
                            menu.in_menu.store(false, Ordering::SeqCst);
                        }

                        // Restore the status display.
                        if let Some(current) = self.state {
                            let (r, g, b) = current.color();
                            if let Some(fb) = &mut self.fb {
                                let _ = fb.draw_status(r, g, b, current.label());
                            }
                        }
                    }

                    last_in_menu = in_menu;

                    if menu.quit_requested.load(Ordering::SeqCst) {
                        break 'main_loop;
                    }
                }

                // --- Heartbeat ---
                _ = heartbeat_interval.tick() => {
                    if menu.in_menu.load(Ordering::Relaxed) {
                        // In menu mode we still send UDP keepalives, but we
                        // don't require the receiver to reply. Reset the
                        // counter so the connection is healthy when the menu
                        // closes.
                        heartbeat_failures = 0;
                        continue;
                    }

                    if let Some(socket) = &self.socket {
                        let mut got_reply = false;
                        while socket.try_recv_from(&mut heartbeat_buf).is_ok() {
                            got_reply = true;
                        }

                        if got_reply {
                            heartbeat_failures = 0;
                            if self.state != Some(ConnectionState::Connected) {
                                eprintln!("✅ Connected to {}", self.config.server_addr);
                                self.switch_state(ConnectionState::Connected);
                            }
                        } else {
                            heartbeat_failures += 1;

                            if heartbeat_failures >= MAX_HEARTBEAR_FAILURES {
                                match self.state {
                                    Some(ConnectionState::Connected) => {
                                        eprintln!(
                                            "🔴 Too many heartbeat failures, disconnecting..."
                                        );
                                        self.socket = None;
                                        self.switch_state(ConnectionState::Disconnected);
                                    }
                                    _ => {
                                        self.socket = None;
                                    }
                                }
                                heartbeat_failures = 0;
                            }
                        }
                    }
                }

                // --- Reconnect ---
                _ = reconnect_interval.tick(), if self.socket.is_none() => {
                    self.try_connect(*output.output_buffer()).await;
                }
            }
        }

        event_thread.await?;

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

        if let Some(fb) = &mut self.fb {
            let (r, g, b) = new_state.color();
            let label = new_state.label();
            if let Err(e) = fb.draw_status(r, g, b, label) {
                eprintln!("⚠️  Framebuffer draw failed: {}", e);
            }
        }
    }

    async fn try_connect(&mut self, report: rgb30::ControllerReport) {
        if self.state != Some(ConnectionState::Connected) {
            self.switch_state(ConnectionState::Waiting);
        }

        match UdpSocket::bind("0.0.0.0:0").await {
            Ok(socket) => {
                if socket.connect(&*self.config.server_addr).await.is_ok() {
                    let first = self.create_report(report, 0);
                    let _ = socket.send(&self.auth.seal(&first)).await;
                    self.socket = Some(socket);
                    self.stats.reconnections += 1;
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

// --- Entry point -------------------------------------------------------

pub async fn run() -> anyhow::Result<()> {
    let mut controller_sender = ControllerSender::new(SenderConfig::new()?)
        .with_context(|| "Error opening controller sender")?;
    controller_sender.switch_state(ConnectionState::Waiting);

    let device_path = find_gamepad_device()?;
    controller_sender.run(device_path.to_str().unwrap()).await
}