//! Pure-Rust ELF32 (ARM) flash extractor and STM32 DfuSe (`.dfu`) image packager/parser.

pub const FLASH_BASE_SPIKE_PRIME: u32 = 0x0800_8000;
pub const FLASH_BASE_SPIKE_PRIME_64K: u32 = 0x0801_0000;
pub const LEGO_USB_VID: u16 = 0x0694;
pub const LEGO_SPIKE_DFU_PID: u16 = 0x0008;

/// Parses an ELF32 little-endian ARM image and produces a contiguous flat binary
/// starting at `flash_base`, filling alignment gaps with `0xFF`.
pub fn elf32_to_flash_bin(elf: &[u8], flash_base: u32) -> Result<Vec<u8>, String> {
    if elf.len() < 52 || &elf[0..4] != b"\x7fELF" {
        return Err("Invalid ELF header".into());
    }
    if elf[4] != 1 || elf[5] != 1 {
        return Err("Expected 32-bit little-endian ELF".into());
    }
    let u16_at = |o: usize| u16::from_le_bytes([elf[o], elf[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes([elf[o], elf[o + 1], elf[o + 2], elf[o + 3]]);

    let machine = u16_at(18);
    if machine != 40 {
        return Err(format!("Expected ARM EM_ARM (40), got {machine}"));
    }
    let phoff = u32_at(28) as usize;
    let phentsize = u16_at(42) as usize;
    let phnum = u16_at(44) as usize;
    if phentsize < 32 || phoff + phnum * phentsize > elf.len() {
        return Err("Invalid ELF program header table".into());
    }

    let mut segments: Vec<(u32, &[u8])> = Vec::new();
    let mut max_end: usize = 0;

    for i in 0..phnum {
        let h = phoff + i * phentsize;
        let p_type = u32_at(h);
        if p_type != 1 {
            continue; // PT_LOAD only
        }
        let p_offset = u32_at(h + 4) as usize;
        let p_vaddr = u32_at(h + 8);
        let p_paddr = u32_at(h + 12);
        let p_filesz = u32_at(h + 16) as usize;
        let p_flags = u32_at(h + 24);
        if p_filesz == 0 || (p_flags & 7) == 0 {
            continue;
        }
        let load_addr = if p_paddr != 0 { p_paddr } else { p_vaddr };
        // Ignore pure RAM segments above flash range unless physically loaded into flash
        if load_addr < flash_base || load_addr >= 0x1000_0000 {
            continue;
        }
        if p_offset + p_filesz > elf.len() {
            return Err("Truncated ELF PT_LOAD segment".into());
        }
        let rel = (load_addr - flash_base) as usize;
        let end = rel.checked_add(p_filesz).ok_or("Segment size overflow")?;
        if end > max_end {
            max_end = end;
        }
        segments.push((load_addr, &elf[p_offset..p_offset + p_filesz]));
    }

    if segments.is_empty() || max_end == 0 {
        return Err("No loadable FLASH segments found in ELF".into());
    }
    if max_end > 960 * 1024 {
        return Err(format!("Firmware image too large for STM32F413 slot ({max_end} B)"));
    }

    let mut bin = vec![0xFFu8; max_end];
    for (addr, data) in segments {
        let start = (addr - flash_base) as usize;
        bin[start..start + data.len()].copy_from_slice(data);
    }
    Ok(bin)
}

/// Standard DFU 1.1 / STMicroelectronics UM0391 CRC-32 (`init = 0xFFFFFFFF`, no final XOR).
pub fn dfu_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// Packages a flat flash binary into a spec-compliant STM32 DfuSe (`.dfu`) image.
pub fn build_dfuse_image(
    flash_base: u32,
    target_name: &str,
    flash_bin: &[u8],
    vid: u16,
    pid: u16,
) -> Vec<u8> {
    let element_hdr_len = 8usize;
    let target_hdr_len = 274usize;
    let prefix_len = 11usize;
    let target_size = (element_hdr_len + flash_bin.len()) as u32;
    let dfu_image_size = (prefix_len + target_hdr_len + element_hdr_len + flash_bin.len()) as u32;

    let mut out = Vec::with_capacity(dfu_image_size as usize + 16);
    // DfuSe Prefix (11 bytes)
    out.extend_from_slice(b"DfuSe");
    out.push(0x01); // bVersion
    out.extend_from_slice(&dfu_image_size.to_le_bytes());
    out.push(1); // bTargets

    // Target Prefix (274 bytes)
    out.extend_from_slice(b"Target");
    out.push(0); // bAlternateSetting
    out.extend_from_slice(&1u32.to_le_bytes()); // bNamed = true
    let mut name_buf = [0u8; 255];
    let nb = target_name.as_bytes();
    let copy_n = nb.len().min(254);
    name_buf[..copy_n].copy_from_slice(&nb[..copy_n]);
    out.extend_from_slice(&name_buf);
    out.extend_from_slice(&target_size.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // dwNbElements

    // Image Element (8 bytes + payload)
    out.extend_from_slice(&flash_base.to_le_bytes());
    out.extend_from_slice(&(flash_bin.len() as u32).to_le_bytes());
    out.extend_from_slice(flash_bin);

    // DFU 1.1 Suffix (16 bytes)
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // bcdDevice (any)
    out.extend_from_slice(&pid.to_le_bytes());
    out.extend_from_slice(&vid.to_le_bytes());
    out.extend_from_slice(&0x011Au16.to_le_bytes()); // bcdDFU = 1.1a (DfuSe)
    out.extend_from_slice(b"UFD");
    out.push(16); // bLength
    let crc = dfu_crc32(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DfUseElement {
    pub address: u32,
    pub data: Vec<u8>,
}

/// Validates and parses an STM32 DfuSe (`.dfu`) image back into writable elements.
pub fn parse_dfuse_image(dfu: &[u8]) -> Result<Vec<DfUseElement>, String> {
    if dfu.len() < 11 + 16 {
        return Err("Plik DFU jest za krótki.".into());
    }
    let suffix_start = dfu.len() - 16;
    if &dfu[suffix_start + 8..suffix_start + 11] != b"UFD" || dfu[suffix_start + 11] != 16 {
        return Err("Brak poprawnej sygnatury sufiksu DFU (UFD).".into());
    }
    let expected_crc = u32::from_le_bytes(dfu[dfu.len() - 4..].try_into().unwrap());
    let actual_crc = dfu_crc32(&dfu[..dfu.len() - 4]);
    if actual_crc != expected_crc {
        return Err(format!(
            "Nieprawidłowa suma kontrolna CRC-32 pliku DFU (oczekiwano 0x{expected_crc:08X}, obliczono 0x{actual_crc:08X})."
        ));
    }

    if &dfu[0..5] != b"DfuSe" || dfu[5] != 0x01 {
        return Err("Plik nie ma nagłówka DfuSe v1.".into());
    }
    let u32_at = |o: usize| u32::from_le_bytes([dfu[o], dfu[o + 1], dfu[o + 2], dfu[o + 3]]);
    let declared_size = u32_at(6) as usize;
    if declared_size != suffix_start {
        return Err("Rozmiar DfuSe nie zgadza się z długością pliku.".into());
    }
    let targets = dfu[10] as usize;
    let mut off = 11usize;
    let mut elements = Vec::new();
    for _ in 0..targets {
        if off + 274 > suffix_start || &dfu[off..off + 6] != b"Target" {
            return Err("Uszkodzony nagłówek Target DfuSe.".into());
        }
        let nb_elements = u32_at(off + 270) as usize;
        off += 274;
        for _ in 0..nb_elements {
            if off + 8 > suffix_start {
                return Err("Uszkodzony nagłówek elementu DfuSe.".into());
            }
            let addr = u32_at(off);
            let len = u32_at(off + 4) as usize;
            off += 8;
            if off + len > suffix_start {
                return Err("Element DfuSe wykracza poza dane obrazu.".into());
            }
            elements.push(DfUseElement {
                address: addr,
                data: dfu[off..off + len].to_vec(),
            });
            off += len;
        }
    }
    Ok(elements)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dfuse_round_trip_preserves_address_payload_and_validates_crc() {
        let bin = vec![0xAA, 0xBB, 0xCC, 0xDD, 0x11, 0x22];
        let dfu = build_dfuse_image(
            FLASH_BASE_SPIKE_PRIME,
            "SpikeRust Hub",
            &bin,
            LEGO_USB_VID,
            LEGO_SPIKE_DFU_PID,
        );
        let parsed = parse_dfuse_image(&dfu).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].address, FLASH_BASE_SPIKE_PRIME);
        assert_eq!(parsed[0].data, bin);

        let mut broken = dfu;
        broken[20] ^= 0x01;
        assert!(parse_dfuse_image(&broken).is_err());
    }
}
