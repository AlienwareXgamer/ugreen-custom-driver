use crate::svf::{BandParams, CytomicSvf};

pub const MAX_BANDS: usize = 16;
pub const SOFT_CLIP_THRESHOLD: f64 = 0.944;
pub const SOFT_CLIP_CEILING: f64 = 0.982;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessMetrics {
    pub peak_l: f32,
    pub peak_r: f32,
    pub clipper_hits: u64,
}

pub struct PeqEngine {
    bands: [CytomicSvf; MAX_BANDS],
    params: [BandParams; MAX_BANDS],
    sample_rate: f64,
    preamp_linear: f64,
    acoustic_drive_linear: f64,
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
            acoustic_drive_linear: 1.0,
        }
    }

    pub fn set_acoustic_drive_db(&mut self, db: f64) {
        let clamped = if db.is_finite() {
            db.clamp(0.0, 6.0)
        } else {
            0.0
        };
        self.acoustic_drive_linear = 10.0_f64.powf(clamped / 20.0);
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

    /// Zero-allocation stereo processing with Auto-Preamp, Acoustic Overdrive,
    /// piecewise tanh soft-clipper, and NaN/Inf hearing-safety tripwire.
    pub fn process_stereo_f32(&mut self, left: &mut [f32], right: &mut [f32]) -> (f32, f32) {
        let m = self.process_stereo_f32_with_metrics(left, right);
        (m.peak_l, m.peak_r)
    }

    pub fn process_stereo_f32_with_metrics(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
    ) -> ProcessMetrics {
        let len = left.len().min(right.len());
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;
        let mut clipper_hits = 0_u64;
        let total_gain = self.preamp_linear * self.acoustic_drive_linear;

        for i in 0..len {
            let mut l = (left[i] as f64) * total_gain;
            let mut r = (right[i] as f64) * total_gain;

            for svf in &mut self.bands {
                (l, r) = svf.process_sample(l, r);
            }

            if l.abs() > SOFT_CLIP_THRESHOLD {
                clipper_hits += 1;
            }
            if r.abs() > SOFT_CLIP_THRESHOLD {
                clipper_hits += 1;
            }

            l = soft_clip(l).clamp(-0.99, 0.99);
            r = soft_clip(r).clamp(-0.99, 0.99);

            if !l.is_finite() || !r.is_finite() {
                for j in 0..len {
                    left[j] = 0.0;
                    right[j] = 0.0;
                }
                self.reset();
                return ProcessMetrics {
                    peak_l: 0.0,
                    peak_r: 0.0,
                    clipper_hits,
                };
            }

            let fl = l as f32;
            let fr = r as f32;
            left[i] = fl;
            right[i] = fr;
            peak_l = peak_l.max(fl.abs());
            peak_r = peak_r.max(fr.abs());
        }

        ProcessMetrics {
            peak_l,
            peak_r,
            clipper_hits,
        }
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

    #[test]
    fn acoustic_overdrive_clamps_and_counts_clips() {
        let mut peq = PeqEngine::new(48000.0);
        peq.set_acoustic_drive_db(12.0); // Clamped to +6.0 dB (~2x)
        let mut l = [0.6_f32; 4];
        let mut r = [0.6_f32; 4];
        let m = peq.process_stereo_f32_with_metrics(&mut l, &mut r);
        assert!(m.clipper_hits > 0);
        assert!(m.peak_l <= 0.99);
        assert!(m.peak_r <= 0.99);
    }
}
