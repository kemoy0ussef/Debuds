use debuds_core::transport::BluetoothAddress;

#[allow(dead_code)]
const TARGET_DEVICE_NAME: &str = "redmi buds 6 play";

/// Converts a canonical `BluetoothAddress` (`AA:BB:CC:DD:EE:FF`) into Linux kernel
/// `sockaddr_rc.rc_bdaddr` byte order (reversed: `[FF, EE, DD, CC, BB, AA]`).
#[allow(dead_code)]
pub const fn bdaddr_from_bluetooth_address(addr: BluetoothAddress) -> [u8; 6] {
    let b = addr.0;
    [b[5], b[4], b[3], b[2], b[1], b[0]]
}

/// Converts a Linux kernel `sockaddr_rc.rc_bdaddr` back into canonical `BluetoothAddress`.
#[allow(dead_code)]
pub const fn bluetooth_address_from_bdaddr(bdaddr: [u8; 6]) -> BluetoothAddress {
    BluetoothAddress([
        bdaddr[5], bdaddr[4], bdaddr[3], bdaddr[2], bdaddr[1], bdaddr[0],
    ])
}

/// Checks whether a BlueZ `Device1` Name/Alias matches `"redmi buds 6 play"` case-insensitively.
/// Returns `Some(true)` for an exact match, `Some(false)` for a substring match, or `None`.
#[allow(dead_code)]
pub fn parse_bluez_device_match(name: Option<&str>, alias: Option<&str>) -> Option<bool> {
    let mut matched = false;
    for candidate in [name, alias].into_iter().flatten() {
        let lower = candidate.trim().to_ascii_lowercase();
        if lower == TARGET_DEVICE_NAME {
            return Some(true);
        }
        if lower.contains(TARGET_DEVICE_NAME) {
            matched = true;
        }
    }
    if matched { Some(false) } else { None }
}

/// Maps XDG Desktop Portal `org.freedesktop.appearance` `color-scheme` uint32:
/// `1` = prefer dark (`Some(true)`), `2` = prefer light (`Some(false)`), `0` = no preference (`None`).
#[allow(dead_code)]
pub const fn parse_portal_color_scheme(value: u32) -> Option<bool> {
    match value {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bdaddr_reverses_bytes_roundtrip() {
        let addr = BluetoothAddress([0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
        let bdaddr = bdaddr_from_bluetooth_address(addr);
        assert_eq!(bdaddr, [0xFF, 0xEE, 0xDD, 0xCC, 0xBB, 0xAA]);
        assert_eq!(bluetooth_address_from_bdaddr(bdaddr), addr);
    }

    #[test]
    fn bluez_device_matcher_distinguishes_exact_substring_and_non_match() {
        assert_eq!(
            parse_bluez_device_match(Some("Redmi Buds 6 Play"), None),
            Some(true)
        );
        assert_eq!(
            parse_bluez_device_match(Some("Other"), Some("  REDMI BUDS 6 PLAY  ")),
            Some(true)
        );
        assert_eq!(
            parse_bluez_device_match(Some("Kareem's Redmi Buds 6 Play"), None),
            Some(false)
        );
        assert_eq!(
            parse_bluez_device_match(Some("Redmi Buds 5 Pro"), Some("Headphones")),
            None
        );
        assert_eq!(parse_bluez_device_match(None, None), None);
    }

    #[test]
    fn portal_color_scheme_maps_prefer_dark_light_and_default() {
        assert_eq!(parse_portal_color_scheme(1), Some(true));
        assert_eq!(parse_portal_color_scheme(2), Some(false));
        assert_eq!(parse_portal_color_scheme(0), None);
        assert_eq!(parse_portal_color_scheme(99), None);
    }
}
