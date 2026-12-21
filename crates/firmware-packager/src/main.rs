use firmware_packager::{
    build_dfuse_image, elf32_to_flash_bin, FLASH_BASE_SPIKE_PRIME, LEGO_SPIKE_DFU_PID,
    LEGO_USB_VID,
};
use std::{env, fs, process};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() != 3 {
        eprintln!("Usage: firmware-packager <input.elf> <output.bin> <output.dfu>");
        process::exit(2);
    }
    let elf = fs::read(&args[0]).unwrap_or_else(|e| {
        eprintln!("Failed to read ELF {}: {e}", args[0]);
        process::exit(1);
    });
    let bin = elf32_to_flash_bin(&elf, FLASH_BASE_SPIKE_PRIME).unwrap_or_else(|e| {
        eprintln!("Failed to extract flash binary: {e}");
        process::exit(1);
    });
    let dfu = build_dfuse_image(
        FLASH_BASE_SPIKE_PRIME,
        "SpikeRust Hub STM32F413",
        &bin,
        LEGO_USB_VID,
        LEGO_SPIKE_DFU_PID,
    );
    fs::write(&args[1], &bin).unwrap_or_else(|e| {
        eprintln!("Failed to write BIN {}: {e}", args[1]);
        process::exit(1);
    });
    fs::write(&args[2], &dfu).unwrap_or_else(|e| {
        eprintln!("Failed to write DFU {}: {e}", args[2]);
        process::exit(1);
    });
    println!(
        "Packaged native firmware: {} B (.bin), {} B (.dfu) @ 0x{:08X}",
        bin.len(),
        dfu.len(),
        FLASH_BASE_SPIKE_PRIME
    );
}
