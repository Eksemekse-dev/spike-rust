//! Real USB DFU 1.1 + STM32 DfuSe firmware flasher built directly on `nusb`.
//! Targets LEGO SPIKE Prime Large Hub DFU (`0694:0008`) and STM32 DFU (`0483:DF11`).

use firmware_packager::{DfUseElement, LEGO_SPIKE_DFU_PID, LEGO_USB_VID};
use nusb::transfer::{ControlIn, ControlOut, ControlType, Recipient};
use nusb::{DeviceInfo, Interface, MaybeFuture};
use serde::Serialize;
use std::time::Duration;

pub const LEGO_SPIKE_NORMAL_PID: u16 = 0x0009;
pub const LEGO_INVENTOR_DFU_PID: u16 = 0x0011;
pub const STM32_DFU_VID: u16 = 0x0483;
pub const STM32_DFU_PID: u16 = 0xDF11;

const DFU_DETACH: u8 = 0x00;
const DFU_DNLOAD: u8 = 0x01;
const DFU_GETSTATUS: u8 = 0x03;
const DFU_CLRSTATUS: u8 = 0x04;
const DFU_ABORT: u8 = 0x06;

const STATE_APP_IDLE: u8 = 0;
const STATE_APP_DETACH: u8 = 1;
const STATE_DFU_IDLE: u8 = 2;
const STATE_DFU_DNLOAD_SYNC: u8 = 3;
const STATE_DFU_DNBUSY: u8 = 4;
const STATE_DFU_DNLOAD_IDLE: u8 = 5;
const STATE_DFU_MANIFEST_SYNC: u8 = 6;
const STATE_DFU_MANIFEST: u8 = 7;
const STATE_DFU_MANIFEST_WAIT_RESET: u8 = 8;
const STATE_DFU_ERROR: u8 = 10;

const DFUSE_CMD_SET_ADDRESS: u8 = 0x21;
const DFUSE_CMD_ERASE: u8 = 0x41;
const DFUSE_BLOCK_SIZE: usize = 2048;

#[derive(Debug, Clone, Serialize)]
pub struct UsbHubDevice {
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub name: String,
    pub mode: String,
    pub dfu_ready: bool,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FlashProgressEvent {
    pub stage: String,
    pub current: usize,
    pub total: usize,
    pub message: String,
}

fn device_id_string(dev: &DeviceInfo, index: usize) -> String {
    let serial = dev.serial_number().unwrap_or("noserial");
    format!(
        "{:04X}:{:04X}:{}:{}:{}:{index}",
        dev.vendor_id(),
        dev.product_id(),
        dev.bus_id(),
        dev.device_address(),
        serial
    )
}

fn classify_device(dev: &DeviceInfo) -> Option<(String, String, bool, String)> {
    let vid = dev.vendor_id();
    let pid = dev.product_id();
    if vid == LEGO_USB_VID && (pid == LEGO_SPIKE_DFU_PID || pid == LEGO_INVENTOR_DFU_PID) {
        return Some((
            dev.product_string()
                .unwrap_or("LEGO SPIKE Prime Hub (DFU)")
                .to_string(),
            "DFU Bootloader".into(),
            true,
            "Gotowy do natywnego wgrania firmware (USB DFU).".into(),
        ));
    }
    if vid == STM32_DFU_VID && pid == STM32_DFU_PID {
        return Some((
            dev.product_string()
                .unwrap_or("STM32 Bootloader DFU")
                .to_string(),
            "STM32 DFU".into(),
            true,
            "Wykryto bootloader STM32 DFU (0483:DF11).".into(),
        ));
    }
    if vid == LEGO_USB_VID && pid == LEGO_SPIKE_NORMAL_PID {
        return Some((
            dev.product_string()
                .unwrap_or("LEGO SPIKE Prime Hub (USB)")
                .to_string(),
            "Tryb normalny".into(),
            false,
            "Aby wejść w DFU: odłącz USB, wyłącz hub, przytrzymaj przycisk Bluetooth i podłącz USB aż dioda zamiga kolorowo.".into(),
        ));
    }
    if vid == LEGO_USB_VID {
        return Some((
            dev.product_string()
                .unwrap_or("LEGO USB Device")
                .to_string(),
            format!("LEGO 0x{pid:04X}"),
            false,
            "Wykryto urządzenie LEGO USB. Dla wgrywania firmware wymagany jest tryb DFU (0694:0008).".into(),
        ));
    }
    None
}

pub fn scan_usb_hubs() -> Result<Vec<UsbHubDevice>, String> {
    let iter = nusb::list_devices()
        .wait()
        .map_err(|e| format!("Nie udało się przeskanować szyny USB: {e}"))?;
    let mut out = Vec::new();
    for (idx, dev) in iter.enumerate() {
        if let Some((name, mode, dfu_ready, hint)) = classify_device(&dev) {
            out.push(UsbHubDevice {
                id: device_id_string(&dev, idx),
                vendor_id: dev.vendor_id(),
                product_id: dev.product_id(),
                name,
                mode,
                dfu_ready,
                hint,
            });
        }
    }
    Ok(out)
}

fn find_dfu_interface_number(dev: &nusb::Device) -> u8 {
    if let Ok(cfg) = dev.active_configuration() {
        for iface in cfg.interfaces() {
            for alt in iface.alt_settings() {
                if alt.class() == 0xFE && alt.subclass() == 0x01 {
                    return iface.interface_number();
                }
            }
        }
    }
    0
}

#[derive(Debug, Clone, Copy)]
struct DfuStatus {
    status: u8,
    poll_timeout_ms: u32,
    state: u8,
}

fn dfu_get_status(iface: &Interface, iface_num: u16) -> Result<DfuStatus, String> {
    let data = iface
        .control_in(
            ControlIn {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: DFU_GETSTATUS,
                value: 0,
                index: iface_num,
                length: 6,
            },
            Duration::from_secs(3),
        )
        .wait()
        .map_err(|e| format!("Błąd USB DFU_GETSTATUS: {e}"))?;
    if data.len() < 6 {
        return Err("Urządzenie zwróciło skróconą odpowiedź DFU_GETSTATUS.".into());
    }
    let poll_timeout_ms =
        u32::from(data[1]) | (u32::from(data[2]) << 8) | (u32::from(data[3]) << 16);
    Ok(DfuStatus {
        status: data[0],
        poll_timeout_ms: poll_timeout_ms.clamp(5, 5000),
        state: data[4],
    })
}

fn dfu_clr_status(iface: &Interface, iface_num: u16) -> Result<(), String> {
    iface
        .control_out(
            ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: DFU_CLRSTATUS,
                value: 0,
                index: iface_num,
                data: &[],
            },
            Duration::from_secs(2),
        )
        .wait()
        .map(|_| ())
        .map_err(|e| format!("Błąd USB DFU_CLRSTATUS: {e}"))
}

fn dfu_abort(iface: &Interface, iface_num: u16) -> Result<(), String> {
    iface
        .control_out(
            ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: DFU_ABORT,
                value: 0,
                index: iface_num,
                data: &[],
            },
            Duration::from_secs(2),
        )
        .wait()
        .map(|_| ())
        .map_err(|e| format!("Błąd USB DFU_ABORT: {e}"))
}

fn dfu_dnload(
    iface: &Interface,
    iface_num: u16,
    block_num: u16,
    payload: &[u8],
) -> Result<(), String> {
    iface
        .control_out(
            ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: DFU_DNLOAD,
                value: block_num,
                index: iface_num,
                data: payload,
            },
            Duration::from_secs(10),
        )
        .wait()
        .map(|_| ())
        .map_err(|e| format!("Błąd USB DFU_DNLOAD (block {block_num}): {e}"))
}

fn ensure_dfu_idle(iface: &Interface, iface_num: u16) -> Result<(), String> {
    for _ in 0..8 {
        let st = dfu_get_status(iface, iface_num)?;
        match st.state {
            STATE_DFU_IDLE => return Ok(()),
            STATE_DFU_ERROR => dfu_clr_status(iface, iface_num)?,
            STATE_DFU_DNLOAD_IDLE | STATE_DFU_MANIFEST_SYNC => dfu_abort(iface, iface_num)?,
            STATE_APP_IDLE | STATE_APP_DETACH => {
                let _ = iface
                    .control_out(
                        ControlOut {
                            control_type: ControlType::Class,
                            recipient: Recipient::Interface,
                            request: DFU_DETACH,
                            value: 1000,
                            index: iface_num,
                            data: &[],
                        },
                        Duration::from_secs(2),
                    )
                    .wait();
                return Err("Hub jest w trybie aplikacji, nie w DFU bootloaderze.".into());
            }
            _ => std::thread::sleep(Duration::from_millis(u64::from(st.poll_timeout_ms))),
        }
    }
    Err("Nie udało się wprowadzić interfejsu DFU w stan dfuIDLE.".into())
}

fn wait_dnload_complete(iface: &Interface, iface_num: u16) -> Result<(), String> {
    for _ in 0..40 {
        let st = dfu_get_status(iface, iface_num)?;
        if st.status != 0 {
            let _ = dfu_clr_status(iface, iface_num);
            return Err(format!("Bootloader DFU zgłosił błąd status={:#04X} (state={}).", st.status, st.state));
        }
        match st.state {
            STATE_DFU_DNLOAD_IDLE | STATE_DFU_IDLE => return Ok(()),
            STATE_DFU_DNBUSY | STATE_DFU_DNLOAD_SYNC => {
                std::thread::sleep(Duration::from_millis(u64::from(st.poll_timeout_ms)));
            }
            other => {
                return Err(format!("Nieoczekiwany stan DFU podczas zapisu: {other}."));
            }
        }
    }
    Err("Przekroczono limit czasu oczekiwania na zapis/kasowanie sektora Flash.".into())
}

/// STM32F413 1 MiB Flash sector layout (starts at 0x0800_0000).
fn stm32f413_sectors_for_range(start_addr: u32, len: usize) -> Vec<u32> {
    const SECTORS: &[(u32, u32)] = &[
        (0x0800_0000, 16 * 1024),
        (0x0800_4000, 16 * 1024),
        (0x0800_8000, 16 * 1024),
        (0x0800_C000, 16 * 1024),
        (0x0801_0000, 64 * 1024),
        (0x0802_0000, 128 * 1024),
        (0x0804_0000, 128 * 1024),
        (0x0806_0000, 128 * 1024),
        (0x0808_0000, 128 * 1024),
        (0x080A_0000, 128 * 1024),
        (0x080C_0000, 128 * 1024),
        (0x080E_0000, 128 * 1024),
    ];
    let end_addr = start_addr.saturating_add(len as u32);
    SECTORS
        .iter()
        .copied()
        .filter(|&(base, sz)| {
            let s_end = base + sz;
            base >= 0x0800_8000 && start_addr < s_end && end_addr > base
        })
        .map(|(base, _)| base)
        .collect()
}

pub fn flash_dfuse_elements<F>(
    device_id: Option<&str>,
    elements: &[DfUseElement],
    mut progress: F,
) -> Result<usize, String>
where
    F: FnMut(FlashProgressEvent),
{
    let list: Vec<(usize, DeviceInfo)> = nusb::list_devices()
        .wait()
        .map_err(|e| format!("Błąd skanowania USB: {e}"))?
        .enumerate()
        .collect();

    let target_dev = if let Some(wanted) = device_id {
        list.into_iter()
            .find(|(idx, d)| device_id_string(d, *idx) == wanted)
            .map(|(_, d)| d)
            .ok_or_else(|| "Wybrane urządzenie USB DFU zostało odłączone. Odśwież listę USB.".to_string())?
    } else {
        list.into_iter()
            .find(|(_, d)| classify_device(d).is_some_and(|(_, _, ready, _)| ready))
            .map(|(_, d)| d)
            .ok_or_else(|| {
                "Nie znaleziono huba w trybie USB DFU (0694:0008 lub 0483:DF11). Przytrzymaj przycisk Bluetooth podczas podłączania kabla USB."
                    .to_string()
            })?
    };

    let dev = target_dev.open().wait().map_err(|e| {
        format!(
            "Nie udało się otworzyć urządzenia USB DFU ({e}). Na Windows zainstaluj sterownik WinUSB dla 0694:0008 (np. narzędziem Zadig)."
        )
    })?;
    let iface_num = find_dfu_interface_number(&dev);
    let iface = dev.claim_interface(iface_num).wait().map_err(|e| {
        format!(
            "Nie można zająć interfejsu DFU #{iface_num} ({e}). Sprawdź sterownik WinUSB w systemie Windows."
        )
    })?;

    ensure_dfu_idle(&iface, u16::from(iface_num))?;

    let mut total_bytes = 0usize;
    let mut sectors_to_erase = Vec::new();
    for el in elements {
        if el.address < 0x0800_8000 {
            return Err(format!(
                "Odmowa zapisu pod chroniony adres bootloadera 0x{:08X} (< 0x08008000).",
                el.address
            ));
        }
        total_bytes += el.data.len();
        for s in stm32f413_sectors_for_range(el.address, el.data.len()) {
            if !sectors_to_erase.contains(&s) {
                sectors_to_erase.push(s);
            }
        }
    }

    let erase_count = sectors_to_erase.len();
    for (idx, sector_addr) in sectors_to_erase.iter().enumerate() {
        progress(FlashProgressEvent {
            stage: "erase".into(),
            current: idx + 1,
            total: erase_count,
            message: format!("Kasowanie sektora Flash 0x{sector_addr:08X} ({}/{erase_count})…", idx + 1),
        });
        let ab = sector_addr.to_le_bytes();
        let cmd = [DFUSE_CMD_ERASE, ab[0], ab[1], ab[2], ab[3]];
        dfu_dnload(&iface, u16::from(iface_num), 0, &cmd)?;
        wait_dnload_complete(&iface, u16::from(iface_num))?;
    }

    let mut written = 0usize;
    for el in elements {
        let mut cursor = 0usize;
        while cursor < el.data.len() {
            let chunk_end = (cursor + DFUSE_BLOCK_SIZE).min(el.data.len());
            let addr = el.address + cursor as u32;
            let ab = addr.to_le_bytes();
            let set_addr = [DFUSE_CMD_SET_ADDRESS, ab[0], ab[1], ab[2], ab[3]];
            dfu_dnload(&iface, u16::from(iface_num), 0, &set_addr)?;
            wait_dnload_complete(&iface, u16::from(iface_num))?;

            let block = &el.data[cursor..chunk_end];
            dfu_dnload(&iface, u16::from(iface_num), 2, block)?;
            wait_dnload_complete(&iface, u16::from(iface_num))?;

            written += block.len();
            progress(FlashProgressEvent {
                stage: "flash".into(),
                current: written,
                total: total_bytes,
                message: format!(
                    "Wgrywanie Flash 0x{addr:08X}: {written}/{total_bytes} B ({}%)",
                    (written * 100) / total_bytes.max(1)
                ),
            });
            cursor = chunk_end;
        }
    }

    progress(FlashProgressEvent {
        stage: "manifest".into(),
        current: total_bytes,
        total: total_bytes,
        message: "Weryfikacja i restart huba do natywnego firmware SpikeRust…".into(),
    });
    dfu_dnload(&iface, u16::from(iface_num), 2, &[])?;
    for _ in 0..8 {
        match dfu_get_status(&iface, u16::from(iface_num)) {
            Ok(st) if matches!(st.state, STATE_DFU_MANIFEST | STATE_DFU_MANIFEST_WAIT_RESET | STATE_DFU_IDLE) => {
                break;
            }
            Ok(st) if st.state == STATE_DFU_MANIFEST_SYNC => {
                std::thread::sleep(Duration::from_millis(u64::from(st.poll_timeout_ms)));
            }
            // Device reset during manifest often disconnects USB immediately — that's expected!
            Err(_) => break,
            Ok(_) => break,
        }
    }

    Ok(total_bytes)
}
