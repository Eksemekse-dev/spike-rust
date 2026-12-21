# SpikeRust compiler and runtime boundary

## Target: LEGO SPIKE Prime large hub (set 45601)

The large hub runs LEGO's MicroPython-based operating environment and exposes six LPF2 ports, a 5x5 monochrome light matrix, built-in motion sensing, buttons, and sound. SpikeRust therefore does not claim that a general Rust compiler can currently produce native code for the stock hub firmware.

## First compiler milestone

`crates/spike-rust-compiler` is a small, deliberately restricted source-to-source compiler. It accepts a documented Rust-like subset and emits a standalone MicroPython program using the hub's existing modules. Supported statements in this first milestone:

- `hub::log("text");`
- `motor::run(Port::A, 50);`
- `motor::stop(Port::A);`
- `sensor::distance_mm(Port::B);`
- `sensor::force_n(Port::C);`
- `sensor::color(Port::D);`
- `sensor::reflection(Port::E);
- `light::write("TEXT");`
- `sleep_ms(250);`

The compiler rejects unsupported syntax rather than silently generating incorrect output. It is not rustc, does not support arbitrary Rust crates, ownership, generics, traits, or async Rust, and it does not yet upload or run the generated program from the Studio UI.

## Runtime and hardware abstraction

`firmware/runtime-core` defines a `no_std`, hardware-independent contract for six ports, validated motor commands, typed sensor values, 5x5 light commands, and a `HubIo` trait. It is a portable foundation for later native firmware work, not a board support package and not a flashable binary.

The first compiler output uses LEGO's documented MicroPython modules on the stock hub. This avoids replacing the hub operating system merely to test basic motors, lights, and timing.

## Firmware status

No custom firmware image or firmware installer is produced by this milestone. Before implementing a board-specific HAL or update path, the project must validate the exact MCU and board revision, memory map, bootloader behavior, signed/unsigned image requirements, and a tested recovery process. Program upload over BLE is not firmware flashing.

## References

- LEGO SPIKE Prime technical specifications: https://www.lego.com/en-us/service/help-topics/article/lego-education-spike-prime-technical-specifications
- LEGO SPIKE Prime public communication protocol: https://lego.github.io/spike-prime-docs/
- The hub's MicroPython API is supplied by the LEGO firmware; SpikeRust does not copy Pybricks source code.
