use std::fs;
use std::path::PathBuf;

use debuds_core::model::EarbudBattery;
use debuds_core::protocol::{
    BATTERY_REQUEST, BatterySlot, Frame, FrameDecoder, HANDSHAKE_REQUEST, HandshakeFrame,
    LowLatencyAck, MAX_BUFFER_LEN, classify_handshake_frame, decode_battery_byte,
    encode_low_latency_command, is_handshake_response, parse_battery_telemetry,
    parse_low_latency_ack,
};
use serde_json::Value;

fn load_vectors() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("protocol-vectors")
        .join("vectors.json");
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("valid vectors.json")
}

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    let clean: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
    assert_eq!(clean.len() % 2, 0, "odd hex length: {clean}");
    (0..clean.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).expect("valid hex byte"))
        .collect()
}

fn hex_to_byte(hex: &str) -> u8 {
    u8::from_str_radix(hex.trim(), 16).expect("valid single hex byte")
}

fn assert_bud_matches(expected: &Value, actual: Option<EarbudBattery>) {
    if expected["connected"].as_bool().expect("connected bool") {
        let bud = actual.expect("expected connected earbud");
        assert_eq!(
            bud.percentage,
            expected["percentage"].as_u64().expect("percentage") as u8
        );
        assert_eq!(
            bud.is_charging,
            expected["is_charging"].as_bool().expect("is_charging")
        );
    } else {
        assert_eq!(actual, None);
    }
}

fn assert_slot_matches(expected: &Value, actual: BatterySlot) {
    if expected["connected"].as_bool().expect("connected bool") {
        match actual {
            BatterySlot::Connected(bud) => {
                assert_eq!(
                    bud.percentage,
                    expected["percentage"].as_u64().expect("percentage") as u8
                );
                assert_eq!(
                    bud.is_charging,
                    expected["is_charging"].as_bool().expect("is_charging")
                );
            }
            BatterySlot::Disconnected => panic!("expected connected case slot"),
        }
    } else {
        assert_eq!(actual, BatterySlot::Disconnected);
    }
}

#[test]
fn matches_handshake_and_battery_request_vectors() {
    let vectors = load_vectors();
    assert_eq!(
        hex_to_bytes(vectors["handshake_request"].as_str().expect("handshake")),
        HANDSHAKE_REQUEST
    );
    assert_eq!(
        hex_to_bytes(vectors["battery_request"].as_str().expect("battery")),
        BATTERY_REQUEST
    );
}

#[test]
fn decodes_spec_handshake_ack_vector() {
    let vectors = load_vectors();
    let mut decoder = FrameDecoder::new();
    let frames = decoder.push(&hex_to_bytes(
        vectors["handshake_ack_spec"].as_str().expect("ack spec"),
    ));
    assert_eq!(frames.len(), 1);
    assert!(is_handshake_response(&frames[0]));
    assert_eq!(
        classify_handshake_frame(&frames[0]),
        Some(HandshakeFrame::Ack)
    );
}

#[test]
fn validates_relaxed_and_negative_handshake_ack_vectors() {
    let vectors = load_vectors();
    let cases = vectors["handshake_ack_relaxed"]
        .as_array()
        .expect("relaxed cases");
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let frame = Frame {
            direction: hex_to_byte(case["dir"].as_str().expect("dir")),
            subsystem: hex_to_byte(case["sub"].as_str().expect("sub")),
            payload: hex_to_bytes(case["payload"].as_str().expect("payload")),
        };
        let expected_ack = case["expected_ack"].as_bool().expect("expected_ack");
        assert_eq!(
            is_handshake_response(&frame),
            expected_ack,
            "case '{name}' is_handshake_response"
        );
        assert_eq!(
            classify_handshake_frame(&frame),
            if expected_ack {
                Some(HandshakeFrame::Ack)
            } else {
                None
            },
            "case '{name}' classify_handshake_frame"
        );
    }
}

#[test]
fn decodes_spec_62_byte_telemetry_vector_and_fallback() {
    let vectors = load_vectors();
    let obj = &vectors["telemetry_spec_62_byte"];
    let raw = hex_to_bytes(obj["hex"].as_str().expect("hex"));
    assert_eq!(raw.len(), 62);

    let mut decoder = FrameDecoder::new();
    let frames = decoder.push(&raw);
    assert_eq!(frames.len(), 1);

    let reading = parse_battery_telemetry(&frames[0]).expect("valid telemetry");
    let expected = &obj["expected"];
    assert_bud_matches(&expected["left"], reading.left);
    assert_bud_matches(&expected["right"], reading.right);
    assert_slot_matches(&expected["case"], reading.case_slot);

    assert_eq!(
        classify_handshake_frame(&frames[0]),
        Some(HandshakeFrame::Telemetry(reading))
    );
}

#[test]
fn tlv_parser_ignores_embedded_decoy_04_07_vector() {
    let vectors = load_vectors();
    let obj = &vectors["telemetry_embedded_04_07_decoy"];
    let mut decoder = FrameDecoder::new();
    let frames = decoder.push(&hex_to_bytes(obj["hex"].as_str().expect("hex")));
    assert_eq!(frames.len(), 1);

    let reading = parse_battery_telemetry(&frames[0]).expect("valid telemetry");
    let expected = &obj["expected"];
    assert_bud_matches(&expected["left"], reading.left);
    assert_bud_matches(&expected["right"], reading.right);
    assert_slot_matches(&expected["case"], reading.case_slot);
}

#[test]
fn decodes_battery_byte_boundary_cases() {
    let vectors = load_vectors();
    let cases = vectors["battery_byte_cases"]
        .as_array()
        .expect("battery_byte_cases");
    for case in cases {
        let raw = hex_to_byte(case["raw"].as_str().expect("raw"));
        let result = decode_battery_byte(raw);
        match case["status"].as_str().expect("status") {
            "disconnected" => assert_eq!(result, Some(BatterySlot::Disconnected)),
            "invalid" => assert_eq!(result, None, "expected invalid for 0x{raw:02X}"),
            "connected" => {
                let expected = EarbudBattery {
                    percentage: case["percentage"].as_u64().expect("percentage") as u8,
                    is_charging: case["is_charging"].as_bool().expect("is_charging"),
                };
                assert_eq!(result, Some(BatterySlot::Connected(expected)));
            }
            other => panic!("unknown status: {other}"),
        }
    }
}

#[test]
fn encodes_low_latency_commands_from_vectors() {
    let vectors = load_vectors();
    let cases = vectors["low_latency_commands"]
        .as_array()
        .expect("low_latency_commands");
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let counter = hex_to_byte(case["counter"].as_str().expect("counter"));
        let enabled = case["enabled"].as_bool().expect("enabled");
        let expected = hex_to_bytes(case["hex"].as_str().expect("hex"));
        let actual = encode_low_latency_command(counter, enabled);
        assert_eq!(actual.as_slice(), expected.as_slice(), "case '{name}'");
    }
}

#[test]
fn validates_low_latency_acks_from_vectors() {
    let vectors = load_vectors();
    let cases = vectors["low_latency_acks"]
        .as_array()
        .expect("low_latency_acks");
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let frame = Frame {
            direction: hex_to_byte(case["dir"].as_str().expect("dir")),
            subsystem: hex_to_byte(case["sub"].as_str().expect("sub")),
            payload: hex_to_bytes(case["payload"].as_str().expect("payload")),
        };
        let expected_counter =
            hex_to_byte(case["expected_counter"].as_str().expect("expected_counter"));
        let expected_result = match case["expected_result"].as_str() {
            None => None,
            Some("accepted") => Some(LowLatencyAck::Accepted),
            Some("rejected") => Some(LowLatencyAck::Rejected),
            Some(other) => panic!("unknown expected_result: {other}"),
        };
        assert_eq!(
            parse_low_latency_ack(&frame, expected_counter),
            expected_result,
            "case '{name}'"
        );
    }
}

#[test]
fn handles_one_byte_fragmented_stream_coalesced_frames_and_garbage_prefix() {
    let vectors = load_vectors();
    let handshake = hex_to_bytes(vectors["handshake_ack_spec"].as_str().expect("ack"));
    let telemetry = hex_to_bytes(
        vectors["telemetry_spec_62_byte"]["hex"]
            .as_str()
            .expect("telemetry"),
    );
    let ack = hex_to_bytes("FE DC BA 04 F2 00 02 00 91 EF");
    let garbage_prefix = hex_to_bytes("00 11 FE DC 99");

    let mut stream = Vec::new();
    stream.extend_from_slice(&garbage_prefix);
    stream.extend_from_slice(&handshake);
    stream.extend_from_slice(&telemetry);
    stream.extend_from_slice(&ack);

    let mut decoder = FrameDecoder::new();
    let mut decoded = Vec::new();
    for byte in stream {
        decoded.extend(decoder.push(&[byte]));
    }

    assert_eq!(decoded.len(), 3);
    assert!(is_handshake_response(&decoded[0]));
    assert!(parse_battery_telemetry(&decoded[1]).is_some());
    assert_eq!(
        parse_low_latency_ack(&decoded[2], 0x91),
        Some(LowLatencyAck::Accepted)
    );
}

#[test]
fn recovers_by_one_byte_on_bad_trailer_and_oversized_length() {
    let vectors = load_vectors();
    let handshake = hex_to_bytes(vectors["handshake_ack_spec"].as_str().expect("ack"));

    let bad_trailer = hex_to_bytes("FE DC BA 04 02 00 01 00 AA");
    let oversized = hex_to_bytes("FE DC BA 04 02 FF FF");

    let mut stream = Vec::new();
    stream.extend_from_slice(&bad_trailer);
    stream.extend_from_slice(&oversized);
    stream.extend_from_slice(&handshake);

    let mut decoder = FrameDecoder::new();
    let frames = decoder.push(&stream);
    assert_eq!(frames.len(), 1);
    assert!(is_handshake_response(&frames[0]));

    // 1-byte resync when valid frame starts at offset + 2
    let mut nested = vec![0xFE, 0xDC];
    nested.extend_from_slice(&handshake);
    let frames2 = decoder.push(&nested);
    assert_eq!(frames2.len(), 1);
    assert!(is_handshake_response(&frames2[0]));

    // Oversized length followed immediately by valid frame
    let mut decoder3 = FrameDecoder::new();
    let mut shifted = vec![0xFE, 0xDC, 0xBA, 0x04, 0x02, 0xFF, 0xFF];
    shifted.extend_from_slice(&handshake);
    let frames3 = decoder3.push(&shifted);
    assert_eq!(frames3.len(), 1);
    assert!(parse_battery_telemetry(&frames3[0]).is_none());
    assert!(is_handshake_response(&frames3[0]));
}

#[test]
fn preserves_trailing_preamble_prefix_across_buffer_overflow() {
    let mut decoder = FrameDecoder::new();
    let mut noise = vec![0x11u8; MAX_BUFFER_LEN - 2];
    noise.extend_from_slice(&[0xFE, 0xDC]);
    assert!(decoder.push(&noise).is_empty());

    let handshake_tail = hex_to_bytes("BA C7 F4 00 05 0B 03 00 07 00 EF");
    let frames = decoder.push(&handshake_tail);
    assert_eq!(frames.len(), 1);
    assert!(is_handshake_response(&frames[0]));
}

#[test]
fn handles_tail_keep_two_plus_max_minus_one_chunk_without_overflow() {
    let vectors = load_vectors();
    let handshake = hex_to_bytes(vectors["handshake_ack_spec"].as_str().expect("ack"));

    let mut decoder = FrameDecoder::new();
    // Seed decoder with 2 trailing preamble prefix bytes (tail_keep == 2)
    assert!(decoder.push(&[0xFE, 0xDC]).is_empty());

    // Push chunk of size MAX_BUFFER_LEN - 1 ending with a valid handshake ACK
    let chunk_len = MAX_BUFFER_LEN - 1;
    let mut chunk = vec![0x11u8; chunk_len];
    let start = chunk_len - handshake.len();
    chunk[start..].copy_from_slice(&handshake);

    let frames = decoder.push(&chunk);
    assert_eq!(frames.len(), 1);
    assert!(is_handshake_response(&frames[0]));
}

#[test]
fn handles_chunk_larger_than_max_buffer_len() {
    let vectors = load_vectors();
    let handshake = hex_to_bytes(vectors["handshake_ack_spec"].as_str().expect("ack"));

    let mut decoder = FrameDecoder::new();
    let chunk_len = MAX_BUFFER_LEN + 256;
    let mut chunk = vec![0x22u8; chunk_len];
    let start = chunk_len - handshake.len();
    chunk[start..].copy_from_slice(&handshake);

    let frames = decoder.push(&chunk);
    assert_eq!(frames.len(), 1);
    assert!(is_handshake_response(&frames[0]));
}
