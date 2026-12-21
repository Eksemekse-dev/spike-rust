# SpikeRust

An independent Rust-based development environment and runtime for the LEGO SPIKE Prime Hub.

## Current development

- `studio/` — Windows desktop IDE scaffold (Tauri 2, React, Monaco).
- `crates/spike-prime-protocol/` — independent implementation of LEGO's documented SPIKE Prime BLE framing and initial message metadata parsing.
- `firmware/` — firmware architecture and hardware-validation plan.
- `docs/protocol-research.md` — protocol notes based on LEGO's public documentation.

## Status

This repository is under active development. The IDE shell and protocol codec are initial groundwork, not a finished hub programming environment. Windows BLE discovery/connection, complete program upload, a Rust compiler target, hub-side runtime, board support package, and firmware flashing are not implemented yet.

No Pybricks source code is copied. Pybricks is used only as a reference for user-facing capabilities; host communication is based on LEGO's public SPIKE Prime protocol documentation.

## Build the protocol crate

```sh
cargo test --manifest-path crates/spike-prime-protocol/Cargo.toml
```

## Desktop IDE

See [studio/README.md](studio/README.md) for Windows development instructions.

## References

- [LEGO SPIKE Prime communication protocol](https://lego.github.io/spike-prime-docs/)
- [Pybricks documentation](https://docs.pybricks.com/en/stable/) (behavioral reference only)
