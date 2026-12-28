use crate::bs2b::{Bs2bCrossfeed, Bs2bPreset};
use crate::svf::{BandParams, CytomicSvf, FilterKind};

pub const MAX_BANDS: usize = 16;
pub const AUTO_PREAMP_POINTS: usize = 512;
pub const SOFT_CLIP_THRESHOLD: f64 = 0.944;
pub const SOFT_CLIP_CEILING: f64 = 0.982;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessMetrics {
    pub peak_l: f32,
    pub peak_r: f32,
    pub clipper_hits: u64,
}

/// 512-point log-spaced Auto-Preamp solver across `20 Hz .. min(20 kHz, 0.48 * fs)`.
/// Executes purely on stack filters with zero heap allocations.
pub fn compute_auto_preamp_db(params: &[BandParams; MAX_BANDS], sample_rate: f64) -> f64 {
    if sample_rate <= 100.0 {
        return 0.0;
    }
    let mut svfs = [CytomicSvf::new(); MAX_BANDS];
    let mut any_enabled = false;
    for (svf, p) in svfs.iter_mut().zip(params.iter()) {
        svf.set_params(*p, sample_rate);
        if p.enabled && !matches!(p.kind, FilterKind::Bypass) {
            any_enabled = true;
        }
    }
    if !any_enabled {
        return 0.0;
    }

    let f_min = 20.0_f64;
    let f_max = (sample_rate * 0.48).min(20_000.0).max(f_min + 1.0);
    let ratio = f_max / f_min;
    let mut max_boost_db = 0.0_f64;

    for i in 0..AUTO_PREAMP_POINTS {
        let t = (i as f64) / ((AUTO_PREAMP_POINTS - 1) as f64);
        let f = f_min * ratio.powf(t);
        let mut total_db = 0.0_f64;
        for (svf, p) in svfs.iter().zip(params.iter()) {
            if p.enabled && !matches!(p.kind, FilterKind::Bypass) {
                total_db += svf.magnitude_db(f, sample_rate);
            }
        }
        if total_db > max_boost_db {
            max_boost_db = total_db;
        }
    }

    if max_boost_db > 0.0 {
        -max_boost_db
    } else {
        0.0
    }
}

pub struct PeqEngine {
    bands: [CytomicSvf; MAX_BANDS],
    params: [BandParams; MAX_BANDS],
    loudness_low_shelf: CytomicSvf,
    loudness_high_shelf: CytomicSvf,
    loudness_enabled: bool,
    loudness_low_db: f64,
    loudness_high_db: f64,
    bs2b: Bs2bCrossfeed,
    overdrive_shelf: CytomicSvf,
    sample_rate: f64,
    preamp_linear: f64,
    acoustic_drive_db: f64,
    acoustic_drive_linear: f64,
    trim_l_target: f64,
    trim_r_target: f64,
    trim_l_current: f64,
    trim_r_current: f64,
    trim_alpha: f64,
}

impl Default for PeqEngine {
    fn default() -> Self {
        Self::new(48000.0)
    }
}

impl PeqEngine {
    pub fn new(sample_rate: f64) -> Self {
        let fs = sample_rate.max(8_000.0);
        Self {
            bands: [CytomicSvf::new(); MAX_BANDS],
            params: [BandParams::default(); MAX_BANDS],
            loudness_low_shelf: CytomicSvf::new(),
            loudness_high_shelf: CytomicSvf::new(),
            loudness_enabled: false,
            loudness_low_db: 0.0,
            loudness_high_db: 0.0,
            bs2b: Bs2bCrossfeed::new(fs),
            overdrive_shelf: CytomicSvf::new(),
            sample_rate: fs,
            preamp_linear: 1.0,
            acoustic_drive_db: 0.0,
            acoustic_drive_linear: 1.0,
            trim_l_target: 1.0,
            trim_r_target: 1.0,
            trim_l_current: 1.0,
            trim_r_current: 1.0,
            trim_alpha: 1.0 - (-1.0 / (0.015 * fs)).exp(),
        }
    }

    pub fn set_bs2b(&mut self, preset: Bs2bPreset) {
        self.bs2b.set_preset(preset);
    }

    pub fn set_dynamic_loudness(&mut self, enabled: bool, low_db: f64, high_db: f64) {
        self.loudness_enabled = enabled;
        self.loudness_low_db = if low_db.is_finite() {
            low_db.clamp(0.0, 9.0)
        } else {
            0.0
        };
        self.loudness_high_db = if high_db.is_finite() {
            high_db.clamp(0.0, 3.5)
        } else {
            0.0
        };
        self.update_loudness_shelves();
    }

    pub fn set_channel_trim_db(&mut self, trim_l_db: f64, trim_r_db: f64) {
        let cl = if trim_l_db.is_finite() {
            trim_l_db.clamp(-6.0, 6.0)
        } else {
            0.0
        };
        let cr = if trim_r_db.is_finite() {
            trim_r_db.clamp(-6.0, 6.0)
        } else {
            0.0
        };
        self.trim_l_target = 10.0_f64.powf(cl / 20.0);
        self.trim_r_target = 10.0_f64.powf(cr / 20.0);
    }

    fn update_loudness_shelves(&mut self) {
        if self.loudness_enabled && self.loudness_low_db > 0.01 {
            self.loudness_low_shelf.set_params(
                BandParams {
                    enabled: true,
                    kind: FilterKind::LowShelf,
                    freq_hz: 85.0,
                    gain_db: self.loudness_low_db,
                    q: 0.65,
                },
                self.sample_rate,
            );
        } else {
            self.loudness_low_shelf
                .set_params(BandParams::default(), self.sample_rate);
        }

        if self.loudness_enabled && self.loudness_high_db > 0.01 {
            self.loudness_high_shelf.set_params(
                BandParams {
                    enabled: true,
                    kind: FilterKind::HighShelf,
                    freq_hz: 10_000.0,
                    gain_db: self.loudness_high_db,
                    q: 0.70,
                },
                self.sample_rate,
            );
        } else {
            self.loudness_high_shelf
                .set_params(BandParams::default(), self.sample_rate);
        }
    }

    pub fn set_acoustic_drive_db(&mut self, db: f64) {
        let clamped = if db.is_finite() {
            db.clamp(0.0, 6.0)
        } else {
            0.0
        };
        self.acoustic_drive_db = clamped;
        self.acoustic_drive_linear = 10.0_f64.powf(clamped / 20.0);
        self.update_overdrive_shelf();
    }

    fn update_overdrive_shelf(&mut self) {
        if self.acoustic_drive_db > 0.0 {
            let shelf_gain = (self.acoustic_drive_db * 0.35).min(2.0);
            self.overdrive_shelf.set_params(
                BandParams {
                    enabled: true,
                    kind: FilterKind::LowShelf,
                    freq_hz: 90.0,
                    gain_db: shelf_gain,
                    q: 0.65,
                },
                self.sample_rate,
            );
        } else {
            self.overdrive_shelf.set_params(
                BandParams {
                    enabled: false,
                    ..BandParams::default()
                },
                self.sample_rate,
            );
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        let fs = sample_rate.max(8_000.0);
        self.sample_rate = fs;
        self.trim_alpha = 1.0 - (-1.0 / (0.015 * fs)).exp();
        for (svf, p) in self.bands.iter_mut().zip(self.params.iter()) {
            svf.set_params(*p, fs);
        }
        self.bs2b.set_sample_rate(fs);
        self.update_loudness_shelves();
        self.update_overdrive_shelf();
    }

    pub fn set_bands(&mut self, params: &[BandParams; MAX_BANDS], manual_preamp_db: Option<f64>) {
        self.params = *params;
        for (svf, p) in self.bands.iter_mut().zip(self.params.iter()) {
            svf.set_params(*p, self.sample_rate);
        }
        let auto_db = compute_auto_preamp_db(params, self.sample_rate);
        let loudness_headroom = if self.loudness_enabled {
            self.loudness_low_db.max(self.loudness_high_db)
        } else {
            0.0
        };
        let preamp_db = manual_preamp_db.unwrap_or(auto_db - loudness_headroom);
        self.preamp_linear = 10.0_f64.powf(preamp_db / 20.0);
    }

    pub fn reset(&mut self) {
        for svf in &mut self.bands {
            svf.reset();
        }
        self.loudness_low_shelf.reset();
        self.loudness_high_shelf.reset();
        self.bs2b.reset();
        self.overdrive_shelf.reset();
    }

    /// Zero-allocation stereo processing with Auto-Preamp, Acoustic Overdrive + dynamic shelf,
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
            let (mut l, mut r) = self.process_stereo_sample(
                (left[i] as f64) * total_gain,
                (right[i] as f64) * total_gain,
                &mut clipper_hits,
            );

            if !l.is_finite() || !r.is_finite() {
                left[..len].fill(0.0);
                right[..len].fill(0.0);
                self.reset();
                return ProcessMetrics {
                    peak_l: 0.0,
                    peak_r: 0.0,
                    clipper_hits,
                };
            }

            l = l.clamp(-0.99, 0.99);
            r = r.clamp(-0.99, 0.99);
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

    /// Zero-allocation interleaved float32 processing supporting 2..=8 channels (`WAVE_FORMAT_EXTENSIBLE`).
    pub fn process_interleaved_f32(
        &mut self,
        samples: &mut [f32],
        channels: usize,
    ) -> ProcessMetrics {
        if channels < 2 || samples.len() < channels {
            return ProcessMetrics {
                peak_l: 0.0,
                peak_r: 0.0,
                clipper_hits: 0,
            };
        }
        let frames = samples.len() / channels;
        let total_len = frames * channels;
        let mut peak_l = 0.0_f32;
        let mut peak_r = 0.0_f32;
        let mut clipper_hits = 0_u64;
        let total_gain = self.preamp_linear * self.acoustic_drive_linear;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let (l, r) = self.process_stereo_sample(
                (samples[base] as f64) * total_gain,
                (samples[base + 1] as f64) * total_gain,
                &mut clipper_hits,
            );
            if !l.is_finite() || !r.is_finite() {
                samples[..total_len].fill(0.0);
                self.reset();
                return ProcessMetrics {
                    peak_l: 0.0,
                    peak_r: 0.0,
                    clipper_hits,
                };
            }
            let fl = l.clamp(-0.99, 0.99) as f32;
            let fr = r.clamp(-0.99, 0.99) as f32;
            samples[base] = fl;
            samples[base + 1] = fr;
            peak_l = peak_l.max(fl.abs());
            peak_r = peak_r.max(fr.abs());

            for ch in 2..channels {
                let raw = (samples[base + ch] as f64) * total_gain;
                if raw.abs() > SOFT_CLIP_THRESHOLD {
                    clipper_hits += 1;
                }
                let shaped = soft_clip(raw);
                if !shaped.is_finite() {
                    samples[..total_len].fill(0.0);
                    self.reset();
                    return ProcessMetrics {
                        peak_l: 0.0,
                        peak_r: 0.0,
                        clipper_hits,
                    };
                }
                samples[base + ch] = shaped.clamp(-0.99, 0.99) as f32;
            }
        }

        ProcessMetrics {
            peak_l,
            peak_r,
            clipper_hits,
        }
    }

    #[inline]
    fn process_stereo_sample(
        &mut self,
        mut l: f64,
        mut r: f64,
        clipper_hits: &mut u64,
    ) -> (f64, f64) {
        for svf in &mut self.bands {
            (l, r) = svf.process_sample(l, r);
        }
        if self.loudness_enabled {
            (l, r) = self.loudness_low_shelf.process_sample(l, r);
            (l, r) = self.loudness_high_shelf.process_sample(l, r);
        }
        (l, r) = self.bs2b.process_sample(l, r);

        self.trim_l_current += (self.trim_l_target - self.trim_l_current) * self.trim_alpha;
        self.trim_r_current += (self.trim_r_target - self.trim_r_current) * self.trim_alpha;
        l *= self.trim_l_current;
        r *= self.trim_r_current;

        (l, r) = self.overdrive_shelf.process_sample(l, r);

        if l.abs() > SOFT_CLIP_THRESHOLD {
            *clipper_hits += 1;
        }
        if r.abs() > SOFT_CLIP_THRESHOLD {
            *clipper_hits += 1;
        }
        (soft_clip(l), soft_clip(r))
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

    #[test]
    fn auto_preamp_solver_captures_overlapping_boosts() {
        let mut bands = [BandParams::default(); MAX_BANDS];
        bands[0] = BandParams {
            enabled: true,
            kind: FilterKind::Peak,
            freq_hz: 1000.0,
            gain_db: 4.0,
            q: 1.41,
        };
        bands[1] = BandParams {
            enabled: true,
            kind: FilterKind::Peak,
            freq_hz: 1000.0,
            gain_db: 4.0,
            q: 1.41,
        };
        let preamp = compute_auto_preamp_db(&bands, 48000.0);
        assert!(
            (preamp + 8.0).abs() < 0.05,
            "overlapping +4 dB peaks must yield ~ -8.0 dB preamp, got {preamp}"
        );
    }

    #[test]
    fn interleaved_multichannel_handles_8ch_and_nan_tripwire() {
        let mut peq = PeqEngine::new(192_000.0);
        peq.set_acoustic_drive_db(6.0);
        let mut buf = vec![0.75_f32; 8 * 16];
        let m = peq.process_interleaved_f32(&mut buf, 8);
        assert!(m.peak_l <= 0.99 && m.peak_r <= 0.99);
        assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 0.99));

        buf[5 * 8 + 6] = f32::NAN;
        let m_nan = peq.process_interleaved_f32(&mut buf, 8);
        assert_eq!(m_nan.peak_l, 0.0);
        assert!(buf.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn loudness_bs2b_and_trim_stay_finite_and_bounded() {
        let mut peq = PeqEngine::new(48_000.0);
        peq.set_bs2b(Bs2bPreset::ChuMoy700Hz60dB);
        peq.set_dynamic_loudness(true, 6.0, 2.5);
        peq.set_channel_trim_db(2.0, -2.0);
        peq.set_bands(&[BandParams::default(); MAX_BANDS], None);

        let mut l = vec![0.6_f32; 512];
        let mut r = vec![0.3_f32; 512];
        let m = peq.process_stereo_f32_with_metrics(&mut l, &mut r);
        assert!(m.peak_l.is_finite() && m.peak_r.is_finite());
        assert!(m.peak_l <= 0.99 && m.peak_r <= 0.99);
    }
}
