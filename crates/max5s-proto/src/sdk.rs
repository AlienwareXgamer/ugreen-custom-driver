use crate::ProtoError;
use crate::rcsp::RcspFrame;
use crate::ug1::Ug1Frame;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DEVICE_PROFILE_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedSdkFrame {
    pub protocol: &'static str,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

pub trait ProtocolFramer {
    fn protocol_id(&self) -> &'static str;
    fn encode(&self, opcode: u8, payload: &[u8]) -> Vec<u8>;
    fn decode(&self, bytes: &[u8]) -> Result<DecodedSdkFrame, ProtoError>;
}

pub struct Ug1Framer;

impl ProtocolFramer for Ug1Framer {
    fn protocol_id(&self) -> &'static str {
        "ug1"
    }

    fn encode(&self, opcode: u8, payload: &[u8]) -> Vec<u8> {
        Ug1Frame {
            cmd: opcode,
            payload: payload.to_vec(),
        }
        .encode()
    }

    fn decode(&self, bytes: &[u8]) -> Result<DecodedSdkFrame, ProtoError> {
        let f = Ug1Frame::decode(bytes)?;
        Ok(DecodedSdkFrame {
            protocol: "ug1",
            opcode: f.cmd,
            payload: f.payload,
        })
    }
}

pub struct RcspFramer;

impl ProtocolFramer for RcspFramer {
    fn protocol_id(&self) -> &'static str {
        "rcsp"
    }

    fn encode(&self, opcode: u8, payload: &[u8]) -> Vec<u8> {
        RcspFrame {
            flags: 0xC0,
            opcode,
            payload: payload.to_vec(),
        }
        .encode()
    }

    fn decode(&self, bytes: &[u8]) -> Result<DecodedSdkFrame, ProtoError> {
        let f = RcspFrame::decode(bytes)?;
        Ok(DecodedSdkFrame {
            protocol: "rcsp",
            opcode: f.opcode,
            payload: f.payload,
        })
    }
}

pub const USB_HID_REPORT_ID: u8 = 0x01;

/// Generic USB Audio HID feature report framing:
/// `[0x01 report_id | cmd | len | payload... | xor_checksum]`
pub struct UsbHidFeatureFramer;

impl ProtocolFramer for UsbHidFeatureFramer {
    fn protocol_id(&self) -> &'static str {
        "usb_hid_feature"
    }

    fn encode(&self, opcode: u8, payload: &[u8]) -> Vec<u8> {
        let len = payload.len().min(u8::MAX as usize) as u8;
        let mut out = Vec::with_capacity(4 + len as usize);
        out.push(USB_HID_REPORT_ID);
        out.push(opcode);
        out.push(len);
        out.extend_from_slice(&payload[..len as usize]);
        let xor = out[1..].iter().fold(0u8, |acc, &b| acc ^ b);
        out.push(xor);
        out
    }

    fn decode(&self, bytes: &[u8]) -> Result<DecodedSdkFrame, ProtoError> {
        if bytes.len() < 4 {
            return Err(ProtoError::FrameTooShort {
                expected: 4,
                actual: bytes.len(),
            });
        }
        if bytes[0] != USB_HID_REPORT_ID {
            return Err(ProtoError::InvalidFraming);
        }
        let cmd = bytes[1];
        let declared = bytes[2] as usize;
        let expected_total = 3 + declared + 1;
        if bytes.len() < expected_total {
            return Err(ProtoError::LengthMismatch {
                declared,
                available: bytes.len().saturating_sub(4),
            });
        }
        let expected_xor = bytes[1..3 + declared].iter().fold(0u8, |acc, &b| acc ^ b);
        let actual_xor = bytes[expected_total - 1];
        if expected_xor != actual_xor {
            return Err(ProtoError::ChecksumMismatch {
                expected: expected_xor,
                actual: actual_xor,
            });
        }
        Ok(DecodedSdkFrame {
            protocol: "usb_hid_feature",
            opcode: cmd,
            payload: bytes[3..3 + declared].to_vec(),
        })
    }
}

pub fn build_framer(protocol: &str) -> Option<Box<dyn ProtocolFramer>> {
    match protocol {
        "ug1" => Some(Box::new(Ug1Framer)),
        "rcsp" => Some(Box::new(RcspFramer)),
        "usb_hid_feature" => Some(Box::new(UsbHidFeatureFramer)),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceOpcodeV2 {
    pub cmd: String,
    pub verified: bool,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceFeaturesV2 {
    pub anc_levels: u8,
    pub adaptive_anc: bool,
    pub transparency: bool,
    pub onboard_eq_bands: u8,
    pub ldac_toggle: bool,
    pub multipoint: bool,
    pub game_mode_ms: u16,
    pub spatial_audio: bool,
    pub voice_prompts: Vec<String>,
    pub button_remap: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceProfileV2 {
    pub schema_version: u32,
    pub vendor: String,
    pub model: String,
    pub model_id: String,
    pub chipset: String,
    pub transport_protocols: Vec<String>,
    pub features: DeviceFeaturesV2,
    pub opcodes: BTreeMap<String, DeviceOpcodeV2>,
    pub write_verified: bool,
}

impl DeviceProfileV2 {
    pub fn require_verified_write(&self, opcode_name: &str) -> Result<&DeviceOpcodeV2, ProtoError> {
        let entry = self
            .opcodes
            .get(opcode_name)
            .ok_or_else(|| ProtoError::UnknownOpcode(opcode_name.to_string()))?;
        if !entry.read_only && (!self.write_verified || !entry.verified) {
            return Err(ProtoError::UnverifiedOpcode(opcode_name.to_string()));
        }
        Ok(entry)
    }
}

pub fn validate_device_profile_v2(json: &str) -> Result<DeviceProfileV2, ProtoError> {
    let profile: DeviceProfileV2 =
        serde_json::from_str(json).map_err(|e| ProtoError::Json(e.to_string()))?;
    if profile.schema_version != DEVICE_PROFILE_SCHEMA_VERSION {
        return Err(ProtoError::InvalidSchema(format!(
            "unsupported schema_version {} (expected {})",
            profile.schema_version, DEVICE_PROFILE_SCHEMA_VERSION
        )));
    }
    if profile.vendor.trim().is_empty()
        || profile.model.trim().is_empty()
        || profile.model_id.trim().is_empty()
    {
        return Err(ProtoError::InvalidSchema(
            "vendor, model, and model_id must be non-empty".to_string(),
        ));
    }
    if profile.transport_protocols.is_empty() {
        return Err(ProtoError::InvalidSchema(
            "transport_protocols must specify at least one supported protocol".to_string(),
        ));
    }
    for proto in &profile.transport_protocols {
        if build_framer(proto).is_none() {
            return Err(ProtoError::InvalidSchema(format!(
                "unsupported protocol framer '{proto}'"
            )));
        }
    }
    if profile.features.anc_levels > 10 || profile.features.onboard_eq_bands > 32 {
        return Err(ProtoError::InvalidSchema(
            "anc_levels or onboard_eq_bands exceeds safe bounds".to_string(),
        ));
    }
    for (name, op) in &profile.opcodes {
        let hex = op.cmd.trim_start_matches("0x").trim_start_matches("0X");
        if !(1..=2).contains(&hex.len()) || u8::from_str_radix(hex, 16).is_err() {
            return Err(ProtoError::InvalidSchema(format!(
                "opcode '{name}' has invalid byte literal '{}'",
                op.cmd
            )));
        }
    }
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_hid_feature_framer_roundtrips_and_rejects_corruption() {
        let framer = UsbHidFeatureFramer;
        let encoded = framer.encode(0x42, &[0x10, 0x20, 0x30]);
        let decoded = framer.decode(&encoded).expect("valid HID frame");
        assert_eq!(decoded.protocol, "usb_hid_feature");
        assert_eq!(decoded.opcode, 0x42);
        assert_eq!(decoded.payload, vec![0x10, 0x20, 0x30]);

        let mut bad = encoded;
        let last = bad.len() - 1;
        bad[last] ^= 0x01;
        assert!(matches!(
            framer.decode(&bad),
            Err(ProtoError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn validates_shipped_v2_device_profiles_and_enforces_write_lock() {
        for raw in [
            include_str!("../../../config/devices/ugreen_max5s_hp208.json"),
            include_str!("../../../config/devices/ugreen_max5c_hp203.json"),
        ] {
            let prof = validate_device_profile_v2(raw).expect("shipped profile must validate");
            assert!(!prof.write_verified);
            assert!(matches!(
                prof.require_verified_write("set_ldac_enabled"),
                Err(ProtoError::UnverifiedOpcode(_))
            ));
        }
    }

    #[test]
    fn rejects_invalid_framer_or_bad_hex_opcode() {
        let bad_json = include_str!("../../../config/devices/ugreen_max5s_hp208.json")
            .replace("\"ug1\"", "\"unknown_proto\"");
        assert!(matches!(
            validate_device_profile_v2(&bad_json),
            Err(ProtoError::InvalidSchema(_))
        ));

        let bad_hex = include_str!("../../../config/devices/ugreen_max5s_hp208.json")
            .replace("\"0x03\"", "\"0xZZ\"");
        assert!(matches!(
            validate_device_profile_v2(&bad_hex),
            Err(ProtoError::InvalidSchema(_))
        ));
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(3500))]
        #[test]
        fn fuzz_sdk_framers_and_schema_validator(
            bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512),
            text in ".*"
        ) {
            let _ = Ug1Framer.decode(&bytes);
            let _ = RcspFramer.decode(&bytes);
            let _ = UsbHidFeatureFramer.decode(&bytes);
            let _ = validate_device_profile_v2(&text);
        }
    }
}
