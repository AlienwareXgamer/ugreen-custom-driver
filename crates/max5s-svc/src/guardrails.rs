#[allow(dead_code)]
pub struct AutoClipBackoff {
    streak_secs: u8,
    pub threshold_hits_per_sec: u64,
}

#[allow(dead_code)]
impl AutoClipBackoff {
    pub fn new(threshold_hits_per_sec: u64) -> Self {
        Self {
            streak_secs: 0,
            threshold_hits_per_sec,
        }
    }

    /// Evaluates 1 second of `clipper_hits` delta. If sustained clipping exceeds
    /// `threshold_hits_per_sec` for 3 consecutive seconds, steps `acoustic_drive_db`
    /// down by `-0.5 dB` (clamped >= 0.0 dB) and returns `Some(new_db)`.
    pub fn evaluate_second(&mut self, clips_delta: u64, current_drive_db: f32) -> Option<f32> {
        if clips_delta > self.threshold_hits_per_sec {
            self.streak_secs = self.streak_secs.saturating_add(1);
            if self.streak_secs >= 3 {
                self.streak_secs = 0;
                let next = (current_drive_db - 0.5).max(0.0);
                return Some(next);
            }
        } else {
            self.streak_secs = 0;
        }
        None
    }
}

#[allow(dead_code)]
pub fn is_24ghz_band(freq_mhz: u32) -> bool {
    (2400..=2500).contains(&freq_mhz)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_clip_backoff_steps_down_after_3s_and_clamps_zero() {
        let mut wd = AutoClipBackoff::new(10);
        assert_eq!(wd.evaluate_second(50, 3.0), None);
        assert_eq!(wd.evaluate_second(50, 3.0), None);
        assert_eq!(wd.evaluate_second(50, 3.0), Some(2.5));

        assert_eq!(wd.evaluate_second(50, 0.2), None);
        assert_eq!(wd.evaluate_second(50, 0.2), None);
        assert_eq!(wd.evaluate_second(50, 0.2), Some(0.0));
    }

    #[test]
    fn rf_band_classifier_detects_24ghz() {
        assert!(is_24ghz_band(2412));
        assert!(is_24ghz_band(2462));
        assert!(!is_24ghz_band(5180));
        assert!(!is_24ghz_band(5955));
    }
}
