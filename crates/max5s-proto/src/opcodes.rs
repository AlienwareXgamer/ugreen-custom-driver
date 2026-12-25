use crate::ProtoError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpcodeEntry {
    pub cmd: String,
    pub verified: bool,
    pub read_only: bool,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolSection {
    pub description: String,
    pub opcodes: BTreeMap<String, OpcodeEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpcodeRegistry {
    pub device: String,
    pub chipset: String,
    pub note: String,
    pub ug1: ProtocolSection,
    pub rcsp: ProtocolSection,
}

impl OpcodeRegistry {
    pub fn from_json_str(json: &str) -> Result<Self, ProtoError> {
        serde_json::from_str(json).map_err(|e| ProtoError::Json(e.to_string()))
    }

    pub fn require_verified_write(
        &self,
        protocol: &str,
        name: &str,
    ) -> Result<&OpcodeEntry, ProtoError> {
        let section = match protocol {
            "ug1" => &self.ug1,
            "rcsp" => &self.rcsp,
            _ => return Err(ProtoError::UnknownOpcode(format!("{protocol}:{name}"))),
        };
        let entry = section
            .opcodes
            .get(name)
            .ok_or_else(|| ProtoError::UnknownOpcode(format!("{protocol}:{name}")))?;

        if !entry.read_only && !entry.verified {
            return Err(ProtoError::UnverifiedOpcode(format!("{protocol}:{name}")));
        }
        Ok(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unverified_write_is_blocked() {
        let json = include_str!("../../../config/hp208_opcodes.json");
        let reg = OpcodeRegistry::from_json_str(json).expect("valid config json");
        let err = reg
            .require_verified_write("ug1", "set_ldac_enabled")
            .expect_err("unverified write must be rejected");
        assert_eq!(
            err,
            ProtoError::UnverifiedOpcode("ug1:set_ldac_enabled".to_string())
        );
    }
}
