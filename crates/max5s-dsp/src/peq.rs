use crate::svf::{BandParams, CytomicSvf};

pub const MAX_BANDS: usize = 16;
pub const SOFT_CLIP_THRESHOLD: f64 = 0.944;
pub const SOFT_CLIP_CEILING: f64 = 0.982;

pub struct PeqEngine {
    bands: [CytomicSvf; MAX_BANDS],
    params: [BandParams; MAX_BANDS],
    sample_rate: f64,
    preamp_linear: f64,
}

impl Default for PeqEngine {
    fn default() -> Self {
        Self::new(48000.0)
    }
}

impl PeqEngine {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            bands: [CytomicSvf::new(); MAX_BANDS],
            params: [BandParams::default(); MAX_BANDS],
            sample_rate,
            preamp_linear: 1.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        for (svf, p) in self.bands.iter_mut().zip(self.params.iter()) {
            svf.set_params(*p, sample_rate);
        }
    }

    pub fn set_bands(&mut self, params: &[BandParams; MAX_BANDS], manual_preamp_db: Option<f64>) {
        self.params = *params;
        let mut max_boost_db = 0.0_f64;
        for (svf, p) in self.bands.iter_mut().zip(self.params.iter()) {
            svf.set_params(*p, self.sample_rate);
            if p.enabled && p.gain_db > max_boost_db {
                max_boost_db = p.gain_db;
            }
        }
        let preamp_db = manual_preamp_db.unwrap_or(-max_boost_db);
        self.preamp_linear = 10.0_f64.powf(preamp_db / 20.0);
    }

    pub fn reset(&mut self) {
        for svf in &mut self.bands {
            svf.reset();
        }
    }

    /// Zero-allocation stereo processing with Auto-Preamp, piecewise tanh soft-clipper,
    /// and NaN/Inf hearing-safety tripwire. Returns (peak_l, peak_r).
    pub fn process_stereo_f32(&mut self, left: &mut [f32], right: &mut [f32]) -> (f32, f32) {
        let len = left.len().min(right.len());
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;

        for i in 0..len {
            let mut l = (left[i] as f64) * self.preamp_linear;
            let mut r = (right[i] as f64) * self.preamp_linear;

            for svf in &mut self.bands {
                (l, r) = svf.process_sample(l, r);
            }

            l = soft_clip(l);
            r = soft_clip(r);

            if !l.is_finite() || !r.is_finite() {
                // Hearing-safety tripwire: zero output and reset all filter state.
                for j in 0..len {
                    left[j] = 0.0;
                    right[j] = 0.0;
                }
                self.reset();
                return (0.0, 0.0);
            }

            let fl = l as f32;
            let fr = r as f32;
            left[i] = fl;
            right[i] = fr;
            peak_l = peak_l.max(fl.abs());
            peak_r = peak_r.max(fr.abs());
        }

        (peak_l, peak_r)
    }
}

#[inline]
pub fn soft_clip(x: f64) -> f64 {
    let abs = x.abs();
    if abs <= SOFT_CLIP_THRESHOLD {
        x
    } else {
        let span = SOFT_CLIP_CEILING - SOFT_CLIP_THRESHOLD;
        let excess = (abs - SOFT_CLIP_THRESHOLD) / span;
        x.signum() * (SOFT_CLIP_THRESHOLD + span * excess.tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_clip_never_exceeds_ceiling() {
        assert!((soft_clip(0.5) - 0.5).abs() < 1e-12);
        assert!(soft_clip(10.0) <= SOFT_CLIP_CEILING);
        assert!(soft_clip(-10.0) >= -SOFT_CLIP_CEILING);
    }

    #[test]
    fn nan_tripwire_zeros_buffer() {
        let mut peq = PeqEngine::new(48000.0);
        let mut l = [f32::NAN, 0.5];
        let mut r = [0.2, 0.5];
        let (pl, pr) = peq.process_stereo_f32(&mut l, &mut r);
        assert_eq!(pl, 0.0);
        assert_eq!(pr, 0.0);
        assert_eq!(l, [0.0, 0.0]);
        assert_eq!(r, [0.0, 0.0]);
    }
}
