use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterKind {
    Bypass,
    Peak,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BandParams {
    pub enabled: bool,
    pub kind: FilterKind,
    pub freq_hz: f64,
    pub gain_db: f64,
    pub q: f64,
}

impl Default for BandParams {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: FilterKind::Peak,
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 0.707,
        }
    }
}

/// Zero-allocation f64 Cytomic TPT State Variable Filter (stereo).
#[derive(Debug, Clone, Copy)]
pub struct CytomicSvf {
    a1: f64,
    a2: f64,
    a3: f64,
    m0: f64,
    m1: f64,
    m2: f64,
    ic1_l: f64,
    ic2_l: f64,
    ic1_r: f64,
    ic2_r: f64,
}

impl Default for CytomicSvf {
    fn default() -> Self {
        Self::new()
    }
}

impl CytomicSvf {
    pub const fn new() -> Self {
        Self {
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            m0: 1.0,
            m1: 0.0,
            m2: 0.0,
            ic1_l: 0.0,
            ic2_l: 0.0,
            ic1_r: 0.0,
            ic2_r: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.ic1_l = 0.0;
        self.ic2_l = 0.0;
        self.ic1_r = 0.0;
        self.ic2_r = 0.0;
    }

    pub fn set_params(&mut self, params: BandParams, sample_rate: f64) {
        if !params.enabled || matches!(params.kind, FilterKind::Bypass) || sample_rate <= 0.0 {
            self.m0 = 1.0;
            self.m1 = 0.0;
            self.m2 = 0.0;
            return;
        }

        let fc = params.freq_hz.clamp(10.0, sample_rate * 0.48);
        let q = params.q.clamp(0.1, 20.0);
        let a = 10.0_f64.powf(params.gain_db / 40.0);

        match params.kind {
            FilterKind::Bypass => {
                self.m0 = 1.0;
                self.m1 = 0.0;
                self.m2 = 0.0;
            }
            FilterKind::Peak => {
                let g = (PI * fc / sample_rate).tan();
                let k = 1.0 / (q * a);
                self.a1 = 1.0 / (1.0 + g * (g + k));
                self.a2 = g * self.a1;
                self.a3 = g * self.a2;
                self.m0 = 1.0;
                self.m1 = k * (a * a - 1.0);
                self.m2 = 0.0;
            }
            FilterKind::LowShelf => {
                let g = (PI * fc / sample_rate).tan() / a.sqrt();
                let k = 1.0 / q;
                self.a1 = 1.0 / (1.0 + g * (g + k));
                self.a2 = g * self.a1;
                self.a3 = g * self.a2;
                self.m0 = 1.0;
                self.m1 = k * (a - 1.0);
                self.m2 = a * a - 1.0;
            }
            FilterKind::HighShelf => {
                let g = (PI * fc / sample_rate).tan() * a.sqrt();
                let k = 1.0 / q;
                self.a1 = 1.0 / (1.0 + g * (g + k));
                self.a2 = g * self.a1;
                self.a3 = g * self.a2;
                self.m0 = a * a;
                self.m1 = k * (1.0 - a) * a;
                self.m2 = 1.0 - a * a;
            }
            FilterKind::LowPass => {
                let g = (PI * fc / sample_rate).tan();
                let k = 1.0 / q;
                self.a1 = 1.0 / (1.0 + g * (g + k));
                self.a2 = g * self.a1;
                self.a3 = g * self.a2;
                self.m0 = 0.0;
                self.m1 = 0.0;
                self.m2 = 1.0;
            }
            FilterKind::HighPass => {
                let g = (PI * fc / sample_rate).tan();
                let k = 1.0 / q;
                self.a1 = 1.0 / (1.0 + g * (g + k));
                self.a2 = g * self.a1;
                self.a3 = g * self.a2;
                self.m0 = 1.0;
                self.m1 = -k;
                self.m2 = -1.0;
            }
        }
    }

    #[inline]
    pub fn process_sample(&mut self, left: f64, right: f64) -> (f64, f64) {
        let v3_l = left - self.ic2_l;
        let v1_l = self.a1 * self.ic1_l + self.a2 * v3_l;
        let v2_l = self.ic2_l + self.a2 * self.ic1_l + self.a3 * v3_l;
        self.ic1_l = 2.0 * v1_l - self.ic1_l;
        self.ic2_l = 2.0 * v2_l - self.ic2_l;
        let out_l = self.m0 * left + self.m1 * v1_l + self.m2 * v2_l;

        let v3_r = right - self.ic2_r;
        let v1_r = self.a1 * self.ic1_r + self.a2 * v3_r;
        let v2_r = self.ic2_r + self.a2 * self.ic1_r + self.a3 * v3_r;
        self.ic1_r = 2.0 * v1_r - self.ic1_r;
        self.ic2_r = 2.0 * v2_r - self.ic2_r;
        let out_r = self.m0 * right + self.m1 * v1_r + self.m2 * v2_r;

        (out_l, out_r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_is_unity() {
        let mut svf = CytomicSvf::new();
        svf.set_params(BandParams::default(), 48000.0);
        let (l, r) = svf.process_sample(0.5, -0.25);
        assert!((l - 0.5).abs() < 1e-12);
        assert!((r + 0.25).abs() < 1e-12);
    }
}
