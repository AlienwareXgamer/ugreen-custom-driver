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
pub struct AutoLdacStateMachine {
    pub config: AutoLdacConfig,
}

#[allow(dead_code)]
impl AutoLdacStateMachine {
    pub fn new(config: AutoLdacConfig) -> Self {
        Self { config }
    }

    /// Enforces LDAC ON by default on Bluetooth arrival, disables Multipoint if
    /// `prefer_ldac_990` is set, and flattens onboard EQ to 0 dB when host APO is active.
    /// Pauses cleanly when `TransportLink::UsbC` is active (since USB-C powers off BT).
    pub fn on_link_state<T: BtTransport>(
        &self,
        link: TransportLink,
        session: &mut BtSession<T>,
    ) -> Result<(), String> {
        match link {
            TransportLink::UsbC | TransportLink::BluetoothLeAudio | TransportLink::Disconnected => {
                Ok(())
            }
            TransportLink::Bluetooth => {
                session.query_status()?;
                if self.config.prefer_ldac_990 && session.state.multipoint_enabled {
                    session.set_multipoint(false)?;
                }
                if !session.state.ldac_enabled {
                    session.set_ldac(true)?;
                }
                if self.config.host_apo_active && session.state.onboard_eq.bands_db != [0; 8] {
                    session.set_onboard_eq([0; 8])?;
                }
                Ok(())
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
        sm.on_link_state(TransportLink::Bluetooth, &mut session)
            .expect("auto ldac sequence");

        assert!(!session.state.multipoint_enabled);
        assert!(session.state.ldac_enabled);
        assert_eq!(session.state.onboard_eq.bands_db, [0; 8]);
        assert_eq!(session.transport.sent.len(), 4); // query + multipoint + ldac + flat eq
    }

    #[test]
    fn auto_ldac_pauses_on_usbc() {
        let json = include_str!("../../../config/hp208_opcodes.json")
            .replace("\"verified\": false", "\"verified\": true");
        let reg = OpcodeRegistry::from_json_str(&json).expect("valid json");
        let mut session = BtSession::new(MockTransport { sent: vec![] }, reg, "ug1");

        let sm = AutoLdacStateMachine::new(AutoLdacConfig::default());
        sm.on_link_state(TransportLink::UsbC, &mut session)
            .expect("usbc pause");
        assert!(session.transport.sent.is_empty());
    }
}
