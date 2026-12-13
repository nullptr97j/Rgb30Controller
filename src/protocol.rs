//! Shared wire protocol for the control channel between the RGB30
//! sender and the PC receiver.
//!
//! The control channel runs over TCP on `CONTROL_PORT`. Each message is
//! framed as:
//!
//! ```text
//! [u32 length BE][u8 type][payload...]
//! ```
//!
//! `length` counts the type byte and payload, but not the four length
//! bytes themselves. Frames are capped at `MAX_FRAME_SIZE` to catch
//! protocol violations early.

use crate::auth::{Auth, NONCE_LEN, TAG_LEN, random_nonce};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// TCP port for the control channel.
pub const CONTROL_PORT: u16 = 4041;

/// Receiver side: send a nonce, expect its keyed tag back.
pub async fn server_handshake(stream: &mut TcpStream, auth: &Auth) -> anyhow::Result<()> {
    let nonce = random_nonce()?;
    stream.write_all(&nonce).await?;
    let mut reply = [0u8; TAG_LEN];
    tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut reply)).await??;
    if !auth.verify(&nonce, &reply) {
        anyhow::bail!("bad handshake");
    }
    Ok(())
}

/// Sender side: answer the receiver's nonce.
pub async fn client_handshake(stream: &mut TcpStream, auth: &Auth) -> anyhow::Result<()> {
    let mut nonce = [0u8; NONCE_LEN];
    tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut nonce)).await??;
    stream.write_all(&auth.tag(&nonce)).await?;
    Ok(())
}

/// Maximum accepted frame size. Anything larger is a bug or attack;
/// the connection is closed rather than allocating for it.
pub const MAX_FRAME_SIZE: u32 = 4096;

// --- Client -> Server message types ------------------------------------

pub const TYPE_MENU_OPEN:   u8 = 0x01;
pub const TYPE_MENU_CLOSE:  u8 = 0x02;
pub const TYPE_MENU_SELECT: u8 = 0x03;
pub const TYPE_APP_EXIT:    u8 = 0x04;

// --- Server -> Client message types ------------------------------------

pub const TYPE_MENU_LIST:      u8 = 0x81;
pub const TYPE_MENU_CONFIRMED: u8 = 0x82;
pub const TYPE_MENU_ERROR:     u8 = 0x83;

// --- Frame I/O ---------------------------------------------------------

/// Read one frame from `stream`, returning `(type_byte, payload)`.
///
/// Returns `Ok(None)` on clean EOF at a frame boundary (i.e., the peer
/// closed the connection between frames). Returns `Err` for I/O errors
/// or malformed frames.
pub async fn read_frame(stream: &mut TcpStream) -> anyhow::Result<Option<(u8, Vec<u8>)>> {
    let mut len_buf = [0u8; 4];
    match stream.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_be_bytes(len_buf);

    if len == 0 {
        anyhow::bail!("zero-length frame");
    }
    if len > MAX_FRAME_SIZE {
        anyhow::bail!("frame too large: {} bytes", len);
    }

    let mut buf = vec![0u8; len as usize];
    stream.read_exact(&mut buf).await?;

    let type_byte = buf[0];
    let payload = buf[1..].to_vec();
    Ok(Some((type_byte, payload)))
}

/// Write one frame to `stream` with the given type byte and payload.
pub async fn write_frame(
    stream: &mut TcpStream,
    type_byte: u8,
    payload: &[u8],
) -> anyhow::Result<()> {
    let len = (1 + payload.len()) as u32;
    let mut frame = Vec::with_capacity(4 + len as usize);
    frame.extend_from_slice(&len.to_be_bytes());
    frame.push(type_byte);
    frame.extend_from_slice(payload);
    stream.write_all(&frame).await?;
    stream.flush().await?;
    Ok(())
}

// --- Menu list encoding -------------------------------------------------

/// Encode a list of menu entry names into the payload format used by
/// `TYPE_MENU_LIST`. The first byte is the count; then for each entry,
/// one length byte followed by that many UTF-8 bytes.
///
/// Names longer than 255 bytes are truncated.
pub fn encode_menu_list(names: &[String]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.push(names.len().min(255) as u8);
    for name in names.iter().take(255) {
        let bytes = name.as_bytes();
        let len = bytes.len().min(255);
        payload.push(len as u8);
        payload.extend_from_slice(&bytes[..len]);
    }
    payload
}

/// Decode the payload of a `TYPE_MENU_LIST` frame into a list of names.
pub fn decode_menu_list(payload: &[u8]) -> anyhow::Result<Vec<String>> {
    if payload.is_empty() {
        anyhow::bail!("MENU_LIST payload is empty");
    }
    let count = payload[0] as usize;
    let mut names = Vec::with_capacity(count);
    let mut i = 1;

    for n in 0..count {
        if i >= payload.len() {
            anyhow::bail!("MENU_LIST truncated at entry {}", n);
        }
        let len = payload[i] as usize;
        i += 1;
        if i + len > payload.len() {
            anyhow::bail!("MENU_LIST entry {} truncated", n);
        }
        let name = std::str::from_utf8(&payload[i..i + len])
            .map_err(|e| anyhow::anyhow!("MENU_LIST entry {} not UTF-8: {}", n, e))?
            .to_string();
        i += len;
        names.push(name);
    }

    Ok(names)
}

// --- Error encoding -----------------------------------------------------

/// Encode an error string into the payload format used by `TYPE_MENU_ERROR`.
/// The first byte is the length, followed by that many UTF-8 bytes.
///
/// Strings longer than 255 bytes are truncated.
pub fn encode_menu_error(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let len = bytes.len().min(255);
    let mut payload = Vec::with_capacity(1 + len);
    payload.push(len as u8);
    payload.extend_from_slice(&bytes[..len]);
    payload
}

/// Decode the payload of a `TYPE_MENU_ERROR` frame into a string.
pub fn decode_menu_error(payload: &[u8]) -> anyhow::Result<String> {
    if payload.is_empty() {
        anyhow::bail!("MENU_ERROR payload is empty");
    }
    let len = payload[0] as usize;
    if 1 + len > payload.len() {
        anyhow::bail!("MENU_ERROR payload truncated");
    }
    Ok(String::from_utf8_lossy(&payload[1..1 + len]).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_menu_list() {
        let names = vec![
            "(default gamepad)".to_string(),
            "alex.conf".to_string(),
            "sony.conf".to_string(),
        ];
        let encoded = encode_menu_list(&names);
        let decoded = decode_menu_list(&encoded).unwrap();
        assert_eq!(decoded, names);
    }

    #[test]
    fn roundtrip_menu_error() {
        let text = "something failed";
        let encoded = encode_menu_error(text);
        let decoded = decode_menu_error(&encoded).unwrap();
        assert_eq!(decoded, text);
    }

    #[test]
    fn reject_truncated_menu_list() {
        // count = 2, but only one entry is present
        let payload = vec![2u8, 4, b'a', b'b', b'c', b'd'];
        assert!(decode_menu_list(&payload).is_err());
    }
}