use max5s_proto::state::TransportLink;

#[allow(dead_code)]
pub trait AudioEndpointProvider {
    fn current_link(&self) -> TransportLink;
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
                    if id.contains("USB") && id.to_ascii_uppercase().contains("HP208") {
                        link = TransportLink::UsbC;
                        break;
                    }
                    if id.contains("BTHENUM") {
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
