use max5s_dsp::peq::PeqEngine;
use max5s_dsp::shmem::TelemetryBlock;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::Ordering;

/// CLSID for Ugreen custom Driver User-Mode EFX sAPO (`{A8F5E102-7D3B-4B9E-9F11-885544332211}`).
pub const MAX5S_EFX_APO_CLSID_STR: &str = "{A8F5E102-7D3B-4B9E-9F11-885544332211}";

pub struct Max5sEfxApo {
    pub peq: Box<PeqEngine>,
    pub telemetry: TelemetryBlock,
    pinned: bool,
}

impl Default for Max5sEfxApo {
    fn default() -> Self {
        Self::new(48000.0)
    }
}

impl Max5sEfxApo {
    pub fn new(sample_rate: f64) -> Self {
        let peq = Box::new(PeqEngine::new(sample_rate));
        let pinned = lock_dsp_pages(&peq);
        Self {
            peq,
            telemetry: TelemetryBlock::default(),
            pinned,
        }
    }

    pub fn process_buffer(&mut self, left: &mut [f32], right: &mut [f32]) -> u64 {
        let m = self.peq.process_stereo_f32_with_metrics(left, right);
        self.telemetry
            .record_frame_with_clips(m.peak_l, m.peak_r, m.clipper_hits);
        self.telemetry.heartbeat.load(Ordering::Acquire)
    }
}

impl Drop for Max5sEfxApo {
    fn drop(&mut self) {
        if self.pinned {
            unlock_dsp_pages(&self.peq);
            self.pinned = false;
        }
    }
}

#[cfg(windows)]
fn lock_dsp_pages(peq: &PeqEngine) -> bool {
    let ptr = (peq as *const PeqEngine).cast::<c_void>();
    // SAFETY: `peq` points to a valid heap-allocated `PeqEngine` of `size_of::<PeqEngine>()` bytes.
    unsafe { windows::Win32::System::Memory::VirtualLock(ptr, size_of::<PeqEngine>()).is_ok() }
}

#[cfg(not(windows))]
fn lock_dsp_pages(_peq: &PeqEngine) -> bool {
    false
}

#[cfg(windows)]
fn unlock_dsp_pages(peq: &PeqEngine) {
    let ptr = (peq as *const PeqEngine).cast::<c_void>();
    // SAFETY: Balances `VirtualLock` on the same pinned `PeqEngine` allocation before drop.
    unsafe {
        let _ = windows::Win32::System::Memory::VirtualUnlock(ptr, size_of::<PeqEngine>());
    }
}

#[cfg(not(windows))]
fn unlock_dsp_pages(_peq: &PeqEngine) {}

#[cfg(windows)]
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> windows::core::HRESULT {
    windows::Win32::Foundation::S_OK
}

/// # Safety
/// `ppv` must be null or a valid writable pointer to a COM interface pointer.
#[cfg(windows)]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    _rclsid: *const windows::core::GUID,
    _riid: *const windows::core::GUID,
    ppv: *mut *mut std::ffi::c_void,
) -> windows::core::HRESULT {
    if !ppv.is_null() {
        // SAFETY: Caller guaranteed `ppv` is writable when non-null.
        unsafe { *ppv = std::ptr::null_mut() };
    }
    windows::Win32::Foundation::CLASS_E_CLASSNOTAVAILABLE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apo_process_increments_heartbeat() {
        let mut apo = Max5sEfxApo::new(48000.0);
        let mut l = [0.25_f32; 64];
        let mut r = [-0.25_f32; 64];
        let hb1 = apo.process_buffer(&mut l, &mut r);
        let hb2 = apo.process_buffer(&mut l, &mut r);
        assert_eq!(hb1, 1);
        assert_eq!(hb2, 2);

        apo.peq.set_acoustic_drive_db(6.0);
        let mut hot_l = [0.7_f32; 8];
        let mut hot_r = [0.7_f32; 8];
        apo.process_buffer(&mut hot_l, &mut hot_r);
        assert!(apo.telemetry.clipper_hits.load(Ordering::Acquire) > 0);
    }
}
