use max5s_ipc::StateJournal;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiBandStatus {
    Band24Ghz { channel: u32 },
    Band5Or6Ghz { channel: u32 },
    DisconnectedOrUnknown,
}

impl WifiBandStatus {
    pub fn is_24ghz_risk(&self) -> bool {
        matches!(self, Self::Band24Ghz { .. })
    }
}

pub fn classify_wifi_channel(channel: u32) -> WifiBandStatus {
    if (1..=14).contains(&channel) {
        WifiBandStatus::Band24Ghz { channel }
    } else if channel > 14 {
        WifiBandStatus::Band5Or6Ghz { channel }
    } else {
        WifiBandStatus::DisconnectedOrUnknown
    }
}

#[derive(Debug, Clone)]
pub struct Ax210HygieneReport {
    pub wifi_band: WifiBandStatus,
    pub wifi_band_note: String,
    pub usb_power_sleep_disabled: Option<bool>,
    pub usb_power_nodes: usize,
    pub usb_power_note: String,
    pub avrcp_abs_vol_disabled: bool,
    pub hp208_pnp_battery_percent: Option<u8>,
}

pub fn check_ax210_hygiene() -> Ax210HygieneReport {
    let wifi_band = query_active_wifi_band();
    let wifi_band_note = match wifi_band {
        WifiBandStatus::Band24Ghz { channel } => format!(
            "2.4 GHz Interference Risk (Wi-Fi Ch {channel}): move AX210 Wi-Fi to 5/6 GHz so coexistence does not degrade LDAC 3-DH5 (46.9% airtime) to 2-DH5 (70.3% airtime)."
        ),
        WifiBandStatus::Band5Or6Ghz { channel } => {
            format!("Clean: active Wi-Fi Ch {channel} (5/6 GHz) leaves 2.4 GHz clear for LDAC 3-DH5.")
        }
        WifiBandStatus::DisconnectedOrUnknown => {
            "Wi-Fi disconnected/inactive; ensure Intel AX210 stays on 5 GHz or 6 GHz when connected."
                .to_string()
        }
    };

    let (usb_power_sleep_disabled, usb_nodes) = read_ax210_usb_power_status();
    let usb_power_note = match usb_power_sleep_disabled {
        Some(true) => format!(
            "Clean: EnhancedPowerManagementEnabled=0 across {usb_nodes} Intel VID_8087 Bluetooth node(s)."
        ),
        Some(false) => format!(
            "Power-saving active on {usb_nodes} Intel VID_8087 node(s) (EnhancedPowerManagementEnabled!=0; run `max5s-svc ax210-power --disable-sleep` to optimize)."
        ),
        None => {
            "No Intel VID_8087 EnhancedPowerManagementEnabled registry nodes inspected.".to_string()
        }
    };

    Ax210HygieneReport {
        wifi_band,
        wifi_band_note,
        usb_power_sleep_disabled,
        usb_power_nodes: usb_nodes,
        usb_power_note,
        avrcp_abs_vol_disabled: is_avrcp_abs_vol_disabled(),
        hp208_pnp_battery_percent: query_hp208_pnp_battery_percent(),
    }
}

#[cfg(windows)]
pub fn query_active_wifi_band() -> WifiBandStatus {
    use windows::Win32::NetworkManagement::WiFi::{
        WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
        WlanOpenHandle, WlanQueryInterface, wlan_interface_state_connected,
        wlan_intf_opcode_channel_number,
    };

    let mut neg_ver = 0u32;
    let mut hclient = Default::default();
    // SAFETY: Standard Win32 WLAN API open/enumerate/query with matching `WlanFreeMemory` and `WlanCloseHandle`.
    unsafe {
        if WlanOpenHandle(2, None, &mut neg_ver, &mut hclient) != 0 {
            return WifiBandStatus::DisconnectedOrUnknown;
        }
        let mut if_list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(hclient, None, &mut if_list_ptr) != 0 || if_list_ptr.is_null() {
            let _ = WlanCloseHandle(hclient, None);
            return WifiBandStatus::DisconnectedOrUnknown;
        }

        let mut status = WifiBandStatus::DisconnectedOrUnknown;
        let count = (*if_list_ptr).dwNumberOfItems as usize;
        let ifaces = std::slice::from_raw_parts((*if_list_ptr).InterfaceInfo.as_ptr(), count);
        for iface in ifaces {
            if iface.isState == wlan_interface_state_connected {
                let mut data_size = 0u32;
                let mut data_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
                let qerr = WlanQueryInterface(
                    hclient,
                    &iface.InterfaceGuid,
                    wlan_intf_opcode_channel_number,
                    None,
                    &mut data_size,
                    &mut data_ptr,
                    None,
                );
                if qerr == 0
                    && !data_ptr.is_null()
                    && data_size >= std::mem::size_of::<u32>() as u32
                {
                    let channel = *(data_ptr as *const u32);
                    status = classify_wifi_channel(channel);
                }
                if !data_ptr.is_null() {
                    WlanFreeMemory(data_ptr);
                }
                if status != WifiBandStatus::DisconnectedOrUnknown {
                    break;
                }
            }
        }
        WlanFreeMemory(if_list_ptr.cast());
        let _ = WlanCloseHandle(hclient, None);
        status
    }
}

#[cfg(not(windows))]
pub fn query_active_wifi_band() -> WifiBandStatus {
    WifiBandStatus::DisconnectedOrUnknown
}

#[cfg(windows)]
fn read_reg_dword(
    hkey: windows::Win32::System::Registry::HKEY,
    name: windows::core::PCWSTR,
) -> Option<u32> {
    use windows::Win32::System::Registry::{REG_DWORD, RegQueryValueExW};
    let mut val = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let mut ty = REG_DWORD;
    // SAFETY: Caller supplies an open `HKEY` and valid null-terminated value name.
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            name,
            None,
            Some(&mut ty),
            Some((&mut val as *mut u32).cast()),
            Some(&mut size),
        )
        .is_ok()
    };
    if ok && ty == REG_DWORD {
        Some(val)
    } else {
        None
    }
}

#[cfg(windows)]
fn enum_subkeys(hkey: windows::Win32::System::Registry::HKEY) -> Vec<String> {
    use windows::Win32::System::Registry::RegEnumKeyExW;
    use windows::core::PWSTR;

    let mut out = Vec::new();
    let mut idx = 0u32;
    loop {
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` is valid writable UTF-16 storage for `RegEnumKeyExW`.
        let err = unsafe {
            RegEnumKeyExW(
                hkey,
                idx,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if err.0 != 0 {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
        idx += 1;
    }
    out
}

#[cfg(windows)]
fn find_ax210_device_param_paths() -> Vec<String> {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    use windows::core::HSTRING;

    let mut paths = Vec::new();
    let root_path = r"SYSTEM\CurrentControlSet\Enum\USB";
    let mut h_usb = Default::default();
    let root_h = HSTRING::from(root_path);
    // SAFETY: Read-only HKLM enumeration of Intel `VID_8087` USB Bluetooth subkeys.
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, &root_h, Some(0), KEY_READ, &mut h_usb).is_err() {
            return paths;
        }
        for vid_pid in enum_subkeys(h_usb) {
            if !vid_pid.to_ascii_uppercase().starts_with("VID_8087") {
                continue;
            }
            let dev_path = format!(r"{root_path}\{vid_pid}");
            let mut h_dev = Default::default();
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(&dev_path),
                Some(0),
                KEY_READ,
                &mut h_dev,
            )
            .is_ok()
            {
                for inst in enum_subkeys(h_dev) {
                    paths.push(format!(r"{dev_path}\{inst}\Device Parameters"));
                }
                let _ = RegCloseKey(h_dev);
            }
        }
        let _ = RegCloseKey(h_usb);
    }
    paths
}

#[cfg(windows)]
pub fn read_ax210_usb_power_status() -> (Option<bool>, usize) {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    use windows::core::{HSTRING, w};

    let param_paths = find_ax210_device_param_paths();
    let mut inspected = 0usize;
    let mut all_disabled = true;
    for path in &param_paths {
        let mut hkey = Default::default();
        // SAFETY: Read-only check of `Device Parameters\EnhancedPowerManagementEnabled`.
        unsafe {
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(path),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
            .is_ok()
            {
                inspected += 1;
                match read_reg_dword(hkey, w!("EnhancedPowerManagementEnabled")) {
                    Some(0) => {}
                    _ => all_disabled = false,
                }
                let _ = RegCloseKey(hkey);
            }
        }
    }
    if inspected == 0 {
        (None, 0)
    } else {
        (Some(all_disabled), inspected)
    }
}

#[cfg(not(windows))]
pub fn read_ax210_usb_power_status() -> (Option<bool>, usize) {
    (None, 0)
}

#[cfg(windows)]
pub fn set_ax210_usb_power_hygiene(
    disable_sleep: bool,
    journal: &mut StateJournal,
    journal_path: &Path,
) -> Result<(), String> {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegOpenKeyExW,
        RegSetValueExW,
    };
    use windows::core::{HSTRING, w};

    let param_paths = find_ax210_device_param_paths();
    if param_paths.is_empty() {
        return Err("No Intel USB\\VID_8087 Bluetooth Device Parameters keys found".to_string());
    }

    let mut backups = std::mem::take(&mut journal.ax210_power_prev);
    let val: u32 = if disable_sleep { 0 } else { 1 };
    let mut touched = 0usize;

    for path in &param_paths {
        let mut hkey = Default::default();
        // SAFETY: Privileged write to `EnhancedPowerManagementEnabled` after backing up prior DWORD.
        unsafe {
            let err = RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(path),
                Some(0),
                KEY_READ | KEY_SET_VALUE,
                &mut hkey,
            );
            if err.0 != 0 {
                continue;
            }
            if !backups.iter().any(|(p, _)| p == path) {
                let prev = read_reg_dword(hkey, w!("EnhancedPowerManagementEnabled"));
                backups.push((path.clone(), prev));
            }
            let set_err = RegSetValueExW(
                hkey,
                w!("EnhancedPowerManagementEnabled"),
                None,
                REG_DWORD,
                Some(&val.to_le_bytes()),
            );
            let _ = RegCloseKey(hkey);
            if set_err.0 != 0 {
                journal.ax210_power_prev = backups;
                return Err(format!(
                    "RegSetValueExW failed on {path} with Win32 error {} (run elevated as Administrator)",
                    set_err.0
                ));
            }
            touched += 1;
        }
    }

    if touched == 0 {
        journal.ax210_power_prev = backups;
        return Err(
            "Unable to open Intel USB\\VID_8087 Device Parameters with write access (run as Administrator)".to_string(),
        );
    }

    journal.ax210_power_prev = backups;
    journal.ax210_power_tweaked = disable_sleep;
    journal
        .save_atomic(journal_path)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(windows))]
pub fn set_ax210_usb_power_hygiene(
    disable_sleep: bool,
    journal: &mut StateJournal,
    journal_path: &Path,
) -> Result<(), String> {
    journal.ax210_power_tweaked = disable_sleep;
    journal.save_atomic(journal_path).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn is_avrcp_abs_vol_disabled() -> bool {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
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
        let val = read_reg_dword(hkey, w!("DisableAbsoluteVolume"));
        let _ = RegCloseKey(hkey);
        val == Some(1)
    }
}

#[cfg(not(windows))]
fn is_avrcp_abs_vol_disabled() -> bool {
    false
}

#[cfg(windows)]
pub fn set_avrcp_disable_absolute_volume(
    disable: bool,
    journal: &mut StateJournal,
    journal_path: &Path,
) -> Result<(), String> {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
        RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::{PCWSTR, w};

    let mut hkey = Default::default();
    // SAFETY: Create/open AVRCP\CT key, record original DWORD in journal, and write DWORD `0`/`1`.
    unsafe {
        let err = RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Control\Bluetooth\Audio\AVRCP\CT"),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        );
        if err.0 != 0 {
            return Err(format!(
                "Failed to open AVRCP\\CT key for writing (Win32 error {}; run as Administrator)",
                err.0
            ));
        }
        if !journal.avrcp_abs_vol_disabled && journal.avrcp_abs_vol_prev.is_none() {
            journal.avrcp_abs_vol_prev = read_reg_dword(hkey, w!("DisableAbsoluteVolume"));
        }
        let val = u32::from(disable);
        let set_err = RegSetValueExW(
            hkey,
            w!("DisableAbsoluteVolume"),
            None,
            REG_DWORD,
            Some(&val.to_le_bytes()),
        );
        let _ = RegCloseKey(hkey);
        if set_err.0 != 0 {
            return Err(format!(
                "RegSetValueExW DisableAbsoluteVolume failed (Win32 error {})",
                set_err.0
            ));
        }
    }

    journal.avrcp_abs_vol_disabled = disable;
    journal
        .save_atomic(journal_path)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(windows))]
pub fn set_avrcp_disable_absolute_volume(
    disable: bool,
    journal: &mut StateJournal,
    journal_path: &Path,
) -> Result<(), String> {
    journal.avrcp_abs_vol_disabled = disable;
    journal.save_atomic(journal_path).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn query_hp208_pnp_battery_percent() -> Option<u8> {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_GETIDLIST_FILTER_ENUMERATOR, CM_Get_DevNode_PropertyW, CM_Get_Device_ID_List_SizeW,
        CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
    };
    use windows::Win32::Devices::Properties::DEVPROPTYPE;
    use windows::Win32::Foundation::DEVPROPKEY;
    use windows::core::{GUID, PCWSTR, w};

    // Bluetooth Hands-Free / Battery Level property: {104EA319-6EE2-4701-BD47-8DDBF425BBE5} pid 2
    const DEVPKEY_BT_BATTERY: DEVPROPKEY = DEVPROPKEY {
        fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
        pid: 2,
    };
    const DEVPKEY_FRIENDLY_NAME: DEVPROPKEY = DEVPROPKEY {
        fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
        pid: 14,
    };

    for enumerator in [w!("BTHENUM"), w!("BTHHFENUM")] {
        let mut list_len = 0u32;
        // SAFETY: Querying PnP devnode IDs and read-only battery DEVPROPKEY via `cfgmgr32.dll`.
        unsafe {
            if CM_Get_Device_ID_List_SizeW(
                &mut list_len,
                enumerator,
                CM_GETIDLIST_FILTER_ENUMERATOR,
            ) != CR_SUCCESS
                || list_len <= 1
            {
                continue;
            }
            let mut buf = vec![0u16; list_len as usize];
            if CM_Get_Device_ID_ListW(enumerator, &mut buf, CM_GETIDLIST_FILTER_ENUMERATOR)
                != CR_SUCCESS
            {
                continue;
            }

            let mut start = 0usize;
            while start < buf.len() && buf[start] != 0 {
                let rel_end = buf[start..].iter().position(|&c| c == 0).unwrap_or(0);
                if rel_end == 0 {
                    break;
                }
                let id_slice = &buf[start..start + rel_end];
                let id_str = String::from_utf16_lossy(id_slice).to_ascii_uppercase();

                let mut devinst = 0u32;
                if CM_Locate_DevNodeW(
                    &mut devinst,
                    PCWSTR(id_slice.as_ptr()),
                    CM_LOCATE_DEVNODE_NORMAL,
                ) == CR_SUCCESS
                {
                    let mut name_buf = [0u8; 512];
                    let mut name_size = name_buf.len() as u32;
                    let mut name_ty = DEVPROPTYPE(0);
                    let friendly = if CM_Get_DevNode_PropertyW(
                        devinst,
                        &DEVPKEY_FRIENDLY_NAME,
                        &mut name_ty,
                        Some(name_buf.as_mut_ptr()),
                        &mut name_size,
                        0,
                    ) == CR_SUCCESS
                        && name_size >= 2
                    {
                        let words = std::slice::from_raw_parts(
                            name_buf.as_ptr().cast::<u16>(),
                            (name_size as usize) / 2,
                        );
                        String::from_utf16_lossy(words).to_ascii_uppercase()
                    } else {
                        String::new()
                    };

                    let matches_hp208 = id_str.contains("EC1AC303BC4A")
                        || id_str.contains("HP208")
                        || id_str.contains("MAX5S")
                        || friendly.contains("UGREEN")
                        || friendly.contains("MAX5S")
                        || friendly.contains("HP208");

                    if matches_hp208 {
                        let mut val_buf = [0u8; 4];
                        let mut val_size = val_buf.len() as u32;
                        let mut val_ty = DEVPROPTYPE(0);
                        if CM_Get_DevNode_PropertyW(
                            devinst,
                            &DEVPKEY_BT_BATTERY,
                            &mut val_ty,
                            Some(val_buf.as_mut_ptr()),
                            &mut val_size,
                            0,
                        ) == CR_SUCCESS
                            && val_size >= 1
                        {
                            let pct = if val_size == 1 {
                                val_buf[0]
                            } else {
                                u32::from_le_bytes(val_buf).min(100) as u8
                            };
                            return Some(pct.min(100));
                        }
                    }
                }
                start += rel_end + 1;
            }
        }
    }
    None
}

#[cfg(not(windows))]
pub fn query_hp208_pnp_battery_percent() -> Option<u8> {
    None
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

#[cfg(windows)]
fn restore_recorded_registry_entries(journal: &StateJournal) {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
        RegSetValueExW,
    };
    use windows::core::{HSTRING, w};

    if journal.avrcp_abs_vol_disabled {
        let mut hkey = Default::default();
        // SAFETY: Best-effort registry rollback to journaled pre-change AVRCP value.
        unsafe {
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                w!(r"SYSTEM\CurrentControlSet\Control\Bluetooth\Audio\AVRCP\CT"),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
            .is_ok()
            {
                match journal.avrcp_abs_vol_prev {
                    Some(prev) => {
                        let _ = RegSetValueExW(
                            hkey,
                            w!("DisableAbsoluteVolume"),
                            None,
                            REG_DWORD,
                            Some(&prev.to_le_bytes()),
                        );
                    }
                    None => {
                        let _ = RegDeleteValueW(hkey, w!("DisableAbsoluteVolume"));
                    }
                }
                let _ = RegCloseKey(hkey);
            }
        }
    }

    for (path, prev_opt) in &journal.ax210_power_prev {
        let mut hkey = Default::default();
        // SAFETY: Best-effort registry rollback to journaled pre-change `EnhancedPowerManagementEnabled`.
        unsafe {
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(path),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
            .is_ok()
            {
                match prev_opt {
                    Some(prev) => {
                        let _ = RegSetValueExW(
                            hkey,
                            w!("EnhancedPowerManagementEnabled"),
                            None,
                            REG_DWORD,
                            Some(&prev.to_le_bytes()),
                        );
                    }
                    None => {
                        let _ = RegDeleteValueW(hkey, w!("EnhancedPowerManagementEnabled"));
                    }
                }
                let _ = RegCloseKey(hkey);
            }
        }
    }
}

pub fn restore_all(journal_path: &Path) -> Result<(), String> {
    let mut journal = StateJournal::load(journal_path).map_err(|e| e.to_string())?;
    if journal.hfp_disabled {
        let _ = set_hfp_stereo_lock(false, &mut journal, journal_path);
    }
    #[cfg(windows)]
    restore_recorded_registry_entries(&journal);
    crate::apo_bind::restore_endpoint_fx_backups(&journal);

    journal.hfp_disabled = false;
    journal.avrcp_abs_vol_disabled = false;
    journal.avrcp_abs_vol_prev = None;
    journal.ax210_power_tweaked = false;
    journal.ax210_power_prev.clear();
    journal.mmcss_pro_audio_modified = false;
    journal.high_res_timer_active = false;
    journal.endpoint_fx_backups.clear();
    journal
        .save_atomic(journal_path)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_channel_classification_distinguishes_24ghz_and_5_6ghz() {
        assert_eq!(
            classify_wifi_channel(1),
            WifiBandStatus::Band24Ghz { channel: 1 }
        );
        assert_eq!(
            classify_wifi_channel(11),
            WifiBandStatus::Band24Ghz { channel: 11 }
        );
        assert!(classify_wifi_channel(6).is_24ghz_risk());
        assert_eq!(
            classify_wifi_channel(36),
            WifiBandStatus::Band5Or6Ghz { channel: 36 }
        );
        assert!(!classify_wifi_channel(149).is_24ghz_risk());
        assert_eq!(
            classify_wifi_channel(0),
            WifiBandStatus::DisconnectedOrUnknown
        );
    }
}
