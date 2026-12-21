# SpikeRust

Native Rust development environment, `SPRB` bytecode/machine-instruction compiler, STM32F413 bare-metal firmware (`spikerust-hub`), and Windows desktop IDE (`spikerust-studio.exe`) with built-in USB DFU firmware flashing for the LEGO SPIKE Prime Hub.

## No MicroPython codegen
`crates/spike-rust-compiler` compiles SpikeRust source code **directly into native `SPRB` binaries** (`compile_native`), executed by `spikerust-runtime-core` inside our bare-metal `thumbv7em-none-eabihf` STM32F413 firmware — never MicroPython `.py` scripts.

## Repository layout
- `crates/spike-rust-compiler/` — Rust-subset compiler emitting `SPRB` binaries + disassembly (`compile_native`).
- `crates/firmware-packager/` — pure-Rust ELF32-to-BIN converter and STM32 DfuSe (`.dfu`) image packager/parser.
- `crates/spike-prime-protocol/` — COBS/BLE protocol framing and chunked upload plan builder.
- `firmware/runtime-core/` — `#![no_std]` `SPRB` binary format specification, CRC-32 validation, and deterministic VM over `HubIo`.
- `firmware/hub-stm32f413/` — bare-metal `#![no_std]` / `#![no_main]` ARM Cortex-M4F firmware image (`0x0800_8000` flash base, user `SPRB` flash slot at `0x080E_0000`).
- `studio/` — Windows desktop IDE (Tauri 2 `.exe` + React + Monaco) that compiles and embeds `spikerust-hub.bin`/`.dfu` at build time and flashes hubs over USB DFU (`nusb`).

## Validation status
- Host unit tests cover `spike-prime-protocol`, `spikerust-runtime-core`, `spike-rust-compiler`, and `firmware-packager`, and `firmware/hub-stm32f413` compiles cleanly for `thumbv7em-none-eabihf`.
- **Hardware validation boundary:** Direct register-level STM32F413 drivers, USB DFU flashing (`0694:0008` / `0483:DF11`), and BLE runtime behavior have not yet been tested against a physical LEGO SPIKE Prime Hub in CI. On Windows, USB DFU flashing requires the WinUSB driver (e.g. via Zadig) bound to the hub DFU interface.

## Local tests & firmware build
```sh
cargo test --manifest-path crates/spike-prime-protocol/Cargo.toml
cargo test --manifest-path firmware/runtime-core/Cargo.toml
cargo test --manifest-path crates/spike-rust-compiler/Cargo.toml
cargo test --manifest-path crates/firmware-packager/Cargo.toml
rustup target add thumbv7em-none-eabihf
cargo build --manifest-path firmware/hub-stm32f413/Cargo.toml --target thumbv7em-none-eabihf --release
```
