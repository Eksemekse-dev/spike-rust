# SpikeRust Native Hub Firmware (`thumbv7em-none-eabihf`)

This directory contains the native `#![no_std]` runtime and STM32F413VGT6 firmware for the LEGO SPIKE Prime Large Hub — without MicroPython.

- `runtime-core/`: portable `no_std` crate defining the `SPRB` binary header, IEEE CRC-32 validation, compact 8-byte instruction set, deterministic `Vm`, and `HubIo` hardware trait.
- `hub-stm32f413/`: bare-metal ARM Cortex-M4F firmware linked at `0x0800_8000` (preserving the 32 KB bootloader at `0x0800_0000..0x0800_7FFF`), with user `SPRB` program storage at `0x080E_0000` (Sector 11, 128 KB) and fallback to `BUILTIN_HEARTBEAT_SPRB`.

## Building `.elf`, `.bin`, and `.dfu`
```sh
rustup target add thumbv7em-none-eabihf
cargo build --manifest-path firmware/hub-stm32f413/Cargo.toml --target thumbv7em-none-eabihf --release
cargo run --manifest-path crates/firmware-packager/Cargo.toml -- \
  firmware/hub-stm32f413/target/thumbv7em-none-eabihf/release/spikerust-hub \
  spikerust-hub.bin \
  spikerust-hub.dfu
```

## Hardware notice
Firmware binaries compile cleanly and pass VM/format tests on host, while live board-level validation on physical LEGO SPIKE Prime hardware remains pending physical hub testing.
