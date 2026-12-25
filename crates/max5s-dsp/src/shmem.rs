use crate::peq::MAX_BANDS;
use crate::svf::BandParams;
use std::sync::atomic::{AtomicU64, Ordering};

/// 4 KB-aligned ControlBlock (Service = RW, APO/LOCAL SERVICE = RO).
#[repr(C, align(64))]
pub struct ControlBlock {
    pub seq: AtomicU64,
    pub enabled: bool,
    pub preamp_db: f64,
    pub bands: [BandParams; MAX_BANDS],
}

impl Default for ControlBlock {
    fn default() -> Self {
        Self {
            seq: AtomicU64::new(0),
            enabled: true,
            preamp_db: 0.0,
            bands: [BandParams::default(); MAX_BANDS],
        }
    }
}

/// 4 KB-aligned TelemetryBlock (Service = RO, APO/LOCAL SERVICE = RW).
#[repr(C, align(64))]
pub struct TelemetryBlock {
    pub heartbeat: AtomicU64,
    pub peak_l_bits: AtomicU64,
    pub peak_r_bits: AtomicU64,
    pub clipper_hits: AtomicU64,
}

impl Default for TelemetryBlock {
    fn default() -> Self {
        Self {
            heartbeat: AtomicU64::new(0),
            peak_l_bits: AtomicU64::new(0),
            peak_r_bits: AtomicU64::new(0),
            clipper_hits: AtomicU64::new(0),
        }
    }
}

impl TelemetryBlock {
    pub fn record_frame(&self, peak_l: f32, peak_r: f32) {
        self.record_frame_with_clips(peak_l, peak_r, 0);
    }

    pub fn record_frame_with_clips(&self, peak_l: f32, peak_r: f32, clips: u64) {
        self.peak_l_bits
            .store((peak_l as f64).to_bits(), Ordering::Relaxed);
        self.peak_r_bits
            .store((peak_r as f64).to_bits(), Ordering::Relaxed);
        if clips > 0 {
            self.clipper_hits.fetch_add(clips, Ordering::Relaxed);
        }
        self.heartbeat.fetch_add(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_increments_heartbeat() {
        let t = TelemetryBlock::default();
        t.record_frame(0.5, 0.25);
        assert_eq!(t.heartbeat.load(Ordering::Acquire), 1);
    }
}
