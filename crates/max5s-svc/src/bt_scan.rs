#[cfg(windows)]
pub fn run_bt_scan() -> Result<(), String> {
    use windows::Devices::Bluetooth::GenericAttributeProfile::GattCommunicationStatus;
    use windows::Devices::Bluetooth::{
        BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice,
    };
    use windows::Devices::Enumeration::DeviceInformation;

    println!("=== Ugreen custom Driver: Read-Only Bluetooth & Audio Endpoint Scan ===");

    // 1. Paired Bluetooth Classic devices + RFCOMM services
    println!("\n[1/3] Paired Bluetooth Classic Devices (RFCOMM / SPP):");
    let classic_selector =
        BluetoothDevice::GetDeviceSelectorFromPairingState(true).map_err(|e| e.to_string())?;
    let classic_devs = DeviceInformation::FindAllAsyncAqsFilter(&classic_selector)
        .map_err(|e| e.to_string())?
        .get()
        .map_err(|e| e.to_string())?;

    let count = classic_devs.Size().unwrap_or(0);
    for i in 0..count {
        if let Ok(info) = classic_devs.GetAt(i) {
            let name = info.Name().map(|s| s.to_string_lossy()).unwrap_or_default();
            let id = info.Id().map(|s| s.to_string_lossy()).unwrap_or_default();
            let is_target = is_hp208_name(&name);
            let tag = if is_target { " [TARGET HP208]" } else { "" };
            println!("  - {name}{tag} ({id})");

            if is_target {
                match info.Id() {
                    Ok(dev_id) => match BluetoothDevice::FromIdAsync(&dev_id)
                        .and_then(|op| op.get())
                    {
                        Ok(bt_dev) => {
                            let connected = bt_dev
                                .ConnectionStatus()
                                .map(|s| s == BluetoothConnectionStatus::Connected)
                                .unwrap_or(false);
                            println!(
                                "      Status: {}",
                                if connected {
                                    "Connected"
                                } else {
                                    "Disconnected"
                                }
                            );
                            if let Ok(addr) = bt_dev.BluetoothAddress() {
                                println!("      MAC: {}", format_mac(addr));
                            }
                            let cache_mode = if connected {
                                BluetoothCacheMode::Uncached
                            } else {
                                BluetoothCacheMode::Cached
                            };
                            match bt_dev
                                .GetRfcommServicesWithCacheModeAsync(cache_mode)
                                .and_then(|op| op.get())
                            {
                                Ok(rfcomm_res) => {
                                    println!("      RFCOMM Query Error: {:?}", rfcomm_res.Error());
                                    if let Ok(services) = rfcomm_res.Services() {
                                        let svc_count = services.Size().unwrap_or(0);
                                        if svc_count == 0 {
                                            println!(
                                                "      RFCOMM Services: 0 discovered (power on / connect HP208 over Bluetooth and re-run bt-scan)"
                                            );
                                        }
                                        for s in 0..svc_count {
                                            if let Ok(svc) = services.GetAt(s) {
                                                let uuid = svc
                                                    .ServiceId()
                                                    .and_then(|sid| sid.Uuid())
                                                    .map(|g| format!("{g:?}"))
                                                    .unwrap_or_else(|_| "unknown".to_string());
                                                let port = svc
                                                    .ConnectionServiceName()
                                                    .map(|p| p.to_string_lossy())
                                                    .unwrap_or_default();
                                                println!(
                                                    "      RFCOMM Service: UUID={uuid} Port/Ch={port}"
                                                );
                                            }
                                        }
                                    }
                                }
                                Err(e) => {
                                    println!("      RFCOMM lookup error: {e}");
                                }
                            }
                        }
                        Err(e) => {
                            println!(
                                "      Device state: offline/unreachable ({e}; power on & connect HP208 over Bluetooth and re-run bt-scan)"
                            );
                        }
                    },
                    Err(e) => println!("      DeviceInformation::Id error: {e}"),
                }
            }
        }
    }

    // 2. Paired BLE devices + GATT services/characteristics
    println!("\n[2/3] Paired Bluetooth LE Devices (GATT):");
    let ble_selector =
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(true).map_err(|e| e.to_string())?;
    let ble_devs = DeviceInformation::FindAllAsyncAqsFilter(&ble_selector)
        .map_err(|e| e.to_string())?
        .get()
        .map_err(|e| e.to_string())?;

    let ble_count = ble_devs.Size().unwrap_or(0);
    for i in 0..ble_count {
        if let Ok(info) = ble_devs.GetAt(i) {
            let name = info.Name().map(|s| s.to_string_lossy()).unwrap_or_default();
            let id = info.Id().map(|s| s.to_string_lossy()).unwrap_or_default();
            let is_target = is_hp208_name(&name);
            let tag = if is_target { " [TARGET HP208]" } else { "" };
            println!("  - {name}{tag} ({id})");

            if is_target {
                match info.Id() {
                    Ok(dev_id) => {
                        match BluetoothLEDevice::FromIdAsync(&dev_id).and_then(|op| op.get()) {
                            Ok(ble_dev) => {
                                let connected = ble_dev
                                    .ConnectionStatus()
                                    .map(|s| s == BluetoothConnectionStatus::Connected)
                                    .unwrap_or(false);
                                println!(
                                    "      BLE Status: {}",
                                    if connected {
                                        "Connected"
                                    } else {
                                        "Disconnected"
                                    }
                                );
                                if let Ok(addr) = ble_dev.BluetoothAddress() {
                                    println!("      BLE MAC: {}", format_mac(addr));
                                }
                                let cache_mode = if connected {
                                    BluetoothCacheMode::Uncached
                                } else {
                                    BluetoothCacheMode::Cached
                                };
                                match ble_dev
                                    .GetGattServicesWithCacheModeAsync(cache_mode)
                                    .and_then(|op| op.get())
                                {
                                    Ok(gatt_res) => {
                                        if gatt_res.Status() == Ok(GattCommunicationStatus::Success)
                                            && let Ok(services) = gatt_res.Services()
                                        {
                                            let svc_count = services.Size().unwrap_or(0);
                                            for s in 0..svc_count {
                                                if let Ok(svc) = services.GetAt(s) {
                                                    let uuid = svc
                                                        .Uuid()
                                                        .map(|g| format!("{g:?}"))
                                                        .unwrap_or_else(|_| "unknown".to_string());
                                                    println!("      GATT Service: {uuid}");
                                                    if let Ok(ch_op) = svc.GetCharacteristicsAsync()
                                                        && let Ok(ch_res) = ch_op.get()
                                                        && ch_res.Status()
                                                            == Ok(GattCommunicationStatus::Success)
                                                        && let Ok(chars) = ch_res.Characteristics()
                                                    {
                                                        let ch_count = chars.Size().unwrap_or(0);
                                                        for c in 0..ch_count {
                                                            if let Ok(ch) = chars.GetAt(c) {
                                                                let cuuid = ch
                                                                    .Uuid()
                                                                    .map(|g| format!("{g:?}"))
                                                                    .unwrap_or_else(|_| {
                                                                        "unknown".to_string()
                                                                    });
                                                                let props = ch
                                                                    .CharacteristicProperties()
                                                                    .map(|p| format!("{p:?}"))
                                                                    .unwrap_or_default();
                                                                println!(
                                                                    "        Char: {cuuid} Props={props}"
                                                                );
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        } else {
                                            println!("      GATT Status: {:?}", gatt_res.Status());
                                        }
                                    }
                                    Err(e) => println!("      GATT lookup error: {e}"),
                                }
                            }
                            Err(e) => println!("      BluetoothLEDevice::FromIdAsync error: {e}"),
                        }
                    }
                    Err(e) => println!("      DeviceInformation::Id error: {e}"),
                }
            }
        }
    }

    // 3. Active Core Audio Render Endpoints (resolved via IDeviceTopology hardware PnP paths)
    println!("\n[3/3] Active Core Audio Render Endpoints:");
    let audio_eps = crate::endpoints::enumerate_active_render_endpoints()?;
    for ep in audio_eps {
        let is_target =
            crate::endpoints::is_hp208_endpoint(&ep.friendly_name, &ep.hardware_pnp_path);
        let tag = if is_target { " [TARGET HP208]" } else { "" };
        let name = if ep.friendly_name.is_empty() {
            "<Unnamed Endpoint>"
        } else {
            &ep.friendly_name
        };
        let pnp = if ep.hardware_pnp_path.is_empty() {
            "<unknown>"
        } else {
            &ep.hardware_pnp_path
        };
        println!("  - [{:?}]{tag} {name}", ep.transport);
        println!("      Endpoint ID: {}", ep.id);
        println!("      Hardware PnP: {pnp}");
    }

    Ok(())
}

#[cfg(not(windows))]
pub fn run_bt_scan() -> Result<(), String> {
    Err("bt-scan is only supported on Windows 11".to_string())
}

fn is_hp208_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.contains("UGREEN") || upper.contains("MAX5S") || upper.contains("HP208")
}

fn format_mac(addr: u64) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        (addr >> 40) & 0xFF,
        (addr >> 32) & 0xFF,
        (addr >> 24) & 0xFF,
        (addr >> 16) & 0xFF,
        (addr >> 8) & 0xFF,
        addr & 0xFF
    )
}
