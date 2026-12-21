#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use btleplug::api::{Central, Manager as _, Peripheral as _, ScanFilter};
use btleplug::platform::Manager;
use serde::Serialize;
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Serialize)]
struct HubDevice {
    id: String,
    name: String,
    address: String,
    rssi: Option<i16>,
}

#[tauri::command]
async fn scan_hubs() -> Result<Vec<HubDevice>, String> {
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
                    found.push(HubDevice {
                        id: peripheral.id().to_string(),
                        name: properties.local_name.unwrap_or_else(|| "SPIKE Prime Hub".to_string()),
                        address: properties.address.to_string(),
                        rssi: properties.rssi,
                    });
                }
            }
        }

        adapter
            .stop_scan()
            .await
            .map_err(|error| format!("Nie można zatrzymać skanowania BLE: {error}"))?;
    }

    found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    found.dedup_by(|a, b| a.id == b.id);
    Ok(found)
}

#[tauri::command]
fn build_info_request() -> Vec<u8> {
    spike_prime_protocol::info_request_frame()
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![scan_hubs, build_info_request])
        .run(tauri::generate_context!())
        .expect("error while running SpikeRust Studio");
}
