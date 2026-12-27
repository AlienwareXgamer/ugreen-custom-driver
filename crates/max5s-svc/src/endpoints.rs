use max5s_proto::state::{EndpointTransportClass, TransportLink};

#[allow(dead_code)]
pub trait AudioEndpointProvider {
    fn current_link(&self) -> TransportLink;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioEndpointInfo {
    pub id: String,
    pub friendly_name: String,
    pub hardware_pnp_path: String,
    pub transport: EndpointTransportClass,
}

pub fn is_hp208_endpoint(friendly_name: &str, hardware_pnp_path: &str) -> bool {
    let name_u = friendly_name.to_ascii_uppercase();
    let path_u = hardware_pnp_path.to_ascii_uppercase();
    name_u.contains("UGREEN")
        || name_u.contains("MAX5S")
        || name_u.contains("HP208")
        || path_u.contains("HP208")
        || path_u.contains("MAX5S")
        || path_u.contains("VID_3654&PID_4A55")
}

fn strip_topology_prefix(instance_id: &str) -> &str {
    if let Some(pos) = instance_id.find("\\\\?\\") {
        &instance_id[pos + 4..]
    } else {
        instance_id
    }
}

/// Classifies an audio endpoint with strict transport-first precedence so Bluetooth
/// devices with vendor names (e.g., "UGREEN") are never misclassified as USB-C, and
/// Windows 11 LE Audio (`BTHLEDEVICE\` / `LC3` / `TMAP`) is cleanly separated from
/// Classic A2DP (`BTHENUM\`). Supports both PnP `\` and `IDeviceTopology` `#` paths.
#[allow(dead_code)]
pub fn classify_endpoint_transport(
    instance_id: &str,
    enumerator: &str,
    friendly_name: &str,
) -> EndpointTransportClass {
    let stripped = strip_topology_prefix(instance_id).to_ascii_uppercase();
    let en = enumerator.to_ascii_uppercase();
    let name = friendly_name.to_ascii_uppercase();

    if stripped.starts_with("BTHLEDEVICE\\")
        || stripped.starts_with("BTHLEDEVICE#")
        || stripped.starts_with("BTHLE\\")
        || stripped.starts_with("BTHLE#")
        || en.starts_with("BTHLE")
        || name.contains("LE AUDIO")
        || name.contains("LC3")
        || name.contains("TMAP")
    {
        EndpointTransportClass::LeAudioLc3
    } else if stripped.starts_with("BTHENUM\\")
        || stripped.starts_with("BTHENUM#")
        || stripped.starts_with("BTHHFENUM\\")
        || stripped.starts_with("BTHHFENUM#")
        || stripped.contains("{0000110B-0000-1000-8000-00805F9B34FB}")
        || stripped.contains("{0000110A-0000-1000-8000-00805F9B34FB}")
        || stripped.contains("BTHHFPAUDIO")
        || en == "BTH"
        || en == "BTHENUM"
        || en == "BTHHFENUM"
    {
        EndpointTransportClass::ClassicA2dp
    } else if stripped.starts_with("USB\\")
        || stripped.starts_with("USB#")
        || stripped.contains("USB\\VID_")
        || stripped.contains("USB#VID_")
        || en == "USB"
    {
        EndpointTransportClass::UsbC
    } else if stripped.starts_with("HDAUDIO\\")
        || stripped.starts_with("HDAUDIO#")
        || stripped.contains("HDAUDIO\\FUNC_")
        || stripped.contains("HDAUDIO#FUNC_")
        || en == "HDAUDIO"
        || name.contains("REALTEK")
    {
        EndpointTransportClass::HdAudio
    } else {
        EndpointTransportClass::Unknown
    }
}

#[cfg(windows)]
pub fn enumerate_active_render_endpoints() -> Result<Vec<AudioEndpointInfo>, String> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, IDeviceTopology, IMMDevice, IMMDeviceEnumerator, IPart,
        MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PropVariantToStringAlloc,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize, STGM_READ,
    };
    use windows::core::Interface;

    // SAFETY: Caller must be on an initialized COM thread and release returned interfaces before CoUninitialize.
    unsafe fn read_friendly_name(dev: &IMMDevice) -> String {
        let Ok(store) = (unsafe { dev.OpenPropertyStore(STGM_READ) }) else {
            return String::new();
        };
        let Ok(mut prop) = (unsafe { store.GetValue(&PKEY_Device_FriendlyName) }) else {
            return String::new();
        };
        let out = match unsafe { PropVariantToStringAlloc(&prop) } {
            Ok(pwstr) => {
                let s = unsafe { pwstr.to_string() }.unwrap_or_default();
                unsafe { CoTaskMemFree(Some(pwstr.0 as *const _)) };
                s
            }
            Err(_) => String::new(),
        };
        let _ = unsafe { PropVariantClear(&mut prop) };
        out
    }

    // SAFETY: Caller must be on an initialized COM thread and release returned interfaces before CoUninitialize.
    unsafe fn read_hardware_pnp_path(dev: &IMMDevice) -> String {
        let Ok(topology) = (unsafe { dev.Activate::<IDeviceTopology>(CLSCTX_ALL, None) }) else {
            return String::new();
        };
        let Ok(connector) = (unsafe { topology.GetConnector(0) }) else {
            return String::new();
        };
        if let Ok(remote_conn) = unsafe { connector.GetConnectedTo() }
            && let Ok(part) = remote_conn.cast::<IPart>()
            && let Ok(remote_topo) = unsafe { part.GetTopologyObject() }
            && let Ok(pwstr) = unsafe { remote_topo.GetDeviceId() }
        {
            let s = unsafe { pwstr.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(pwstr.0 as *const _)) };
            return s;
        }
        if let Ok(pwstr) = unsafe { connector.GetDeviceIdConnectedTo() } {
            let s = unsafe { pwstr.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(pwstr.0 as *const _)) };
            return s;
        }
        String::new()
    }

    // SAFETY: COM objects are scoped cleanly and dropped before balanced `CoUninitialize`, and `PWSTR`s are freed via `CoTaskMemFree`.
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| -> Result<Vec<AudioEndpointInfo>, String> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| e.to_string())?;
            let collection = enumerator
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                .map_err(|e| e.to_string())?;
            let count = collection.GetCount().unwrap_or(0);
            let mut endpoints = Vec::with_capacity(count as usize);
            for i in 0..count {
                if let Ok(dev) = collection.Item(i)
                    && let Ok(id_pwstr) = dev.GetId()
                {
                    let id = id_pwstr.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(id_pwstr.0 as *const _));
                    let friendly_name = read_friendly_name(&dev);
                    let hardware_pnp_path = read_hardware_pnp_path(&dev);
                    let transport =
                        classify_endpoint_transport(&hardware_pnp_path, "", &friendly_name);
                    endpoints.push(AudioEndpointInfo {
                        id,
                        friendly_name,
                        hardware_pnp_path,
                        transport,
                    });
                }
            }
            Ok(endpoints)
        })();
        if com_ok {
            CoUninitialize();
        }
        res
    }
}

#[cfg(not(windows))]
pub fn enumerate_active_render_endpoints() -> Result<Vec<AudioEndpointInfo>, String> {
    Ok(Vec::new())
}

#[cfg(windows)]
pub fn detect_hp208_transport() -> Result<TransportLink, String> {
    let endpoints = enumerate_active_render_endpoints()?;
    let mut link = TransportLink::Disconnected;
    for ep in endpoints {
        if !is_hp208_endpoint(&ep.friendly_name, &ep.hardware_pnp_path) {
            continue;
        }
        match ep.transport {
            EndpointTransportClass::UsbC => return Ok(TransportLink::UsbC),
            EndpointTransportClass::LeAudioLc3 => link = TransportLink::BluetoothLeAudio,
            EndpointTransportClass::ClassicA2dp if link == TransportLink::Disconnected => {
                link = TransportLink::Bluetooth;
            }
            _ => {}
        }
    }
    Ok(link)
}

#[cfg(not(windows))]
pub fn detect_hp208_transport() -> Result<TransportLink, String> {
    Ok(TransportLink::Disconnected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_classic_le_audio_usbc_and_hdaudio_cleanly() {
        assert_eq!(
            classify_endpoint_transport(
                r"BTHLEDEVICE\{0000184E-0000-1000-8000-00805F9B34FB}_DEV_VID",
                "BTHLEDEVICE",
                "UGREEN Studio Max5s LE Audio",
            ),
            EndpointTransportClass::LeAudioLc3
        );
        assert_eq!(
            classify_endpoint_transport(
                r"{2}.\\?\bthenum#{0000110b-0000-1000-8000-00805f9b34fb}_localmfg&0002#8&1",
                "",
                "Headphones (UGREEN Studio Max5s)",
            ),
            EndpointTransportClass::ClassicA2dp
        );
        assert_eq!(
            classify_endpoint_transport(
                r"{2}.\\?\bthledevice#{0000184e-0000-1000-8000-00805f9b34fb}#8&1",
                "",
                "UGREEN Studio Max5s",
            ),
            EndpointTransportClass::LeAudioLc3
        );
        assert_eq!(
            classify_endpoint_transport(
                r"{2}.\\?\usb#vid_3654&pid_4a55&mi_00#7&171679c1&0&0000",
                "",
                "Speakers (UGREEN Studio Max5s)",
            ),
            EndpointTransportClass::UsbC
        );
        assert_eq!(
            classify_endpoint_transport(
                r"{2}.\\?\hdaudio#func_01&ven_10ec&dev_0256#5&1",
                "",
                "Speakers (Realtek(R) Audio)",
            ),
            EndpointTransportClass::HdAudio
        );
        assert_eq!(
            classify_endpoint_transport(r"SWD\MMDEVAPI\VIRTUAL", "SWD", "Virtual Cable"),
            EndpointTransportClass::Unknown
        );
        assert!(is_hp208_endpoint(
            "Speakers (UGREEN Studio Max5s)",
            r"{2}.\\?\usb#vid_3654&pid_4a55&mi_00#7"
        ));
    }
}
