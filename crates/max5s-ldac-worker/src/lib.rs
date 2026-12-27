//! User-mode Apache-2.0 AOSP `libldac` encoder + ABR + RTP/L2CAP packetizer worker
//! for Track B (`drivers/max5s-ldac-a2dp`). Isolated from daily-driver builds.

use std::ffi::c_void;
use thiserror::Error;

pub const AVDTP_LDAC_MEDIA_TYPE: u8 = 0x00;
pub const AVDTP_LDAC_CODEC_TYPE: u8 = 0xFF;
pub const AVDTP_LDAC_VENDOR_ID_LE: [u8; 4] = [0x2D, 0x01, 0x00, 0x00]; // 0x0000012D Sony LE
pub const AVDTP_LDAC_CODEC_ID_LE: [u8; 2] = [0xAA, 0x00]; // 0x00AA LDAC LE
pub const L2CAP_MTU_3DH5: usize = 1008;
pub const L2CAP_MTU_2DH5: usize = 672;
pub const RTP_LDAC_HEADER_BYTES: usize = 13; // 12 B RTP + 1 B LDAC media header
pub const L2CAP_HEADER_BYTES: usize = 4;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LdacWorkerError {
    #[error("failed to open libldac encoder for {0} Hz")]
    OpenFailed(u32),
    #[error("encode failed with status code {0}")]
    EncodeFailed(i32),
    #[error("buffer too small for encoded frame")]
    BufferTooSmall,
    #[error("invalid PCM frame count {actual}; expected {expected}")]
    InvalidFrameCount { expected: usize, actual: usize },
    #[error("VirtualLock failed on page-locked PCM ring buffer")]
    PageLockFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LdacSampleRate {
    Hz44100 = 44_100,
    Hz48000 = 48_000,
    Hz88200 = 88_200,
    Hz96000 = 96_000,
}

impl LdacSampleRate {
    pub const fn samples_per_channel(self) -> usize {
        match self {
            Self::Hz44100 | Self::Hz48000 => 128,
            Self::Hz88200 | Self::Hz96000 => 256,
        }
    }

    pub const fn avdtp_bitmask(self) -> u8 {
        match self {
            Self::Hz96000 => 0x01,
            Self::Hz88200 => 0x02,
            Self::Hz48000 => 0x10,
            Self::Hz44100 => 0x20,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum LdacQuality {
    Hq990 = 0,
    Sq660 = 1,
    Mq330 = 2,
}

/// Builds the 10-byte AVDTP 1.3 Media Codec Capabilities payload for Sony LDAC.
pub fn encode_avdtp_ldac_capabilities(rate: LdacSampleRate, stereo: bool) -> [u8; 10] {
    let ch = if stereo { 0x01 } else { 0x04 };
    [
        AVDTP_LDAC_MEDIA_TYPE,
        AVDTP_LDAC_CODEC_TYPE,
        AVDTP_LDAC_VENDOR_ID_LE[0],
        AVDTP_LDAC_VENDOR_ID_LE[1],
        AVDTP_LDAC_VENDOR_ID_LE[2],
        AVDTP_LDAC_VENDOR_ID_LE[3],
        AVDTP_LDAC_CODEC_ID_LE[0],
        AVDTP_LDAC_CODEC_ID_LE[1],
        rate.avdtp_bitmask(),
        ch,
    ]
}

unsafe extern "C" {
    fn max5s_ldac_enc_open(sample_rate_hz: i32, eqmid: i32) -> *mut c_void;
    fn max5s_ldac_enc_close(ptr: *mut c_void);
    fn max5s_ldac_enc_set_eqmid(ptr: *mut c_void, eqmid: i32) -> i32;
    fn max5s_ldac_enc_encode_frame(
        ptr: *mut c_void,
        pcm_interleaved: *const i16,
        pcm_frames: u32,
        out_buf: *mut u8,
        out_cap: u32,
        out_written: *mut u32,
    ) -> i32;
}

pub struct LdacEncoder {
    handle: *mut c_void,
    sample_rate: LdacSampleRate,
    quality: LdacQuality,
}

impl LdacEncoder {
    pub fn open(
        sample_rate: LdacSampleRate,
        quality: LdacQuality,
    ) -> Result<Self, LdacWorkerError> {
        let hz = sample_rate as i32;
        // SAFETY: Valid primitive arguments; null check enforced below.
        let handle = unsafe { max5s_ldac_enc_open(hz, quality as i32) };
        if handle.is_null() {
            return Err(LdacWorkerError::OpenFailed(hz as u32));
        }
        Ok(Self {
            handle,
            sample_rate,
            quality,
        })
    }

    pub fn set_quality(&mut self, quality: LdacQuality) -> Result<(), LdacWorkerError> {
        // SAFETY: `self.handle` is a valid non-null handle owned by `Self`.
        let rc = unsafe { max5s_ldac_enc_set_eqmid(self.handle, quality as i32) };
        if rc != 0 {
            return Err(LdacWorkerError::EncodeFailed(rc));
        }
        self.quality = quality;
        Ok(())
    }

    pub fn encode_frame(
        &mut self,
        pcm_stereo_i16: &[i16],
        out: &mut [u8],
    ) -> Result<usize, LdacWorkerError> {
        let expected_frames = self.sample_rate.samples_per_channel();
        let actual_frames = pcm_stereo_i16.len() / 2;
        if pcm_stereo_i16.len() != expected_frames * 2 {
            return Err(LdacWorkerError::InvalidFrameCount {
                expected: expected_frames,
                actual: actual_frames,
            });
        }
        if out.len() < 330 {
            return Err(LdacWorkerError::BufferTooSmall);
        }
        let mut written: u32 = 0;
        // SAFETY: `self.handle` is valid; input and output buffers are valid for their declared lengths.
        let rc = unsafe {
            max5s_ldac_enc_encode_frame(
                self.handle,
                pcm_stereo_i16.as_ptr(),
                expected_frames as u32,
                out.as_mut_ptr(),
                out.len() as u32,
                &mut written,
            )
        };
        if rc != 0 {
            return Err(LdacWorkerError::EncodeFailed(rc));
        }
        Ok(written as usize)
    }
}

impl Drop for LdacEncoder {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `self.handle` was allocated by `max5s_ldac_enc_open` and not yet freed.
            unsafe { max5s_ldac_enc_close(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

/// Adaptive Bitrate controller stepping between `990 kbps (Hq990)` and `660 kbps (Sq660)`,
/// clamping the default floor at `Sq660` unless explicitly lowered.
#[derive(Debug, Clone)]
pub struct LdacAbrController {
    current: LdacQuality,
    floor: LdacQuality,
    clean_streak: u32,
}

impl Default for LdacAbrController {
    fn default() -> Self {
        Self::new(LdacQuality::Hq990, LdacQuality::Sq660)
    }
}

impl LdacAbrController {
    pub const fn new(initial: LdacQuality, floor: LdacQuality) -> Self {
        Self {
            current: initial,
            floor,
            clean_streak: 0,
        }
    }

    pub const fn current(&self) -> LdacQuality {
        self.current
    }

    pub fn update_tx_queue(&mut self, pending_frames: u32) -> LdacQuality {
        if pending_frames >= 6 {
            self.clean_streak = 0;
            if (self.current as i32) < (self.floor as i32) {
                self.current = LdacQuality::Sq660;
            }
        } else {
            self.clean_streak = self.clean_streak.saturating_add(1);
            if self.clean_streak >= 16 && self.current == LdacQuality::Sq660 {
                self.current = LdacQuality::Hq990;
                self.clean_streak = 0;
            }
        }
        self.current
    }
}

/// Packs LDAC frames into a single A2DP L2CAP media payload (`<= L2CAP_MTU_3DH5` or `L2CAP_MTU_2DH5`).
pub struct RtpLdacPacketizer {
    seq: u16,
    timestamp: u32,
    ssrc: u32,
}

impl Default for RtpLdacPacketizer {
    fn default() -> Self {
        Self {
            seq: 1,
            timestamp: 0,
            ssrc: 0x4D41_5835,
        }
    }
}

impl RtpLdacPacketizer {
    pub fn pack_frames(&mut self, frames: &[&[u8]], mtu: usize, out: &mut Vec<u8>) -> bool {
        let payload_bytes: usize = frames.iter().map(|f| f.len()).sum();
        let rtp_total = RTP_LDAC_HEADER_BYTES + payload_bytes;
        if rtp_total + L2CAP_HEADER_BYTES > mtu || frames.is_empty() || frames.len() > 15 {
            return false;
        }
        out.clear();
        // 12-byte RTP header (V=2, PT=96)
        out.push(0x80);
        out.push(0x60);
        out.extend_from_slice(&self.seq.to_be_bytes());
        out.extend_from_slice(&self.timestamp.to_be_bytes());
        out.extend_from_slice(&self.ssrc.to_be_bytes());
        // 1-byte LDAC media header (bits 0..=3 = frame count)
        out.push((frames.len() as u8) & 0x0F);
        for f in frames {
            out.extend_from_slice(f);
        }
        self.seq = self.seq.wrapping_add(1);
        self.timestamp = self.timestamp.wrapping_add(frames.len() as u32 * 128);
        true
    }
}

/// Page-locked PCM ring buffer for WaveRT-to-encoder handoff (`VirtualLock`/`VirtualUnlock`).
pub struct PageLockedPcmRing {
    buf: Box<[i16]>,
    read_idx: usize,
    write_idx: usize,
    locked: bool,
}

impl PageLockedPcmRing {
    pub fn new(capacity_samples: usize) -> Result<Self, LdacWorkerError> {
        let buf = vec![0i16; capacity_samples.max(512)].into_boxed_slice();
        let locked = lock_slice(&buf);
        if !locked {
            return Err(LdacWorkerError::PageLockFailed);
        }
        Ok(Self {
            buf,
            read_idx: 0,
            write_idx: 0,
            locked,
        })
    }

    pub fn push(&mut self, samples: &[i16]) -> usize {
        let cap = self.buf.len();
        let mut pushed = 0;
        for &s in samples {
            let next = (self.write_idx + 1) % cap;
            if next == self.read_idx {
                break;
            }
            self.buf[self.write_idx] = s;
            self.write_idx = next;
            pushed += 1;
        }
        pushed
    }

    pub fn pop(&mut self, out: &mut [i16]) -> usize {
        let cap = self.buf.len();
        let mut popped = 0;
        for slot in out.iter_mut() {
            if self.read_idx == self.write_idx {
                break;
            }
            *slot = self.buf[self.read_idx];
            self.read_idx = (self.read_idx + 1) % cap;
            popped += 1;
        }
        popped
    }
}

impl Drop for PageLockedPcmRing {
    fn drop(&mut self) {
        if self.locked {
            unlock_slice(&self.buf);
            self.locked = false;
        }
    }
}

#[cfg(windows)]
fn lock_slice(slice: &[i16]) -> bool {
    let ptr = slice.as_ptr().cast::<c_void>();
    let bytes = std::mem::size_of_val(slice);
    // SAFETY: `ptr` points to a heap-allocated `[i16]` buffer of `bytes` size.
    unsafe { windows::Win32::System::Memory::VirtualLock(ptr, bytes).is_ok() }
}

#[cfg(not(windows))]
fn lock_slice(_slice: &[i16]) -> bool {
    true
}

#[cfg(windows)]
fn unlock_slice(slice: &[i16]) {
    let ptr = slice.as_ptr().cast::<c_void>();
    let bytes = std::mem::size_of_val(slice);
    // SAFETY: Balances `VirtualLock` on the exact same `[i16]` buffer before drop.
    unsafe {
        let _ = windows::Win32::System::Memory::VirtualUnlock(ptr, bytes);
    }
}

#[cfg(not(windows))]
fn unlock_slice(_slice: &[i16]) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avdtp_ldac_cap_and_frame_sizes_match_spec() {
        let cap = encode_avdtp_ldac_capabilities(LdacSampleRate::Hz48000, true);
        assert_eq!(cap[0], 0x00);
        assert_eq!(cap[1], 0xFF);
        assert_eq!(&cap[2..6], &[0x2D, 0x01, 0x00, 0x00]);
        assert_eq!(&cap[6..8], &[0xAA, 0x00]);
        assert_eq!(cap[8], 0x10);
        assert_eq!(cap[9], 0x01);

        assert_eq!(LdacSampleRate::Hz44100.samples_per_channel(), 128);
        assert_eq!(LdacSampleRate::Hz48000.samples_per_channel(), 128);
        assert_eq!(LdacSampleRate::Hz88200.samples_per_channel(), 256);
        assert_eq!(LdacSampleRate::Hz96000.samples_per_channel(), 256);
    }

    #[test]
    fn ffi_encoder_and_3dh5_packetizer_pack_1007_bytes_sdu() {
        let mut enc =
            LdacEncoder::open(LdacSampleRate::Hz48000, LdacQuality::Hq990).expect("open encoder");
        let pcm = [1024_i16; 128 * 2];
        let mut f1 = [0u8; 330];
        let mut f2 = [0u8; 330];
        let mut f3 = [0u8; 330];

        let n1 = enc.encode_frame(&pcm, &mut f1).expect("f1");
        let n2 = enc.encode_frame(&pcm, &mut f2).expect("f2");
        let n3 = enc.encode_frame(&pcm, &mut f3).expect("f3");
        assert_eq!((n1, n2, n3), (330, 330, 330));

        let mut pkt = RtpLdacPacketizer::default();
        let mut rtp_payload = Vec::new();
        assert!(pkt.pack_frames(
            &[&f1[..n1], &f2[..n2], &f3[..n3]],
            L2CAP_MTU_3DH5,
            &mut rtp_payload
        ));
        assert_eq!(rtp_payload.len(), 1003);
        assert_eq!(rtp_payload.len() + L2CAP_HEADER_BYTES, 1007);
        assert!(rtp_payload.len() + L2CAP_HEADER_BYTES <= L2CAP_MTU_3DH5);
        assert!(!pkt.pack_frames(
            &[&f1[..n1], &f2[..n2], &f3[..n3]],
            L2CAP_MTU_2DH5,
            &mut rtp_payload
        ));
    }

    #[test]
    fn abr_steps_990_to_660_floor_and_recovers() {
        let mut abr = LdacAbrController::default();
        assert_eq!(abr.current(), LdacQuality::Hq990);
        assert_eq!(abr.update_tx_queue(7), LdacQuality::Sq660);
        for _ in 0..15 {
            assert_eq!(abr.update_tx_queue(1), LdacQuality::Sq660);
        }
        assert_eq!(abr.update_tx_queue(1), LdacQuality::Hq990);
    }

    #[test]
    fn page_locked_pcm_ring_roundtrips_wraparound() {
        let mut ring = PageLockedPcmRing::new(512).expect("page lock");
        let in_data: Vec<i16> = (0..300).collect();
        assert_eq!(ring.push(&in_data), 300);
        let mut out = [0i16; 300];
        assert_eq!(ring.pop(&mut out), 300);
        assert_eq!(out.as_slice(), in_data.as_slice());
        assert_eq!(ring.push(&in_data), 300);
        assert_eq!(ring.pop(&mut out), 300);
        assert_eq!(out.as_slice(), in_data.as_slice());
    }
}
