# SPIKE Prime protocol research

Research date: 2026-12-21.

This project uses the public LEGO SPIKE Prime protocol documentation as the source of truth for host communication. Pybricks is a behavioral/product reference only; its implementation is not copied.

## BLE transport

The hub exposes a BLE GATT service:
- Service: 0000FD02-0000-1000-8000-00805F9B34FB
- RX (host writes without response): 0000FD02-0001-1000-8000-00805F9B34FB
- TX (hub notifications): 0000FD02-0002-1000-8000-00805F9B34FB

The client enables TX notifications, connects, then sends InfoRequest. InfoResponse provides maximum packet, message, and chunk sizes. Writes must respect the negotiated packet size.

## Message encoding

A payload is encoded with LEGO's SPIKE-specific COBS variant, each encoded byte is XORed with 0x03, and the frame is terminated by 0x02. A leading 0x01 is used for high-priority framing. This is not ordinary COBS framing.

All multi-byte message fields are little-endian. Message types and payload layouts are documented in the LEGO reference.

## Initial Rust crate scope

The initial crate implements:
- SPIKE-specific low-priority frame encoding and decoding;
- documented BLE service and characteristic UUID constants;
- message type constants for discovery, transfer, program flow, and device notifications;
- parsing the fixed-size InfoResponse.

Not implemented yet:
- BLE scanning and connection on Windows;
- high-priority frame queueing;
- request/response matching and timeouts;
- full program upload and program-flow operations;
- decoding all device notifications;
- USB DFU firmware installation.

## Firmware vs. program deployment

Program upload over LEGO's BLE protocol is not the same operation as replacing hub firmware. SPIKE Prime firmware update/recovery uses a separate USB bootloader path. Exact MCU, board revision, linker map, and bootloader compatibility must be verified before producing a Rust firmware image.
