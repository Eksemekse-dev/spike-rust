# SpikeRust Studio (Windows Desktop `.exe`)

Native Windows Tauri 2 desktop IDE for compiling SpikeRust to native `SPRB` binaries and flashing `spikerust-hub` firmware directly over USB DFU.

## Built-in capabilities
- Compiles SpikeRust to native `SPRB` binary (`compile_source` -> `spike_rust_compiler::compile_native`) with live instruction disassembly view.
- Compiles and embeds `spikerust-hub.bin` + `spikerust-hub.dfu` (`thumbv7em-none-eabihf`) into the Windows `.exe` at build time via `src-tauri/build.rs`.
- Scans USB devices and flashes firmware (`0x08008000`) or user `SPRB` programs (`0x080E0000`) over USB DFU 1.1 / STM32 DfuSe (`nusb`), plus BLE upload (`main.sprb`).
- On Windows, DFU interfaces (`0694:0008` / `0483:DF11`) require the WinUSB driver (installable with Zadig) so `nusb` can claim the DFU interface.

## Build Windows `.exe`
Requirements: Windows, Node.js 20+, Rust stable with `thumbv7em-none-eabihf` target (`rustup target add thumbv7em-none-eabihf`).
```powershell
cd studio
npm install
npm run tauri build
```
