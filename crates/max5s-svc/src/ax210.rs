use max5s_ipc::StateJournal;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Ax210HygieneReport {
    pub wifi_band_note: String,
    pub usb_power_note: String,
    pub avrcp_abs_vol_disabled: bool,
}

pub fn check_ax210_hygiene() -> Ax210HygieneReport {
    Ax210HygieneReport {
        wifi_band_note: "Ensure Intel AX210 Wi-Fi is on 5 GHz or 6 GHz so 2.4 GHz coexistence does not force LDAC off 3-DH5 (46.9% airtime) onto 2-DH5 (70.3% airtime).".to_string(),
        usb_power_note: "Ensure USB Selective Suspend is disabled and EnhancedPowerManagementEnabled=0 on USB\\VID_8087.".to_string(),
        avrcp_abs_vol_disabled: is_avrcp_abs_vol_disabled(),
    }
}

#[cfg(windows)]
fn is_avrcp_abs_vol_disabled() -> bool {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::w;

    let mut hkey = Default::default();
    // SAFETY: Registry read of a standard HKLM path.
    unsafe {
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Control\Bluetooth\Audio\AVRCP\CT"),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut ty = REG_DWORD;
        let ok = RegQueryValueExW(
            hkey,
            w!("DisableAbsoluteVolume"),
            None,
            Some(&mut ty),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok && val == 1
    }
}

#[cfg(not(windows))]
fn is_avrcp_abs_vol_disabled() -> bool {
    false
}

#[cfg(windows)]
pub fn set_hfp_stereo_lock(
    disable_hfp: bool,
    journal: &mut StateJournal,
    journal_path: &Path,
) -> Result<(), String> {
    use windows::Win32::Devices::Bluetooth::{
        BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_SERVICE_DISABLE,
        BLUETOOTH_SERVICE_ENABLE, BluetoothFindDeviceClose, BluetoothFindFirstDevice,
        BluetoothFindNextDevice, BluetoothSetServiceState,
    };
    const HANDSFREE_SERVICE_CLASS_UUID: windows::core::GUID =
        windows::core::GUID::from_u128(0x0000111E_0000_1000_8000_00805F9B34FB);

    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: true.into(),
        fReturnRemembered: true.into(),
        fReturnConnected: true.into(),
        fReturnUnknown: false.into(),
        fIssueInquiry: false.into(),
        cTimeoutMultiplier: 1,
        hRadio: Default::default(),
    };
    let mut dev_info = BLUETOOTH_DEVICE_INFO {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };

    let mut updated = false;
    // SAFETY: Standard Win32 Bluetooth device enumeration and service state toggle.
    unsafe {
        if let Ok(hfind) = BluetoothFindFirstDevice(&params, &mut dev_info) {
            loop {
                let name = String::from_utf16_lossy(&dev_info.szName)
                    .trim_end_matches('\0')
                    .to_ascii_uppercase();
                if name.contains("UGREEN") || name.contains("MAX5S") || name.contains("HP208") {
                    let flag = if disable_hfp {
                        BLUETOOTH_SERVICE_DISABLE
                    } else {
                        BLUETOOTH_SERVICE_ENABLE
                    };
                    let err = BluetoothSetServiceState(
                        None,
                        &dev_info,
                        &HANDSFREE_SERVICE_CLASS_UUID,
                        flag,
                    );
                    if err != 0 {
                        let _ = BluetoothFindDeviceClose(hfind);
                        return Err(format!(
                            "BluetoothSetServiceState failed with Win32 error {err}"
                        ));
                    }
                    updated = true;
                }
                if BluetoothFindNextDevice(hfind, &mut dev_info).is_err() {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(hfind);
        }
    }

    if !updated {
        return Err("No paired HP208/Max5s device found for HFP toggle".to_string());
    }

    journal.hfp_disabled = disable_hfp;
    journal
        .save_atomic(journal_path)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(windows))]
pub fn set_hfp_stereo_lock(
    disable_hfp: bool,
    journal: &mut StateJournal,
    journal_path: &Path,
) -> Result<(), String> {
    journal.hfp_disabled = disable_hfp;
    journal.save_atomic(journal_path).map_err(|e| e.to_string())
}

pub fn restore_all(journal_path: &Path) -> Result<(), String> {
    let mut journal = StateJournal::load(journal_path).map_err(|e| e.to_string())?;
    if journal.hfp_disabled {
        let _ = set_hfp_stereo_lock(false, &mut journal, journal_path);
    }
    journal.hfp_disabled = false;
    journal.avrcp_abs_vol_disabled = false;
    journal.ax210_power_tweaked = false;
    journal.mmcss_pro_audio_modified = false;
    journal.high_res_timer_active = false;
    journal.endpoint_fx_backups.clear();
    journal
        .save_atomic(journal_path)
        .map_err(|e| e.to_string())?;
    Ok(())
}
