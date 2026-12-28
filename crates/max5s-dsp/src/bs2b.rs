use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Verified Bauer Stereophonic-to-Binaural (BS2B) headphone crossfeed presets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bs2bPreset {
    #[default]
    Off,
    /// 700 Hz cutoff · 4.5 dB feed (30 deg / 3 m virtual speaker stage)
    Default700Hz45dB,
    /// 700 Hz cutoff · 6.0 dB feed (Chu Moy natural crossfeed)
    ChuMoy700Hz60dB,
    /// 650 Hz cutoff · 9.5 dB feed (Jan Meier subtle crossfeed)
    JanMeier650Hz95dB,
}

impl Bs2bPreset {
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Default700Hz45dB => 1,
            Self::ChuMoy700Hz60dB => 2,
            Self::JanMeier650Hz95dB => 3,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Default700Hz45dB,
            2 => Self::ChuMoy700Hz60dB,
            3 => Self::JanMeier650Hz95dB,
            _ => Self::Off,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Default700Hz45dB => "Default (700 Hz · 4.5 dB)",
            Self::ChuMoy700Hz60dB => "Chu Moy (700 Hz · 6.0 dB)",
            Self::JanMeier650Hz95dB => "Jan Meier (650 Hz · 9.5 dB)",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Default700Hz45dB => "Default",
            Self::ChuMoy700Hz60dB => "Chu Moy",
            Self::JanMeier650Hz95dB => "Jan Meier",
        }
    }

    fn params(self) -> Option<(f64, f64)> {
        match self {
            Self::Off => None,
            Self::Default700Hz45dB => Some((700.0, 4.5)),
            Self::ChuMoy700Hz60dB => Some((700.0, 6.0)),
            Self::JanMeier650Hz95dB => Some((650.0, 9.5)),
        }
    }
}

/// Zero-allocation `f64` first-order BS2B crossfeed with click-free `20 ms` mix ramp.
#[derive(Debug, Clone, Copy)]
pub struct Bs2bCrossfeed {
    preset: Bs2bPreset,
    sample_rate: f64,
    a0_hi: f64,
    a1_hi: f64,
    b1_hi: f64,
    a0_lo: f64,
    b1_lo: f64,
    hi_in_l: f64,
    hi_in_r: f64,
    hi_out_l: f64,
    hi_out_r: f64,
    lo_out_l: f64,
    lo_out_r: f64,
    wet_current: f64,
    wet_target: f64,
    ramp_alpha: f64,
}

impl Default for Bs2bCrossfeed {
    fn default() -> Self {
        Self::new(48_000.0)
    }
}

impl Bs2bCrossfeed {
    pub fn new(sample_rate: f64) -> Self {
        let mut s = Self {
            preset: Bs2bPreset::Off,
            sample_rate: sample_rate.max(8_000.0),
            a0_hi: 1.0,
            a1_hi: 0.0,
            b1_hi: 0.0,
            a0_lo: 0.0,
            b1_lo: 0.0,
            hi_in_l: 0.0,
            hi_in_r: 0.0,
            hi_out_l: 0.0,
            hi_out_r: 0.0,
            lo_out_l: 0.0,
            lo_out_r: 0.0,
            wet_current: 0.0,
            wet_target: 0.0,
            ramp_alpha: 0.001,
        };
        s.recompute();
        s
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate.max(8_000.0);
        self.recompute();
    }

    pub fn set_preset(&mut self, preset: Bs2bPreset) {
        if self.preset == preset {
            return;
        }
        self.preset = preset;
        self.recompute();
    }

    pub fn reset(&mut self) {
        self.hi_in_l = 0.0;
        self.hi_in_r = 0.0;
        self.hi_out_l = 0.0;
        self.hi_out_r = 0.0;
        self.lo_out_l = 0.0;
        self.lo_out_r = 0.0;
    }

    fn recompute(&mut self) {
        let fs = self.sample_rate;
        self.ramp_alpha = 1.0 - (-1.0 / (0.020 * fs)).exp();

        let Some((fcut, feed_db)) = self.preset.params() else {
            self.wet_target = 0.0;
            return;
        };
        self.wet_target = 1.0;

        let g_lo = 10.0_f64.powf(-feed_db / 20.0);
        let g_hi = 1.0 - g_lo;
        let fc_lo = fcut.clamp(300.0, 2000.0);
        let fc_hi = (fc_lo * (1.0 + g_lo)).min(fs * 0.45);

        let x_lo = (-2.0 * PI * fc_lo / fs).exp();
        self.b1_lo = x_lo;
        self.a0_lo = g_lo * (1.0 - x_lo);

        let x_hi = (-2.0 * PI * fc_hi / fs).exp();
        let norm = 1.0 / (1.0 + g_lo);
        self.b1_hi = x_hi;
        self.a0_hi = (1.0 - g_hi * (1.0 - x_hi)) * norm;
        self.a1_hi = -x_hi * norm;
    }

    #[inline]
    pub fn process_sample(&mut self, l: f64, r: f64) -> (f64, f64) {
        self.wet_current += (self.wet_target - self.wet_current) * self.ramp_alpha;
        if self.wet_current <= 1e-6 && self.wet_target == 0.0 {
            self.wet_current = 0.0;
            return (l, r);
        }

        let hi_l = self.a0_hi * l + self.a1_hi * self.hi_in_l + self.b1_hi * self.hi_out_l;
        let hi_r = self.a0_hi * r + self.a1_hi * self.hi_in_r + self.b1_hi * self.hi_out_r;
        self.hi_in_l = l;
        self.hi_in_r = r;
        self.hi_out_l = hi_l;
        self.hi_out_r = hi_r;

        let lo_l = self.a0_lo * l + self.b1_lo * self.lo_out_l;
        let lo_r = self.a0_lo * r + self.b1_lo * self.lo_out_r;
        self.lo_out_l = lo_l;
        self.lo_out_r = lo_r;

        let wet_l = hi_l + lo_r;
        let wet_r = hi_r + lo_l;
        let w = self.wet_current;
        (l * (1.0 - w) + wet_l * w, r * (1.0 - w) + wet_r * w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bs2b_off_is_identity_and_presets_crossfeed_low_freq() {
        let mut off = Bs2bCrossfeed::new(48_000.0);
        let (ol, or) = off.process_sample(0.75, 0.0);
        assert!((ol - 0.75).abs() < 1e-12);
        assert!(or.abs() < 1e-12);

        let mut cf = Bs2bCrossfeed::new(48_000.0);
        cf.set_preset(Bs2bPreset::Default700Hz45dB);
        let mut right_energy = 0.0_f64;
        for i in 0..2048 {
            let s = (2.0 * PI * 120.0 * (i as f64) / 48_000.0).sin() * 0.5;
            let (l, r) = cf.process_sample(s, 0.0);
            assert!(l.is_finite() && r.is_finite());
            if i > 1024 {
                right_energy += r * r;
            }
        }
        assert!(
            right_energy > 1.0,
            "expected low-frequency crossfeed into right channel"
        );
    }
}
