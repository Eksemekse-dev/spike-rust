# SpikeRust Native Compiler & Firmware Runtime

## Native `SPRB` pipeline (zero MicroPython)
`crates/spike-rust-compiler` compiles SpikeRust directly into an `SPRB` binary image (`compile_native`), targeting the VM embedded inside `firmware/hub-stm32f413`:

- **Binary container:** 24-byte `SPRB` header (`magic = "SPRB"`, `version = 1`, `arch = 0x413F`, `code_len`, `const_len`, IEEE `crc32`), followed by fixed 8-byte VM instructions and UTF-8 string constant pool.
- **Supported SpikeRust syntax:**
  - `hub::log("text");`, `hub::log_var("label", var);`
  - `motor::run(Port::A, speed);`, `motor::stop(Port::A);`
  - `sensor::distance_mm(Port::B)`, `sensor::force_n(Port::C)`, `sensor::color(Port::D)`, `sensor::reflection(Port::E)`
  - `light::write("TEXT");`, `light::pixel(x, y, brightness);`, `light::clear();`
  - `sleep_ms(ms);`
  - `let x = ...;`, `x += ...;`, `x -= ...;`, `for _ in a..b { ... }`, `loop { ... }`, `if ... { ... }`, `break;`
- **Hardware execution:** `spikerust-hub` loads a valid `SPRB` image from user Flash Sector 11 (`0x080E_0000`) or falls back to the built-in heartbeat program, executing instructions via `Stm32f413Hub` (`HubIo` implementation).

## USB DFU flashing
`studio/src-tauri` builds `spikerust-hub` via `build.rs`, packages `.bin` + `.dfu` via `firmware-packager`, embeds them with `include_bytes!`, and flashes STM32/LEGO DFU devices (`0694:0008` / `0483:DF11`) directly over USB using `nusb` (STM32 DfuSe commands: sector erase `0x41`, set address `0x21`, 2048 B `DFU_DNLOAD`, `DFU_GETSTATUS` polling, manifest reset).
