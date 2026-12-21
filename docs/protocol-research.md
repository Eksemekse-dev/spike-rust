# SPIKE Prime protocol research

Research date: 2026-12-21.

This project uses the public LEGO SPIKE Prime protocol documentation as the source of truth for host communication. Pybricks is a behavioral/product reference only; its implementation is not copied.

## BLE transport

The hub exposes a BLE GATT service:
- Service: 0000FD02-0000-1000-8000-00805F9B34FB
- RX (host writes without response): 0000FD02-0001-1000-8000-00805F9B34FB
- TX (hub notifications): 0000FD02-0002-1000-8000-00805F9B34FB

The Windows host implements:
- advertisement scanning filtered by the SPIKE service UUID;
- GATT connection to a selected discovered peripheral;
- service and characteristic discovery;
- TX notification subscription;
- InfoRequest transmission and InfoResponse parsing with an eight-second timeout.

The InfoResponse limits are parsed and surfaced to the UI. The current connection code does not yet retain a full bidirectional notification task after the handshake, so runtime console logs are not streamed yet.

## Message encoding

A payload is encoded with LEGO's SPIKE-specific COBS variant, each encoded byte is XORed with 0x03, and the frame is terminated by 0x02. A leading 0x01 is used for high-priority framing. This is not ordinary COBS framing.

The Rust crate provides:
- low- and high-priority frame encoding;
- complete frame decoding;
- an incremental frame assembler that tolerates arbitrary notification boundaries and preserves a low-priority frame interrupted by a high-priority frame;
- BLE packetization using the negotiated packet-size limit;
- InfoRequest frame creation and fixed-size InfoResponse parsing.

All multi-byte message fields are little-endian. Message types and payload layouts are documented in the LEGO reference.

## Current implementation boundary

Implemented in code:
- public BLE service and characteristic UUID constants;
- documented message type constants;
- frame encoding/decoding and incremental assembly;
- packet splitting and InfoRequest construction;
- InfoResponse parsing;
- initial Windows BLE scanning and device listing;
- GATT connection, TX notification subscription, and the InfoRequest/InfoResponse handshake.

Not implemented:
- persistent notification routing and live console logs;
- request/response matching for operations beyond the initial handshake;
- full program upload, CRC32 transfer workflow, and program-flow operations;
- decoding all device notifications;
- USB DFU firmware installation;
- target-specific Rust compilation or a flashable custom firmware.

## Firmware vs. program deployment

Program upload over LEGO's BLE protocol is not the same operation as replacing hub firmware. SPIKE Prime firmware update/recovery uses a separate USB bootloader path. Exact MCU, board revision, linker map, and bootloader compatibility must be verified before producing a Rust firmware image.
