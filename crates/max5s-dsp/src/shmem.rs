use crate::peq::MAX_BANDS;
use crate::svf::BandParams;
use std::sync::atomic::{AtomicU64, Ordering, fence};

pub const SHMEM_LAYOUT_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct ControlSnapshot {
    pub enabled: bool,
    pub preamp_db: f64,
    pub acoustic_drive_db: f64,
    pub bands: [BandParams; MAX_BANDS],
}

impl Default for ControlSnapshot {
    fn default() -> Self {
        Self {
            enabled: true,
            preamp_db: 0.0,
            acoustic_drive_db: 0.0,
            bands: [BandParams::default(); MAX_BANDS],
        }
    }
}

/// 4 KB page-budgeted Seqlock ControlBlock (Service = RW, APO/LOCAL SERVICE + LPAC = RO).
#[repr(C, align(64))]
pub struct ControlBlock {
    pub seq: AtomicU64,
    pub version: u32,
    pub enabled: bool,
    pub preamp_db: f64,
    pub acoustic_drive_db: f64,
    pub bands: [BandParams; MAX_BANDS],
}

impl Default for ControlBlock {
    fn default() -> Self {
        Self {
            seq: AtomicU64::new(0),
            version: SHMEM_LAYOUT_VERSION,
            enabled: true,
            preamp_db: 0.0,
            acoustic_drive_db: 0.0,
            bands: [BandParams::default(); MAX_BANDS],
        }
    }
}

impl ControlBlock {
    /// Service-side single-writer Seqlock publication (bumps odd, writes payload, bumps even).
    pub fn write_snapshot(&mut self, snap: &ControlSnapshot) {
        let s = self.seq.load(Ordering::Relaxed);
        let odd = s.wrapping_add(1) | 1;
        self.seq.store(odd, Ordering::Release);
        fence(Ordering::SeqCst);

        self.version = SHMEM_LAYOUT_VERSION;
        self.enabled = snap.enabled;
        self.preamp_db = snap.preamp_db;
        self.acoustic_drive_db = snap.acoustic_drive_db;
        self.bands = snap.bands;

        fence(Ordering::SeqCst);
        self.seq.store(odd.wrapping_add(1), Ordering::Release);
    }

    /// Wait-free bounded Seqlock reader safe inside `APOProcess()` (zero blocking, zero allocation).
    pub fn try_read_snapshot(&self, last_seq: u64) -> Option<(u64, ControlSnapshot)> {
        for _ in 0..4 {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 == last_seq || (s1 & 1) == 1 {
                continue;
            }
            fence(Ordering::Acquire);
            // SAFETY: Plain read within `self`'s initialized shared struct; torn reads rejected when `s1 != s2`.
            let (version, enabled, preamp_db, acoustic_drive_db, bands) = unsafe {
                (
                    std::ptr::read_volatile(&self.version),
                    std::ptr::read_volatile(&self.enabled),
                    std::ptr::read_volatile(&self.preamp_db),
                    std::ptr::read_volatile(&self.acoustic_drive_db),
                    std::ptr::read_volatile(&self.bands),
                )
            };
            fence(Ordering::Acquire);
            let s2 = self.seq.load(Ordering::Acquire);
            if s1 == s2 && version == SHMEM_LAYOUT_VERSION {
                return Some((
                    s2,
                    ControlSnapshot {
                        enabled,
                        preamp_db,
                        acoustic_drive_db,
                        bands,
                    },
                ));
            }
        }
        None
    }
}

/// 4 KB page-budgeted TelemetryBlock (Service = RO, APO/LOCAL SERVICE + LPAC = RW).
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
    use crate::svf::FilterKind;

    #[test]
    fn telemetry_increments_heartbeat() {
        let t = TelemetryBlock::default();
        t.record_frame(0.5, 0.25);
        assert_eq!(t.heartbeat.load(Ordering::Acquire), 1);
    }

    #[test]
    fn seqlock_control_block_roundtrips_and_fits_in_4kb() {
        assert!(std::mem::size_of::<ControlBlock>() <= 4096);
        assert!(std::mem::size_of::<TelemetryBlock>() <= 4096);

        let mut blk = ControlBlock::default();
        let mut snap = ControlSnapshot {
            enabled: true,
            preamp_db: -3.5,
            acoustic_drive_db: 2.5,
            ..Default::default()
        };
        snap.bands[0] = BandParams {
            enabled: true,
            kind: FilterKind::LowShelf,
            freq_hz: 105.0,
            gain_db: 3.5,
            q: 0.71,
        };
        blk.write_snapshot(&snap);

        let (seq, read_back) = blk.try_read_snapshot(0).expect("new seq readable");
        assert_eq!(seq, 2);
        assert_eq!(read_back, snap);
        assert!(blk.try_read_snapshot(seq).is_none());
    }
}
