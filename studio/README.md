# SpikeRust Studio

Windows desktop IDE for the `Eksemekse-dev/spike-rust` project.

## Current status

The app contains a React/Monaco editing workspace and a Tauri native backend. The backend now has an initial Windows BLE discovery command that filters advertisements by the public SPIKE Prime GATT service UUID. The UI can run the scan and list matching devices.

The independent Rust protocol crate is linked into the native app. It implements SPIKE frame encoding/decoding, incremental frame assembly, packet splitting, InfoRequest creation, and InfoResponse parsing.

**Important boundary:** BLE scanning is implemented in code, but connecting to a selected hub, subscribing to TX notifications, exchanging the InfoRequest/InfoResponse handshake, program upload, BLE log streaming, USB DFU, target compilation, and firmware installation are not yet implemented. A discovered hub is not yet a connected hub.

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
- `src-tauri/`: native Windows host integration and BLE discovery.
- `../../crates/spike-prime-protocol/`: independent protocol codec and frame handling.
- `../firmware/`: firmware architecture plan; not a flashable image.

Do not flash firmware built for another hub revision. The firmware/target compatibility checks belong in the native backend before enabling deployment.
