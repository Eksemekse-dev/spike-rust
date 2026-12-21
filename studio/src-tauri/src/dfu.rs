use firmware_packager::{
    DfUseElement, FLASH_BASE_SPIKE_PRIME, FLASH_BASE_SPIKE_PRIME_64K, LEGO_SPIKE_DFU_PID,
    LEGO_USB_VID,
};
use nusb::{
    transfer::{ControlIn, ControlType, Recipient},
    DeviceInfo, Interface, MaybeFuture,
};
use serde::Serialize;
use std::time::Duration;

const DFU_DNLOAD: u8 = 1;
const DFU_GETSTATUS: u8 = 3;
const DFU_CLRSTATUS: u8 = 4;
const DFU_ABORT: u8 = 6;

const STATE_APP_IDLE: u8 = 0x00;
const STATE_APP_DETACH: u8 = 0x01;
const STATE_DFU_IDLE: u8 = 0x02;
const STATE_DFU_DNLOAD_SYNC: u8 = 0x03;
const STATE_DFU_DNBUSY: u8 = 0x04;
const STATE_DFU_DNLOAD_IDLE: u8 = 0x05;
const STATE_DFU_MANIFEST_SYNC: u8 = 0x06;
const STATE_DFU_MANIFEST: u8 = 0x07;
const STATE_DFU_MANIFEST_WAIT_RESET: u8 = 0x08;
const STATE_DFU_UPLOAD_IDLE: u8 = 0x09;
const STATE_DFU_ERROR: u8 = 0x0A;

const DFUSE_CMD_SET_ADDRESS: u8 = 0x21;
const DFUSE_CMD_ERASE: u8 = 0x41;

const STM_DFU_VID: u16 = 0x0483;
const STM_DFU_PID: u16 = 0xDF11;
const LEGO_PRIME_APP_PID: u16 = 0x0009;
const LEGO_INVENTOR_DFU_PID: u16 = 0x0010;
const LEGO_INVENTOR_APP_PID: u16 = 0x0011;
const LEGO_ESSENTIAL_DFU_PID: u16 = 0x000C;

const DEFAULT_TRANSFER_SIZE: usize = 2048;

#[derive(Debug, Clone, Serialize)]
pub struct UsbHubDevice {
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub bcd_device: u16,
    pub bootloader_kb: u32,
    pub firmware_base: String,
    pub mcu_family: String,
    pub name: String,
    pub mode: String,
    pub dfu_ready: bool,
    pub winusb_ok: bool,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FlashProgressEvent {
    pub stage: String,
    pub current: usize,
    pub total: usize,
    pub message: String,
}

fn device_id_string(dev: &DeviceInfo, idx: usize) -> String {
    format!(
        "{:04x}:{:04x}:{}:{}",
        dev.vendor_id(),
        dev.product_id(),
        dev.busnum(),
        idx
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HubPlatformKind {
    PrimeF4Frozen32k,
    PrimeF4Mboot64k,
    PrimeH5Mboot64k,
    Essential32k,
    StmGeneric,
}

fn detect_platform_kind(
    vid: u16,
    pid: u16,
    bcd: u16,
    layout_str: Option<&str>,
) -> HubPlatformKind {
    if vid == STM_DFU_VID && pid == STM_DFU_PID {
        return HubPlatformKind::StmGeneric;
    }
    if pid == LEGO_ESSENTIAL_DFU_PID {
        return HubPlatformKind::Essential32k;
    }
    if bcd == 0x0100 {
        return HubPlatformKind::PrimeF4Frozen32k;
    }
    if let Some(layout) = layout_str {
        if layout.contains("08Kg") {
            return HubPlatformKind::PrimeH5Mboot64k;
        }
        if layout.contains("064Kg") || layout.contains("128Kg") {
            return HubPlatformKind::PrimeF4Mboot64k;
        }
    }
    if bcd == 0x0300 {
        HubPlatformKind::PrimeF4Mboot64k
    } else {
        HubPlatformKind::PrimeF4Frozen32k
    }
}

fn platform_flash_geometry(kind: HubPlatformKind) -> (u32, u32, &'static str) {
    match kind {
        HubPlatformKind::PrimeF4Frozen32k | HubPlatformKind::Essential32k | HubPlatformKind::StmGeneric => {
            (32, FLASH_BASE_SPIKE_PRIME, "f4")
        }
        HubPlatformKind::PrimeF4Mboot64k => (64, FLASH_BASE_SPIKE_PRIME_64K, "f4"),
        HubPlatformKind::PrimeH5Mboot64k => (64, FLASH_BASE_SPIKE_PRIME_64K, "h5"),
    }
}

fn classify_device(dev: &DeviceInfo) -> Option<(String, String, bool, String)> {
    let vid = dev.vendor_id();
    let pid = dev.product_id();
    let product = dev.product_string().unwrap_or("");
    if vid == LEGO_USB_VID {
        match pid {
            LEGO_SPIKE_DFU_PID => Some((
                if product.is_empty() {
                    "LEGO SPIKE Prime DFU".into()
                } else {
                    product.into()
                },
                "DFU Bootloader".into(),
                true,
                "Gotowy do wgrywania natywnego firmware przez USB DFU.".into(),
            )),
            LEGO_INVENTOR_DFU_PID => Some((
                if product.is_empty() {
                    "LEGO MINDSTORMS Hub DFU".into()
                } else {
                    product.into()
                },
                "DFU Bootloader".into(),
                true,
                "Gotowy do wgrywania natywnego firmware przez USB DFU.".into(),
            )),
            LEGO_ESSENTIAL_DFU_PID => Some((
                "LEGO SPIKE Essential DFU".into(),
                "DFU Bootloader".into(),
                true,
                "Wykryto SPIKE Essential — firmware docelowy w IDE jest dla SPIKE Prime.".into(),
            )),
            LEGO_PRIME_APP_PID | LEGO_INVENTOR_APP_PID => Some((
                if product.is_empty() {
                    "LEGO SPIKE Prime USB".into()
                } else {
                    product.into()
                },
                "Tryb aplikacji (nie DFU)".into(),
                false,
                "Hub działa w trybie aplikacji. Odłącz USB, wyłącz hub, przytrzymaj przycisk Bluetooth i podłącz USB.".into(),
            )),
            _ => Some((
                if product.is_empty() {
                    format!("LEGO USB ({vid:04X}:{pid:04X})")
                } else {
                    product.into()
                },
                "USB LEGO".into(),
                false,
                "Sprawdź tryb DFU (przytrzymaj Bluetooth przy podłączaniu kabla USB).".into(),
            )),
        }
    } else if vid == STM_DFU_VID && pid == STM_DFU_PID {
        Some((
            if product.is_empty() {
                "STM32 Bootloader DFU".into()
            } else {
                product.into()
            },
            "DFU Bootloader".into(),
            true,
            "Gotowy do wgrywania natywnego firmware STM32F413.".into(),
        ))
    } else {
        None
    }
}

fn find_dfu_interface_info(dev: &nusb::Device) -> (u8, u8, usize, u8) {
    if let Ok(cfg) = dev.active_configuration() {
        for iface in cfg.interfaces() {
            for alt in iface.alt_settings() {
                if alt.class() == 0xFE && alt.subclass() == 0x01 {
                    let mut xfer = DEFAULT_TRANSFER_SIZE;
                    for desc in alt.descriptors() {
                        // USB DFU Functional Descriptor (bDescriptorType = 0x21, length >= 9)
                        if desc.descriptor_type() == 0x21 && desc.len() >= 7 {
                            let w_xfer = u16::from_le_bytes([desc[5], desc[6]]) as usize;
                            if w_xfer >= 64 && w_xfer <= 4096 {
                                xfer = w_xfer;
                            }
                        }
                    }
                    let str_idx = alt.string_index().map(|n| n.get()).unwrap_or(0);
                    return (
                        iface.interface_number(),
                        alt.alternate_setting(),
                        xfer,
                        str_idx,
                    );
                }
            }
        }
    }
    (0, 0, DEFAULT_TRANSFER_SIZE, 0)
}

fn read_usb_string(dev: &nusb::Device, idx: u8) -> Option<String> {
    if idx == 0 {
        return None;
    }
    let nz = std::num::NonZeroU8::new(idx)?;
    let langs: Vec<u16> = dev
        .get_string_descriptor_supported_languages(Duration::from_secs(1))
        .wait()
        .map(|it| it.collect())
        .unwrap_or_else(|_| vec![0x0409]);
    let lang = langs.first().copied().unwrap_or(0x0409);
    dev.get_string_descriptor(nz, lang, Duration::from_secs(1))
        .wait()
        .ok()
}

pub fn scan_usb_hubs() -> Result<Vec<UsbHubDevice>, String> {
    let devices = nusb::list_devices()
        .wait()
        .map_err(|e| format!("Błąd skanowania magistrali USB: {e}"))?;
    let mut out = Vec::new();
    for (idx, dev) in devices.enumerate() {
        if let Some((name, mode, dfu_ready, mut hint)) = classify_device(&dev) {
            let bcd = dev.device_version();
            let mut winusb_ok = false;
            let mut layout_str = None;
            if dfu_ready {
                match dev.open().wait() {
                    Ok(opened) => {
                        let (iface_num, _, _, str_idx) = find_dfu_interface_info(&opened);
                        layout_str = read_usb_string(&opened, str_idx);
                        match opened.claim_interface(iface_num).wait() {
                            Ok(_) => {
                                winusb_ok = true;
                            }
                            Err(e) => {
                                hint = format!(
                                    "Wykryto DFU, ale system odmówił dostępu ({e}). Na Windows zainstaluj sterownik WinUSB dla 0694:0008 (np. programem Zadig)."
                                );
                            }
                        }
                    }
                    Err(e) => {
                        hint = format!(
                            "Wykryto DFU, ale nie można otworzyć urządzenia ({e}). Na Windows zainstaluj sterownik WinUSB dla 0694:0008 (Zadig)."
                        );
                    }
                }
            }

            let kind = detect_platform_kind(
                dev.vendor_id(),
                dev.product_id(),
                bcd,
                layout_str.as_deref(),
            );
            let (bl_kb, base_addr, mcu) = platform_flash_geometry(kind);
            if dfu_ready && winusb_ok {
                hint = match kind {
                    HubPlatformKind::PrimeH5Mboot64k => format!(
                        "Wykryto nowszy hub 2026 (STM32H5, bcd=0x{bcd:04X}, 64 KB BL). Wbudowany firmware SpikeRust jest dla STM32F413."
                    ),
                    HubPlatformKind::PrimeF4Mboot64k => format!(
                        "WinUSB OK · wykryto drugi bootloader mboot (bcd=0x{bcd:04X}, 64 KB BL @ 0x{base_addr:08X}) — gotowy do wgrywania."
                    ),
                    _ => format!(
                        "WinUSB OK · fabryczny bootloader F4 (bcd=0x{bcd:04X}, 32 KB BL @ 0x{base_addr:08X}) — gotowy do wgrywania."
                    ),
                };
            }

            out.push(UsbHubDevice {
                id: device_id_string(&dev, idx),
                vendor_id: dev.vendor_id(),
                product_id: dev.product_id(),
                bcd_device: bcd,
                bootloader_kb: bl_kb,
                firmware_base: format!("0x{base_addr:08X}"),
                mcu_family: mcu.to_string(),
                name,
                mode,
                dfu_ready,
                winusb_ok,
                hint,
            });
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy)]
struct DfuStatus {
    status: u8,
    poll_timeout_ms: u32,
    state: u8,
    string_idx: u8,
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
            Duration::from_secs(20),
        )
        .wait()
        .map_err(|e| format!("Błąd odczytu statusu DFU (GETSTATUS): {e}"))?;
    if data.len() < 6 {
        return Err("Bootloader zwrócił zbyt krótką odpowiedź DFU_GETSTATUS.".into());
    }
    let poll = u32::from(data[1]) | (u32::from(data[2]) << 8) | (u32::from(data[3]) << 16);
    Ok(DfuStatus {
        status: data[0],
        poll_timeout_ms: poll,
        state: data[4],
        string_idx: data[5],
    })
}

fn dfu_clr_status(iface: &Interface, iface_num: u16) -> Result<(), String> {
    iface
        .control_out(
            nusb::transfer::ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: DFU_CLRSTATUS,
                value: 0,
                index: iface_num,
                data: &[],
            },
            Duration::from_secs(4),
        )
        .wait()
        .map_err(|e| format!("Błąd DFU_CLRSTATUS: {e}"))?;
    Ok(())
}

fn dfu_abort(iface: &Interface, iface_num: u16) -> Result<(), String> {
    iface
        .control_out(
            nusb::transfer::ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: DFU_ABORT,
                value: 0,
                index: iface_num,
                data: &[],
            },
            Duration::from_secs(4),
        )
        .wait()
        .map_err(|e| format!("Błąd DFU_ABORT: {e}"))?;
    Ok(())
}

fn dfu_dnload(
    iface: &Interface,
    iface_num: u16,
    w_value: u16,
    data: &[u8],
) -> Result<(), String> {
    iface
        .control_out(
            nusb::transfer::ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: DFU_DNLOAD,
                value: w_value,
                index: iface_num,
                data,
            },
            Duration::from_secs(5),
        )
        .wait()
        .map_err(|e| format!("Błąd zapisu DFU_DNLOAD (block {w_value}): {e}"))?;
    Ok(())
}

fn ensure_dfu_idle(iface: &Interface, iface_num: u16) -> Result<(), String> {
    for _ in 0..8 {
        let st = dfu_get_status(iface, iface_num)?;
        match st.state {
            STATE_DFU_IDLE => return Ok(()),
            STATE_DFU_DNLOAD_IDLE | STATE_DFU_UPLOAD_IDLE | STATE_DFU_DNLOAD_SYNC => {
                dfu_abort(iface, iface_num)?;
            }
            STATE_DFU_ERROR => {
                dfu_clr_status(iface, iface_num)?;
            }
            STATE_APP_IDLE | STATE_APP_DETACH => {
                return Err(
                    "Hub jest uruchomiony w trybie aplikacji, a nie w bootloaderze DFU."
                        .into(),
                );
            }
            _ => {
                std::thread::sleep(Duration::from_millis(u64::from(st.poll_timeout_ms.max(15))));
            }
        }
    }
    Err("Nie udało się wprowadzić interfejsu DFU w stan dfuIDLE.".into())
}

fn wait_dnload_complete(
    dev: &nusb::Device,
    iface: &Interface,
    iface_num: u16,
) -> Result<(), String> {
    // Pybricks/mboot quirk: mboot returns bwPollTimeout = 0 during flash sector erase (~1.5s)!
    // Always sleep >= 15 ms when DNBUSY and allow up to 500 polls (~7.5 s).
    for _ in 0..500 {
        let st = dfu_get_status(iface, iface_num)?;
        if st.status != 0 {
            let extra = read_usb_string(dev, st.string_idx).unwrap_or_default();
            let _ = dfu_clr_status(iface, iface_num);
            return Err(if extra.is_empty() {
                format!(
                    "Bootloader DFU zgłosił błąd status={:#04X} (state={}).",
                    st.status, st.state
                )
            } else {
                format!(
                    "Bootloader DFU zgłosił błąd status={:#04X}: {extra}",
                    st.status
                )
            });
        }
        match st.state {
            STATE_DFU_DNLOAD_IDLE | STATE_DFU_IDLE => return Ok(()),
            STATE_DFU_DNBUSY | STATE_DFU_DNLOAD_SYNC => {
                std::thread::sleep(Duration::from_millis(u64::from(st.poll_timeout_ms.max(15))));
            }
            other => {
                return Err(format!("Nieoczekiwany stan DFU podczas zapisu: {other}."));
            }
        }
    }
    Err("Przekroczono limit czasu oczekiwania na zapis/kasowanie sektora Flash.".into())
}

fn set_address(
    dev: &nusb::Device,
    iface: &Interface,
    iface_num: u16,
    addr: u32,
) -> Result<(), String> {
    let ab = addr.to_le_bytes();
    let cmd = [DFUSE_CMD_SET_ADDRESS, ab[0], ab[1], ab[2], ab[3]];
    dfu_dnload(iface, iface_num, 0, &cmd)?;
    wait_dnload_complete(dev, iface, iface_num)
}

#[derive(Debug, Clone, Copy)]
struct SectorRange {
    start: u32,
    size: u32,
}

fn stm32f413_sectors() -> Vec<SectorRange> {
    [
        (0x0800_0000u32, 16 * 1024),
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
    ]
    .into_iter()
    .map(|(start, size)| SectorRange { start, size })
    .collect()
}

fn sectors_for_range(min_protected_end: u32, start_addr: u32, len: usize) -> Vec<u32> {
    let end_addr = start_addr.saturating_add(len as u32);
    stm32f413_sectors()
        .into_iter()
        .filter(|s| {
            let s_end = s.start.saturating_add(s.size);
            s.start >= min_protected_end && start_addr < s_end && end_addr > s.start
        })
        .map(|s| s.start)
        .collect()
}

fn open_dfu_target(device_id: Option<&str>) -> Result<DeviceInfo, String> {
    let list: Vec<(usize, DeviceInfo)> = nusb::list_devices()
        .wait()
        .map_err(|e| format!("Błąd skanowania USB: {e}"))?
        .enumerate()
        .collect();

    if let Some(wanted) = device_id {
        list.into_iter()
            .find(|(idx, d)| device_id_string(d, *idx) == wanted)
            .map(|(_, d)| d)
            .ok_or_else(|| {
                "Wybrane urządzenie USB DFU zostało odłączone. Odśwież listę USB.".to_string()
            })
    } else {
        list.into_iter()
            .find(|(_, d)| classify_device(d).is_some_and(|(_, _, ready, _)| ready))
            .map(|(_, d)| d)
            .ok_or_else(|| {
                "Nie znaleziono huba w trybie USB DFU (0694:0008 lub 0483:DF11). Odłącz kabel, wyłącz hub, przytrzymaj przycisk Bluetooth i podłącz kabel USB."
                    .to_string()
            })
    }
}

fn write_region<F>(
    dev: &nusb::Device,
    iface: &Interface,
    iface_num: u16,
    xfer_size: usize,
    addr: u32,
    data: &[u8],
    written_base: usize,
    total_bytes: usize,
    progress: &mut F,
) -> Result<(), String>
where
    F: FnMut(FlashProgressEvent),
{
    let mut cursor = 0usize;
    while cursor < data.len() {
        let chunk_end = (cursor + xfer_size).min(data.len());
        let write_addr = addr + cursor as u32;
        set_address(dev, iface, iface_num, write_addr)?;

        let block = &data[cursor..chunk_end];
        dfu_dnload(iface, iface_num, 2, block)?;
        wait_dnload_complete(dev, iface, iface_num)?;

        let done = written_base + chunk_end;
        progress(FlashProgressEvent {
            stage: "flash".into(),
            current: done.min(total_bytes),
            total: total_bytes,
            message: format!(
                "Wgrywanie Flash 0x{write_addr:08X}: {}/{total_bytes} B ({}%)",
                done.min(total_bytes),
                (done.min(total_bytes) * 100) / total_bytes.max(1)
            ),
        });
        cursor = chunk_end;
    }
    Ok(())
}

fn exit_dfu_and_boot(
    dev: &nusb::Device,
    iface: &Interface,
    iface_num: u16,
    total_bytes: usize,
    progress: &mut impl FnMut(FlashProgressEvent),
) -> Result<(), String> {
    progress(FlashProgressEvent {
        stage: "manifest".into(),
        current: total_bytes,
        total: total_bytes,
        message: "Wyjście z DFU i uruchomienie natywnego firmware SpikeRust…".into(),
    });
    // Exact Pybricks/mboot exit sequence: SET_ADDRESS(0x08000000) -> 0-byte DNLOAD(wValue=0) -> GETSTATUS
    let _ = set_address(dev, iface, iface_num, 0x0800_0000);
    dfu_dnload(iface, iface_num, 0, &[])?;
    for _ in 0..8 {
        match dfu_get_status(iface, iface_num) {
            Ok(st)
                if matches!(
                    st.state,
                    STATE_DFU_MANIFEST | STATE_DFU_MANIFEST_WAIT_RESET | STATE_DFU_IDLE
                ) =>
            {
                break;
            }
            Ok(st) if st.state == STATE_DFU_MANIFEST_SYNC => {
                std::thread::sleep(Duration::from_millis(u64::from(st.poll_timeout_ms.max(15))));
            }
            // Device immediately resetting on manifest drops USB — expected!
            Err(_) => break,
            Ok(_) => break,
        }
    }
    Ok(())
}

/// Flashes native STM32F413 firmware choosing the exact start address required by the hub's bootloader:
/// - `0x0800_8000` when in frozen 32 KB bootloader (`bcdDevice == 0x0100`)
/// - `0x0801_0000` when in 64 KB second-stage `mboot` (`bcdDevice == 0x0300` F4)
/// Follows Pybricks `tools/flash/dfu.py`: defers writing first 4 bytes (MSP) until flash completes.
pub fn flash_native_firmware_auto<F>(
    device_id: Option<&str>,
    bin_32k: &[u8],
    bin_64k: &[u8],
    mut progress: F,
) -> Result<(usize, u32), String>
where
    F: FnMut(FlashProgressEvent),
{
    let target_dev = open_dfu_target(device_id)?;
    let vid = target_dev.vendor_id();
    let pid = target_dev.product_id();
    let bcd = target_dev.device_version();

    let dev = target_dev.open().wait().map_err(|e| {
        format!(
            "Nie udało się otworzyć urządzenia USB DFU ({e}). Na Windows zainstaluj sterownik WinUSB dla 0694:0008 (np. w programie Zadig)."
        )
    })?;
    let (iface_num, alt_setting, xfer_size, str_idx) = find_dfu_interface_info(&dev);
    let layout_str = read_usb_string(&dev, str_idx);
    let kind = detect_platform_kind(vid, pid, bcd, layout_str.as_deref());

    if kind == HubPlatformKind::PrimeH5Mboot64k {
        return Err(
            "Podłączony hub to nowsza wersja sprzętowa STM32H5 (2026, bcdDevice=0x0300, sektory 8 KB). Ten build firmware jest skompilowany wyłącznie dla STM32F413."
                .into(),
        );
    }

    let (bl_kb, base_addr, _) = platform_flash_geometry(kind);
    let chosen_bin = if bl_kb == 64 { bin_64k } else { bin_32k };
    if chosen_bin.len() < 0x284 || chosen_bin[0x1F0] >= 0x0F || chosen_bin[0x264] >= 0x0F {
        return Err("Wbudowany obraz firmware nie przeszedł walidacji nagłówka mboot.".into());
    }

    let iface = dev.claim_interface(iface_num).wait().map_err(|e| {
        format!(
            "Nie można zająć interfejsu DFU #{iface_num} ({e}). Na Windows upewnij się, że 0694:0008 używa sterownika WinUSB (Zadig)."
        )
    })?;
    if alt_setting != 0 {
        let _ = iface.set_alt_setting(alt_setting).wait();
    }
    ensure_dfu_idle(&iface, u16::from(iface_num))?;

    let sectors = sectors_for_range(base_addr, base_addr, chosen_bin.len());
    let erase_count = sectors.len();
    for (idx, sector_addr) in sectors.iter().enumerate() {
        progress(FlashProgressEvent {
            stage: "erase".into(),
            current: idx + 1,
            total: erase_count,
            message: format!(
                "Kasowanie sektora 0x{sector_addr:08X} (BL {bl_kb} KB, {}/{erase_count})…",
                idx + 1
            ),
        });
        let ab = sector_addr.to_le_bytes();
        let cmd = [DFUSE_CMD_ERASE, ab[0], ab[1], ab[2], ab[3]];
        dfu_dnload(&iface, u16::from(iface_num), 0, &cmd)?;
        wait_dnload_complete(&dev, &iface, u16::from(iface_num))?;
    }

    // Pybricks safety technique: write MSP[0..4] as 0xFFFFFFFF first, then patch MSP[0..4] last!
    let total_bytes = chosen_bin.len();
    let header: [u8; 4] = chosen_bin[0..4].try_into().unwrap();
    let mut staged = chosen_bin.to_vec();
    staged[0..4].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);

    write_region(
        &dev,
        &iface,
        u16::from(iface_num),
        xfer_size,
        base_addr,
        &staged,
        0,
        total_bytes,
        &mut progress,
    )?;

    // Commit valid MSP header word at base_addr last
    set_address(&dev, &iface, u16::from(iface_num), base_addr)?;
    dfu_dnload(&iface, u16::from(iface_num), 2, &header)?;
    wait_dnload_complete(&dev, &iface, u16::from(iface_num))?;

    exit_dfu_and_boot(&dev, &iface, u16::from(iface_num), total_bytes, &mut progress)?;
    Ok((total_bytes, base_addr))
}

pub fn flash_dfuse_elements<F>(
    device_id: Option<&str>,
    elements: &[DfUseElement],
    mut progress: F,
) -> Result<usize, String>
where
    F: FnMut(FlashProgressEvent),
{
    let target_dev = open_dfu_target(device_id)?;
    let vid = target_dev.vendor_id();
    let pid = target_dev.product_id();
    let bcd = target_dev.device_version();

    let dev = target_dev.open().wait().map_err(|e| {
        format!(
            "Nie udało się otworzyć urządzenia USB DFU ({e}). Na Windows zainstaluj sterownik WinUSB dla 0694:0008 (np. w programie Zadig)."
        )
    })?;
    let (iface_num, alt_setting, xfer_size, str_idx) = find_dfu_interface_info(&dev);
    let layout_str = read_usb_string(&dev, str_idx);
    let kind = detect_platform_kind(vid, pid, bcd, layout_str.as_deref());
    let (_, min_app_addr, _) = platform_flash_geometry(kind);

    let iface = dev.claim_interface(iface_num).wait().map_err(|e| {
        format!(
            "Nie można zająć interfejsu DFU #{iface_num} ({e}). Na Windows upewnij się, że 0694:0008 używa sterownika WinUSB (Zadig)."
        )
    })?;
    if alt_setting != 0 {
        let _ = iface.set_alt_setting(alt_setting).wait();
    }
    ensure_dfu_idle(&iface, u16::from(iface_num))?;

    let mut total_bytes = 0usize;
    let mut sectors_to_erase = Vec::new();
    for el in elements {
        if el.address < min_app_addr {
            return Err(format!(
                "Odmowa zapisu pod adres 0x{:08X}: bootloader tego huba (bcd=0x{bcd:04X}) chroni obszar poniżej 0x{min_app_addr:08X}.",
                el.address
            ));
        }
        total_bytes += el.data.len();
        for s in sectors_for_range(min_app_addr, el.address, el.data.len()) {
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
            message: format!(
                "Kasowanie sektora Flash 0x{sector_addr:08X} ({}/{erase_count})…",
                idx + 1
            ),
        });
        let ab = sector_addr.to_le_bytes();
        let cmd = [DFUSE_CMD_ERASE, ab[0], ab[1], ab[2], ab[3]];
        dfu_dnload(&iface, u16::from(iface_num), 0, &cmd)?;
        wait_dnload_complete(&dev, &iface, u16::from(iface_num))?;
    }

    let mut written = 0usize;
    for el in elements {
        write_region(
            &dev,
            &iface,
            u16::from(iface_num),
            xfer_size,
            el.address,
            &el.data,
            written,
            total_bytes,
            &mut progress,
        )?;
        written += el.data.len();
    }

    exit_dfu_and_boot(&dev, &iface, u16::from(iface_num), total_bytes, &mut progress)?;
    Ok(total_bytes)
}
