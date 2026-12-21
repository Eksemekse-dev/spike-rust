# SPIKE Prime Rust firmware — development plan

This directory is the home for an original Rust firmware/runtime. It is not yet a flashable firmware image.

## Hardware target

Initial target: LEGO SPIKE Prime Hub (large hub). LEGO's public technical specification identifies an Arm Cortex-M4-class processor, but this repository does not yet establish the exact MCU, board revision, memory map, linker layout, boot chain, or peripheral pin map. Those must be verified before selecting a HAL, linker script, or flashing image.

## Current portable runtime core

`runtime-core/` now contains a small `no_std` crate with typed ports A–F, validated motor speed commands, typed sensor value representations, 5x5 light-matrix command validation, and a `HubIo` trait. It has host-side unit tests. It does not contain a board driver, scheduler, peripheral implementation, linker script, or firmware image.

The Studio compiler milestone targets the stock MicroPython firmware first; it does not depend on replacing HubOS.

## Planned layers

1. Portable runtime core: program lifecycle, cooperative task scheduler, time abstractions, typed motor/sensor commands, and structured logs. Keep this layer testable on a desktop host.
2. Board support package: clocks, GPIO, timers/PWM, UART/LPF2, IMU, buttons, display, battery, and USB. Implement only after the exact silicon and board revision are verified.
3. Hub protocol: independent host/hub transport implementation. The desktop-side LEGO SPIKE Prime BLE message framing is being implemented in crates/spike-prime-protocol.
4. Program execution: Rust user programs compiled for a verified no_std target and linked against a documented SpikeRust API.
5. Update path: separate update component with image validation, compatibility checks, backup/restore guidance, and recovery handling.

## Safety and compatibility rules

- Never flash an image unless its board target, size, checksum, and version metadata match the connected hub.
- Keep the user's existing firmware backup before any destructive update.
- Do not treat the LEGO BLE program-transfer protocol as a firmware bootloader.
- Do not assume Pybricks firmware images, bootloader metadata, or private implementation details are compatible with this project.
- Until a verified board support package and update format exist, the IDE must show firmware installation as unavailable rather than attempting a write.

## References

- LEGO SPIKE Prime communication protocol: https://lego.github.io/spike-prime-docs/
- LEGO SPIKE Prime technical specifications: https://www.lego.com/en-us/service/help-topics/article/lego-education-spike-prime-technical-specifications
- Pybricks documentation is used only to compare user-facing capabilities and workflows. No Pybricks source code is copied.
