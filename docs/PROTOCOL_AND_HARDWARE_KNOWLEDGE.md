# Technical Protocol & Hardware Specification: Redmi Buds 6 Play

---

## 1. Device Identification & Hardware Profile

- **Device Name**: Redmi Buds 6 Play
- **Model Code**: `n79bg` (Global Model `M2420E1`)
- **Vendor ID (VID)**: `0x2717` (Xiaomi)
- **Product ID (PID)**: `0x509B`
- **Supported Audio Codecs**: SBC
- **Supported Classic Profiles**: A2DP, AVRCP, HFP, SPP (RFCOMM)
- **Physical Pin Communication**:
  - The charging case contains no Bluetooth transceiver or independent radio.
  - Telemetry from the case is transmitted exclusively through physical pogo pin contacts to docked earbuds.
  - When both earbuds are undocked, the physical connection between case and earbuds is open-circuit. In this state, the earbud firmware reports `0xFF` for case battery.

---

## 2. Bluetooth Transport Layer

- **Protocol**: RFCOMM (Radio Frequency Communication / Serial Port Profile)
- **RFCOMM Channel / Port**: `6`
- **Socket Mode**: Stream-oriented, full-duplex

---

## 3. Frame Structure

All frames exchanged over RFCOMM follow this format:

| Byte Offset | Field | Length | Description |
| --- | --- | --- | --- |
| `0x00 - 0x02` | **Preamble** | 3 bytes | Fixed magic header: `0xFE 0xDC 0xBA` |
| `0x03` | **Direction / Type** | 1 byte | `0xC4` (Host -> Device), `0x04` (Device -> Host / Setup) |
| `0x04` | **Subsystem ID** | 1 byte | Target firmware subsystem: `0x02` (Device Info), `0xF2` (Audio Settings), `0x51` (Handshake) |
| `0x05 - 0x06` | **Payload Length** | 2 bytes | 16-bit big-endian length of the subsequent payload |
| `0x07 ... N` | **Payload** | Variable | Subsystem-specific parameters or TLV structures |
| `End` | **Trailer** | 1 byte | Fixed magic delimiter: `0xEF` |

---

## 4. Connection Handshake Sequence

Immediately upon establishing the RFCOMM socket connection, the host must issue the initialization handshake frame:

### Host Handshake Frame

- **Hex**: `FE DC BA 04 51 00 03 00 03 01 EF`
- **Breakdown**:
  - Preamble: `FE DC BA`
  - Direction: `04`
  - Subsystem: `51`
  - Length: `00 03`
  - Payload: `00 03 01`
  - Trailer: `EF`

### Device Handshake Response

- **Hex**: `FE DC BA C7 F4 00 05 0B 03 00 07 00 EF` (13 bytes)
- **Breakdown**:
  - Preamble: `FE DC BA`
  - Direction / Status: `C7`
  - Subsystem: `F4`
  - Length: `00 05`
  - Payload: `0B 03 00 07 00`
  - Trailer: `EF`

---

## 5. Battery & Device Telemetry Protocol

### Battery Request Frame

- **Hex**: `FE DC BA C4 02 00 05 0B FF FF FF FF EF`
- **Breakdown**:
  - Preamble: `FE DC BA`
  - Direction: `C4`
  - Subsystem: `02` (Device Info & Telemetry)
  - Length: `00 05`
  - Payload: `0B FF FF FF FF` (Telemetry query mask)
  - Trailer: `EF`

### Device Telemetry Response Frame (62 Bytes)

- **Raw Hex Example**: `FE DC BA 04 02 00 36 00 0B 12 00 52 65 64 6d 69 20 42 75 64 73 20 36 20 50 6c 61 79 05 01 20 22 20 22 02 02 0A 05 03 27 17 50 9B 02 04 01 02 05 00 03 06 02 02 04 07 5A 50 FF 02 0D 02 EF`

### TLV Field Layout Inside Payload

| Tag ID | Pattern / Key | Length | Description & Example Content |
| --- | --- | --- | --- |
| `0x00` | Model Name | 18 bytes | `12 00` followed by ASCII `"Redmi Buds 6 Play"` |
| `0x01` | Firmware Revision | 5 bytes | `05 01 20 22 20 22` |
| `0x03` | Hardware IDs | 5 bytes | `05 03 27 17 50 9B` (`0x2717` = VID, `0x509B` = PID) |
| `0x07` | **Battery Status** | 4 bytes | `04 07 [Left] [Right] [Case]` |

### Battery Parsing & Bit Definitions

Locate tag `04 07` (or `02 04 07`) in the payload. The 3 bytes immediately following the tag map directly to:

1. `Byte 0`: **Left Earbud** raw byte
2. `Byte 1`: **Right Earbud** raw byte
3. `Byte 2`: **Charging Case** raw byte

Each byte is evaluated as follows:

- **`0xFF` (`255`)**: Component is disconnected / inactive / undocked.
- **Bit 7 (`0x80`)**: Charging status flag:
  - `1`: Component is charging.
  - `0`: Component is not charging.
- **Bits 0–6 (`0x7F`)**: Battery percentage (`0` to `100`):
  - If raw byte $\ge 128$: `Percentage = RawByte - 128`, `IsCharging = True`
  - If raw byte $< 128$: `Percentage = RawByte`, `IsCharging = False`

---

## 6. Low Latency Mode (Gaming Mode) Protocol

### Command Frame

- **Hex**: `FE DC BA C4 F2 00 05 [Counter] 03 00 2F [Param] EF`
- **Breakdown**:
  - Preamble: `FE DC BA`
  - Direction: `C4`
  - Subsystem: `F2` (Audio / Latency Control)
  - Length: `00 05`
  - `[Counter]`: 1-byte sequence counter (arbitrary value incremented per transmission, e.g. `0x90`, `0x91`)
  - Opcode: `03` (Set Property)
  - Property ID: `00 2F` (Low Latency Mode property identifier)
  - `[Param]`:
    - `01`: Low Latency Mode ON (~60ms buffer)
    - `00`: Low Latency Mode OFF (Standard buffer)
  - Trailer: `EF`

### Device Acknowledgment Frame (10 Bytes)

- **Hex**: `FE DC BA 04 F2 00 02 00 [Counter] EF`
- **Breakdown**:
  - Preamble: `FE DC BA`
  - Direction: `04`
  - Subsystem: `F2`
  - Length: `00 02`
  - Status Code: `00` (`0x00` = Success)
  - Echoed Counter: `[Counter]` (matches counter from command)
  - Trailer: `EF`

### Hardware Audio Indication

- Upon receiving a valid Low Latency command (`01` or `00`), the earbud firmware synthesizes an internal hardware tone sequence in both earbuds confirming mode transition.
