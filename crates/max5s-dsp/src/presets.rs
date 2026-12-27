use crate::autoeq::{AutoEqPreset, parse_autoeq_txt};
use crate::peq::MAX_BANDS;
use crate::svf::BandParams;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareSlot {
    ProfileA,
    ProfileB,
    Bypass,
}

pub struct PresetLibrary {
    pub presets: BTreeMap<String, AutoEqPreset>,
    pub slot_a: Option<String>,
    pub slot_b: Option<String>,
    pub active_slot: CompareSlot,
}

impl Default for PresetLibrary {
    fn default() -> Self {
        Self::new()
    }
}

impl PresetLibrary {
    pub fn new() -> Self {
        Self {
            presets: BTreeMap::new(),
            slot_a: None,
            slot_b: None,
            active_slot: CompareSlot::ProfileA,
        }
    }

    pub fn import_txt(&mut self, name: impl Into<String>, txt: &str) -> usize {
        let preset = parse_autoeq_txt(txt);
        let count = preset.active_count;
        self.presets.insert(name.into(), preset);
        count
    }

    pub fn active_bands(&self) -> ([BandParams; MAX_BANDS], f64) {
        let key = match self.active_slot {
            CompareSlot::ProfileA => self.slot_a.as_deref(),
            CompareSlot::ProfileB => self.slot_b.as_deref(),
            CompareSlot::Bypass => None,
        };
        if let Some(k) = key
            && let Some(p) = self.presets.get(k)
        {
            return (p.bands, p.preamp_db);
        }
        ([BandParams::default(); MAX_BANDS], 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_library_ab_and_bypass() {
        let mut lib = PresetLibrary::new();
        lib.import_txt(
            "Harman",
            "Preamp: -3.0 dB\nFilter 1: ON PK Fc 1000 Hz Gain 3.0 dB Q 1.41",
        );
        lib.import_txt("Flat", "Preamp: 0.0 dB");
        lib.slot_a = Some("Harman".to_string());
        lib.slot_b = Some("Flat".to_string());

        lib.active_slot = CompareSlot::ProfileA;
        let (bands_a, preamp_a) = lib.active_bands();
        assert!((preamp_a + 3.0).abs() < 1e-6);
        assert!(bands_a[0].enabled);

        lib.active_slot = CompareSlot::Bypass;
        let (bands_bp, preamp_bp) = lib.active_bands();
        assert_eq!(preamp_bp, 0.0);
        assert!(!bands_bp[0].enabled);
    }
}
