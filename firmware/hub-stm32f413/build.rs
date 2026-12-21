use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut link_x = include_str!("link.x").to_string();
    println!("cargo:rerun-if-env-changed=SPIKERUST_FLASH_OFFSET");
    if env::var("SPIKERUST_FLASH_OFFSET").as_deref() == Ok("64k") {
        assert!(link_x.contains("0x08008000"));
        link_x = link_x.replace(
            "FLASH : ORIGIN = 0x08008000, LENGTH = 992K",
            "FLASH : ORIGIN = 0x08010000, LENGTH = 960K",
        );
    }
    let out_link = out.join("spikerust-link.x");
    fs::write(&out_link, link_x).unwrap();
    let target = env::var("TARGET").unwrap_or_default();
    if target.starts_with("thumb") {
        println!("cargo:rustc-link-arg=-T{}", out_link.display());
    }
    println!("cargo:rerun-if-changed=link.x");
    println!("cargo:rerun-if-changed=build.rs");
}
