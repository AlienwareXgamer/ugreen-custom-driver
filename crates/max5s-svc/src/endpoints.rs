use max5s_proto::state::{EndpointTransportClass, TransportLink};

#[allow(dead_code)]
pub trait AudioEndpointProvider {
    fn current_link(&self) -> TransportLink;
}

/// Classifies an audio endpoint with strict transport-first precedence so Bluetooth
/// devices with vendor names (e.g., "UGREEN") are never misclassified as USB-C, and
/// Windows 11 LE Audio (`BTHLEDEVICE\` / `LC3` / `TMAP`) is cleanly separated from
/// Classic A2DP (`BTHENUM\`).
#[allow(dead_code)]
pub fn classify_endpoint_transport(
    instance_id: &str,
    enumerator: &str,
    friendly_name: &str,
) -> EndpointTransportClass {
    let inst = instance_id.to_ascii_uppercase();
    let en = enumerator.to_ascii_uppercase();
    let name = friendly_name.to_ascii_uppercase();

    if inst.starts_with("BTHLEDEVICE\\")
        || inst.starts_with("BTHLE\\")
        || en.starts_with("BTHLE")
        || name.contains("LE AUDIO")
        || name.contains("LC3")
        || name.contains("TMAP")
    {
        EndpointTransportClass::LeAudioLc3
    } else if inst.starts_with("BTHENUM\\")
        || inst.starts_with("BTHHFENUM\\")
        || en == "BTH"
        || en == "BTHENUM"
    {
        EndpointTransportClass::ClassicA2dp
    } else if inst.starts_with("USB\\") || inst.contains("USB\\VID_") || en == "USB" {
        EndpointTransportClass::UsbC
    } else if inst.starts_with("HDAUDIO\\") || en == "HDAUDIO" || name.contains("REALTEK") {
        EndpointTransportClass::HdAudio
    } else {
        EndpointTransportClass::Unknown
    }
}

#[cfg(windows)]
pub fn detect_hp208_transport() -> Result<TransportLink, String> {
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };

    // SAFETY: COM objects are dropped and `PWSTR`s freed before balanced `CoUninitialize`.
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| -> Result<TransportLink, String> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| e.to_string())?;
            let collection = enumerator
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                .map_err(|e| e.to_string())?;
            let count = collection.GetCount().unwrap_or(0);
            let mut link = TransportLink::Disconnected;
            for i in 0..count {
                if let Ok(dev) = collection.Item(i)
                    && let Ok(id_pwstr) = dev.GetId()
                {
                    let id = id_pwstr.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(id_pwstr.0 as *const _));
                    let upper = id.to_ascii_uppercase();
                    if upper.contains("USB") && upper.contains("HP208") {
                        link = TransportLink::UsbC;
                        break;
                    }
                    if upper.contains("BTHLEDEVICE") || upper.contains("BTHLE\\") {
                        link = TransportLink::BluetoothLeAudio;
                    } else if upper.contains("BTHENUM") {
                        link = TransportLink::Bluetooth;
                    }
                }
            }
            Ok(link)
        })();
        if com_ok {
            CoUninitialize();
        }
        res
    }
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
                r"BTHENUM\{0000110B-0000-1000-8000-00805F9B34FB}_LOCALMFG&0002",
                "BTHENUM",
                "UGREEN Studio Max5s",
            ),
            EndpointTransportClass::ClassicA2dp
        );
        assert_eq!(
            classify_endpoint_transport(
                r"USB\VID_2B89&PID_0208&MI_00\7&1A2B3C",
                "USB",
                "UGREEN HP208 USB-C",
            ),
            EndpointTransportClass::UsbC
        );
        assert_eq!(
            classify_endpoint_transport(
                r"HDAUDIO\FUNC_01&VEN_10EC&DEV_0256",
                "HDAUDIO",
                "Speakers (Realtek(R) Audio)",
            ),
            EndpointTransportClass::HdAudio
        );
        assert_eq!(
            classify_endpoint_transport(r"SWD\MMDEVAPI\VIRTUAL", "SWD", "Virtual Cable"),
            EndpointTransportClass::Unknown
        );
    }
}
