# SpikeRust Studio

Windows desktop IDE for the `Eksemekse-dev/spike-rust` project.

## Current status

The app contains a React/Monaco editing workspace and a Tauri native backend. The backend implements Windows BLE discovery, GATT connection, TX notification subscription, and the initial InfoRequest/InfoResponse handshake. It forwards console and program-flow notifications to the Studio event bus.

The native upload API implements the acknowledged BLE sequence: clear a slot, start file upload, transfer chunks with running CRC-32 and wait for each response, then optionally start the selected slot. Writes are packetized using the negotiated BLE packet size. Upload progress and completion are emitted to the UI.

The upload API accepts bytes that are already executable by the hub. It does not compile Rust source. The editor's Compile and Upload buttons are still placeholders until the Rust target compiler and hub runtime exist.

**Validation boundary:** BLE connection and upload code have not yet been validated against a physical SPIKE Prime hub. No custom firmware image is flashable or available. The hub's exact board revision, memory map, linker setup, and bootloader compatibility still require verification.

## Development

Requirements: Windows, Node.js 20+, Rust stable, and the Tauri v2 prerequisites.

```powershell
cd studio
npm install
npm run tauri dev
```

Build a Windows installer/bundle:

```powershell
npm run tauri build
```

## Architecture

- `src/`: React + Monaco editor UI.
- `src-tauri/`: native Windows host integration, BLE connection, request routing, and program upload.
- `../../crates/spike-prime-protocol/`: independent protocol codec, frame handling, CRC-32, and upload payload planning.
- `../firmware/`: firmware architecture plan; not a flashable image.
