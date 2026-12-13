#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    #[default]
    Waiting,
    Connected,
    Disconnected,
}

impl ConnectionState {
    pub fn color(self) -> (u8, u8, u8) {
        match self {
            Self::Waiting => (200, 140, 0),    // amber
            Self::Connected => (0, 200, 0),    // green
            Self::Disconnected => (200, 0, 0), // red
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "WAITING",
            Self::Connected => "CONNECTED",
            Self::Disconnected => "DISCONNECTED",
        }
    }
}