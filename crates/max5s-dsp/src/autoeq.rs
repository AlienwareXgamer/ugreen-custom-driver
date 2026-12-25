use crate::peq::MAX_BANDS;
use crate::svf::{BandParams, FilterKind};

#[derive(Debug, Clone, PartialEq)]
pub struct AutoEqPreset {
    pub preamp_db: f64,
    pub bands: [BandParams; MAX_BANDS],
    pub active_count: usize,
}

pub fn parse_autoeq_txt(input: &str) -> AutoEqPreset {
    let mut preamp_db = 0.0_f64;
    let mut bands = [BandParams::default(); MAX_BANDS];
    let mut idx = 0usize;

    for line in input.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Preamp:") {
            let val = rest.trim().trim_end_matches("dB").trim();
            if let Ok(db) = val.parse::<f64>() {
                preamp_db = db;
            }
            continue;
        }
        if trimmed.starts_with("Filter") && idx < MAX_BANDS {
            let tokens: Vec<&str> = trimmed.split_whitespace().collect();
            // Expected: Filter N: ON PK Fc 100 Hz Gain -2.5 dB Q 1.41
            if tokens.len() >= 12 && tokens[2].eq_ignore_ascii_case("ON") {
                let kind = match tokens[3].to_ascii_uppercase().as_str() {
                    "PK" => FilterKind::Peak,
                    "LSC" => FilterKind::LowShelf,
                    "HSC" => FilterKind::HighShelf,
                    _ => continue,
                };
                let freq = tokens[5].parse::<f64>().unwrap_or(1000.0);
                let gain = tokens[8].parse::<f64>().unwrap_or(0.0);
                let q = tokens[11].parse::<f64>().unwrap_or(0.707);
                bands[idx] = BandParams {
                    enabled: true,
                    kind,
                    freq_hz: freq,
                    gain_db: gain,
                    q,
                };
                idx += 1;
            }
        }
    }

    AutoEqPreset {
        preamp_db,
        bands,
        active_count: idx,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_autoeq_txt() {
        let txt = "\
Preamp: -4.2 dB
Filter 1: ON LSC Fc 105 Hz Gain 3.5 dB Q 0.70
Filter 2: ON PK Fc 1000 Hz Gain -2.0 dB Q 1.41
";
        let preset = parse_autoeq_txt(txt);
        assert!((preset.preamp_db + 4.2).abs() < 1e-6);
        assert_eq!(preset.active_count, 2);
        assert_eq!(preset.bands[0].kind, FilterKind::LowShelf);
        assert_eq!(preset.bands[1].kind, FilterKind::Peak);
    }

    proptest::proptest! {
        #[test]
        fn fuzz_autoeq_parser_never_panics(s in ".*") {
            let preset = parse_autoeq_txt(&s);
            proptest::prop_assert!(preset.active_count <= MAX_BANDS);
        }
    }
}
