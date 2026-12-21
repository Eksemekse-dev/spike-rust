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
- InfoRequest transmission and InfoResponse parsing;
- a background notification reader that routes response payloads and forwards ConsoleNotification and ProgramFlowNotification events to the Studio event bus.

## Framing and messages

A payload is encoded with LEGO's SPIKE-specific COBS variant, each encoded byte is XORed with 0x03, and the frame is terminated by 0x02. A leading 0x01 is used for high-priority framing. This is not ordinary COBS framing.

The Rust crate provides low/high-priority encoding, frame decoding, incremental assembly across fragmented notifications and priority interruptions, packetization by the negotiated max_packet_size, InfoRequest construction, and InfoResponse parsing.

## Program upload transaction

The native backend contains an experimental acknowledged program-upload sequence (not yet verified against a physical large hub):
1. ClearSlotRequest for the selected slot. A NACK is tolerated because an empty slot may already be clear.
2. StartFileUploadRequest with a fixed-width NUL-terminated filename, slot, and whole-file CRC-32.
3. TransferChunkRequest messages, each carrying the running CRC-32 and chunk length. Each chunk is sent using BLE packets no larger than max_packet_size and waits for TransferChunkResponse before continuing.
4. Optional ProgramFlowRequest(Start, slot), only when the caller explicitly requests start-after-upload.

The implementation currently expects a two-byte status response for these requests. These payload assumptions, ClearSlot behavior, CRC/chunk semantics, and response ordering still require validation against the public protocol reference and a physical large hub. Request timeouts are reported. Upload progress and completion are forwarded to the Studio UI.

The protocol crate creates the upload payload plan and uses chunks no larger than max_chunk_size. Non-final chunks are kept four-byte aligned so the running CRC, which pads each CRC call to a four-byte boundary, matches the whole-file checksum. The last chunk may be shorter.

The upload API accepts bytes that are already executable by the hub. It does not compile Rust source. The current editor's Compile and Upload buttons remain disabled in practice because a Rust-to-hub compiler and runtime are not yet available.

## Current implementation boundary

Implemented in code:
- public BLE service and characteristic UUID constants;
- frame encoding/decoding and incremental assembly;
- BLE packetization using negotiated packet size;
- InfoRequest/InfoResponse handshake;
- Windows BLE discovery, GATT connection, and TX notification subscription;
- console and program-flow notification forwarding;
- CRC-32 and validated file-upload payload planning;
- acknowledged ClearSlot, StartFileUpload, TransferChunk, and optional ProgramFlow transactions;
- request timeouts, response validation, and UI progress events.

Not implemented:
- Rust-to-hub compilation and a hub runtime/BSP;
- sensor/device notification decoding and a stable public Rust API for motors/sensors/lights;
- USB DFU firmware installation or a flashable custom firmware.

## Firmware vs. program deployment

Program upload over LEGO's BLE protocol is not the same operation as replacing hub firmware. SPIKE Prime firmware update/recovery uses a separate USB bootloader path. Exact MCU, board revision, linker map, and bootloader compatibility must be verified before producing a Rust firmware image.
