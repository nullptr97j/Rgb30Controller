use std::path::PathBuf;

use crate::auth::Auth;
use crate::protocol::{
    TYPE_APP_EXIT, TYPE_MENU_CLOSE, TYPE_MENU_CONFIRMED, TYPE_MENU_ERROR, TYPE_MENU_LIST, TYPE_MENU_OPEN, TYPE_MENU_SELECT, encode_menu_error, encode_menu_list, read_frame, write_frame
};

use anyhow::Context;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

/// Messages sent from the RGB30 to the receiver.
#[derive(Debug, Clone)]
pub enum ClientMessage {
    /// User pressed Select + Start; wants the menu.
    MenuOpen,
    /// User pressed B in the menu; close without selecting.
    MenuClose,
    /// User pressed A on an item.
    MenuSelect(u8),
    /// User pressed Start in the menu; quit the sender entirely.
    AppExit,
}

/// Messages sent from the receiver back to the RGB30.
#[derive(Debug, Clone)]
pub enum ServerMessage {
    /// Response to MenuOpen: the list of available configs.
    /// Entry 0 is always the synthetic "(default gamepad)" entry.
    MenuList(Vec<String>),
    /// Response to MenuSelect: the config was activated.
    MenuConfirmed(u8),
    /// Sent when something went wrong (bad config, serial port busy, etc).
    MenuError(String),
}

// --- ClientMessage parsing / ServerMessage serialization ---------------
fn parse_client_message(type_byte: u8, payload: &[u8]) -> anyhow::Result<ClientMessage> {
    match type_byte {
        TYPE_MENU_OPEN => {
            if !payload.is_empty() {
                anyhow::bail!("MENU_OPEN expects empty payload");
            }
            Ok(ClientMessage::MenuOpen)
        }
        TYPE_MENU_CLOSE => {
            if !payload.is_empty() {
                anyhow::bail!("MENU_CLOSE expects empty payload");
            }
            Ok(ClientMessage::MenuClose)
        }
        TYPE_MENU_SELECT => {
            if payload.len() != 1 {
                anyhow::bail!("MENU_SELECT expects 1 byte payload, got {}", payload.len());
            }
            Ok(ClientMessage::MenuSelect(payload[0]))
        }
        TYPE_APP_EXIT => {
            if !payload.is_empty() {
                anyhow::bail!("APP_EXIT expects empty payload");
            }
            Ok(ClientMessage::AppExit)
        }
        other => anyhow::bail!("unknown client message type 0x{:02X}", other),
    }
}

fn serialize_server_message(msg: &ServerMessage) -> (u8, Vec<u8>) {
    match msg {
        ServerMessage::MenuList(names) => (TYPE_MENU_LIST, encode_menu_list(names)),
        ServerMessage::MenuConfirmed(index) => (TYPE_MENU_CONFIRMED, vec![*index]),
        ServerMessage::MenuError(text) => (TYPE_MENU_ERROR, encode_menu_error(text)),
    }
}

// --- Control channel events --------------------------------------------

/// Events sent from the control listener to the main receiver loop.
///
/// Each event carries a `reply` sender: the main loop uses it to send
/// a `ServerMessage` back to the specific connection that triggered the
/// event. When the connection closes, the reply sender's receiver side
/// drops, and any send fails silently.
#[derive(Debug)]
pub enum ControlEvent {
    MenuOpen {
        reply: mpsc::Sender<ServerMessage>,
    },
    MenuClose,
    MenuSelect {
        index: u8,
        reply: mpsc::Sender<ServerMessage>,
    },
    AppExit,
}

// --- Config scanning ---------------------------------------------------

/// Scan a directory for `.conf` files and return their names, sorted.
/// The synthetic "(default gamepad)" entry is added by the caller; this
/// function only reports actual files on disk.
pub fn scan_config_names(dir: &PathBuf) -> anyhow::Result<Vec<String>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)
        .with_context(|| format!("Failed to read config dir {}", dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|e| e == "conf") {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                names.push(name.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}

// --- Listener ----------------------------------------------------------

/// Run the control listener. Accepts TCP connections on `CONTROL_PORT`
/// and forwards parsed `ClientMessage`s to the main loop via `events_tx`.
///
/// Each accepted connection spawns a task that:
///   1. Reads frames in a loop
///   2. Parses them into `ClientMessage`
///   3. Forwards them as `ControlEvent` with a per-connection reply channel
///   4. Writes any responses received on that reply channel back to the socket
///
/// The listener never exits unless an unrecoverable error occurs (e.g.,
/// the port is already in use). Normal operation is a steady accept loop.
pub async fn control_listener(
    bind_addr: &str,
    events_tx: mpsc::Sender<ControlEvent>,
    auth: Auth,
) -> anyhow::Result<()> {
    let listener = TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("Failed to bind control listener to {}", bind_addr))?;

    eprintln!("🎛️  Control listener on {}", bind_addr);

    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("[control] accept error: {}", e);
                continue;
            }
        };

        eprintln!("[control] connection from {}", peer);
        let events_tx = events_tx.clone();
        let auth = auth.clone();

        tokio::spawn(async move {
            if let Err(e) = handle_connection(stream, events_tx, auth).await {
                eprintln!("[control] connection from {} ended: {}", peer, e);
            } else {
                eprintln!("[control] connection from {} closed", peer);
            }
        });
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    events_tx: mpsc::Sender<ControlEvent>,
    auth: Auth,
) -> anyhow::Result<()> {
    crate::protocol::server_handshake(&mut stream, &auth)
        .await
        .context("control handshake failed")?;
    // Each connection has its own reply channel. The main loop uses
    // the sender side (embedded in each ControlEvent) to send responses
    // back, and this task reads from the receiver side and writes them
    // to the socket.
    let (reply_tx, mut reply_rx) = mpsc::channel::<ServerMessage>(4);

    loop {
        tokio::select! {
            // Read the next frame from the client.
            frame = read_frame(&mut stream) => {
                match frame {
                    Ok(Some((type_byte, payload))) => {
                        match parse_client_message(type_byte, &payload) {
                            Ok(ClientMessage::MenuOpen) => {
                                eprintln!("[control] MENU_OPEN");
                                if events_tx
                                    .send(ControlEvent::MenuOpen { reply: reply_tx.clone() })
                                    .await
                                    .is_err()
                                {
                                    // Main loop is gone; nothing to do.
                                    return Ok(());
                                }
                            }
                            Ok(ClientMessage::MenuClose) => {
                                eprintln!("[control] MENU_CLOSE");
                                let _ = events_tx.send(ControlEvent::MenuClose).await;
                            }
                            Ok(ClientMessage::MenuSelect(index)) => {
                                eprintln!("[control] MENU_SELECT({})", index);
                                if events_tx
                                    .send(ControlEvent::MenuSelect {
                                        index,
                                        reply: reply_tx.clone(),
                                    })
                                    .await
                                    .is_err()
                                {
                                    return Ok(());
                                }
                            }
                            Ok(ClientMessage::AppExit) => {
                                eprintln!("[control] APP_EXIT");
                                let _ = events_tx.send(ControlEvent::AppExit).await;
                            }
                            Err(e) => {
                                eprintln!("[control] parse error: {}", e);
                                let (t, p) = serialize_server_message(
                                    &ServerMessage::MenuError(format!("parse error: {}", e)),
                                );
                                let _ = write_frame(&mut stream, t, &p).await;
                                return Ok(());
                            }
                        }
                    }
                    Ok(None) => {
                        // Clean EOF; the sender closed the connection.
                        return Ok(());
                    }
                    Err(e) => {
                        return Err(e);
                    }
                }
            }

            // Send a pending reply back to the client.
            Some(msg) = reply_rx.recv() => {
                let (type_byte, payload) = serialize_server_message(&msg);
                if let Err(e) = write_frame(&mut stream, type_byte, &payload).await {
                    eprintln!("[control] failed to write reply: {}", e);
                    return Ok(());
                }
            }
        }
    }
}