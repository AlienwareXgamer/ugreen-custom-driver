use crate::{OverdriveProfile, clamp_acoustic_drive_db};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortableProfile {
    pub schema_version: u32,
    pub name: String,
    pub overdrive: OverdriveProfile,
    pub acoustic_drive_db: f32,
    pub monitor_brightness: u32,
    pub monitor_contrast: u32,
}

impl PortableProfile {
    pub fn from_json_sanitized(json: &str) -> Result<Self, String> {
        let mut parsed: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if parsed.schema_version != 1 {
            return Err(format!(
                "Unsupported profile schema_version {} (expected 1)",
                parsed.schema_version
            ));
        }
        parsed.acoustic_drive_db = clamp_acoustic_drive_db(parsed.acoustic_drive_db);
        parsed.monitor_brightness = parsed.monitor_brightness.min(100);
        parsed.monitor_contrast = parsed.monitor_contrast.min(100);
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_profile_validates_and_clamps() {
        let json = r#"{
            "schema_version": 1,
            "name": "Valorant",
            "overdrive": "LowLatencyGaming",
            "acoustic_drive_db": 18.0,
            "monitor_brightness": 150,
            "monitor_contrast": 60
        }"#;
        let p = PortableProfile::from_json_sanitized(json).expect("valid");
        assert_eq!(p.acoustic_drive_db, 6.0);
        assert_eq!(p.monitor_brightness, 100);
        assert_eq!(p.monitor_contrast, 60);

        let bad = json.replace("\"schema_version\": 1", "\"schema_version\": 99");
        assert!(PortableProfile::from_json_sanitized(&bad).is_err());
    }
}
