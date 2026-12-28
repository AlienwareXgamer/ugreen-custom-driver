use max5s_dsp::peq::PeqEngine;
use max5s_dsp::shmem::{ControlBlock, TelemetryBlock};
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::sync::atomic::{AtomicU32, Ordering};

/// CLSID for Ugreen custom Driver User-Mode EFX sAPO (`{A8F5E102-7D3B-4B9E-9F11-885544332211}`).
pub const MAX5S_EFX_APO_CLSID_STR: &str = "{A8F5E102-7D3B-4B9E-9F11-885544332211}";

/// Validates whether a requested audio format is supported (`WAVE_FORMAT_IEEE_FLOAT` or
/// `WAVE_FORMAT_EXTENSIBLE` IEEE Float, 32-bit, 2..=8 channels, 44.1..=192 kHz).
pub fn is_supported_audio_format(
    format_tag: u16,
    subformat_is_ieee_float: bool,
    channels: u16,
    sample_rate: u32,
    bits_per_sample: u16,
) -> bool {
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

    let float_ok = match format_tag {
        WAVE_FORMAT_IEEE_FLOAT => true,
        WAVE_FORMAT_EXTENSIBLE => subformat_is_ieee_float,
        _ => false,
    };
    float_ok
        && bits_per_sample == 32
        && (2..=8).contains(&channels)
        && (44_100..=192_000).contains(&sample_rate)
}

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
mod com_apo {
    use super::*;
    use max5s_ipc::{SHMEM_CONTROL_NAME, SHMEM_TELEMETRY_NAME};
    use windows::Win32::Foundation::{
        CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, CloseHandle, E_INVALIDARG, E_NOINTERFACE,
        E_POINTER, HANDLE, S_FALSE, S_OK,
    };
    use windows::Win32::System::Com::CoTaskMemAlloc;
    use windows::Win32::System::Memory::{
        FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
        UnmapViewOfFile,
    };
    use windows::core::{GUID, HRESULT, HSTRING};

    const APO_FLAG_INPLACE: u32 = 0x0000_0001;
    const BUFFER_VALID: u32 = 1;
    const BUFFER_SILENT: u32 = 2;
    const APOERR_FORMAT_NOT_SUPPORTED: HRESULT = HRESULT(0x887D_0001_u32 as i32);

    pub const MAX5S_EFX_APO_CLSID: GUID = GUID::from_u128(0xA8F5E102_7D3B_4B9E_9F11_885544332211);
    pub const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
    pub const IID_ICLASS_FACTORY: GUID = GUID::from_u128(0x00000001_0000_0000_C000_000000000046);
    pub const IID_IAUDIO_PROCESSING_OBJECT: GUID =
        GUID::from_u128(0xFD7F2B29_24D0_4B5C_B177_592C39F9CA10);
    pub const IID_IAUDIO_PROCESSING_OBJECT_CONFIGURATION: GUID =
        GUID::from_u128(0x0E5ED805_ABA6_49C3_8F9A_2B8C889C4FA8);
    pub const IID_IAUDIO_PROCESSING_OBJECT_RT: GUID =
        GUID::from_u128(0x9E1D6A6D_DDBC_4E95_A4C7_AD64BA37846C);
    pub const IID_IAUDIO_SYSTEM_EFFECTS: GUID =
        GUID::from_u128(0x5FA00F27_ADD6_499A_8A9D_6B98521FA75B);
    pub const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
        GUID::from_u128(0x00000003_0000_0010_8000_00AA00389B71);

    pub static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);
    pub static SERVER_LOCKS: AtomicU32 = AtomicU32::new(0);

    #[repr(C)]
    pub struct IUnknownVtbl {
        pub query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        pub release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    #[repr(C)]
    pub struct IClassFactoryVtbl {
        pub base: IUnknownVtbl,
        pub create_instance: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const GUID,
            *mut *mut c_void,
        ) -> HRESULT,
        pub lock_server: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
    }

    #[repr(C)]
    pub struct IAudioMediaTypeVtbl {
        pub base: IUnknownVtbl,
        pub is_compressed_format: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT,
        pub is_equal: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> HRESULT,
        pub get_audio_format: unsafe extern "system" fn(*mut c_void) -> *const WaveFormatEx,
        pub get_uncompressed_audio_format:
            unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    }

    #[repr(C, packed)]
    pub struct WaveFormatEx {
        pub w_format_tag: u16,
        pub n_channels: u16,
        pub n_samples_per_sec: u32,
        pub n_avg_bytes_per_sec: u32,
        pub n_block_align: u16,
        pub w_bits_per_sample: u16,
        pub cb_size: u16,
    }

    #[repr(C, packed)]
    pub struct WaveFormatExtensible {
        pub format: WaveFormatEx,
        pub valid_bits_per_sample: u16,
        pub dw_channel_mask: u32,
        pub sub_format: GUID,
    }

    #[repr(C)]
    pub struct ApoConnectionDescriptor {
        pub buf_type: u32,
        pub p_buffer: usize,
        pub max_frame_count: u32,
        pub p_format: *mut c_void,
        pub u32_signature: u32,
    }

    #[repr(C)]
    pub struct ApoConnectionProperty {
        pub p_buffer: usize,
        pub valid_frame_count: u32,
        pub buffer_flags: u32,
        pub u32_signature: u32,
    }

    #[repr(C)]
    pub struct ApoRegProperties {
        pub clsid: GUID,
        pub flags: u32,
        pub sz_friendly_name: [u16; 256],
        pub sz_copyright_info: [u16; 256],
        pub major_version: u32,
        pub minor_version: u32,
        pub min_input_connections: u32,
        pub max_input_connections: u32,
        pub min_output_connections: u32,
        pub max_output_connections: u32,
        pub max_instances: u32,
        pub num_apo_interfaces: u32,
        pub iid_apo_interface_list: [GUID; 1],
    }

    #[repr(C)]
    pub struct IAudioProcessingObjectVtbl {
        pub base: IUnknownVtbl,
        pub reset: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        pub get_latency: unsafe extern "system" fn(*mut c_void, *mut i64) -> HRESULT,
        pub get_registration_properties:
            unsafe extern "system" fn(*mut c_void, *mut *mut ApoRegProperties) -> HRESULT,
        pub initialize: unsafe extern "system" fn(*mut c_void, u32, *const u8) -> HRESULT,
        pub is_input_format_supported: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut *mut c_void,
        ) -> HRESULT,
        pub is_output_format_supported: unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut *mut c_void,
        ) -> HRESULT,
        pub get_input_channel_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    }

    #[repr(C)]
    pub struct IAudioProcessingObjectConfigurationVtbl {
        pub base: IUnknownVtbl,
        pub lock_for_process: unsafe extern "system" fn(
            *mut c_void,
            u32,
            *const *const ApoConnectionDescriptor,
            u32,
            *const *const ApoConnectionDescriptor,
        ) -> HRESULT,
        pub unlock_for_process: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    }

    #[repr(C)]
    pub struct IAudioProcessingObjectRTVtbl {
        pub base: IUnknownVtbl,
        pub apo_process: unsafe extern "system" fn(
            *mut c_void,
            u32,
            *const *const ApoConnectionProperty,
            u32,
            *const *mut ApoConnectionProperty,
        ),
        pub calc_input_frames: unsafe extern "system" fn(*mut c_void, u32) -> u32,
        pub calc_output_frames: unsafe extern "system" fn(*mut c_void, u32) -> u32,
    }

    #[repr(C)]
    pub struct IAudioSystemEffectsVtbl {
        pub base: IUnknownVtbl,
    }

    struct MappedSection {
        handle: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
    }

    impl MappedSection {
        fn open(name: &str, access: u32, bytes: usize) -> Option<Self> {
            let h_name = HSTRING::from(name);
            // SAFETY: Opens existing named kernel section; `MapViewOfFile` validated non-null before use.
            unsafe {
                let Ok(handle) = OpenFileMappingW(access, false, &h_name) else {
                    return None;
                };
                let view = MapViewOfFile(
                    handle,
                    windows::Win32::System::Memory::FILE_MAP(access),
                    0,
                    0,
                    bytes,
                );
                if view.Value.is_null() {
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(Self { handle, view })
            }
        }
    }

    impl Drop for MappedSection {
        fn drop(&mut self) {
            // SAFETY: `view` and `handle` were created by `MapViewOfFile` and `OpenFileMappingW`.
            unsafe {
                let _ = UnmapViewOfFile(self.view);
                let _ = CloseHandle(self.handle);
            }
        }
    }

    #[repr(C)]
    pub struct ApoComObject {
        vtbl_apo: *const IAudioProcessingObjectVtbl,
        vtbl_cfg: *const IAudioProcessingObjectConfigurationVtbl,
        vtbl_rt: *const IAudioProcessingObjectRTVtbl,
        vtbl_fx: *const IAudioSystemEffectsVtbl,
        vtbl_non_delegating: *const IUnknownVtbl,
        ref_count: AtomicU32,
        p_unk_outer: *mut c_void,
        core: Max5sEfxApo,
        channels: usize,
        last_ctrl_seq: u64,
        bypassed: bool,
        locked: bool,
        shm_ctrl: Option<MappedSection>,
        shm_telem: Option<MappedSection>,
    }

    impl ApoComObject {
        /// # Safety
        /// `this` must point to `field_offset` bytes inside a live `ApoComObject`.
        unsafe fn from_offset(this: *mut c_void, field_offset: usize) -> *mut Self {
            // SAFETY: Caller guarantees valid interface subobject pointer at `field_offset`.
            unsafe { this.cast::<u8>().sub(field_offset).cast::<Self>() }
        }
    }

    unsafe extern "system" fn del_qi(
        this: *mut c_void,
        offset: usize,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if this.is_null() {
            return E_POINTER;
        }
        // SAFETY: `p_unk_outer` is initialized to non-null outer `IUnknown` (self non-delegating when standalone).
        unsafe {
            let obj = ApoComObject::from_offset(this, offset);
            let outer = (*obj).p_unk_outer;
            let outer_vtbl = *(outer as *const *const IUnknownVtbl);
            ((*outer_vtbl).query_interface)(outer, riid, ppv)
        }
    }

    unsafe extern "system" fn del_add_ref(this: *mut c_void, offset: usize) -> u32 {
        if this.is_null() {
            return 0;
        }
        // SAFETY: Delegates reference counting to outer `IUnknown`.
        unsafe {
            let obj = ApoComObject::from_offset(this, offset);
            let outer = (*obj).p_unk_outer;
            let outer_vtbl = *(outer as *const *const IUnknownVtbl);
            ((*outer_vtbl).add_ref)(outer)
        }
    }

    unsafe extern "system" fn del_release(this: *mut c_void, offset: usize) -> u32 {
        if this.is_null() {
            return 0;
        }
        // SAFETY: Delegates reference counting to outer `IUnknown`.
        unsafe {
            let obj = ApoComObject::from_offset(this, offset);
            let outer = (*obj).p_unk_outer;
            let outer_vtbl = *(outer as *const *const IUnknownVtbl);
            ((*outer_vtbl).release)(outer)
        }
    }

    macro_rules! delegating_iunknown {
        ($qi:ident, $add:ident, $rel:ident, $field:ident) => {
            unsafe extern "system" fn $qi(
                this: *mut c_void,
                riid: *const GUID,
                ppv: *mut *mut c_void,
            ) -> HRESULT {
                unsafe { del_qi(this, offset_of!(ApoComObject, $field), riid, ppv) }
            }
            unsafe extern "system" fn $add(this: *mut c_void) -> u32 {
                unsafe { del_add_ref(this, offset_of!(ApoComObject, $field)) }
            }
            unsafe extern "system" fn $rel(this: *mut c_void) -> u32 {
                unsafe { del_release(this, offset_of!(ApoComObject, $field)) }
            }
        };
    }

    delegating_iunknown!(apo_qi, apo_add_ref, apo_release, vtbl_apo);
    delegating_iunknown!(cfg_qi, cfg_add_ref, cfg_release, vtbl_cfg);
    delegating_iunknown!(rt_qi, rt_add_ref, rt_release, vtbl_rt);
    delegating_iunknown!(fx_qi, fx_add_ref, fx_release, vtbl_fx);

    unsafe extern "system" fn non_del_qi(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() || riid.is_null() || this.is_null() {
            return E_POINTER;
        }
        // SAFETY: Checks requested IID against implemented COM subobjects and adjusts pointer offset cleanly.
        unsafe {
            *ppv = std::ptr::null_mut();
            let obj =
                ApoComObject::from_offset(this, offset_of!(ApoComObject, vtbl_non_delegating));
            let target = *riid;
            if target == IID_IUNKNOWN {
                *ppv = (&raw mut (*obj).vtbl_non_delegating).cast();
            } else if target == IID_IAUDIO_PROCESSING_OBJECT {
                *ppv = (&raw mut (*obj).vtbl_apo).cast();
            } else if target == IID_IAUDIO_PROCESSING_OBJECT_CONFIGURATION {
                *ppv = (&raw mut (*obj).vtbl_cfg).cast();
            } else if target == IID_IAUDIO_PROCESSING_OBJECT_RT {
                *ppv = (&raw mut (*obj).vtbl_rt).cast();
            } else if target == IID_IAUDIO_SYSTEM_EFFECTS {
                *ppv = (&raw mut (*obj).vtbl_fx).cast();
            } else {
                return E_NOINTERFACE;
            }
            non_del_add_ref(this);
            S_OK
        }
    }

    unsafe extern "system" fn non_del_add_ref(this: *mut c_void) -> u32 {
        if this.is_null() {
            return 0;
        }
        // SAFETY: `this` points to `vtbl_non_delegating` inside a live heap `ApoComObject`.
        unsafe {
            let obj =
                ApoComObject::from_offset(this, offset_of!(ApoComObject, vtbl_non_delegating));
            (*obj).ref_count.fetch_add(1, Ordering::Relaxed) + 1
        }
    }

    unsafe extern "system" fn non_del_release(this: *mut c_void) -> u32 {
        if this.is_null() {
            return 0;
        }
        // SAFETY: Destroys `ApoComObject` only when atomic ref_count drops to zero.
        unsafe {
            let obj =
                ApoComObject::from_offset(this, offset_of!(ApoComObject, vtbl_non_delegating));
            let prev = (*obj).ref_count.fetch_sub(1, Ordering::Release);
            if prev == 1 {
                std::sync::atomic::fence(Ordering::Acquire);
                drop(Box::from_raw(obj));
                ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
                0
            } else {
                prev - 1
            }
        }
    }

    unsafe extern "system" fn apo_reset(this: *mut c_void) -> HRESULT {
        if this.is_null() {
            return E_POINTER;
        }
        // SAFETY: `this` points to `vtbl_apo`.
        unsafe {
            let obj = ApoComObject::from_offset(this, offset_of!(ApoComObject, vtbl_apo));
            (*obj).core.peq.reset();
        }
        S_OK
    }

    unsafe extern "system" fn apo_get_latency(_this: *mut c_void, p_time: *mut i64) -> HRESULT {
        if p_time.is_null() {
            return E_POINTER;
        }
        // SAFETY: Output pointer validated non-null.
        unsafe {
            *p_time = 0;
        }
        S_OK
    }

    fn copy_wide_fixed<const N: usize>(src: &str, dst: &mut [u16; N]) {
        dst.fill(0);
        for (slot, unit) in dst.iter_mut().take(N - 1).zip(src.encode_utf16()) {
            *slot = unit;
        }
    }

    unsafe extern "system" fn apo_get_registration_properties(
        _this: *mut c_void,
        pp_reg_props: *mut *mut ApoRegProperties,
    ) -> HRESULT {
        if pp_reg_props.is_null() {
            return E_POINTER;
        }
        // SAFETY: Allocates `APO_REG_PROPERTIES` with `CoTaskMemAlloc` per Windows Audio Engine contract.
        unsafe {
            let raw = CoTaskMemAlloc(size_of::<ApoRegProperties>()).cast::<ApoRegProperties>();
            if raw.is_null() {
                *pp_reg_props = std::ptr::null_mut();
                return windows::Win32::Foundation::E_OUTOFMEMORY;
            }
            std::ptr::write_bytes(raw, 0, 1);
            (*raw).clsid = MAX5S_EFX_APO_CLSID;
            (*raw).flags = APO_FLAG_INPLACE;
            copy_wide_fixed(
                "Ugreen custom Driver Max5s EFX sAPO",
                &mut (*raw).sz_friendly_name,
            );
            copy_wide_fixed("Ugreen custom Driver", &mut (*raw).sz_copyright_info);
            (*raw).major_version = 1;
            (*raw).minor_version = 0;
            (*raw).min_input_connections = 1;
            (*raw).max_input_connections = 1;
            (*raw).min_output_connections = 1;
            (*raw).max_output_connections = 1;
            (*raw).max_instances = u32::MAX;
            (*raw).num_apo_interfaces = 1;
            (*raw).iid_apo_interface_list[0] = IID_IAUDIO_SYSTEM_EFFECTS;
            *pp_reg_props = raw;
        }
        S_OK
    }

    unsafe extern "system" fn apo_initialize(
        this: *mut c_void,
        _cb_data_size: u32,
        _pby_data: *const u8,
    ) -> HRESULT {
        if this.is_null() {
            return E_POINTER;
        }
        // SAFETY: Attaches read-only control & read/write telemetry sections when mapped by service.
        unsafe {
            let obj = ApoComObject::from_offset(this, offset_of!(ApoComObject, vtbl_apo));
            if (*obj).shm_ctrl.is_none() {
                (*obj).shm_ctrl = MappedSection::open(
                    SHMEM_CONTROL_NAME,
                    FILE_MAP_READ.0,
                    size_of::<ControlBlock>(),
                );
            }
            if (*obj).shm_telem.is_none() {
                (*obj).shm_telem = MappedSection::open(
                    SHMEM_TELEMETRY_NAME,
                    FILE_MAP_WRITE.0,
                    size_of::<TelemetryBlock>(),
                );
            }
        }
        S_OK
    }

    unsafe fn check_audio_media_type(p_media_type: *mut c_void) -> Option<(usize, u32)> {
        if p_media_type.is_null() {
            return None;
        }
        // SAFETY: Calls `IAudioMediaType::GetAudioFormat` on caller's valid COM interface.
        unsafe {
            let vtbl = *(p_media_type as *const *const IAudioMediaTypeVtbl);
            let wf = ((*vtbl).get_audio_format)(p_media_type);
            if wf.is_null() {
                return None;
            }
            let tag = std::ptr::addr_of!((*wf).w_format_tag).read_unaligned();
            let ch = std::ptr::addr_of!((*wf).n_channels).read_unaligned();
            let rate = std::ptr::addr_of!((*wf).n_samples_per_sec).read_unaligned();
            let bits = std::ptr::addr_of!((*wf).w_bits_per_sample).read_unaligned();
            let cb_size = std::ptr::addr_of!((*wf).cb_size).read_unaligned();
            let subformat_ok = if tag == 0xFFFE && cb_size >= 22 {
                let wfx = wf.cast::<WaveFormatExtensible>();
                let sf = std::ptr::addr_of!((*wfx).sub_format).read_unaligned();
                sf == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
            } else {
                false
            };

            if is_supported_audio_format(tag, subformat_ok, ch, rate, bits) {
                Some((ch as usize, rate))
            } else {
                None
            }
        }
    }

    unsafe extern "system" fn apo_is_format_supported(
        _this: *mut c_void,
        _p_opposite: *mut c_void,
        p_requested: *mut c_void,
        pp_supported: *mut *mut c_void,
    ) -> HRESULT {
        if p_requested.is_null() || pp_supported.is_null() {
            return E_POINTER;
        }
        // SAFETY: Validates format and AddRefs `p_requested` into `*pp_supported` on match.
        unsafe {
            *pp_supported = std::ptr::null_mut();
            if check_audio_media_type(p_requested).is_some() {
                let vtbl = *(p_requested as *const *const IUnknownVtbl);
                ((*vtbl).add_ref)(p_requested);
                *pp_supported = p_requested;
                S_OK
            } else {
                APOERR_FORMAT_NOT_SUPPORTED
            }
        }
    }

    unsafe extern "system" fn apo_get_input_channel_count(
        this: *mut c_void,
        pu32_channel_count: *mut u32,
    ) -> HRESULT {
        if this.is_null() || pu32_channel_count.is_null() {
            return E_POINTER;
        }
        // SAFETY: Reads channel count from valid `ApoComObject`.
        unsafe {
            let obj = ApoComObject::from_offset(this, offset_of!(ApoComObject, vtbl_apo));
            *pu32_channel_count = (*obj).channels as u32;
        }
        S_OK
    }

    unsafe extern "system" fn cfg_lock_for_process(
        this: *mut c_void,
        num_in: u32,
        pp_in: *const *const ApoConnectionDescriptor,
        num_out: u32,
        _pp_out: *const *const ApoConnectionDescriptor,
    ) -> HRESULT {
        if this.is_null() || num_in == 0 || num_out == 0 || pp_in.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: Configures sample rate and channel count once before real-time `APOProcess`.
        unsafe {
            let desc = *pp_in;
            if desc.is_null() {
                return E_INVALIDARG;
            }
            let Some((ch, rate)) = check_audio_media_type((*desc).p_format) else {
                return APOERR_FORMAT_NOT_SUPPORTED;
            };
            let obj = ApoComObject::from_offset(this, offset_of!(ApoComObject, vtbl_cfg));
            (*obj).channels = ch;
            (*obj).core.peq.set_sample_rate(rate as f64);
            (*obj).core.peq.reset();
            (*obj).locked = true;
        }
        S_OK
    }

    unsafe extern "system" fn cfg_unlock_for_process(this: *mut c_void) -> HRESULT {
        if this.is_null() {
            return E_POINTER;
        }
        // SAFETY: Unlocks APO on non-RT thread.
        unsafe {
            let obj = ApoComObject::from_offset(this, offset_of!(ApoComObject, vtbl_cfg));
            (*obj).locked = false;
        }
        S_OK
    }

    /// Real-time audio thread callback: 0 heap allocations, 0 locks, 0 COM calls, 0 I/O, 0 panics.
    unsafe extern "system" fn rt_apo_process(
        this: *mut c_void,
        num_in: u32,
        pp_in: *const *const ApoConnectionProperty,
        num_out: u32,
        pp_out: *const *mut ApoConnectionProperty,
    ) {
        if this.is_null() || num_in == 0 || num_out == 0 || pp_in.is_null() || pp_out.is_null() {
            return;
        }
        // SAFETY: Audio engine supplies valid connection property pointers matching locked format.
        unsafe {
            let obj = ApoComObject::from_offset(this, offset_of!(ApoComObject, vtbl_rt));
            let p_in = *pp_in;
            let p_out = *pp_out;
            if p_in.is_null() || p_out.is_null() {
                return;
            }
            let frames = (*p_in).valid_frame_count;
            let ch = (*obj).channels.clamp(2, 8);
            (*p_out).valid_frame_count = frames;

            if let Some(ctrl_sec) = (*obj).shm_ctrl.as_ref() {
                let ctrl = &*(ctrl_sec.view.Value as *const ControlBlock);
                if let Some((seq, snap)) = ctrl.try_read_snapshot((*obj).last_ctrl_seq) {
                    (*obj).last_ctrl_seq = seq;
                    (*obj).bypassed = !snap.enabled;
                    (*obj)
                        .core
                        .peq
                        .set_bs2b(max5s_dsp::bs2b::Bs2bPreset::from_u8(snap.bs2b_preset));
                    (*obj).core.peq.set_dynamic_loudness(
                        snap.loudness_enabled,
                        snap.loudness_low_db,
                        snap.loudness_high_db,
                    );
                    (*obj)
                        .core
                        .peq
                        .set_channel_trim_db(snap.trim_l_db, snap.trim_r_db);
                    (*obj)
                        .core
                        .peq
                        .set_acoustic_drive_db(snap.acoustic_drive_db);
                    let preamp_opt = if snap.preamp_db == 0.0 {
                        None
                    } else {
                        Some(snap.preamp_db)
                    };
                    (*obj).core.peq.set_bands(&snap.bands, preamp_opt);
                }
            }

            let out_ptr = (*p_out).p_buffer as *mut f32;
            let in_flags = (*p_in).buffer_flags;
            let total_samples = (frames as usize).saturating_mul(ch);

            if total_samples == 0 || out_ptr.is_null() || in_flags != BUFFER_VALID {
                if !out_ptr.is_null() && total_samples > 0 {
                    std::slice::from_raw_parts_mut(out_ptr, total_samples).fill(0.0);
                }
                (*p_out).buffer_flags = BUFFER_SILENT;
                (*obj).core.peq.reset();
                record_rt_telemetry(&mut *obj, 0.0, 0.0, 0);
                return;
            }

            let in_ptr = (*p_in).p_buffer as *const f32;
            if !in_ptr.is_null() && !std::ptr::eq(in_ptr, out_ptr) {
                std::ptr::copy_nonoverlapping(in_ptr, out_ptr, total_samples);
            }

            let out_slice = std::slice::from_raw_parts_mut(out_ptr, total_samples);
            let (peak_l, peak_r, clips) = if (*obj).bypassed {
                let mut pl = 0.0_f32;
                let mut pr = 0.0_f32;
                for frame_idx in 0..frames as usize {
                    let base = frame_idx * ch;
                    pl = pl.max(out_slice[base].abs());
                    pr = pr.max(out_slice[base + 1].abs());
                }
                (pl, pr, 0)
            } else {
                let m = (*obj).core.peq.process_interleaved_f32(out_slice, ch);
                (m.peak_l, m.peak_r, m.clipper_hits)
            };

            (*p_out).buffer_flags = BUFFER_VALID;
            record_rt_telemetry(&mut *obj, peak_l, peak_r, clips);
        }
    }

    #[inline]
    unsafe fn record_rt_telemetry(obj: &mut ApoComObject, peak_l: f32, peak_r: f32, clips: u64) {
        obj.core
            .telemetry
            .record_frame_with_clips(peak_l, peak_r, clips);
        if let Some(telem_sec) = obj.shm_telem.as_ref() {
            // SAFETY: Telemetry section is valid for the lifetime of `MappedSection` and sized `>= TelemetryBlock`.
            let shm_t = unsafe { &*(telem_sec.view.Value as *const TelemetryBlock) };
            shm_t.record_frame_with_clips(peak_l, peak_r, clips);
        }
    }

    unsafe extern "system" fn rt_calc_frames(_this: *mut c_void, frames: u32) -> u32 {
        frames
    }

    static VTBL_APO: IAudioProcessingObjectVtbl = IAudioProcessingObjectVtbl {
        base: IUnknownVtbl {
            query_interface: apo_qi,
            add_ref: apo_add_ref,
            release: apo_release,
        },
        reset: apo_reset,
        get_latency: apo_get_latency,
        get_registration_properties: apo_get_registration_properties,
        initialize: apo_initialize,
        is_input_format_supported: apo_is_format_supported,
        is_output_format_supported: apo_is_format_supported,
        get_input_channel_count: apo_get_input_channel_count,
    };

    static VTBL_CFG: IAudioProcessingObjectConfigurationVtbl =
        IAudioProcessingObjectConfigurationVtbl {
            base: IUnknownVtbl {
                query_interface: cfg_qi,
                add_ref: cfg_add_ref,
                release: cfg_release,
            },
            lock_for_process: cfg_lock_for_process,
            unlock_for_process: cfg_unlock_for_process,
        };

    static VTBL_RT: IAudioProcessingObjectRTVtbl = IAudioProcessingObjectRTVtbl {
        base: IUnknownVtbl {
            query_interface: rt_qi,
            add_ref: rt_add_ref,
            release: rt_release,
        },
        apo_process: rt_apo_process,
        calc_input_frames: rt_calc_frames,
        calc_output_frames: rt_calc_frames,
    };

    static VTBL_FX: IAudioSystemEffectsVtbl = IAudioSystemEffectsVtbl {
        base: IUnknownVtbl {
            query_interface: fx_qi,
            add_ref: fx_add_ref,
            release: fx_release,
        },
    };

    static VTBL_NON_DEL: IUnknownVtbl = IUnknownVtbl {
        query_interface: non_del_qi,
        add_ref: non_del_add_ref,
        release: non_del_release,
    };

    #[repr(C)]
    struct Max5sClassFactory {
        vtbl: *const IClassFactoryVtbl,
    }

    // SAFETY: `Max5sClassFactory` holds only an immutable `'static` COM vtable pointer and zero mutable state.
    unsafe impl Sync for Max5sClassFactory {}

    unsafe extern "system" fn cf_qi(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() || riid.is_null() || this.is_null() {
            return E_POINTER;
        }
        // SAFETY: Class factory singleton returns itself for `IUnknown` / `IClassFactory`.
        unsafe {
            let target = *riid;
            if target == IID_IUNKNOWN || target == IID_ICLASS_FACTORY {
                *ppv = this;
                S_OK
            } else {
                *ppv = std::ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }

    unsafe extern "system" fn cf_add_ref(_this: *mut c_void) -> u32 {
        1
    }

    unsafe extern "system" fn cf_release(_this: *mut c_void) -> u32 {
        1
    }

    unsafe extern "system" fn cf_create_instance(
        _this: *mut c_void,
        p_unk_outer: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() || riid.is_null() {
            return E_POINTER;
        }
        // SAFETY: Implements standard MS COM aggregation (`p_unk_outer != null` requires `riid == IID_IUnknown`).
        unsafe {
            *ppv = std::ptr::null_mut();
            if !p_unk_outer.is_null() && *riid != IID_IUNKNOWN {
                return CLASS_E_NOAGGREGATION;
            }

            let obj = Box::into_raw(Box::new(ApoComObject {
                vtbl_apo: &VTBL_APO,
                vtbl_cfg: &VTBL_CFG,
                vtbl_rt: &VTBL_RT,
                vtbl_fx: &VTBL_FX,
                vtbl_non_delegating: &VTBL_NON_DEL,
                ref_count: AtomicU32::new(1),
                p_unk_outer: std::ptr::null_mut(),
                core: Max5sEfxApo::new(48000.0),
                channels: 2,
                last_ctrl_seq: 0,
                bypassed: false,
                locked: false,
                shm_ctrl: None,
                shm_telem: None,
            }));
            ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);

            let non_del_ptr: *mut c_void = (&raw mut (*obj).vtbl_non_delegating).cast();
            if p_unk_outer.is_null() {
                (*obj).p_unk_outer = non_del_ptr;
                let hr = non_del_qi(non_del_ptr, riid, ppv);
                non_del_release(non_del_ptr);
                hr
            } else {
                (*obj).p_unk_outer = p_unk_outer;
                *ppv = non_del_ptr;
                S_OK
            }
        }
    }

    unsafe extern "system" fn cf_lock_server(_this: *mut c_void, f_lock: i32) -> HRESULT {
        if f_lock != 0 {
            SERVER_LOCKS.fetch_add(1, Ordering::AcqRel);
        } else {
            SERVER_LOCKS.fetch_sub(1, Ordering::AcqRel);
        }
        S_OK
    }

    static VTBL_CF: IClassFactoryVtbl = IClassFactoryVtbl {
        base: IUnknownVtbl {
            query_interface: cf_qi,
            add_ref: cf_add_ref,
            release: cf_release,
        },
        create_instance: cf_create_instance,
        lock_server: cf_lock_server,
    };

    static CLASS_FACTORY: Max5sClassFactory = Max5sClassFactory { vtbl: &VTBL_CF };

    pub fn get_class_object(
        rclsid: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() || rclsid.is_null() || riid.is_null() {
            return E_POINTER;
        }
        // SAFETY: Validates CLSID and delegates to class factory singleton QI.
        unsafe {
            *ppv = std::ptr::null_mut();
            if *rclsid != MAX5S_EFX_APO_CLSID {
                return CLASS_E_CLASSNOTAVAILABLE;
            }
            cf_qi(
                (&raw const CLASS_FACTORY as *mut Max5sClassFactory).cast(),
                riid,
                ppv,
            )
        }
    }

    pub fn can_unload_now() -> HRESULT {
        if ACTIVE_OBJECTS.load(Ordering::Acquire) == 0 && SERVER_LOCKS.load(Ordering::Acquire) == 0
        {
            S_OK
        } else {
            S_FALSE
        }
    }

    #[cfg(test)]
    pub(crate) fn read_apo_heartbeat_for_test(apo_ptr: *mut c_void) -> u64 {
        // SAFETY: Test helper reading `core.telemetry.heartbeat` from live `ApoComObject`.
        unsafe {
            let obj = ApoComObject::from_offset(apo_ptr, offset_of!(ApoComObject, vtbl_apo));
            (*obj).core.telemetry.heartbeat.load(Ordering::Acquire)
        }
    }
}

#[cfg(windows)]
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> windows::core::HRESULT {
    com_apo::can_unload_now()
}

/// # Safety
/// `rclsid`, `riid`, and `ppv` must be valid pointers or null.
#[cfg(windows)]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const windows::core::GUID,
    riid: *const windows::core::GUID,
    ppv: *mut *mut std::ffi::c_void,
) -> windows::core::HRESULT {
    com_apo::get_class_object(rclsid, riid, ppv)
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

    #[test]
    fn validates_ieee_float_and_extensible_formats() {
        assert!(is_supported_audio_format(0x0003, false, 2, 48_000, 32));
        assert!(is_supported_audio_format(0xFFFE, true, 8, 192_000, 32));
        assert!(!is_supported_audio_format(0x0001, false, 2, 48_000, 16));
        assert!(!is_supported_audio_format(0xFFFE, false, 2, 48_000, 32));
        assert!(!is_supported_audio_format(0x0003, false, 1, 48_000, 32));
    }

    #[cfg(windows)]
    #[test]
    fn com_class_factory_aggregation_and_rt_process_work_cleanly() {
        use com_apo::*;
        use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, S_OK};
        use windows::Win32::System::Com::CoTaskMemFree;

        #[repr(C)]
        struct MockMediaType {
            vtbl: *const IAudioMediaTypeVtbl,
            fmt: WaveFormatExtensible,
        }
        unsafe extern "system" fn mt_qi(
            this: *mut c_void,
            _riid: *const windows::core::GUID,
            ppv: *mut *mut c_void,
        ) -> windows::core::HRESULT {
            unsafe {
                *ppv = this;
            }
            S_OK
        }
        unsafe extern "system" fn mt_ref(_: *mut c_void) -> u32 {
            1
        }
        unsafe extern "system" fn mt_uncomp(_: *mut c_void, p: *mut i32) -> windows::core::HRESULT {
            unsafe {
                *p = 0;
            }
            S_OK
        }
        unsafe extern "system" fn mt_eq(
            _: *mut c_void,
            _: *mut c_void,
            _: *mut u32,
        ) -> windows::core::HRESULT {
            S_OK
        }
        unsafe extern "system" fn mt_fmt(this: *mut c_void) -> *const WaveFormatEx {
            unsafe { &raw const (*this.cast::<MockMediaType>()).fmt.format }
        }
        unsafe extern "system" fn mt_uncomp_fmt(
            _: *mut c_void,
            _: *mut c_void,
        ) -> windows::core::HRESULT {
            S_OK
        }
        static MT_VTBL: IAudioMediaTypeVtbl = IAudioMediaTypeVtbl {
            base: IUnknownVtbl {
                query_interface: mt_qi,
                add_ref: mt_ref,
                release: mt_ref,
            },
            is_compressed_format: mt_uncomp,
            is_equal: mt_eq,
            get_audio_format: mt_fmt,
            get_uncompressed_audio_format: mt_uncomp_fmt,
        };

        let mut mock_mt = MockMediaType {
            vtbl: &MT_VTBL,
            fmt: WaveFormatExtensible {
                format: WaveFormatEx {
                    w_format_tag: 0xFFFE,
                    n_channels: 2,
                    n_samples_per_sec: 96_000,
                    n_avg_bytes_per_sec: 96_000 * 8,
                    n_block_align: 8,
                    w_bits_per_sample: 32,
                    cb_size: 22,
                },
                valid_bits_per_sample: 32,
                dw_channel_mask: 3,
                sub_format: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            },
        };

        unsafe {
            let mut cf_ptr: *mut c_void = std::ptr::null_mut();
            assert_eq!(
                DllGetClassObject(&MAX5S_EFX_APO_CLSID, &IID_ICLASS_FACTORY, &mut cf_ptr),
                S_OK
            );
            let cf_vtbl = *(cf_ptr as *const *const IClassFactoryVtbl);

            // 1. Aggregation rejection when non-IUnknown IID is requested with outer IUnknown
            let mut bad_agg: *mut c_void = std::ptr::null_mut();
            assert_eq!(
                ((*cf_vtbl).create_instance)(
                    cf_ptr,
                    &raw mut mock_mt as *mut c_void,
                    &IID_IAUDIO_PROCESSING_OBJECT,
                    &mut bad_agg
                ),
                CLASS_E_NOAGGREGATION
            );

            // 2. Aggregated creation requesting IID_IUnknown
            let mut agg_unk: *mut c_void = std::ptr::null_mut();
            assert_eq!(
                ((*cf_vtbl).create_instance)(
                    cf_ptr,
                    &raw mut mock_mt as *mut c_void,
                    &IID_IUNKNOWN,
                    &mut agg_unk
                ),
                S_OK
            );
            let agg_vtbl = *(agg_unk as *const *const IUnknownVtbl);
            assert_eq!(((*agg_vtbl).release)(agg_unk), 0);

            // 3. Standalone creation -> QI all interfaces -> Lock -> APOProcess (valid + >4096 silent) -> Release
            let mut apo_ptr: *mut c_void = std::ptr::null_mut();
            assert_eq!(
                ((*cf_vtbl).create_instance)(
                    cf_ptr,
                    std::ptr::null_mut(),
                    &IID_IAUDIO_PROCESSING_OBJECT,
                    &mut apo_ptr
                ),
                S_OK
            );
            let apo_vtbl = *(apo_ptr as *const *const IAudioProcessingObjectVtbl);

            let mut reg_props: *mut ApoRegProperties = std::ptr::null_mut();
            assert_eq!(
                ((*apo_vtbl).get_registration_properties)(apo_ptr, &mut reg_props),
                S_OK
            );
            assert!(!reg_props.is_null());
            CoTaskMemFree(Some(reg_props.cast()));

            let mut cfg_ptr: *mut c_void = std::ptr::null_mut();
            assert_eq!(
                ((*apo_vtbl).base.query_interface)(
                    apo_ptr,
                    &IID_IAUDIO_PROCESSING_OBJECT_CONFIGURATION,
                    &mut cfg_ptr
                ),
                S_OK
            );
            let mut rt_ptr: *mut c_void = std::ptr::null_mut();
            assert_eq!(
                ((*apo_vtbl).base.query_interface)(
                    apo_ptr,
                    &IID_IAUDIO_PROCESSING_OBJECT_RT,
                    &mut rt_ptr
                ),
                S_OK
            );
            let mut fx_ptr: *mut c_void = std::ptr::null_mut();
            assert_eq!(
                ((*apo_vtbl).base.query_interface)(
                    apo_ptr,
                    &IID_IAUDIO_SYSTEM_EFFECTS,
                    &mut fx_ptr
                ),
                S_OK
            );

            let cfg_vtbl = *(cfg_ptr as *const *const IAudioProcessingObjectConfigurationVtbl);
            let desc = ApoConnectionDescriptor {
                buf_type: 0,
                p_buffer: 0,
                max_frame_count: 4800,
                p_format: (&raw mut mock_mt).cast(),
                u32_signature: 0x4143_4453,
            };
            let descs = [&raw const desc];
            assert_eq!(
                ((*cfg_vtbl).lock_for_process)(cfg_ptr, 1, descs.as_ptr(), 1, descs.as_ptr()),
                S_OK
            );

            let rt_vtbl = *(rt_ptr as *const *const IAudioProcessingObjectRTVtbl);
            let mut samples = vec![0.35_f32; 4800 * 2];
            let in_prop = ApoConnectionProperty {
                p_buffer: samples.as_mut_ptr() as usize,
                valid_frame_count: 4800,
                buffer_flags: 1,
                u32_signature: 0x4143_5053,
            };
            let mut out_prop = ApoConnectionProperty {
                p_buffer: samples.as_mut_ptr() as usize,
                valid_frame_count: 0,
                buffer_flags: 0,
                u32_signature: 0x4143_5053,
            };
            let in_arr = [&raw const in_prop];
            let out_arr = [&raw mut out_prop];
            ((*rt_vtbl).apo_process)(rt_ptr, 1, in_arr.as_ptr(), 1, out_arr.as_ptr());
            assert_eq!(read_apo_heartbeat_for_test(apo_ptr), 1);

            // >4096 silent frames (4800 * 2 = 9600 floats) must ALL be zeroed cleanly
            samples.fill(0.5);
            let in_prop_silent = ApoConnectionProperty {
                buffer_flags: 2,
                ..in_prop
            };
            let in_arr_silent = [&raw const in_prop_silent];
            ((*rt_vtbl).apo_process)(rt_ptr, 1, in_arr_silent.as_ptr(), 1, out_arr.as_ptr());
            assert_eq!(out_prop.buffer_flags, 2);
            assert!(samples.iter().all(|&s| s == 0.0));
            assert_eq!(read_apo_heartbeat_for_test(apo_ptr), 2);

            assert_eq!(((*cfg_vtbl).unlock_for_process)(cfg_ptr), S_OK);
            let fx_vtbl = *(fx_ptr as *const *const IAudioSystemEffectsVtbl);
            ((*fx_vtbl).base.release)(fx_ptr);
            ((*rt_vtbl).base.release)(rt_ptr);
            ((*cfg_vtbl).base.release)(cfg_ptr);
            ((*apo_vtbl).base.release)(apo_ptr);

            assert_eq!(DllCanUnloadNow(), S_OK);
        }
    }
}
