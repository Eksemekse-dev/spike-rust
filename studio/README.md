# SpikeRust Studio

Windows desktop IDE concept for the `Eksemekse-dev/spike-rust` project.

## Current status

This is the first UI/application scaffold. It provides a Rust editing workspace and a clear separation between the desktop IDE, the future hub runtime/firmware, and user programs.

**USB flashing, BLE log streaming, firmware installation, and target compilation are not implemented yet.** They must be connected to the actual protocols and APIs exposed by the spike-rust firmware before the UI can claim they work.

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

## Planned architecture

- `src/`: React + Monaco editor UI.
- `src-tauri/`: native Windows host integration.
- Future transport layer: USB for program/firmware transfer and BLE for runtime logs.
- Future compiler layer: build Rust programs for the exact target supported by spike-rust.

Do not flash firmware built for another hub revision. The firmware/target compatibility checks belong in the native backend before enabling deployment.
