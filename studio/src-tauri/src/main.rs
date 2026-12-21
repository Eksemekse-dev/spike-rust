#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use btleplug::api::{
    Central, CharPropFlags, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Manager, Peripheral};
use futures::StreamExt;
use serde::Serialize;
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tauri::{Emitter, State};
use uuid::Uuid;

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

#[derive(Default)]
struct AppState {
    discovered: Mutex<HashMap<String, Peripheral>>,
    connected: Mutex<Option<Peripheral>>,
}

#[tauri::command]
async fn scan_hubs(state: State<'_, AppState>) -> Result<Vec<HubDevice>, String> {
    let manager = Manager::new()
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
            .start_scan(ScanFilter { services: vec![service] })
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
                            name: properties.local_name.unwrap_or_else(|| "SPIKE Prime Hub".to_string()),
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

    let devices = found.iter().map(|(device, _)| {
        HubDevice {
            id: device.id.clone(),
            name: device.name.clone(),
            address: device.address.clone(),
            rssi: device.rssi,
        }
    }).collect();

    let mut discovered = state.discovered
        .lock()
        .map_err(|_| "Stan skanowania BLE jest niedostępny.".to_string())?;
    discovered.clear();
    for (device, peripheral) in found {
        discovered.insert(device.id, peripheral);
    }

    Ok(devices)
}

#[tauri::command]
async fn connect_hub(app: tauri::AppHandle, state: State<'_, AppState>, id: String) -> Result<HubInfoDto, String> {
    let peripheral = state.discovered
        .lock()
        .map_err(|_| "Stan skanowania BLE jest niedostępny.".to_string())?
        .get(&id)
        .cloned()
        .ok_or_else(|| "Urządzenie nie znajduje się na aktualnej liście skanowania. Wykonaj skan ponownie.".to_string())?;

    if !peripheral.is_connected().await
        .map_err(|error| format!("Nie można sprawdzić połączenia BLE: {error}"))?
    {
        peripheral.connect().await
            .map_err(|error| format!("Nie udało się połączyć z hubem: {error}"))?;
    }

    peripheral.discover_services().await
        .map_err(|error| format!("Nie udało się odczytać usług GATT huba: {error}"))?;

    let rx_uuid = Uuid::parse_str(spike_prime_protocol::RX_CHARACTERISTIC_UUID)
        .map_err(|error| error.to_string())?;
    let tx_uuid = Uuid::parse_str(spike_prime_protocol::TX_CHARACTERISTIC_UUID)
        .map_err(|error| error.to_string())?;

    let characteristics = peripheral.characteristics();
    let rx = characteristics.iter()
        .find(|characteristic| characteristic.uuid == rx_uuid)
        .cloned()
        .ok_or_else(|| "Hub nie udostępnia charakterystyki RX SPIKE.".to_string())?;
    let tx = characteristics.iter()
        .find(|characteristic| characteristic.uuid == tx_uuid)
        .cloned()
        .ok_or_else(|| "Hub nie udostępnia charakterystyki TX SPIKE.".to_string())?;

    if !rx.properties.contains(CharPropFlags::WRITE_WITHOUT_RESPONSE) {
        return Err("Charakterystyka RX nie obsługuje wymaganej operacji Write Without Response.".to_string());
    }
    if !tx.properties.contains(CharPropFlags::NOTIFY) {
        return Err("Charakterystyka TX nie obsługuje powiadomień BLE.".to_string());
    }

    peripheral.subscribe(&tx).await
        .map_err(|error| format!("Nie można włączyć powiadomień TX: {error}"))?;
    let mut notifications = peripheral.notifications().await
        .map_err(|error| format!("Nie można otworzyć strumienia powiadomień BLE: {error}"))?;

    let request = spike_prime_protocol::info_request_frame();
    peripheral.write(&rx, &request, WriteType::WithoutResponse).await
        .map_err(|error| format!("Nie udało się wysłać InfoRequest: {error}"))?;

    let response = tokio::time::timeout(Duration::from_secs(8), async {
        let mut assembler = spike_prime_protocol::FrameAssembler::default();
        while let Some(notification) = notifications.next().await {
            if notification.uuid != tx_uuid {
                continue;
            }
            for frame in assembler.feed(&notification.value) {
                if let Ok(payload) = frame {
                    if payload.first() == Some(&spike_prime_protocol::MSG_INFO_RESPONSE) {
                        if let Ok(info) = spike_prime_protocol::HubInfo::parse(&payload) {
                            return Some(info);
                        }
                    }
                }
            }
        }
        None
    }).await
        .map_err(|_| "Hub nie odpowiedział na InfoRequest w ciągu 8 sekund.".to_string())?
        .ok_or_else(|| "Strumień BLE zakończył się przed otrzymaniem InfoResponse.".to_string())?;

    *state.connected.lock()
        .map_err(|_| "Stan połączenia BLE jest niedostępny.".to_string())? = Some(peripheral);

    tokio::spawn(async move {
        let mut assembler = spike_prime_protocol::FrameAssembler::default();
        while let Some(notification) = notifications.next().await {
            if notification.uuid != tx_uuid {
                continue;
            }
            for frame in assembler.feed(&notification.value) {
                if let Ok(payload) = frame {
                    if payload.first() == Some(&spike_prime_protocol::MSG_CONSOLE_NOTIFICATION) {
                        let text_bytes = payload[1..].split(|byte| *byte == 0).next().unwrap_or(&[]);
                        let line = String::from_utf8_lossy(text_bytes).to_string();
                        let _ = app.emit("hub-console-log", line);
                    }
                }
            }
        }
        let _ = app.emit("hub-console-log", "[BLE] Strumień powiadomień został zakończony.");
    });

    Ok(response.into())
}

#[tauri::command]
async fn disconnect_hub(state: State<'_, AppState>) -> Result<(), String> {
    let peripheral = state.connected.lock()
        .map_err(|_| "Stan połączenia BLE jest niedostępny.".to_string())?
        .take();

    if let Some(peripheral) = peripheral {
        peripheral.disconnect().await
            .map_err(|error| format!("Nie udało się rozłączyć huba: {error}"))?;
    }
    Ok(())
}

#[tauri::command]
fn build_info_request() -> Vec<u8> {
    spike_prime_protocol::info_request_frame()
}

fn main() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            scan_hubs,
            connect_hub,
            disconnect_hub,
            build_info_request
        ])
        .run(tauri::generate_context!())
        .expect("error while running SpikeRust Studio");
}
