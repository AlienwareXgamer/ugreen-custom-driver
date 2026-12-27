#[cfg(windows)]
pub fn run_bt_scan() -> Result<(), String> {
    use windows::Devices::Bluetooth::GenericAttributeProfile::GattCommunicationStatus;
    use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };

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

            if is_target
                && let Ok(op) = BluetoothDevice::FromIdAsync(&info.Id().map_err(|e| e.to_string())?)
                && let Ok(bt_dev) = op.get()
            {
                if let Ok(addr) = bt_dev.BluetoothAddress() {
                    println!("      MAC: {}", format_mac(addr));
                }
                if let Ok(rfcomm_op) = bt_dev.GetRfcommServicesAsync()
                    && let Ok(rfcomm_res) = rfcomm_op.get()
                    && let Ok(services) = rfcomm_res.Services()
                {
                    let svc_count = services.Size().unwrap_or(0);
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
                            println!("      RFCOMM Service: UUID={uuid} Port/Ch={port}");
                        }
                    }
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

            if is_target
                && let Ok(op) =
                    BluetoothLEDevice::FromIdAsync(&info.Id().map_err(|e| e.to_string())?)
                && let Ok(ble_dev) = op.get()
            {
                if let Ok(addr) = ble_dev.BluetoothAddress() {
                    println!("      BLE MAC: {}", format_mac(addr));
                }
                if let Ok(gatt_op) = ble_dev.GetGattServicesAsync()
                    && let Ok(gatt_res) = gatt_op.get()
                    && gatt_res.Status() == Ok(GattCommunicationStatus::Success)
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
                                && ch_res.Status() == Ok(GattCommunicationStatus::Success)
                                && let Ok(chars) = ch_res.Characteristics()
                            {
                                let ch_count = chars.Size().unwrap_or(0);
                                for c in 0..ch_count {
                                    if let Ok(ch) = chars.GetAt(c) {
                                        let cuuid = ch
                                            .Uuid()
                                            .map(|g| format!("{g:?}"))
                                            .unwrap_or_else(|_| "unknown".to_string());
                                        let props = ch
                                            .CharacteristicProperties()
                                            .map(|p| format!("{p:?}"))
                                            .unwrap_or_default();
                                        println!("        Char: {cuuid} Props={props}");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Active Core Audio Render Endpoints (BTHENUM\ vs USB\)
    println!("\n[3/3] Active Core Audio Render Endpoints:");
    // SAFETY: COM objects are dropped and `PWSTR`s freed before balanced `CoUninitialize`.
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| -> Result<(), String> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| e.to_string())?;
            let collection = enumerator
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                .map_err(|e| e.to_string())?;
            let ep_count = collection.GetCount().unwrap_or(0);
            for i in 0..ep_count {
                if let Ok(dev) = collection.Item(i) {
                    let id_pwstr = dev.GetId().map_err(|e| e.to_string())?;
                    let id_str = id_pwstr.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(id_pwstr.0 as *const _));
                    let transport = if id_str.contains("BTHENUM") {
                        "BT"
                    } else if id_str.contains("USB") {
                        "USB-C"
                    } else {
                        "Other"
                    };
                    println!("  - [{transport}] ID={id_str}");
                }
            }
            Ok(())
        })();
        if com_ok {
            CoUninitialize();
        }
        res?;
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
