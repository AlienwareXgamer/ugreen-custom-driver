use max5s_proto::opcodes::OpcodeRegistry;
use max5s_proto::rcsp::RcspFrame;
use max5s_proto::state::{AncMode, HeadphoneState, VoicePromptMode};
use max5s_proto::ug1::Ug1Frame;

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

/// Classic Bluetooth SPP (RFCOMM) transport over Windows 11 WinRT StreamSocket.
#[cfg(windows)]
pub struct RfcommTransport {
    connected: bool,
    device_name_filter: String,
}

#[cfg(windows)]
impl RfcommTransport {
    pub fn new(device_name_filter: impl Into<String>) -> Self {
        Self {
            connected: false,
            device_name_filter: device_name_filter.into(),
        }
    }

    pub fn connect(&mut self) -> Result<(), String> {
        use windows::Devices::Bluetooth::BluetoothDevice;
        use windows::Devices::Enumeration::DeviceInformation;

        let selector =
            BluetoothDevice::GetDeviceSelectorFromPairingState(true).map_err(|e| e.to_string())?;
        let devs = DeviceInformation::FindAllAsyncAqsFilter(&selector)
            .map_err(|e| e.to_string())?
            .get()
            .map_err(|e| e.to_string())?;

        let count = devs.Size().unwrap_or(0);
        for i in 0..count {
            if let Ok(info) = devs.GetAt(i) {
                let name = info.Name().map(|s| s.to_string_lossy()).unwrap_or_default();
                if name
                    .to_ascii_uppercase()
                    .contains(&self.device_name_filter.to_ascii_uppercase())
                {
                    let id = info.Id().map_err(|e| e.to_string())?;
                    let bt_dev = BluetoothDevice::FromIdAsync(&id)
                        .map_err(|e| e.to_string())?
                        .get()
                        .map_err(|e| e.to_string())?;
                    let rfcomm = bt_dev
                        .GetRfcommServicesAsync()
                        .map_err(|e| e.to_string())?
                        .get()
                        .map_err(|e| e.to_string())?;
                    if rfcomm
                        .Services()
                        .map(|s| s.Size().unwrap_or(0))
                        .unwrap_or(0)
                        > 0
                    {
                        self.connected = true;
                        return Ok(());
                    }
                }
            }
        }
        Err(format!(
            "No paired RFCOMM service found matching '{}'",
            self.device_name_filter
        ))
    }
}

#[cfg(windows)]
impl BtTransport for RfcommTransport {
    fn is_connected(&self) -> bool {
        self.connected
    }

    fn send_and_await_ack(
        &mut self,
        _frame: &[u8],
        _timeout_ms: u64,
        _retries: u8,
    ) -> Result<Vec<u8>, String> {
        if !self.connected {
            return Err("RFCOMM transport is not connected".to_string());
        }
        Err(
            "RFCOMM StreamSocket I/O requires verified HP208 RFCOMM channel from bt-scan"
                .to_string(),
        )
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
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "query_status")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let frame = self.encode_frame(cmd, &[]);
        let _ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        Ok(())
    }

    pub fn set_ldac(&mut self, enabled: bool) -> Result<(), String> {
        let entry = self
            .registry
            .require_verified_write(&self.protocol, "set_ldac_enabled")
            .map_err(|e| e.to_string())?;
        let cmd = parse_hex_u8(&entry.cmd)?;
        let frame = self.encode_frame(cmd, &[u8::from(enabled)]);
        let _ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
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
        let _ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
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
        let _ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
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
        let _ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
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
        let _ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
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
        let _ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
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
        let _ack = self.transport.send_and_await_ack(&frame, 1000, 2)?;
        self.state.onboard_eq.bands_db = bands_db;
        Ok(())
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
