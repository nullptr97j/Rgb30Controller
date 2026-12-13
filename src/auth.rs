use crate::rgb30::ControllerReport;

pub const TAG_LEN: usize = 8;
pub const NONCE_LEN: usize = 16;
pub const REPORT_LEN: usize = core::mem::size_of::<ControllerReport>();
pub const PACKET_LEN: usize = REPORT_LEN + TAG_LEN;

#[derive(Clone)]
pub struct Auth {
    key: [u8; 32],
}

impl Auth {
    pub fn from_secret(secret: &str) -> anyhow::Result<Self> {
        anyhow::ensure!(
            secret.len() >= 16,
            "CONTROLLER_SECRET must be at least 16 characters"
        );
        Ok(Self {
            key: blake3::derive_key("rgb30-controller v1", secret.as_bytes()),
        })
    }

    pub fn tag(&self, data: &[u8]) -> [u8; TAG_LEN] {
        let hash = blake3::keyed_hash(&self.key, data);
        let mut out = [0u8; TAG_LEN];
        out.copy_from_slice(&hash.as_bytes()[..TAG_LEN]);
        out
    }

    /// Constant-time comparison.
    pub fn verify(&self, data: &[u8], tag: &[u8]) -> bool {
        let expected = self.tag(data);
        tag.len() == TAG_LEN
            && expected.iter().zip(tag).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
    }

    pub fn seal(&self, report: &ControllerReport) -> [u8; PACKET_LEN] {
        let mut out = [0u8; PACKET_LEN];
        out[..REPORT_LEN].copy_from_slice(bytemuck::bytes_of(report));
        let tag = self.tag(&out[..REPORT_LEN]);
        out[REPORT_LEN..].copy_from_slice(&tag);
        out
    }

    pub fn open(&self, packet: &[u8]) -> Option<ControllerReport> {
        if packet.len() != PACKET_LEN {
            return None;
        }
        let (body, tag) = packet.split_at(REPORT_LEN);
        if !self.verify(body, tag) {
            return None;
        }
        Some(bytemuck::pod_read_unaligned(body))
    }
}

pub fn random_nonce() -> anyhow::Result<[u8; NONCE_LEN]> {
    use std::io::Read;
    let mut nonce = [0u8; NONCE_LEN];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut nonce)?;
    Ok(nonce)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(s: &str) -> Auth {
        Auth::from_secret(s).unwrap()
    }

    #[test]
    fn roundtrip() {
        let a = auth("0123456789abcdef");
        let r = ControllerReport { seq: 7, ..Default::default() };
        assert!(a.open(&a.seal(&r)).unwrap() == r);
    }

    #[test]
    fn rejects_tampering() {
        let a = auth("0123456789abcdef");
        let mut p = a.seal(&Default::default());
        p[3] ^= 1;
        assert!(a.open(&p).is_none());
    }

    #[test]
    fn rejects_wrong_key_and_length() {
        let p = auth("0123456789abcdef").seal(&Default::default());
        assert!(auth("fedcba9876543210").open(&p).is_none());
        assert!(auth("0123456789abcdef").open(&p[..8]).is_none());
    }

    #[test]
    fn short_secret_rejected() {
        assert!(Auth::from_secret("short").is_err());
    }
}