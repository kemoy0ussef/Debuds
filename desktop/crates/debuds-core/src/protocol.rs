use crate::model::EarbudBattery;

pub const PREAMBLE: [u8; 3] = [0xFE, 0xDC, 0xBA];
pub const TRAILER: u8 = 0xEF;

pub const DIR_SETUP: u8 = 0x04;
pub const DIR_HOST_CMD: u8 = 0xC4;
pub const DIR_HANDSHAKE_ACK: u8 = 0xC7;

pub const SUB_DEVICE_INFO: u8 = 0x02;
pub const SUB_HANDSHAKE_ACK: u8 = 0xF4;
pub const SUB_AUDIO_SETTINGS: u8 = 0xF2;

pub const HANDSHAKE_REQUEST: [u8; 11] = [
    0xFE, 0xDC, 0xBA, 0x04, 0x51, 0x00, 0x03, 0x00, 0x03, 0x01, 0xEF,
];

pub const HANDSHAKE_ACK_SIGNATURE: [u8; 3] = [0x03, 0x00, 0x07];

pub const BATTERY_REQUEST: [u8; 13] = [
    0xFE, 0xDC, 0xBA, 0xC4, 0x02, 0x00, 0x05, 0x0B, 0xFF, 0xFF, 0xFF, 0xFF, 0xEF,
];

const TAG_BATTERY_STATUS: u8 = 0x07;
const HEADER_LEN: usize = 7;
const MAX_PAYLOAD_LEN: usize = 1024;
pub const MAX_BUFFER_LEN: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub direction: u8,
    pub subsystem: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatterySlot {
    Disconnected,
    Connected(EarbudBattery),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TelemetryReading {
    pub left: Option<EarbudBattery>,
    pub right: Option<EarbudBattery>,
    pub case_slot: BatterySlot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeFrame {
    Ack,
    Telemetry(TelemetryReading),
}

#[derive(Debug, Default)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
    read_offset: usize,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self {
            buffer: Vec::with_capacity(512),
            read_offset: 0,
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<Frame> {
        if self.read_offset > 0 {
            self.compact();
        }

        if self.buffer.len().saturating_add(chunk.len()) > MAX_BUFFER_LEN {
            if chunk.len() >= MAX_BUFFER_LEN {
                self.buffer.clear();
                let start = chunk.len() - MAX_BUFFER_LEN;
                self.buffer.extend_from_slice(&chunk[start..]);
            } else {
                let tail_keep = trailing_preamble_prefix_len(&self.buffer);
                let max_keep = MAX_BUFFER_LEN - chunk.len();
                let keep = tail_keep.min(max_keep);
                let drop_len = self.buffer.len().saturating_sub(keep);
                if drop_len > 0 {
                    self.buffer.copy_within(drop_len.., 0);
                    self.buffer.truncate(keep);
                }
                self.buffer.extend_from_slice(chunk);
            }
        } else {
            self.buffer.extend_from_slice(chunk);
        }

        debug_assert!(self.buffer.len() <= MAX_BUFFER_LEN);

        let mut frames = Vec::new();

        loop {
            let unread = &self.buffer[self.read_offset..];
            let Some(preamble_idx) = find_preamble(unread) else {
                // Keep up to 2 trailing bytes in case `FE` or `FE DC` spans reads.
                let tail_keep = trailing_preamble_prefix_len(unread);
                self.read_offset = self.buffer.len().saturating_sub(tail_keep);
                break;
            };

            if preamble_idx > 0 {
                self.read_offset += preamble_idx;
            }

            let unread = &self.buffer[self.read_offset..];
            if unread.len() < HEADER_LEN {
                break;
            }

            let payload_len = u16::from_be_bytes([unread[5], unread[6]]) as usize;
            if payload_len > MAX_PAYLOAD_LEN {
                self.read_offset += 1;
                continue;
            }

            let total_len = HEADER_LEN + payload_len + 1;
            if unread.len() < total_len {
                break;
            }

            if unread[HEADER_LEN + payload_len] != TRAILER {
                self.read_offset += 1;
                continue;
            }

            let frame = Frame {
                direction: unread[3],
                subsystem: unread[4],
                payload: unread[HEADER_LEN..HEADER_LEN + payload_len].to_vec(),
            };
            self.read_offset += total_len;
            frames.push(frame);
        }

        self.compact();
        frames
    }

    fn compact(&mut self) {
        if self.read_offset == 0 {
            return;
        }
        if self.read_offset >= self.buffer.len() {
            self.buffer.clear();
        } else {
            self.buffer.copy_within(self.read_offset.., 0);
            self.buffer.truncate(self.buffer.len() - self.read_offset);
        }
        self.read_offset = 0;
    }
}

fn find_preamble(buf: &[u8]) -> Option<usize> {
    buf.windows(PREAMBLE.len()).position(|w| w == PREAMBLE)
}

fn trailing_preamble_prefix_len(buf: &[u8]) -> usize {
    if buf.ends_with(&PREAMBLE[..2]) {
        2
    } else if buf.ends_with(&PREAMBLE[..1]) {
        1
    } else {
        0
    }
}

pub fn encode_low_latency_command(counter: u8, enabled: bool) -> [u8; 13] {
    [
        PREAMBLE[0],
        PREAMBLE[1],
        PREAMBLE[2],
        DIR_HOST_CMD,
        SUB_AUDIO_SETTINGS,
        0x00,
        0x05,
        counter,
        0x03,
        0x00,
        0x2F,
        u8::from(enabled),
        TRAILER,
    ]
}

pub fn is_handshake_response(frame: &Frame) -> bool {
    frame.direction == DIR_HANDSHAKE_ACK
        && frame.subsystem == SUB_HANDSHAKE_ACK
        && frame.payload.len() >= 4
        && frame.payload[1..4] == HANDSHAKE_ACK_SIGNATURE
}

pub fn classify_handshake_frame(frame: &Frame) -> Option<HandshakeFrame> {
    if is_handshake_response(frame) {
        return Some(HandshakeFrame::Ack);
    }
    parse_battery_telemetry(frame).map(HandshakeFrame::Telemetry)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LowLatencyAck {
    Accepted,
    Rejected,
}

pub fn parse_low_latency_ack(frame: &Frame, expected_counter: u8) -> Option<LowLatencyAck> {
    if frame.direction != DIR_SETUP || frame.subsystem != SUB_AUDIO_SETTINGS {
        return None;
    }
    if frame.payload.len() != 2 || frame.payload[1] != expected_counter {
        return None;
    }
    if frame.payload[0] == 0x00 {
        Some(LowLatencyAck::Accepted)
    } else {
        Some(LowLatencyAck::Rejected)
    }
}

pub fn parse_battery_telemetry(frame: &Frame) -> Option<TelemetryReading> {
    if frame.direction != DIR_SETUP || frame.subsystem != SUB_DEVICE_INFO {
        return None;
    }
    if frame.payload.len() < 2 || frame.payload[0] != 0x00 {
        return None;
    }

    let mut cursor = 2usize;
    while cursor < frame.payload.len() {
        let entry_len = frame.payload[cursor] as usize;
        if entry_len < 1 {
            return None;
        }
        let next_cursor = cursor.checked_add(1)?.checked_add(entry_len)?;
        if next_cursor > frame.payload.len() {
            return None;
        }

        let tag = frame.payload[cursor + 1];
        let value = &frame.payload[cursor + 2..next_cursor];

        if tag == TAG_BATTERY_STATUS && entry_len == 4 {
            let left = match decode_battery_byte(value[0])? {
                BatterySlot::Disconnected => None,
                BatterySlot::Connected(b) => Some(b),
            };
            let right = match decode_battery_byte(value[1])? {
                BatterySlot::Disconnected => None,
                BatterySlot::Connected(b) => Some(b),
            };
            let case_slot = decode_battery_byte(value[2])?;
            return Some(TelemetryReading {
                left,
                right,
                case_slot,
            });
        }

        cursor = next_cursor;
    }

    None
}

pub fn decode_battery_byte(raw: u8) -> Option<BatterySlot> {
    if raw == 0xFF {
        return Some(BatterySlot::Disconnected);
    }
    let percentage = raw & 0x7F;
    if percentage > 100 {
        return None;
    }
    Some(BatterySlot::Connected(EarbudBattery {
        percentage,
        is_charging: (raw & 0x80) != 0,
    }))
}
