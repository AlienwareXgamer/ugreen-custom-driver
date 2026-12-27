use crate::bt_transport::{BtSession, BtTransport};
use max5s_proto::state::TransportLink;

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoLdacConfig {
    pub prefer_ldac_990: bool,
    pub host_apo_active: bool,
}

impl Default for AutoLdacConfig {
    fn default() -> Self {
        Self {
            prefer_ldac_990: true,
            host_apo_active: true,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoLdacOutcome {
    pub ldac_flipped_on: bool,
    pub a2dp_reconnected: bool,
    pub eq_flattened: bool,
    pub skipped_non_classic: bool,
}

#[allow(dead_code)]
pub trait A2dpReconnectHook {
    fn reconnect_a2dp(&mut self) -> Result<(), String>;
}

#[allow(dead_code)]
pub struct NoopA2dpReconnector;

impl A2dpReconnectHook for NoopA2dpReconnector {
    fn reconnect_a2dp(&mut self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
#[allow(dead_code)]
pub struct Win32A2dpReconnector {
    pub device_filter: String,
}

#[cfg(windows)]
impl A2dpReconnectHook for Win32A2dpReconnector {
    fn reconnect_a2dp(&mut self) -> Result<(), String> {
        use std::time::Duration;
        use windows::Win32::Devices::Bluetooth::{
            BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_SERVICE_DISABLE,
            BLUETOOTH_SERVICE_ENABLE, BluetoothFindDeviceClose, BluetoothFindFirstDevice,
            BluetoothFindNextDevice, BluetoothSetServiceState,
        };

        const AUDIO_SINK_UUID: windows::core::GUID =
            windows::core::GUID::from_u128(0x0000110B_0000_1000_8000_00805F9B34FB);

        let filter_u = self.device_filter.to_ascii_uppercase();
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

        let mut reconnected = false;
        // SAFETY: Standard Win32 Bluetooth device search + A2DP Sink profile reset (`disable -> settle -> enable`).
        unsafe {
            if let Ok(hfind) = BluetoothFindFirstDevice(&params, &mut dev_info) {
                loop {
                    let name = String::from_utf16_lossy(&dev_info.szName)
                        .trim_end_matches('\0')
                        .to_ascii_uppercase();
                    if name.contains(&filter_u) || name.contains("UGREEN") || name.contains("MAX5S")
                    {
                        let e1 = BluetoothSetServiceState(
                            None,
                            &dev_info,
                            &AUDIO_SINK_UUID,
                            BLUETOOTH_SERVICE_DISABLE,
                        );
                        std::thread::sleep(Duration::from_millis(400));
                        let e2 = BluetoothSetServiceState(
                            None,
                            &dev_info,
                            &AUDIO_SINK_UUID,
                            BLUETOOTH_SERVICE_ENABLE,
                        );
                        if e1 != 0 || e2 != 0 {
                            let _ = BluetoothFindDeviceClose(hfind);
                            return Err(format!(
                                "A2DP Sink reconnect failed (disable={e1}, enable={e2})"
                            ));
                        }
                        reconnected = true;
                        break;
                    }
                    if BluetoothFindNextDevice(hfind, &mut dev_info).is_err() {
                        break;
                    }
                }
                let _ = BluetoothFindDeviceClose(hfind);
            }
        }
        if reconnected {
            Ok(())
        } else {
            Err(format!(
                "No paired A2DP Sink device matched '{}'",
                self.device_filter
            ))
        }
    }
}

#[allow(dead_code)]
pub struct AutoLdacStateMachine {
    pub config: AutoLdacConfig,
}

#[allow(dead_code)]
impl AutoLdacStateMachine {
    pub fn new(config: AutoLdacConfig) -> Self {
        Self { config }
    }

    /// Backwards-compatible wrapper running Auto-LDAC without forcing A2DP reconnect.
    pub fn on_link_state<T: BtTransport>(
        &self,
        link: TransportLink,
        session: &mut BtSession<T>,
    ) -> Result<(), String> {
        let mut noop = NoopA2dpReconnector;
        let _ = self.on_link_state_with_reconnect(link, session, &mut noop)?;
        Ok(())
    }

    /// Enforces LDAC ON by default on Classic Bluetooth arrival, disables Multipoint if
    /// `prefer_ldac_990` is set, reconnects A2DP cleanly when LDAC flips OFF -> ON,
    /// and flattens onboard EQ to 0 dB when host APO is active.
    /// Pauses cleanly when `TransportLink::UsbC` or `BluetoothLeAudio` is active.
    pub fn on_link_state_with_reconnect<T: BtTransport, R: A2dpReconnectHook>(
        &self,
        link: TransportLink,
        session: &mut BtSession<T>,
        reconnector: &mut R,
    ) -> Result<AutoLdacOutcome, String> {
        let mut outcome = AutoLdacOutcome::default();
        match link {
            TransportLink::UsbC | TransportLink::BluetoothLeAudio | TransportLink::Disconnected => {
                outcome.skipped_non_classic = true;
                Ok(outcome)
            }
            TransportLink::Bluetooth => {
                session.query_status()?;
                if self.config.prefer_ldac_990 && session.state.multipoint_enabled {
                    session.set_multipoint(false)?;
                }
                if !session.state.ldac_enabled {
                    session.set_ldac(true)?;
                    outcome.ldac_flipped_on = true;
                    reconnector.reconnect_a2dp()?;
                    outcome.a2dp_reconnected = true;
                }
                if self.config.host_apo_active && session.state.onboard_eq.bands_db != [0; 8] {
                    session.set_onboard_eq([0; 8])?;
                    outcome.eq_flattened = true;
                }
                Ok(outcome)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use max5s_proto::opcodes::OpcodeRegistry;

    struct MockTransport {
        pub sent: Vec<Vec<u8>>,
    }

    impl BtTransport for MockTransport {
        fn is_connected(&self) -> bool {
            true
        }
        fn send_and_await_ack(
            &mut self,
            frame: &[u8],
            _timeout_ms: u64,
            _retries: u8,
        ) -> Result<Vec<u8>, String> {
            self.sent.push(frame.to_vec());
            Ok(vec![0x00])
        }
    }

    struct SpyReconnector {
        pub count: usize,
    }

    impl A2dpReconnectHook for SpyReconnector {
        fn reconnect_a2dp(&mut self) -> Result<(), String> {
            self.count += 1;
            Ok(())
        }
    }

    #[test]
    fn auto_ldac_enforces_sequence_when_verified() {
        let json = include_str!("../../../config/hp208_opcodes.json")
            .replace("\"verified\": false", "\"verified\": true");
        let reg = OpcodeRegistry::from_json_str(&json).expect("valid json");
        let mut session = BtSession::new(MockTransport { sent: vec![] }, reg, "ug1");
        session.state.multipoint_enabled = true;
        session.state.ldac_enabled = false;
        session.state.onboard_eq.bands_db = [-6; 8];

        let sm = AutoLdacStateMachine::new(AutoLdacConfig::default());
        let mut spy = SpyReconnector { count: 0 };
        let outcome = sm
            .on_link_state_with_reconnect(TransportLink::Bluetooth, &mut session, &mut spy)
            .expect("auto ldac sequence");

        assert!(!session.state.multipoint_enabled);
        assert!(session.state.ldac_enabled);
        assert_eq!(session.state.onboard_eq.bands_db, [0; 8]);
        assert_eq!(session.transport.sent.len(), 4); // query + multipoint + ldac + flat eq
        assert!(outcome.ldac_flipped_on);
        assert!(outcome.a2dp_reconnected);
        assert!(outcome.eq_flattened);
        assert_eq!(spy.count, 1);

        // Second pass with LDAC already ON must NOT churn A2DP connection again
        let outcome2 = sm
            .on_link_state_with_reconnect(TransportLink::Bluetooth, &mut session, &mut spy)
            .expect("steady state");
        assert!(!outcome2.ldac_flipped_on);
        assert!(!outcome2.a2dp_reconnected);
        assert_eq!(spy.count, 1);
    }

    #[test]
    fn auto_ldac_pauses_on_usbc() {
        let json = include_str!("../../../config/hp208_opcodes.json")
            .replace("\"verified\": false", "\"verified\": true");
        let reg = OpcodeRegistry::from_json_str(&json).expect("valid json");
        let mut session = BtSession::new(MockTransport { sent: vec![] }, reg, "ug1");

        let sm = AutoLdacStateMachine::new(AutoLdacConfig::default());
        let mut spy = SpyReconnector { count: 0 };
        let out_usb = sm
            .on_link_state_with_reconnect(TransportLink::UsbC, &mut session, &mut spy)
            .expect("usbc pause");
        let out_le = sm
            .on_link_state_with_reconnect(TransportLink::BluetoothLeAudio, &mut session, &mut spy)
            .expect("le audio pause");
        assert!(out_usb.skipped_non_classic);
        assert!(out_le.skipped_non_classic);
        assert!(session.transport.sent.is_empty());
        assert_eq!(spy.count, 0);
    }
}
