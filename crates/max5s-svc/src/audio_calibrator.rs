use max5s_dsp::peq::{PeqEngine, SOFT_CLIP_CEILING};
use std::f64::consts::PI;

#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationPoint {
    pub freq_hz: f64,
    pub target_db: f64,
    pub measured_db: f64,
    pub error_db: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationReport {
    pub points: Vec<CalibrationPoint>,
    pub max_abs_error_db: f64,
    pub passed: bool,
    pub limiter_pumping_detected: bool,
    pub nan_faults: u64,
}

pub fn run_digital_loopback_sweep(engine: &mut PeqEngine, sample_rate: f64) -> CalibrationReport {
    let freqs = [
        63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
    ];
    let n = 4096usize;
    let amp = 0.25_f32;
    let mut points = Vec::with_capacity(freqs.len());
    let mut max_abs_error_db = 0.0_f64;
    let mut limiter_pumping_detected = false;
    let mut nan_faults = 0_u64;

    for &f in &freqs {
        engine.reset();
        let mut left: Vec<f32> = (0..n)
            .map(|i| amp * ((2.0 * PI * f * (i as f64) / sample_rate).sin() as f32))
            .collect();
        let mut right = left.clone();

        let half = n / 2;
        let in_sum_sq: f64 = left[half..].iter().map(|&s| (s as f64) * (s as f64)).sum();
        let in_rms = (in_sum_sq / (half as f64)).sqrt().max(1e-12);

        let m = engine.process_stereo_f32_with_metrics(&mut left, &mut right);
        if (m.peak_l as f64) > SOFT_CLIP_CEILING || (m.peak_r as f64) > SOFT_CLIP_CEILING {
            limiter_pumping_detected = true;
        }
        if !m.peak_l.is_finite() || !m.peak_r.is_finite() {
            nan_faults += 1;
        }

        // Measure RMS over the steady-state second half of the buffer
        let sum_sq: f64 = left[half..].iter().map(|&s| (s as f64) * (s as f64)).sum();
        let out_rms = (sum_sq / (half as f64)).sqrt().max(1e-12);
        let measured_db = 20.0 * (out_rms / in_rms).log10();
        let target_db = 0.0_f64;
        let error_db = measured_db - target_db;
        max_abs_error_db = max_abs_error_db.max(error_db.abs());

        points.push(CalibrationPoint {
            freq_hz: f,
            target_db,
            measured_db,
            error_db,
        });
    }

    CalibrationReport {
        points,
        max_abs_error_db,
        passed: max_abs_error_db <= 0.05 && !limiter_pumping_detected && nan_faults == 0,
        limiter_pumping_detected,
        nan_faults,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digital_loopback_sweep_passes_within_0_05_db() {
        let mut engine = PeqEngine::new(48000.0);
        let report = run_digital_loopback_sweep(&mut engine, 48000.0);
        assert!(
            report.passed,
            "max_abs_error_db={}",
            report.max_abs_error_db
        );
        assert!(report.max_abs_error_db <= 0.05);
        assert!(!report.limiter_pumping_detected);
        assert_eq!(report.nan_faults, 0);
    }
}
