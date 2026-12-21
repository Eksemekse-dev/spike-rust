use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let firmware_dir = manifest_dir.join("../../firmware/hub-stm32f413");
    let firmware_manifest = firmware_dir.join("Cargo.toml");
    let runtime_src = manifest_dir.join("../../firmware/runtime-core/src/lib.rs");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());

    println!("cargo:rerun-if-changed={}", firmware_dir.join("src/main.rs").display());
    println!("cargo:rerun-if-changed={}", firmware_dir.join("link.x").display());
    println!("cargo:rerun-if-changed={}", firmware_manifest.display());
    println!("cargo:rerun-if-changed={}", runtime_src.display());

    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let target_dir = firmware_dir.join("target");

    let status = Command::new(cargo)
        .current_dir(&firmware_dir)
        .arg("build")
        .arg("--release")
        .arg("--target")
        .arg("thumbv7em-none-eabihf")
        .arg("--target-dir")
        .arg(&target_dir)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("failed to invoke cargo to build thumbv7em-none-eabihf firmware");

    if !status.success() {
        panic!(
            "Failed to build native ARM firmware (thumbv7em-none-eabihf). Run `rustup target add thumbv7em-none-eabihf`."
        );
    }

    let elf_path = target_dir.join("thumbv7em-none-eabihf/release/spikerust-hub");
    let elf_bytes = fs::read(&elf_path)
        .unwrap_or_else(|e| panic!("Failed to read compiled firmware ELF at {}: {e}", elf_path.display()));

    let bin = firmware_packager::elf32_to_flash_bin(
        &elf_bytes,
        firmware_packager::FLASH_BASE_SPIKE_PRIME,
    )
    .expect("failed to convert ELF32 firmware to flat flash binary");

    let dfu = firmware_packager::build_dfuse_image(
        firmware_packager::FLASH_BASE_SPIKE_PRIME,
        "SpikeRust Hub STM32F413",
        &bin,
        firmware_packager::LEGO_USB_VID,
        firmware_packager::LEGO_SPIKE_DFU_PID,
    );

    write_if_changed(&out_dir.join("spikerust-hub.bin"), &bin);
    write_if_changed(&out_dir.join("spikerust-hub.dfu"), &dfu);

    tauri_build::build();
}

fn write_if_changed(path: &Path, data: &[u8]) {
    if fs::read(path).ok().as_deref() == Some(data) {
        return;
    }
    fs::write(path, data).unwrap_or_else(|e| panic!("failed writing {}: {e}", path.display()));
}
