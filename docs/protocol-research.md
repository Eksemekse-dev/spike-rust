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
- InfoRequest transmission and InfoResponse parsing with an eight-second timeout;
- a background notification reader that forwards ConsoleNotification messages to the Studio event bus.

The InfoResponse limits are parsed and surfaced to the UI. The host currently uses the handshake for connection validation; the full upload transaction workflow is not implemented.

## Message encoding

A payload is encoded with LEGO's SPIKE-specific COBS variant, each encoded byte is XORed with 0x03, and the frame is terminated by 0x02. A leading 0x01 is used for high-priority framing. This is not ordinary COBS framing.

The Rust crate provides:
- low- and high-priority frame encoding;
- complete frame decoding;
- an incremental frame assembler that tolerates arbitrary notification boundaries, initial low-priority queue delimiters, and high-priority interruptions;
- BLE packetization using the negotiated packet-size limit;
- InfoRequest frame creation and fixed-size InfoResponse parsing.

## Program upload groundwork

The protocol crate now also builds validated upload payloads:
- StartFileUploadRequest with a fixed-width, NUL-terminated file name, slot, and CRC-32;
- TransferChunkRequest payloads with running CRC-32 and little-endian chunk lengths;
- a chunk plan that respects the hub's maximum chunk size and keeps non-final chunks four-byte aligned;
- ProgramFlowRequest payload creation for start/stop actions.

SPIKE CRC-32 input is padded with zero bytes to a four-byte boundary. These payload builders and CRC calculations are unit-tested. They are protocol groundwork only: the desktop app does not yet execute the request/response upload sequence, and the Rust source editor still lacks a compiler/runtime that can produce a hub-executable artifact.

## Current implementation boundary

Implemented in code:
- public BLE service and characteristic UUID constants;
- documented message type constants;
- frame encoding/decoding and incremental assembly;
- packet splitting and InfoRequest construction;
- InfoResponse parsing;
- initial Windows BLE scanning and device listing;
- GATT connection, TX notification subscription, and the InfoRequest/InfoResponse handshake;
- background forwarding of ConsoleNotification text to the UI;
- validated program-upload payload builders and CRC/chunk planning.

Not implemented:
- program upload transaction, response matching, and program execution;
- persistent decoding of sensor/device notifications;
- Rust-to-hub compilation and a hub runtime/BSP;
- USB DFU firmware installation or a flashable custom firmware.

## Firmware vs. program deployment

Program upload over LEGO's BLE protocol is not the same operation as replacing hub firmware. SPIKE Prime firmware update/recovery uses a separate USB bootloader path. Exact MCU, board revision, linker map, and bootloader compatibility must be verified before producing a Rust firmware image.
