# SPIKE Prime protocol research

Research date: 2026-12-21.

This project uses the public LEGO SPIKE Prime protocol documentation as the source of truth for host communication. Pybricks is a behavioral/product reference only; its implementation is not copied.

## BLE transport

The hub exposes a BLE GATT service:
- Service: 0000FD02-0000-1000-8000-00805F9B34FB
- RX (host writes without response): 0000FD02-0001-1000-8000-00805F9B34FB
- TX (hub notifications): 0000FD02-0002-1000-8000-00805F9B34FB

The hub advertises the service UUID. The Windows host now has an initial native scan command that filters for this service. A discovered device is not yet a connected device.

The full connection sequence still needs to:
1. Connect to the selected peripheral.
2. Enable notifications on TX.
3. Send InfoRequest.
4. Parse InfoResponse and retain the negotiated limits.
5. Split every outgoing frame into writes no larger than max_packet_size.

The current desktop backend implements scanning only. GATT connection, notification subscription, handshake transaction matching, and timeouts remain future work.

## Message encoding

A payload is encoded with LEGO's SPIKE-specific COBS variant, each encoded byte is XORed with 0x03, and the frame is terminated by 0x02. A leading 0x01 is used for high-priority framing. This is not ordinary COBS framing.

The Rust crate now provides:
- low- and high-priority frame encoding;
- complete frame decoding;
- an incremental frame assembler that tolerates arbitrary notification boundaries and preserves a low-priority frame interrupted by a high-priority frame;
- BLE packetization using the negotiated packet-size limit;
- InfoRequest frame creation and fixed-size InfoResponse parsing.

All multi-byte message fields are little-endian. Message types and payload layouts are documented in the LEGO reference.

## Current implementation boundary

Implemented:
- public BLE service and characteristic UUID constants;
- documented message type constants;
- frame encoding/decoding and incremental assembly;
- packet splitting and InfoRequest construction;
- InfoResponse parsing;
- initial Windows BLE scan command and a UI action that displays matching SPIKE Prime advertisements.

Not implemented:
- connecting to a selected hub;
- TX notification subscription and live frame routing;
- request/response matching and timeouts;
- full program upload, CRC32 transfer workflow, and program-flow operations;
- decoding all device notifications;
- USB DFU firmware installation;
- target-specific Rust compilation or a flashable custom firmware.

## Firmware vs. program deployment

Program upload over LEGO's BLE protocol is not the same operation as replacing hub firmware. SPIKE Prime firmware update/recovery uses a separate USB bootloader path. Exact MCU, board revision, linker map, and bootloader compatibility must be verified before producing a Rust firmware image.
