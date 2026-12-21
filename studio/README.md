# SpikeRust Studio

Windows desktop IDE for the `Eksemekse-dev/spike-rust` project.

## Current status

The app contains a React/Monaco editing workspace and a Tauri native backend. The backend implements Windows BLE discovery filtered by the public SPIKE Prime GATT service UUID, connection to a selected hub, GATT characteristic discovery, TX notification subscription, and the initial InfoRequest/InfoResponse handshake. The UI can list matching devices, connect, display firmware version and negotiated packet/chunk limits, and disconnect.

After the handshake, a background reader forwards SPIKE ConsoleNotification text to the Studio event log. Sensor/device telemetry is not decoded yet.

The independent Rust protocol crate implements SPIKE frame encoding/decoding, incremental frame assembly, packet splitting, InfoRequest creation, InfoResponse parsing, CRC-32, StartFileUploadRequest/TransferChunkRequest payload construction, upload chunk planning, and ProgramFlowRequest payload creation.

**Important boundary:** BLE connection, handshake, and console-notification forwarding are implemented in code but have not yet been validated against a physical SPIKE Prime hub. The upload payload planner is tested, but the BLE upload transaction and program execution are not implemented. Rust-to-hub compilation, USB DFU, target-specific firmware, and firmware installation are also not implemented.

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
- `src-tauri/`: native Windows host integration and BLE discovery/connection.
- `../../crates/spike-prime-protocol/`: independent protocol codec, frame handling, and upload payload planning.
- `../firmware/`: firmware architecture plan; not a flashable image.

Do not flash firmware built for another hub revision. The firmware/target compatibility checks belong in the native backend before enabling deployment.
