#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dfu;

use btleplug::api::{
    Central, CharPropFlags, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Manager as BluetoothManager, Peripheral};
use firmware_packager::{DfUseElement, FLASH_BASE_SPIKE_PRIME};
use futures::StreamExt;
use serde::Serialize;
use spikerust_runtime_core::crc32_ieee;
use std::{collections::HashMap, fs, path::{Component, Path, PathBuf}, sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{mpsc, Mutex as AsyncMutex};
use uuid::Uuid;

const EMBEDDED_FIRMWARE_BIN_32K: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/spikerust-hub.bin"));
const EMBEDDED_FIRMWARE_DFU_32K: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/spikerust-hub.dfu"));
const EMBEDDED_FIRMWARE_BIN_64K: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/spikerust-hub-64k.bin"));
const USER_SLOT_FLASH_ADDR: u32 = 0x0808_0000;

const MSG_CLEAR_SLOT_REQUEST: u8 = 0x46;
const MSG_CLEAR_SLOT_RESPONSE: u8 = 0x47;
const MSG_START_FILE_UPLOAD_RESPONSE: u8 = 0x0D;
const MSG_TRANSFER_CHUNK_RESPONSE: u8 = 0x11;
const MSG_PROGRAM_FLOW_RESPONSE: u8 = 0x1F;

#[derive(Debug, Serialize)]
struct HubDevice {
    id: String,
    name: String,
    address: String,
    rssi: Option<i16>,
}

#[derive(Debug, Serialize)]
struct HubInfoDto {
    rpc_major: u8,
    rpc_minor: u8,
    rpc_build: u16,
    firmware_major: u8,
    firmware_minor: u8,
    firmware_build: u16,
    max_packet_size: u16,
    max_message_size: u16,
    max_chunk_size: u16,
    product_group: u16,
}

#[derive(Debug, Serialize)]
struct WorkspaceEntry {
    path: String,
    name: String,
    is_dir: bool,
}

fn workspace_root(app: &AppHandle) -> Result<PathBuf, String> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("Nie można ustalić katalogu danych aplikacji: {error}"))?
        .join("projects")
        .join("spike-native-project");
    fs::create_dir_all(&root)
        .map_err(|error| format!("Nie można utworzyć workspace: {error}"))?;
    Ok(root)
}

fn workspace_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative_path = Path::new(relative);
    if relative.trim().is_empty()
        || relative_path.is_absolute()
        || relative_path.components().any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("Ścieżka musi być względna i nie może zawierać '..'.".into());
    }
    Ok(root.join(relative_path))
}

fn collect_workspace_entries(
    root: &Path,
    directory: &Path,
    entries: &mut Vec<WorkspaceEntry>,
) -> Result<(), String> {
    let mut children = fs::read_dir(directory)
        .map_err(|error| format!("Nie można odczytać katalogu workspace: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Nie można odczytać wpisu workspace: {error}"))?;
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        let kind = child.file_type().map_err(|error| error.to_string())?;
        if kind.is_symlink() {
            continue;
        }
        let path = child.path();
        let relative = path
            .strip_prefix(root)
            .map_err(|error| error.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        entries.push(WorkspaceEntry {
            path: relative,
            name: child.file_name().to_string_lossy().into_owned(),
            is_dir: kind.is_dir(),
        });
        if kind.is_dir() {
            collect_workspace_entries(root, &path, entries)?;
        }
    }
    Ok(())
}

#[tauri::command]
fn workspace_list(app: AppHandle) -> Result<Vec<WorkspaceEntry>, String> {
    let root = workspace_root(&app)?;
    let mut entries = Vec::new();
    collect_workspace_entries(&root, &root, &mut entries)?;
    Ok(entries)
}

#[tauri::command]
fn workspace_read_file(app: AppHandle, path: String) -> Result<String, String> {
    let root = workspace_root(&app)?;
    let target = workspace_path(&root, &path)?;
    let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
    let canonical_target = target.canonicalize()
        .map_err(|error| format!("Nie można otworzyć pliku {path}: {error}"))?;
    if !canonical_target.starts_with(&canonical_root) || !canonical_target.is_file() {
        return Err("Plik znajduje się poza workspace lub nie jest zwykłym plikiem.".into());
    }
    fs::read_to_string(canonical_target)
        .map_err(|error| format!("Nie można odczytać pliku {path}: {error}"))
}

#[tauri::command]
fn workspace_write_file(app: AppHandle, path: String, content: String) -> Result<(), String> {
    let root = workspace_root(&app)?;
    let target = workspace_path(&root, &path)?;
    let parent = target.parent().ok_or_else(|| "Nieprawidłowa ścieżka pliku.".to_string())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
    let canonical_parent = parent.canonicalize().map_err(|error| error.to_string())?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err("Zapis poza workspace jest zabroniony.".into());
    }
    if let Ok(metadata) = fs::symlink_metadata(&target) {
        if metadata.file_type().is_symlink() {
            return Err("Zapis do dowiązania symbolicznego jest zabroniony.".into());
        }
    }
    fs::write(&target, content)
        .map_err(|error| format!("Nie można zapisać pliku {path}: {error}"))
}

#[tauri::command]
fn workspace_create_entry(app: AppHandle, path: String, is_dir: bool) -> Result<(), String> {
    let root = workspace_root(&app)?;
    let target = workspace_path(&root, &path)?;
    if is_dir {
        let parent = target.parent().ok_or_else(|| "Nieprawidłowa ścieżka folderu.".to_string())?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
        let canonical_parent = parent.canonicalize().map_err(|error| error.to_string())?;
        if !canonical_parent.starts_with(&canonical_root) {
            return Err("Utworzenie folderu poza workspace jest zabronione.".into());
        }
        fs::create_dir(&target)
            .map_err(|error| format!("Nie można utworzyć folderu {path}: {error}"))?;
    } else {
        let parent = target.parent().ok_or_else(|| "Nieprawidłowa ścieżka pliku.".to_string())?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let canonical_root = root.canonicalize().map_err(|error| error.to_string())?;
        let canonical_parent = parent.canonicalize().map_err(|error| error.to_string())?;
        if !canonical_parent.starts_with(&canonical_root) {
            return Err("Utworzenie pliku poza workspace jest zabronione.".into());
        }
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|error| format!("Nie można utworzyć pliku {path}: {error}"))?;
    }
    Ok(())
}

impl From<spike_prime_protocol::HubInfo> for HubInfoDto {
    fn from(info: spike_prime_protocol::HubInfo) -> Self {
        Self {
            rpc_major: info.rpc_major,
            rpc_minor: info.rpc_minor,
            rpc_build: info.rpc_build,
            firmware_major: info.firmware_major,
            firmware_minor: info.firmware_minor,
            firmware_build: info.firmware_build,
            max_packet_size: info.max_packet_size,
            max_message_size: info.max_message_size,
            max_chunk_size: info.max_chunk_size,
            product_group: info.product_group,
        }
    }
}

struct HubSession {
    peripheral: Peripheral,
    rx: btleplug::api::Characteristic,
    info: spike_prime_protocol::HubInfo,
    incoming: mpsc::UnboundedReceiver<Vec<u8>>,
}

#[derive(Default)]
struct AppState {
    discovered: Mutex<HashMap<String, Peripheral>>,
    connected: AsyncMutex<Option<HubSession>>,
}

#[derive(Debug, Clone, Serialize)]
struct UploadProgress {
    sent_chunks: usize,
    total_chunks: usize,
    sent_bytes: usize,
    total_bytes: usize,
}

#[derive(Debug, Clone, Serialize)]
struct UploadResult {
    filename: String,
    slot: u8,
    bytes_uploaded: usize,
    chunks_uploaded: usize,
    started: bool,
}

#[derive(Debug, Serialize)]
struct CompileResultDto {
    binary: Vec<u8>,
    disassembly: String,
    instruction_count: usize,
    const_pool_bytes: usize,
    crc32: u32,
    size_bytes: usize,
}

#[derive(Debug, Serialize)]
struct EmbeddedFirmwareInfo {
    name: String,
    target_mcu: String,
    arch: String,
    flash_address: String,
    bin_bytes: usize,
    dfu_bytes: usize,
    crc32: String,
}

async fn send_request(
    session: &mut HubSession,
    payload: &[u8],
    expected_response: u8,
    allow_nack: bool,
) -> Result<Vec<u8>, String> {
    let frame = spike_prime_protocol::encode_frame(payload);
    let packets = spike_prime_protocol::packetize_frame(
        &frame,
        usize::from(session.info.max_packet_size),
    )
    .map_err(|error| error.to_string())?;

    for packet in packets {
        session
            .peripheral
            .write(&session.rx, &packet, WriteType::WithoutResponse)
            .await
            .map_err(|error| format!("Błąd zapisu BLE: {error}"))?;
    }

    let response = tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            let payload = session
                .incoming
                .recv()
                .await
                .ok_or_else(|| "Strumień powiadomień huba został zamknięty.".to_string())?;
            if payload.first() == Some(&expected_response) {
                return Ok::<Vec<u8>, String>(payload);
            }
        }
    })
    .await
    .map_err(|_| {
        format!("Hub nie odpowiedział na wiadomość 0x{expected_response:02X} w ciągu 12 sekund.")
    })??;

    if response.len() != 2 {
        return Err(format!(
            "Nieprawidłowa długość odpowiedzi 0x{expected_response:02X}."
        ));
    }

    match response[1] {
        0 => Ok(response),
        1 if allow_nack => Ok(response),
        1 => Err(format!("Hub odrzucił żądanie 0x{:02X} (NACK).", payload[0])),
        status => Err(format!(
            "Hub zwrócił nieznany status {status} dla odpowiedzi 0x{expected_response:02X}."
        )),
    }
}

#[tauri::command]
fn get_embedded_firmware_info() -> EmbeddedFirmwareInfo {
    let crc = crc32_ieee(EMBEDDED_FIRMWARE_BIN_32K, 0);
    EmbeddedFirmwareInfo {
        name: "spikerust-hub v0.2.0".into(),
        target_mcu: "STM32F413VGT6 (LEGO SPIKE Prime Large Hub)".into(),
        arch: "ARM Cortex-M4F (thumbv7em-none-eabihf)".into(),
        flash_address: format!("0x{FLASH_BASE_SPIKE_PRIME:08X} / 0x08010000"),
        bin_bytes: EMBEDDED_FIRMWARE_BIN_32K.len(),
        dfu_bytes: EMBEDDED_FIRMWARE_DFU_32K.len(),
        crc32: format!("0x{crc:08X}"),
    }
}

#[tauri::command]
fn compile_source(source: String) -> Result<CompileResultDto, String> {
    let compiled = spike_rust_compiler::compile_native(&source).map_err(|e| e.to_string())?;
    let size_bytes = compiled.binary.len();
    Ok(CompileResultDto {
        binary: compiled.binary,
        disassembly: compiled.disassembly,
        instruction_count: compiled.instruction_count,
        const_pool_bytes: compiled.const_pool_bytes,
        crc32: compiled.crc32,
        size_bytes,
    })
}

#[tauri::command]
async fn scan_usb_devices() -> Result<Vec<dfu::UsbHubDevice>, String> {
    tokio::task::spawn_blocking(dfu::scan_usb_hubs)
        .await
        .map_err(|e| format!("Błąd zadania skanowania USB: {e}"))?
}

#[derive(Debug, Serialize)]
struct FlashResultDto {
    bytes_flashed: usize,
    flash_address: String,
}

#[tauri::command]
async fn flash_embedded_firmware(
    app: tauri::AppHandle,
    device_id: Option<String>,
) -> Result<FlashResultDto, String> {
    let app_clone = app.clone();
    let (bytes, addr) = tokio::task::spawn_blocking(move || {
        dfu::flash_native_firmware_auto(
            device_id.as_deref(),
            EMBEDDED_FIRMWARE_BIN_32K,
            EMBEDDED_FIRMWARE_BIN_64K,
            |ev| {
                let _ = app_clone.emit("hub-flash-progress", ev);
            },
        )
    })
    .await
    .map_err(|e| format!("Błąd zadania wgrywania firmware: {e}"))??;
    Ok(FlashResultDto {
        bytes_flashed: bytes,
        flash_address: format!("0x{addr:08X}"),
    })
}

#[tauri::command]
async fn flash_user_program_usb(
    app: tauri::AppHandle,
    device_id: Option<String>,
    program: Vec<u8>,
) -> Result<usize, String> {
    spikerust_runtime_core::parse_sprb(&program)
        .map_err(|e| format!("Nieprawidłowy plik binarny SPRB: {e:?}"))?;
    let elements = vec![DfUseElement {
        address: USER_SLOT_FLASH_ADDR,
        data: program,
    }];
    let app_clone = app.clone();
    tokio::task::spawn_blocking(move || {
        dfu::flash_dfuse_elements(device_id.as_deref(), &elements, |ev| {
            let _ = app_clone.emit("hub-flash-progress", ev);
        })
    })
    .await
    .map_err(|e| format!("Błąd zadania wgrywania programu USB: {e}"))?
}

#[tauri::command]
fn export_embedded_dfu(filename: String) -> Result<String, String> {
    let base_dir: PathBuf = dirs_next_fallback();
    std::fs::create_dir_all(&base_dir)
        .map_err(|e| format!("Nie udało się utworzyć katalogu {}: {e}", base_dir.display()))?;
    let safe_name = filename.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_");
    let out_path = base_dir.join(safe_name);
    std::fs::write(&out_path, EMBEDDED_FIRMWARE_DFU_32K)
        .map_err(|e| format!("Nie udało się zapisać firmware: {e}"))?;
    Ok(out_path.display().to_string())
}

#[tauri::command]
fn export_binary_file(filename: String, data: Vec<u8>) -> Result<String, String> {
    let base_dir: PathBuf = dirs_next_fallback();
    std::fs::create_dir_all(&base_dir)
        .map_err(|e| format!("Nie udało się utworzyć katalogu {}: {e}", base_dir.display()))?;
    let safe_name = filename.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_");
    let out_path = base_dir.join(safe_name);
    std::fs::write(&out_path, &data)
        .map_err(|e| format!("Nie udało się zapisać pliku: {e}"))?;
    Ok(out_path.display().to_string())
}

fn dirs_next_fallback() -> PathBuf {
    if let Some(userprofile) = std::env::var_os("USERPROFILE") {
        let base = PathBuf::from(userprofile);
        let desktop = base.join("Desktop");
        if desktop.exists() {
            return desktop;
        }
        return base;
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home);
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

#[tauri::command]
async fn scan_hubs(state: State<'_, AppState>) -> Result<Vec<HubDevice>, String> {
    let manager = BluetoothManager::new()
        .await
        .map_err(|error| format!("Nie można uruchomić Bluetooth LE: {error}"))?;
    let adapters = manager
        .adapters()
        .await
        .map_err(|error| format!("Nie można odczytać adapterów Bluetooth: {error}"))?;
    if adapters.is_empty() {
        return Err("Nie znaleziono adaptera Bluetooth LE.".to_string());
    }

    let service = Uuid::parse_str(spike_prime_protocol::SERVICE_UUID)
        .map_err(|error| format!("Nieprawidłowy UUID usługi SPIKE: {error}"))?;

    let mut found = Vec::new();
    for adapter in adapters {
        adapter
            .start_scan(ScanFilter {
                services: vec![service],
            })
            .await
            .map_err(|error| format!("Nie można rozpocząć skanowania BLE: {error}"))?;
        tokio::time::sleep(Duration::from_secs(5)).await;

        let peripherals = adapter
            .peripherals()
            .await
            .map_err(|error| format!("Nie można odczytać urządzeń BLE: {error}"))?;

        for peripheral in peripherals {
            let properties = peripheral
                .properties()
                .await
                .map_err(|error| format!("Nie można odczytać danych urządzenia BLE: {error}"))?;
            if let Some(properties) = properties {
                if properties.services.contains(&service) {
                    found.push((
                        HubDevice {
                            id: peripheral.id().to_string(),
                            name: properties
                                .local_name
                                .unwrap_or_else(|| "SPIKE Prime Hub".to_string()),
                            address: properties.address.to_string(),
                            rssi: properties.rssi,
                        },
                        peripheral,
                    ));
                }
            }
        }

        adapter
            .stop_scan()
            .await
            .map_err(|error| format!("Nie można zatrzymać skanowania BLE: {error}"))?;
    }

    found.sort_by(|a, b| a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase()));
    found.dedup_by(|a, b| a.0.id == b.0.id);

    let devices = found
        .iter()
        .map(|(device, _)| HubDevice {
            id: device.id.clone(),
            name: device.name.clone(),
            address: device.address.clone(),
            rssi: device.rssi,
        })
        .collect();

    let mut discovered = state
        .discovered
        .lock()
        .map_err(|_| "Stan skanowania BLE jest niedostępny.".to_string())?;
    discovered.clear();
    for (device, peripheral) in found {
        discovered.insert(device.id, peripheral);
    }

    Ok(devices)
}

#[tauri::command]
async fn connect_hub(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<HubInfoDto, String> {
    if state.connected.lock().await.is_some() {
        return Err("Najpierw rozłącz aktualny hub.".to_string());
    }

    let peripheral = state
        .discovered
        .lock()
        .map_err(|_| "Stan skanowania BLE jest niedostępny.".to_string())?
        .get(&id)
        .cloned()
        .ok_or_else(|| {
            "Urządzenie nie znajduje się na aktualnej liście skanowania. Wykonaj skan ponownie."
                .to_string()
        })?;

    if !peripheral
        .is_connected()
        .await
        .map_err(|error| format!("Nie można sprawdzić połączenia BLE: {error}"))?
    {
        peripheral
            .connect()
            .await
            .map_err(|error| format!("Nie udało się połączyć z hubem: {error}"))?;
    }
    peripheral
        .discover_services()
        .await
        .map_err(|error| format!("Nie udało się odczytać usług GATT huba: {error}"))?;

    let rx_uuid = Uuid::parse_str(spike_prime_protocol::RX_CHARACTERISTIC_UUID)
        .map_err(|error| error.to_string())?;
    let tx_uuid = Uuid::parse_str(spike_prime_protocol::TX_CHARACTERISTIC_UUID)
        .map_err(|error| error.to_string())?;
    let characteristics = peripheral.characteristics();

    let rx = characteristics
        .iter()
        .find(|characteristic| characteristic.uuid == rx_uuid)
        .cloned()
        .ok_or_else(|| "Hub nie udostępnia charakterystyki RX SPIKE.".to_string())?;
    let tx = characteristics
        .iter()
        .find(|characteristic| characteristic.uuid == tx_uuid)
        .cloned()
        .ok_or_else(|| "Hub nie udostępnia charakterystyki TX SPIKE.".to_string())?;

    if !rx.properties.contains(CharPropFlags::WRITE_WITHOUT_RESPONSE) {
        return Err("Charakterystyka RX nie obsługuje Write Without Response.".to_string());
    }
    if !tx.properties.contains(CharPropFlags::NOTIFY) {
        return Err("Charakterystyka TX nie obsługuje powiadomień BLE.".to_string());
    }

    peripheral
        .subscribe(&tx)
        .await
        .map_err(|error| format!("Nie można włączyć powiadomień TX: {error}"))?;
    let mut notifications = peripheral
        .notifications()
        .await
        .map_err(|error| format!("Nie można otworzyć strumienia powiadomień BLE: {error}"))?;

    let (incoming_tx, mut incoming_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let app_for_notifications = app.clone();
    tokio::spawn(async move {
        let mut assembler = spike_prime_protocol::FrameAssembler::default();
        while let Some(notification) = notifications.next().await {
            if notification.uuid != tx_uuid {
                continue;
            }
            for frame in assembler.feed(&notification.value) {
                if let Ok(payload) = frame {
                    if payload.first() == Some(&spike_prime_protocol::MSG_CONSOLE_NOTIFICATION) {
                        let text_bytes = payload
                            .get(1..)
                            .unwrap_or(&[])
                            .split(|byte| *byte == 0)
                            .next()
                            .unwrap_or(&[]);
                        let line = String::from_utf8_lossy(text_bytes).to_string();
                        let _ = app_for_notifications.emit("hub-console-log", line);
                    } else if payload.first() == Some(&0x20) {
                        let _ = app_for_notifications
                            .emit("hub-program-flow", payload.get(1).copied().unwrap_or(0xFF));
                    }
                    if incoming_tx.send(payload).is_err() {
                        break;
                    }
                }
            }
        }
        let _ = app_for_notifications.emit(
            "hub-console-log",
            "[BLE] Strumień powiadomień został zakończony.",
        );
    });

    let info_request = spike_prime_protocol::info_request_frame();
    let packets =
        spike_prime_protocol::packetize_frame(&info_request, 20).map_err(|e| e.to_string())?;
    for packet in packets {
        peripheral
            .write(&rx, &packet, WriteType::WithoutResponse)
            .await
            .map_err(|error| format!("Nie udało się wysłać InfoRequest: {error}"))?;
    }

    let info_payload = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let payload = incoming_rx.recv().await.ok_or_else(|| {
                "Strumień BLE zakończył się przed otrzymaniem InfoResponse.".to_string()
            })?;
            if payload.first() == Some(&spike_prime_protocol::MSG_INFO_RESPONSE) {
                return Ok::<Vec<u8>, String>(payload);
            }
        }
    })
    .await
    .map_err(|_| "Hub nie odpowiedział na InfoRequest w ciągu 8 sekund.".to_string())??;

    let info = spike_prime_protocol::HubInfo::parse(&info_payload)
        .map_err(|error| format!("Nieprawidłowy InfoResponse: {error}"))?;
    if info.max_packet_size == 0 || info.max_chunk_size < 4 || info.max_message_size == 0 {
        return Err("Hub zwrócił nieprawidłowe limity transferu.".to_string());
    }

    *state.connected.lock().await = Some(HubSession {
        peripheral,
        rx,
        info,
        incoming: incoming_rx,
    });

    Ok(info.into())
}

#[tauri::command]
async fn disconnect_hub(state: State<'_, AppState>) -> Result<(), String> {
    let session = state.connected.lock().await.take();
    if let Some(session) = session {
        session
            .peripheral
            .disconnect()
            .await
            .map_err(|error| format!("Nie udało się rozłączyć huba: {error}"))?;
    }
    Ok(())
}

#[tauri::command]
async fn upload_program(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    filename: String,
    slot: u8,
    program: Vec<u8>,
    start_after_upload: bool,
) -> Result<UploadResult, String> {
    if program.is_empty() {
        return Err("Plik programu jest pusty.".to_string());
    }
    let mut connected = state.connected.lock().await;
    let session = connected
        .as_mut()
        .ok_or_else(|| "Najpierw połącz się z hubem SPIKE Prime.".to_string())?;
    let plan = spike_prime_protocol::build_upload_plan(
        &filename,
        slot,
        &program,
        session.info.max_chunk_size,
    )
    .map_err(|error| format!("Nie można przygotować uploadu: {error}"))?;

    if plan.start_payload.len() > usize::from(session.info.max_message_size) {
        return Err("StartFileUploadRequest przekracza limit wiadomości huba.".to_string());
    }
    if plan
        .transfer_payloads
        .iter()
        .any(|chunk| chunk.len() > usize::from(session.info.max_message_size))
    {
        return Err("Chunk transferu przekracza limit wiadomości huba.".to_string());
    }

    let clear_payload = [MSG_CLEAR_SLOT_REQUEST, slot];
    let _ = send_request(session, &clear_payload, MSG_CLEAR_SLOT_RESPONSE, true).await?;
    send_request(
        session,
        &plan.start_payload,
        MSG_START_FILE_UPLOAD_RESPONSE,
        false,
    )
    .await?;

    let total_chunks = plan.transfer_payloads.len();
    let mut sent_bytes = 0usize;
    for (index, chunk_payload) in plan.transfer_payloads.iter().enumerate() {
        let chunk_len = usize::from(u16::from_le_bytes([chunk_payload[5], chunk_payload[6]]));
        send_request(session, chunk_payload, MSG_TRANSFER_CHUNK_RESPONSE, false).await?;
        sent_bytes += chunk_len;
        let _ = app.emit(
            "hub-upload-progress",
            UploadProgress {
                sent_chunks: index + 1,
                total_chunks,
                sent_bytes,
                total_bytes: program.len(),
            },
        );
    }

    let started = if start_after_upload {
        let start = spike_prime_protocol::program_flow_payload(
            spike_prime_protocol::PROGRAM_ACTION_START,
            slot,
        )
        .map_err(|error| error.to_string())?;
        send_request(session, &start, MSG_PROGRAM_FLOW_RESPONSE, false).await?;
        true
    } else {
        false
    };

    let result = UploadResult {
        filename,
        slot,
        bytes_uploaded: sent_bytes,
        chunks_uploaded: total_chunks,
        started,
    };
    let _ = app.emit("hub-upload-finished", &result);
    Ok(result)
}

#[tauri::command]
async fn control_program(state: State<'_, AppState>, slot: u8, start: bool) -> Result<(), String> {
    let mut connected = state.connected.lock().await;
    let session = connected
        .as_mut()
        .ok_or_else(|| "Najpierw połącz się z hubem SPIKE Prime.".to_string())?;
    let action = if start {
        spike_prime_protocol::PROGRAM_ACTION_START
    } else {
        spike_prime_protocol::PROGRAM_ACTION_STOP
    };
    let payload = spike_prime_protocol::program_flow_payload(action, slot)
        .map_err(|error| error.to_string())?;
    send_request(session, &payload, MSG_PROGRAM_FLOW_RESPONSE, false).await?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            get_embedded_firmware_info,
            workspace_list,
            workspace_read_file,
            workspace_write_file,
            workspace_create_entry,
            compile_source,
            scan_usb_devices,
            flash_embedded_firmware,
            flash_user_program_usb,
            export_embedded_dfu,
            export_binary_file,
            scan_hubs,
            connect_hub,
            disconnect_hub,
            upload_program,
            control_program
        ])
        .run(tauri::generate_context!())
        .expect("error while running SpikeRust Studio");
}
