use max5s_proto::opcodes::OpcodeRegistry;
use max5s_proto::rcsp::RcspFrame;
use max5s_proto::state::{AncMode, HeadphoneState, VoicePromptMode};
use max5s_proto::ug1::Ug1Frame;
use std::time::Duration;

#[allow(dead_code)]
pub trait BtTransport {
    fn is_connected(&self) -> bool;
    fn send_and_await_ack(
        &mut self,
        frame: &[u8],
        timeout_ms: u64,
        retries: u8,
    ) -> Result<Vec<u8>, String>;
}

/// Bounded exponential reconnect backoff in milliseconds (`500 -> 1000 -> 2000 -> 4000 ms`).
#[allow(dead_code)]
pub fn backoff_delay_ms(attempt: u8) -> u64 {
    let shift = attempt.min(3) as u32;
    500u64.saturating_mul(1u64 << shift).min(4000)
}

#[cfg(windows)]
fn device_matches_filter(name: &str, filter: &str) -> bool {
    let name_u = name.to_ascii_uppercase();
    let filter_u = filter.to_ascii_uppercase();
    name_u.contains(&filter_u) || name_u.contains("UGREEN") || name_u.contains("MAX5S")
}

/// Classic Bluetooth SPP (RFCOMM) transport over Windows 11 WinRT StreamSocket.
#[cfg(windows)]
pub struct RfcommTransport {
    connected: bool,
    device_name_filter: String,
    socket: Option<windows::Networking::Sockets::StreamSocket>,
    writer: Option<windows::Storage::Streams::DataWriter>,
    reader: Option<windows::Storage::Streams::DataReader>,
}

#[cfg(windows)]
impl RfcommTransport {
    pub fn new(device_name_filter: impl Into<String>) -> Self {
        Self {
            connected: false,
            device_name_filter: device_name_filter.into(),
            socket: None,
            writer: None,
            reader: None,
        }
    }

    pub fn disconnect(&mut self) {
        self.writer = None;
        self.reader = None;
        if let Some(sock) = self.socket.take() {
            let _ = sock.Close();
        }
        self.connected = false;
    }

    pub fn connect(&mut self) -> Result<(), String> {
        use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothDevice};
        use windows::Devices::Enumeration::DeviceInformation;
        use windows::Networking::Sockets::StreamSocket;
        use windows::Storage::Streams::{DataReader, DataWriter, InputStreamOptions};

        self.disconnect();

        let selector =
            BluetoothDevice::GetDeviceSelectorFromPairingState(true).map_err(|e| e.to_string())?;
        let devs = DeviceInformation::FindAllAsyncAqsFilter(&selector)
            .map_err(|e| e.to_string())?
            .get()
            .map_err(|e| e.to_string())?;

        let count = devs.Size().unwrap_or(0);
        for i in 0..count {
            let Ok(info) = devs.GetAt(i) else {
                continue;
            };
            let name = info.Name().map(|s| s.to_string_lossy()).unwrap_or_default();
            if !device_matches_filter(&name, &self.device_name_filter) {
                continue;
            }
            let id = info.Id().map_err(|e| e.to_string())?;
            let bt_dev = BluetoothDevice::FromIdAsync(&id)
                .map_err(|e| e.to_string())?
                .get()
                .map_err(|e| e.to_string())?;
            let rfcomm = bt_dev
                .GetRfcommServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
                .map_err(|e| e.to_string())?
                .get()
                .map_err(|e| e.to_string())?;
            let Ok(services) = rfcomm.Services() else {
                continue;
            };
            let svc_count = services.Size().unwrap_or(0);
            if svc_count == 0 {
                continue;
            }

            // Prefer SerialPortProfile (00001101-...) when advertised; otherwise take first service.
            let mut chosen = None;
            for s in 0..svc_count {
                if let Ok(svc) = services.GetAt(s) {
                    let is_spp = svc
                        .ServiceId()
                        .and_then(|sid| sid.AsString())
                        .map(|str_id| {
                            str_id
                                .to_string_lossy()
                                .to_ascii_lowercase()
                                .contains("00001101")
                        })
                        .unwrap_or(false);
                    if is_spp {
                        chosen = Some(svc);
                        break;
                    }
                    if chosen.is_none() {
                        chosen = Some(svc);
                    }
                }
            }

            if let Some(svc) = chosen {
                let host = svc.ConnectionHostName().map_err(|e| e.to_string())?;
                let port = svc.ConnectionServiceName().map_err(|e| e.to_string())?;
                let socket = StreamSocket::new().map_err(|e| e.to_string())?;
                socket
                    .ConnectAsync(&host, &port)
                    .map_err(|e| e.to_string())?
                    .get()
                    .map_err(|e| e.to_string())?;
                let out_stream = socket.OutputStream().map_err(|e| e.to_string())?;
                let in_stream = socket.InputStream().map_err(|e| e.to_string())?;
                let writer =
                    DataWriter::CreateDataWriter(&out_stream).map_err(|e| e.to_string())?;
                let reader = DataReader::CreateDataReader(&in_stream).map_err(|e| e.to_string())?;
                reader
                    .SetInputStreamOptions(InputStreamOptions::Partial)
                    .map_err(|e| e.to_string())?;

                self.socket = Some(socket);
                self.writer = Some(writer);
                self.reader = Some(reader);
                self.connected = true;
                return Ok(());
            }
        }
        Err(format!(
            "No connected RFCOMM service found matching '{}'",
            self.device_name_filter
        ))
    }

    fn exchange_once(&self, frame: &[u8], timeout_ms: u64) -> Result<Vec<u8>, String> {
        let writer = self
            .writer
            .as_ref()
            .ok_or_else(|| "RFCOMM writer missing".to_string())?;
        let reader = self
            .reader
            .as_ref()
            .ok_or_else(|| "RFCOMM reader missing".to_string())?;

        writer.WriteBytes(frame).map_err(|e| e.to_string())?;
        writer
            .StoreAsync()
            .map_err(|e| e.to_string())?
            .get()
            .map_err(|e| e.to_string())?;

        let op = reader.LoadAsync(256).map_err(|e| e.to_string())?;
        let start = std::time::Instant::now();
        let limit = Duration::from_millis(timeout_ms.max(50));
        loop {
            match op.Status() {
                Ok(status) if status.0 == 0 => {
                    if start.elapsed() >= limit {
                        let _ = op.Cancel();
                        return Err(format!("RFCOMM ACK timed out after {timeout_ms} ms"));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => break,
            }
        }
        let loaded = op.GetResults().map_err(|e| e.to_string())? as usize;
        if loaded == 0 {
            return Err("RFCOMM peer closed stream without ACK".to_string());
        }
        let mut buf = vec![0u8; loaded];
        reader.ReadBytes(&mut buf).map_err(|e| e.to_string())?;
        Ok(buf)
    }
}

#[cfg(windows)]
impl Drop for RfcommTransport {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[cfg(windows)]
impl BtTransport for RfcommTransport {
    fn is_connected(&self) -> bool {
        self.connected
    }

    fn send_and_await_ack(
        &mut self,
        frame: &[u8],
        timeout_ms: u64,
        retries: u8,
    ) -> Result<Vec<u8>, String> {
        let mut last_err = "RFCOMM transport is not connected".to_string();
        for attempt in 0..=retries {
            if !self.connected
                && let Err(e) = self.connect()
            {
                last_err = e;
                if attempt < retries {
                    std::thread::sleep(Duration::from_millis(backoff_delay_ms(attempt)));
                }
                continue;
            }
            match self.exchange_once(frame, timeout_ms) {
                Ok(ack) => return Ok(ack),
                Err(e) => {
                    last_err = e;
                    self.disconnect();
                    if attempt < retries {
                        std::thread::sleep(Duration::from_millis(backoff_delay_ms(attempt)));
                    }
                }
            }
        }
        Err(last_err)
    }
}

/// Secondary BLE GATT transport subscribing to vendor `ValueChanged` notifications.
#[cfg(windows)]
#[allow(dead_code)]
pub struct BleGattTransport {
    connected: bool,
    device_name_filter: String,
    write_char: Option<windows::Devices::Bluetooth::GenericAttributeProfile::GattCharacteristic>,
    notify_char: Option<windows::Devices::Bluetooth::GenericAttributeProfile::GattCharacteristic>,
    notify_token: Option<i64>,
    rx: Option<std::sync::mpsc::Receiver<Vec<u8>>>,
}

#[cfg(windows)]
#[allow(dead_code)]
impl BleGattTransport {
    pub fn new(device_name_filter: impl Into<String>) -> Self {
        Self {
            connected: false,
            device_name_filter: device_name_filter.into(),
            write_char: None,
            notify_char: None,
            notify_token: None,
            rx: None,
        }
    }

    pub fn disconnect(&mut self) {
        if let (Some(ch), Some(token)) = (self.notify_char.as_ref(), self.notify_token.take()) {
            let _ = ch.RemoveValueChanged(token);
        }
        self.write_char = None;
        self.notify_char = None;
        self.rx = None;
        self.connected = false;
    }

    pub fn connect(&mut self) -> Result<(), String> {
        use windows::Devices::Bluetooth::GenericAttributeProfile::{
            GattCharacteristic, GattCharacteristicProperties,
            GattClientCharacteristicConfigurationDescriptorValue, GattCommunicationStatus,
            GattValueChangedEventArgs,
        };
        use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothLEDevice};
        use windows::Devices::Enumeration::DeviceInformation;
        use windows::Foundation::TypedEventHandler;
        use windows::Storage::Streams::DataReader;

        self.disconnect();

        let selector = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)
            .map_err(|e| e.to_string())?;
        let devs = DeviceInformation::FindAllAsyncAqsFilter(&selector)
            .map_err(|e| e.to_string())?
            .get()
            .map_err(|e| e.to_string())?;

        let count = devs.Size().unwrap_or(0);
        for i in 0..count {
            let Ok(info) = devs.GetAt(i) else {
                continue;
            };
            let name = info.Name().map(|s| s.to_string_lossy()).unwrap_or_default();
            if !device_matches_filter(&name, &self.device_name_filter) {
                continue;
            }
            let id = info.Id().map_err(|e| e.to_string())?;
            let ble_dev = BluetoothLEDevice::FromIdAsync(&id)
                .map_err(|e| e.to_string())?
                .get()
                .map_err(|e| e.to_string())?;
            let gatt_res = ble_dev
                .GetGattServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
                .map_err(|e| e.to_string())?
                .get()
                .map_err(|e| e.to_string())?;
            if gatt_res.Status() != Ok(GattCommunicationStatus::Success) {
                continue;
            }
            let Ok(services) = gatt_res.Services() else {
                continue;
            };

            let mut best_write: Option<GattCharacteristic> = None;
            let mut best_notify: Option<(GattCharacteristic, bool)> = None;
            let svc_count = services.Size().unwrap_or(0);
            for s in 0..svc_count {
                let Ok(svc) = services.GetAt(s) else {
                    continue;
                };
                let svc_uuid = svc
                    .Uuid()
                    .map(|g| format!("{g:?}").to_ascii_uppercase())
                    .unwrap_or_default();
                let is_vendor_jieli = svc_uuid.contains("AE00") || svc_uuid.contains("A002");
                let Ok(ch_res) = svc.GetCharacteristicsAsync().and_then(|op| op.get()) else {
                    continue;
                };
                if ch_res.Status() != Ok(GattCommunicationStatus::Success) {
                    continue;
                }
                let Ok(chars) = ch_res.Characteristics() else {
                    continue;
                };
                let ch_count = chars.Size().unwrap_or(0);
                for c in 0..ch_count {
                    let Ok(ch) = chars.GetAt(c) else {
                        continue;
                    };
                    let props = ch
                        .CharacteristicProperties()
                        .unwrap_or(GattCharacteristicProperties(0));
                    let can_write = (props & GattCharacteristicProperties::Write).0 != 0
                        || (props & GattCharacteristicProperties::WriteWithoutResponse).0 != 0;
                    let can_notify = (props & GattCharacteristicProperties::Notify).0 != 0;
                    let can_indicate = (props & GattCharacteristicProperties::Indicate).0 != 0;
                    if can_write && (is_vendor_jieli || best_write.is_none()) {
                        best_write = Some(ch.clone());
                    }
                    if (can_notify || can_indicate) && (is_vendor_jieli || best_notify.is_none()) {
                        best_notify = Some((ch, can_indicate && !can_notify));
                    }
                }
            }

            if let (Some(write_ch), Some((notify_ch, use_indicate))) = (best_write, best_notify) {
                let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
                let handler =
                    TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(
                        move |_, args| {
                            if let Some(ev) = args.as_ref()
                                && let Ok(buf) = ev.CharacteristicValue()
                                && let Ok(len) = buf.Length()
                                && len > 0
                                && let Ok(reader) = DataReader::FromBuffer(&buf)
                            {
                                let mut bytes = vec![0u8; len as usize];
                                if reader.ReadBytes(&mut bytes).is_ok() {
                                    let _ = tx.send(bytes);
                                }
                            }
                            Ok(())
                        },
                    );
                let token = notify_ch
                    .ValueChanged(&handler)
                    .map_err(|e| e.to_string())?;
                let cccd = if use_indicate {
                    GattClientCharacteristicConfigurationDescriptorValue::Indicate
                } else {
                    GattClientCharacteristicConfigurationDescriptorValue::Notify
                };
                let cccd_status = notify_ch
                    .WriteClientCharacteristicConfigurationDescriptorAsync(cccd)
                    .map_err(|e| e.to_string())?
                    .get()
                    .map_err(|e| e.to_string())?;
                if cccd_status != GattCommunicationStatus::Success {
                    let _ = notify_ch.RemoveValueChanged(token);
                    continue;
                }

                self.write_char = Some(write_ch);
                self.notify_char = Some(notify_ch);
                self.notify_token = Some(token);
                self.rx = Some(rx);
                self.connected = true;
                return Ok(());
            }
        }

        Err(format!(
            "No compatible BLE GATT write/notify characteristics found matching '{}'",
            self.device_name_filter
        ))
    }
}

#[cfg(windows)]
impl Drop for BleGattTransport {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[cfg(windows)]
impl BtTransport for BleGattTransport {
    fn is_connected(&self) -> bool {
        self.connected
    }

    fn send_and_await_ack(
        &mut self,
        frame: &[u8],
        timeout_ms: u64,
        retries: u8,
    ) -> Result<Vec<u8>, String> {
        use windows::Devices::Bluetooth::GenericAttributeProfile::GattCommunicationStatus;
        use windows::Storage::Streams::DataWriter;

        let mut last_err = "BLE GATT transport is not connected".to_string();
        for attempt in 0..=retries {
            if !self.connected
                && let Err(e) = self.connect()
            {
                last_err = e;
                if attempt < retries {
                    std::thread::sleep(Duration::from_millis(backoff_delay_ms(attempt)));
                }
                continue;
            }
            let Some(write_ch) = self.write_char.as_ref() else {
                last_err = "BLE GATT write characteristic missing".to_string();
                self.disconnect();
                continue;
            };
            let Some(rx) = self.rx.as_ref() else {
                last_err = "BLE GATT notify receiver missing".to_string();
                self.disconnect();
                continue;
            };

            while rx.try_recv().is_ok() {}

            let writer = DataWriter::new().map_err(|e| e.to_string())?;
            writer.WriteBytes(frame).map_err(|e| e.to_string())?;
            let buffer = writer.DetachBuffer().map_err(|e| e.to_string())?;
            let write_res = write_ch
                .WriteValueWithResultAsync(&buffer)
                .map_err(|e| e.to_string())?
                .get()
                .map_err(|e| e.to_string())?;
            if write_res.Status() != Ok(GattCommunicationStatus::Success) {
                last_err = format!("BLE GATT write failed: {:?}", write_res.Status());
                self.disconnect();
                if attempt < retries {
                    std::thread::sleep(Duration::from_millis(backoff_delay_ms(attempt)));
                }
                continue;
            }

            match rx.recv_timeout(Duration::from_millis(timeout_ms.max(50))) {
                Ok(ack) if !ack.is_empty() => return Ok(ack),
                Ok(_) => last_err = "BLE GATT returned empty ACK packet".to_string(),
                Err(e) => {
                    last_err = format!("BLE GATT ACK timed out: {e}");
                    self.disconnect();
                }
            }
            if attempt < retries {
                std::thread::sleep(Duration::from_millis(backoff_delay_ms(attempt)));
            }
        }
        Err(last_err)
    }
}

/// Co-transport selecting Classic SPP (RFCOMM) primary with BLE GATT fallback
/// and clean USB-C suspend when wired audio powers off Bluetooth.
#[cfg(windows)]
#[allow(dead_code)]
pub struct DualBtTransport {
    rfcomm: RfcommTransport,
    ble: BleGattTransport,
    paused_for_usbc: bool,
    active_backend: &'static str,
}

#[cfg(windows)]
#[allow(dead_code)]
impl DualBtTransport {
    pub fn new(device_name_filter: impl Into<String>) -> Self {
        let filter = device_name_filter.into();
        Self {
            rfcomm: RfcommTransport::new(filter.clone()),
            ble: BleGattTransport::new(filter),
            paused_for_usbc: false,
            active_backend: "none",
        }
    }

    pub fn pause_for_usbc(&mut self) {
        self.paused_for_usbc = true;
        self.rfcomm.disconnect();
        self.ble.disconnect();
        self.active_backend = "usb-c-paused";
    }

    pub fn resume_from_usbc(&mut self) {
        if self.paused_for_usbc {
            self.paused_for_usbc = false;
            self.active_backend = "none";
        }
    }

    pub fn connect(&mut self) -> Result<(), String> {
        if self.paused_for_usbc {
            return Err("Bluetooth transport paused while USB-C wired audio is active".to_string());
        }
        match self.rfcomm.connect() {
            Ok(()) => {
                self.active_backend = "rfcomm";
                Ok(())
            }
            Err(rf_err) => match self.ble.connect() {
                Ok(()) => {
                    self.active_backend = "ble-gatt";
                    Ok(())
                }
                Err(ble_err) => Err(format!(
                    "RFCOMM failed ({rf_err}); BLE GATT failed ({ble_err})"
                )),
            },
        }
    }
}

#[cfg(windows)]
impl BtTransport for DualBtTransport {
    fn is_connected(&self) -> bool {
        !self.paused_for_usbc && (self.rfcomm.is_connected() || self.ble.is_connected())
    }

    fn send_and_await_ack(
        &mut self,
        frame: &[u8],
        timeout_ms: u64,
        retries: u8,
    ) -> Result<Vec<u8>, String> {
        if self.paused_for_usbc {
            return Err("Bluetooth transport paused while USB-C wired audio is active".to_string());
        }
        if !self.is_connected() {
            self.connect()?;
        }
        if self.rfcomm.is_connected() {
            match self.rfcomm.send_and_await_ack(frame, timeout_ms, retries) {
                Ok(ack) => return Ok(ack),
                Err(rf_err) => {
                    if self.ble.connect().is_ok() {
                        self.active_backend = "ble-gatt";
                        return self.ble.send_and_await_ack(frame, timeout_ms, retries);
                    }
                    return Err(rf_err);
                }
            }
        }
        self.ble.send_and_await_ack(frame, timeout_ms, retries)
    }
}

pub struct BtSession<T: BtTransport> {
    pub transport: T,
    pub registry: OpcodeRegistry,
    pub state: HeadphoneState,
    pub protocol: String,
}

#[allow(dead_code)]
impl<T: BtTransport> BtSession<T> {
    pub fn new(transport: T, registry: OpcodeRegistry, protocol: impl Into<String>) -> Self {
        Self {
            transport,
            registry,
            state: HeadphoneState::default(),
            protocol: protocol.into(),
        }
    }

    pub fn query_status(&mut self) -> Result<(), String> {
        let opcode_name = if self.protocol == "rcsp" {
            "query_device_info"
        } else {
            "query_status"
        };
        let entry = self
            .registry
            .require_verified_write(&self.protocol, opcode_name)
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let frame = self.encode_frame(cmd, &[]);
        let ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.parse_ack_and_update_state(&ack)
    }

    pub fn set_ldac(&mut self, enabled: bool) -> Result<(), String> {
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "set_ldac_enabled")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let frame = self.encode_frame(cmd, &[u8::from(enabled)]);
        let ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.parse_ack_and_update_state(&ack)?;
        self.state.ldac_enabled = enabled;
        Ok(())
    }

    pub fn set_multipoint(&mut self, enabled: bool) -> Result<(), String> {
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "set_multipoint")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let frame = self.encode_frame(cmd, &[u8::from(enabled)]);
        let ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.parse_ack_and_update_state(&ack)?;
        self.state.multipoint_enabled = enabled;
        Ok(())
    }

    pub fn set_anc(&mut self, mode: AncMode) -> Result<(), String> {
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "set_anc_mode")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let payload = match mode {
            AncMode::Off => [0x00, 0x00],
            AncMode::Transparency => [0x01, 0x00],
            AncMode::Adaptive => [0x02, 0x00],
            AncMode::Manual(lvl) => {
                if !(1..=5).contains(&lvl) {
                    return Err(format!("invalid ANC level {lvl}; expected 1..=5"));
                }
                [0x03, lvl]
            }
        };
        let frame = self.encode_frame(cmd, &payload);
        let ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.parse_ack_and_update_state(&ack)?;
        self.state.anc_mode = mode;
        Ok(())
    }

    pub fn set_game_mode(&mut self, enabled: bool) -> Result<(), String> {
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "set_game_mode")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let frame = self.encode_frame(cmd, &[u8::from(enabled)]);
        let ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.parse_ack_and_update_state(&ack)?;
        self.state.game_mode_enabled = enabled;
        Ok(())
    }

    pub fn set_spatial_audio(&mut self, enabled: bool) -> Result<(), String> {
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "set_spatial_audio")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let frame = self.encode_frame(cmd, &[u8::from(enabled)]);
        let ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.parse_ack_and_update_state(&ack)?;
        self.state.spatial_audio_enabled = enabled;
        Ok(())
    }

    pub fn set_voice_prompt(&mut self, mode: VoicePromptMode) -> Result<(), String> {
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "set_voice_prompt")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let val = match mode {
            VoicePromptMode::English => 0x00,
            VoicePromptMode::Chinese => 0x01,
            VoicePromptMode::Beep => 0x02,
        };
        let frame = self.encode_frame(cmd, &[val]);
        let ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.parse_ack_and_update_state(&ack)?;
        self.state.voice_prompt = mode;
        Ok(())
    }

    pub fn set_onboard_eq(&mut self, bands_db: [i8; 8]) -> Result<(), String> {
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "set_onboard_eq")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let payload: [u8; 8] = bands_db.map(|b| b as u8);
        let frame = self.encode_frame(cmd, &payload);
        let ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.parse_ack_and_update_state(&ack)?;
        self.state.onboard_eq.bands_db = bands_db;
        Ok(())
    }

    pub fn set_button_remap(&mut self, left_action: u8, right_action: u8) -> Result<(), String> {
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "set_button_remap")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let frame = self.encode_frame(cmd, &[left_action, right_action]);
        let ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.parse_ack_and_update_state(&ack)?;
        Ok(())
    }

    pub fn parse_ack_and_update_state(&mut self, ack: &[u8]) -> Result<(), String> {
        if ack.is_empty() {
            return Err("Headphone returned empty ACK packet".to_string());
        }
        if ack == [0x00] {
            return Ok(());
        }
        if let Ok(frame) = Ug1Frame::decode(ack) {
            if frame.cmd == 0x01 && !frame.payload.is_empty() && frame.payload[0] <= 100 {
                self.state.battery_percent = Some(frame.payload[0]);
            }
            return Ok(());
        }
        if let Ok(frame) = RcspFrame::decode(ack) {
            if frame.opcode == 0x03 && !frame.payload.is_empty() && frame.payload[0] <= 100 {
                self.state.battery_percent = Some(frame.payload[0]);
            }
            return Ok(());
        }
        Err("Malformed non-UG1/non-RCSP ACK response from headphone".to_string())
    }

    fn encode_frame(&self, cmd: u8, payload: &[u8]) -> Vec<u8> {
        if self.protocol == "rcsp" {
            RcspFrame {
                flags: 0xC0,
                opcode: cmd,
                payload: payload.to_vec(),
            }
            .encode()
        } else {
            Ug1Frame {
                cmd,
                payload: payload.to_vec(),
            }
            .encode()
        }
    }
}

fn parse_hex_u8(s: &str) -> Result<u8, String> {
    let trimmed = s.trim_start_matches("0x").trim_start_matches("0X");
    u8::from_str_radix(trimmed, 16).map_err(|e| format!("invalid hex opcode '{s}': {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ScriptedTransport {
        next_ack: Result<Vec<u8>, String>,
    }

    impl BtTransport for ScriptedTransport {
        fn is_connected(&self) -> bool {
            true
        }

        fn send_and_await_ack(
            &mut self,
            _frame: &[u8],
            _timeout_ms: u64,
            _retries: u8,
        ) -> Result<Vec<u8>, String> {
            self.next_ack.clone()
        }
    }

    #[test]
    fn backoff_is_exponential_and_capped() {
        assert_eq!(backoff_delay_ms(0), 500);
        assert_eq!(backoff_delay_ms(1), 1000);
        assert_eq!(backoff_delay_ms(2), 2000);
        assert_eq!(backoff_delay_ms(3), 4000);
        assert_eq!(backoff_delay_ms(10), 4000);
    }

    #[test]
    fn parses_ug1_and_rcsp_acks_and_rejects_malformed() {
        let json = include_str!("../../../config/hp208_opcodes.json")
            .replace("\"verified\": false", "\"verified\": true");
        let reg = OpcodeRegistry::from_json_str(&json).expect("valid json");

        let ug1_ack = Ug1Frame {
            cmd: 0x01,
            payload: vec![85],
        }
        .encode();
        let mut session = BtSession::new(
            ScriptedTransport {
                next_ack: Ok(ug1_ack),
            },
            reg.clone(),
            "ug1",
        );
        session.query_status().expect("ug1 status ack");
        assert_eq!(session.state.battery_percent, Some(85));

        let rcsp_ack = RcspFrame {
            flags: 0x40,
            opcode: 0x03,
            payload: vec![72],
        }
        .encode();
        let mut rcsp_session = BtSession::new(
            ScriptedTransport {
                next_ack: Ok(rcsp_ack),
            },
            reg.clone(),
            "rcsp",
        );
        rcsp_session.query_status().expect("rcsp status ack");
        assert_eq!(rcsp_session.state.battery_percent, Some(72));

        let mut bad_session = BtSession::new(
            ScriptedTransport {
                next_ack: Ok(vec![0xDE, 0xAD]),
            },
            reg,
            "ug1",
        );
        assert!(bad_session.set_ldac(true).is_err());
        assert!(!bad_session.state.ldac_enabled);
    }
}
