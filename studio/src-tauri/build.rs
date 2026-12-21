use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn build_firmware_variant(
    cargo: &std::ffi::OsStr,
    firmware_dir: &Path,
    offset_tag: &str,
    flash_base: u32,
) -> (Vec<u8>, Vec<u8>) {
    let target_dir = firmware_dir.join(format!("target-{offset_tag}"));
    let status = Command::new(cargo)
        .current_dir(firmware_dir)
        .arg("build")
        .arg("--release")
        .arg("--target")
        .arg("thumbv7em-none-eabihf")
        .arg("--target-dir")
        .arg(&target_dir)
        .env("SPIKERUST_FLASH_OFFSET", offset_tag)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("failed to invoke cargo to build thumbv7em-none-eabihf firmware");
    if !status.success() {
        panic!(
            "Failed to build native ARM firmware ({offset_tag}, thumbv7em-none-eabihf). Run `rustup target add thumbv7em-none-eabihf`."
        );
    }

    let elf_path = target_dir.join("thumbv7em-none-eabihf/release/spikerust-hub");
    let elf_bytes = fs::read(&elf_path)
        .unwrap_or_else(|e| panic!("Failed to read compiled firmware ELF at {}: {e}", elf_path.display()));
    let bin = firmware_packager::elf32_to_flash_bin(&elf_bytes, flash_base)
        .expect("failed to convert ELF32 firmware to flat flash binary");
    assert!(
        bin.len() >= 0x284 && bin[0x1F0] < 0x0F && bin[0x264] < 0x0F,
        "Embedded firmware ({offset_tag}) failed mboot FW_INFO validation at offsets 0x1F0/0x264"
    );

    let dfu = firmware_packager::build_dfuse_image(
        flash_base,
        &format!("SpikeRust Hub STM32F413 ({offset_tag})"),
        &bin,
        firmware_packager::LEGO_USB_VID,
        firmware_packager::LEGO_SPIKE_DFU_PID,
    );
    (bin, dfu)
}

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let firmware_dir = manifest_dir.join("../../firmware/hub-stm32f413");
    let firmware_manifest = firmware_dir.join("Cargo.toml");
    let runtime_src = manifest_dir.join("../../firmware/runtime-core/src/lib.rs");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());

    println!("cargo:rerun-if-changed={}", firmware_dir.join("src/main.rs").display());
    println!("cargo:rerun-if-changed={}", firmware_dir.join("link.x").display());
    println!("cargo:rerun-if-changed={}", firmware_dir.join("build.rs").display());
    println!("cargo:rerun-if-changed={}", firmware_manifest.display());
    println!("cargo:rerun-if-changed={}", runtime_src.display());

    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());

    let (bin32, dfu32) = build_firmware_variant(
        &cargo,
        &firmware_dir,
        "32k",
        firmware_packager::FLASH_BASE_SPIKE_PRIME,
    );
    let (bin64, dfu64) = build_firmware_variant(
        &cargo,
        &firmware_dir,
        "64k",
        firmware_packager::FLASH_BASE_SPIKE_PRIME_64K,
    );

    write_if_changed(&out_dir.join("spikerust-hub.bin"), &bin32);
    write_if_changed(&out_dir.join("spikerust-hub.dfu"), &dfu32);
    write_if_changed(&out_dir.join("spikerust-hub-64k.bin"), &bin64);
    write_if_changed(&out_dir.join("spikerust-hub-64k.dfu"), &dfu64);

    tauri_build::build();
}

fn write_if_changed(path: &Path, data: &[u8]) {
    if fs::read(path).ok().as_deref() == Some(data) {
        return;
    }
    fs::write(path, data).unwrap_or_else(|e| panic!("failed writing {}: {e}", path.display()));
}
