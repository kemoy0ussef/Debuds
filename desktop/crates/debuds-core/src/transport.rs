use std::fmt;
use std::future::Future;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use tokio::sync::mpsc;

use crate::model::DisconnectedReason;

/// 6-byte Bluetooth MAC address stored in canonical display order (`AA:BB:CC:DD:EE:FF`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BluetoothAddress(pub [u8; 6]);

impl BluetoothAddress {
    /// Converts a Windows `SOCKADDR_BTH::btAddr` (`u64` where `0x0000_AABB_CCDD_EEFF`
    /// represents `AA:BB:CC:DD:EE:FF`) into a canonical `BluetoothAddress`.
    pub const fn from_u64_le(raw: u64) -> Self {
        let b = raw.to_le_bytes();
        Self([b[5], b[4], b[3], b[2], b[1], b[0]])
    }

    /// Converts into a Windows `SOCKADDR_BTH::btAddr` (`u64`).
    pub const fn to_u64_le(self) -> u64 {
        let b = self.0;
        u64::from_le_bytes([b[5], b[4], b[3], b[2], b[1], b[0], 0, 0])
    }

    pub const fn as_bytes(&self) -> &[u8; 6] {
        &self.0
    }
}

impl fmt::Display for BluetoothAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [b0, b1, b2, b3, b4, b5] = self.0;
        write!(f, "{b0:02X}:{b1:02X}:{b2:02X}:{b3:02X}:{b4:02X}:{b5:02X}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseBluetoothAddressError;

impl fmt::Display for ParseBluetoothAddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid Bluetooth MAC address (expected AA:BB:CC:DD:EE:FF)")
    }
}

impl std::error::Error for ParseBluetoothAddressError {}

impl FromStr for BluetoothAddress {
    type Err = ParseBluetoothAddressError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.split(':');
        let mut bytes = [0u8; 6];
        for slot in &mut bytes {
            let part = parts.next().ok_or(ParseBluetoothAddressError)?;
            if part.len() != 2 {
                return Err(ParseBluetoothAddressError);
            }
            *slot = u8::from_str_radix(part, 16).map_err(|_| ParseBluetoothAddressError)?;
        }
        if parts.next().is_some() {
            return Err(ParseBluetoothAddressError);
        }
        Ok(Self(bytes))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Bytes(Vec<u8>),
    Disconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportSignal {
    WakeReconnect,
    SystemSuspend,
    SystemResume,
    SystemThemeChanged { is_dark: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportProbe {
    Ready { targets: Vec<BluetoothAddress> },
    Unavailable(DisconnectedReason),
}

pub trait RfcommStream: Send + Sync + 'static {
    fn write_all(&self, data: &[u8]) -> impl Future<Output = Result<(), ()>> + Send;
    fn close(&self) -> impl Future<Output = ()> + Send;
}

pub trait BluetoothTransport: Send + Sync + 'static {
    type Stream: RfcommStream;

    fn subscribe_signals(&self) -> mpsc::UnboundedReceiver<TransportSignal>;

    fn probe(&self) -> impl Future<Output = TransportProbe> + Send;

    fn open(
        &self,
        addr: BluetoothAddress,
        cancel: &Arc<AtomicBool>,
    ) -> impl Future<
        Output = Result<(Self::Stream, mpsc::UnboundedReceiver<StreamEvent>), DisconnectedReason>,
    > + Send;

    fn shutdown_sync(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_address_u64_le_and_display_roundtrip() {
        let raw: u64 = 0x0000_AABB_CCDD_EEFF;
        let addr = BluetoothAddress::from_u64_le(raw);
        assert_eq!(addr.as_bytes(), &[0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
        assert_eq!(addr.to_string(), "AA:BB:CC:DD:EE:FF");
        assert_eq!(addr.to_u64_le(), raw);

        let parsed: BluetoothAddress = "aa:bb:cc:dd:ee:ff".parse().expect("parse mac");
        assert_eq!(parsed, addr);

        assert!("AA:BB:CC:DD:EE".parse::<BluetoothAddress>().is_err());
        assert!("AA:BB:CC:DD:EE:FF:00".parse::<BluetoothAddress>().is_err());
        assert!("GG:BB:CC:DD:EE:FF".parse::<BluetoothAddress>().is_err());
    }
}
