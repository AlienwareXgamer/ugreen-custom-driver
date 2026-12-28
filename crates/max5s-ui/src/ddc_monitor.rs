use crate::dwm_tray;
use eframe::egui;
use max5s_ipc::MonitorVcpProfile;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DDC_DEBOUNCE_MS: u64 = 120;

const DEFAULT_AOC_VCP_JSON: &str = r#"{
  "monitor": "AOC 24G50Z 260 Hz",
  "connection": "USB-C DisplayPort 1.4",
  "vcp_codes": {
    "brightness": { "code": "0x10", "verified": true },
    "contrast": { "code": "0x12", "verified": true },
    "color_preset": { "code": "0x14", "verified": true },
    "display_mode": { "code": "0xDC", "verified": true },
    "shadow_control": { "code": "0xE0", "verified": false },
    "game_color": { "code": "0xE1", "verified": false }
  }
}"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VcpCodeEntry {
    pub name: String,
    pub code: u8,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VcpCodeRegistry {
    pub monitor_name: String,
    pub connection: String,
    pub entries: Vec<VcpCodeEntry>,
}

impl Default for VcpCodeRegistry {
    fn default() -> Self {
        Self::from_json_str(DEFAULT_AOC_VCP_JSON).unwrap_or_else(|_| Self {
            monitor_name: "Monitor (VESA MCCS)".to_string(),
            connection: "DisplayPort / HDMI".to_string(),
            entries: vec![
                VcpCodeEntry {
                    name: "brightness".to_string(),
                    code: 0x10,
                    verified: true,
                },
                VcpCodeEntry {
                    name: "contrast".to_string(),
                    code: 0x12,
                    verified: true,
                },
            ],
        })
    }
}

impl VcpCodeRegistry {
    pub fn from_json_str(json: &str) -> Result<Self, String> {
        let root: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let monitor_name = root
            .get("monitor")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown Monitor")
            .to_string();
        let connection = root
            .get("connection")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string();
        let obj = root
            .get("vcp_codes")
            .and_then(|v| v.as_object())
            .ok_or_else(|| "Missing vcp_codes object".to_string())?;

        let mut entries = Vec::with_capacity(obj.len());
        for (name, spec) in obj {
            let code_str = spec
                .get("code")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("VCP entry '{name}' missing hex code"))?;
            let hex = code_str
                .trim()
                .trim_start_matches("0x")
                .trim_start_matches("0X");
            let code = u8::from_str_radix(hex, 16)
                .map_err(|e| format!("Invalid VCP hex '{code_str}' for '{name}': {e}"))?;
            let verified = spec
                .get("verified")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            entries.push(VcpCodeEntry {
                name: name.clone(),
                code,
                verified,
            });
        }
        entries.sort_by_key(|e| e.code);
        Ok(Self {
            monitor_name,
            connection,
            entries,
        })
    }

    pub fn load_default() -> Self {
        if let Some(path) = dwm_tray::resolve_aoc_vcp_config_path()
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(reg) = Self::from_json_str(&text)
        {
            return reg;
        }
        Self::default()
    }

    pub fn is_verified(&self, code: u8) -> bool {
        self.entries
            .iter()
            .find(|e| e.code == code)
            .is_some_and(|e| e.verified)
    }

    pub fn entry_label(&self, code: u8) -> &str {
        self.entries
            .iter()
            .find(|e| e.code == code)
            .map(|e| e.name.as_str())
            .unwrap_or("vcp")
    }
}

/// Coalesces rapid Brightness (`0x10`) and Contrast (`0x12`) slider drags inside the
/// Session-1 worker thread using a bounded deadline (`120 ms` default).
#[derive(Debug, Clone)]
pub struct DdcDebouncer {
    pending_brightness: Option<(u32, Instant)>,
    pending_contrast: Option<(u32, Instant)>,
    window: Duration,
}

impl DdcDebouncer {
    pub fn new(window: Duration) -> Self {
        Self {
            pending_brightness: None,
            pending_contrast: None,
            window,
        }
    }

    pub fn enqueue_brightness(&mut self, val: u32, now: Instant) {
        self.pending_brightness = Some((val.min(100), now + self.window));
    }

    pub fn enqueue_contrast(&mut self, val: u32, now: Instant) {
        self.pending_contrast = Some((val.min(100), now + self.window));
    }

    pub fn clear_brightness(&mut self) {
        self.pending_brightness = None;
    }

    pub fn clear_contrast(&mut self) {
        self.pending_contrast = None;
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        match (self.pending_brightness, self.pending_contrast) {
            (Some((_, db)), Some((_, dc))) => Some(db.min(dc)),
            (Some((_, db)), None) => Some(db),
            (None, Some((_, dc))) => Some(dc),
            (None, None) => None,
        }
    }

    pub fn take_due(&mut self, now: Instant) -> Vec<(u8, u32)> {
        let mut due = Vec::new();
        if let Some((val, deadline)) = self.pending_brightness
            && now >= deadline
        {
            self.pending_brightness = None;
            due.push((0x10, val));
        }
        if let Some((val, deadline)) = self.pending_contrast
            && now >= deadline
        {
            self.pending_contrast = None;
            due.push((0x12, val));
        }
        due
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalMonitorInfo {
    pub name: String,
    pub ddc_supported: bool,
    pub brightness_cur: u32,
    pub brightness_max: u32,
    pub contrast_cur: u32,
    pub contrast_max: u32,
    pub color_preset: Option<u32>,
    pub display_mode: Option<u32>,
    pub capabilities: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DdcSnapshot {
    pub probed: bool,
    pub hdr_active: bool,
    pub hdr_supported: bool,
    pub monitors: Vec<PhysicalMonitorInfo>,
    pub probe_summary: String,
}

impl DdcSnapshot {
    pub fn primary_monitor(&self) -> Option<&PhysicalMonitorInfo> {
        self.monitors
            .iter()
            .find(|m| m.ddc_supported)
            .or_else(|| self.monitors.first())
    }

    pub fn any_ddc_ready(&self) -> bool {
        self.monitors.iter().any(|m| m.ddc_supported)
    }

    pub fn short_home_summary(&self) -> String {
        if let Some(m) = self.primary_monitor() {
            if self.hdr_active {
                if m.ddc_supported {
                    return format!("HDR Locked · Bright {}%", m.brightness_cur);
                }
                return "HDR Active · OSD Color Locked".to_string();
            }
            if m.ddc_supported {
                return format!(
                    "Bright {}% · Contrast {}%",
                    m.brightness_cur, m.contrast_cur
                );
            }
            return "DDC/CI Off in Monitor OSD".to_string();
        }
        if self.probed {
            "No DDC Monitor Detected".to_string()
        } else {
            "Session-1 I2C · Probing...".to_string()
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum DdcCommand {
    Probe,
    SetBrightnessDebounced(u32),
    SetBrightnessImmediate(u32),
    SetContrastDebounced(u32),
    SetContrastImmediate(u32),
    SetColorPreset(u32),
    SetDisplayMode(u32),
    SetVerifiedVcp { code: u8, value: u32 },
    ApplyProfile(MonitorVcpProfile),
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum DdcEvent {
    Snapshot(DdcSnapshot),
    WriteComplete {
        label: String,
        result: Result<(), String>,
    },
}

pub struct DdcMonitorWorker {
    tx: Sender<DdcCommand>,
    rx: Receiver<DdcEvent>,
    handle: Option<JoinHandle<()>>,
}

impl DdcMonitorWorker {
    pub fn spawn(ctx: Option<egui::Context>, registry: VcpCodeRegistry) -> Self {
        let (tx, cmd_rx) = mpsc::channel::<DdcCommand>();
        let (ev_tx, rx) = mpsc::channel::<DdcEvent>();

        let handle = thread::spawn(move || {
            let mut debouncer = DdcDebouncer::new(Duration::from_millis(DDC_DEBOUNCE_MS));
            let mut last_snapshot = DdcSnapshot::default();

            loop {
                let next_cmd = match debouncer.next_deadline() {
                    Some(deadline) => {
                        let wait = deadline.saturating_duration_since(Instant::now());
                        match cmd_rx.recv_timeout(wait) {
                            Ok(cmd) => Some(cmd),
                            Err(RecvTimeoutError::Timeout) => {
                                flush_debounced_writes(
                                    &mut debouncer,
                                    &registry,
                                    &mut last_snapshot,
                                    &ev_tx,
                                    ctx.as_ref(),
                                );
                                continue;
                            }
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    None => match cmd_rx.recv() {
                        Ok(cmd) => Some(cmd),
                        Err(_) => break,
                    },
                };

                let Some(cmd) = next_cmd else {
                    continue;
                };
                match cmd {
                    DdcCommand::Shutdown => break,
                    DdcCommand::Probe => {
                        last_snapshot = probe_monitors_snapshot();
                        let _ = ev_tx.send(DdcEvent::Snapshot(last_snapshot.clone()));
                        if let Some(ref c) = ctx {
                            c.request_repaint();
                        }
                    }
                    DdcCommand::SetBrightnessDebounced(val) => {
                        debouncer.enqueue_brightness(val, Instant::now());
                    }
                    DdcCommand::SetBrightnessImmediate(val) => {
                        debouncer.clear_brightness();
                        let res = execute_verified_vcp_write(
                            &registry,
                            last_snapshot.hdr_active,
                            0x10,
                            val.min(100),
                            &mut last_snapshot,
                        );
                        emit_write_result("Brightness (0x10)", res, &ev_tx, ctx.as_ref());
                        thread::sleep(Duration::from_millis(50));
                    }
                    DdcCommand::SetContrastDebounced(val) => {
                        debouncer.enqueue_contrast(val, Instant::now());
                    }
                    DdcCommand::SetContrastImmediate(val) => {
                        debouncer.clear_contrast();
                        let res = execute_verified_vcp_write(
                            &registry,
                            last_snapshot.hdr_active,
                            0x12,
                            val.min(100),
                            &mut last_snapshot,
                        );
                        emit_write_result("Contrast (0x12)", res, &ev_tx, ctx.as_ref());
                        thread::sleep(Duration::from_millis(50));
                    }
                    DdcCommand::SetColorPreset(val) => {
                        let (hdr_active, _) = detect_hdr_status();
                        last_snapshot.hdr_active = hdr_active;
                        let res = execute_verified_vcp_write(
                            &registry,
                            hdr_active,
                            0x14,
                            val,
                            &mut last_snapshot,
                        );
                        emit_write_result("Color Preset (0x14)", res, &ev_tx, ctx.as_ref());
                        thread::sleep(Duration::from_millis(50));
                    }
                    DdcCommand::SetDisplayMode(val) => {
                        let (hdr_active, _) = detect_hdr_status();
                        last_snapshot.hdr_active = hdr_active;
                        let res = execute_verified_vcp_write(
                            &registry,
                            hdr_active,
                            0xDC,
                            val,
                            &mut last_snapshot,
                        );
                        emit_write_result("Display Mode (0xDC)", res, &ev_tx, ctx.as_ref());
                        thread::sleep(Duration::from_millis(50));
                    }
                    DdcCommand::SetVerifiedVcp { code, value } => {
                        let res = execute_verified_vcp_write(
                            &registry,
                            last_snapshot.hdr_active,
                            code,
                            value,
                            &mut last_snapshot,
                        );
                        let lbl = format!("{} (0x{code:02X})", registry.entry_label(code));
                        emit_write_result(&lbl, res, &ev_tx, ctx.as_ref());
                        thread::sleep(Duration::from_millis(50));
                    }
                    DdcCommand::ApplyProfile(prof) => {
                        debouncer.clear_brightness();
                        debouncer.clear_contrast();
                        let (hdr_active, _) = detect_hdr_status();
                        last_snapshot.hdr_active = hdr_active;
                        let mut res = execute_verified_vcp_write(
                            &registry,
                            hdr_active,
                            0x10,
                            prof.brightness.min(100),
                            &mut last_snapshot,
                        );
                        if res.is_ok() {
                            thread::sleep(Duration::from_millis(50));
                            res = execute_verified_vcp_write(
                                &registry,
                                hdr_active,
                                0x12,
                                prof.contrast.min(100),
                                &mut last_snapshot,
                            );
                        }
                        if res.is_ok()
                            && let Some(mode) = prof.display_mode
                        {
                            thread::sleep(Duration::from_millis(50));
                            res = execute_verified_vcp_write(
                                &registry,
                                hdr_active,
                                0xDC,
                                mode,
                                &mut last_snapshot,
                            );
                        }
                        emit_write_result("Match Monitor Profile", res, &ev_tx, ctx.as_ref());
                    }
                }
            }
        });

        Self {
            tx,
            rx,
            handle: Some(handle),
        }
    }

    pub fn send(&self, cmd: DdcCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn poll_events(&self) -> Vec<DdcEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

impl Drop for DdcMonitorWorker {
    fn drop(&mut self) {
        let _ = self.tx.send(DdcCommand::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn flush_debounced_writes(
    debouncer: &mut DdcDebouncer,
    registry: &VcpCodeRegistry,
    last_snapshot: &mut DdcSnapshot,
    ev_tx: &Sender<DdcEvent>,
    ctx: Option<&egui::Context>,
) {
    let due = debouncer.take_due(Instant::now());
    for (idx, (code, val)) in due.into_iter().enumerate() {
        if idx > 0 {
            thread::sleep(Duration::from_millis(50));
        }
        let res = execute_verified_vcp_write(
            registry,
            last_snapshot.hdr_active,
            code,
            val,
            last_snapshot,
        );
        let lbl = match code {
            0x10 => format!("Brightness ({val}%)"),
            0x12 => format!("Contrast ({val}%)"),
            _ => format!("VCP 0x{code:02X}"),
        };
        emit_write_result(&lbl, res, ev_tx, ctx);
    }
}

fn emit_write_result(
    label: &str,
    result: Result<(), String>,
    ev_tx: &Sender<DdcEvent>,
    ctx: Option<&egui::Context>,
) {
    let _ = ev_tx.send(DdcEvent::WriteComplete {
        label: label.to_string(),
        result,
    });
    if let Some(c) = ctx {
        c.request_repaint();
    }
}

fn execute_verified_vcp_write(
    registry: &VcpCodeRegistry,
    hdr_active: bool,
    code: u8,
    value: u32,
    snapshot: &mut DdcSnapshot,
) -> Result<(), String> {
    if !registry.is_verified(code) {
        return Err(format!(
            "Blocked unverified VCP 0x{code:02X} ({}, verified=false in aoc_24g50z_vcp.json)",
            registry.entry_label(code)
        ));
    }
    if hdr_active && matches!(code, 0x14 | 0xDC) {
        return Err(format!(
            "Blocked VCP 0x{code:02X} while Windows HDR is active (OSD color/mode locked)"
        ));
    }
    set_vcp_with_retry(code, value)?;
    for m in &mut snapshot.monitors {
        match code {
            0x10 => m.brightness_cur = value,
            0x12 => m.contrast_cur = value,
            0x14 => m.color_preset = Some(value),
            0xDC => m.display_mode = Some(value),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(windows)]
fn set_vcp_with_retry(vcp_code: u8, value: u32) -> Result<(), String> {
    for _attempt in 0..=2 {
        if set_vcp_first_monitor(vcp_code, value).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(format!(
        "DDC/CI SetVCPFeature(0x{vcp_code:02X}, {value}) failed after retries"
    ))
}

#[cfg(not(windows))]
fn set_vcp_with_retry(_vcp_code: u8, _value: u32) -> Result<(), String> {
    Err("DDC/CI is only supported on Windows".to_string())
}

#[cfg(windows)]
struct PhysicalMonitorsGuard(Vec<windows::Win32::Devices::Display::PHYSICAL_MONITOR>);

#[cfg(windows)]
impl Drop for PhysicalMonitorsGuard {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            // SAFETY: Handles were obtained from GetPhysicalMonitorsFromHMONITOR.
            unsafe {
                let _ = windows::Win32::Devices::Display::DestroyPhysicalMonitors(&self.0);
            }
        }
    }
}

#[cfg(windows)]
fn set_vcp_first_monitor(vcp_code: u8, value: u32) -> Result<(), String> {
    use windows::Win32::Devices::Display::{
        GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
        SetVCPFeature,
    };
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::core::BOOL;

    unsafe extern "system" fn enum_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        // SAFETY: lparam points to a valid Vec<HMONITOR> on the stack.
        let list = unsafe { &mut *(lparam.0 as *mut Vec<HMONITOR>) };
        list.push(hmon);
        BOOL(1)
    }

    let mut hmons: Vec<HMONITOR> = Vec::new();
    // SAFETY: EnumDisplayMonitors with valid stack pointer.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_cb),
            LPARAM(&mut hmons as *mut Vec<HMONITOR> as isize),
        );
    }

    for hmon in hmons {
        let mut count = 0u32;
        // SAFETY: Valid HMONITOR and output count pointer.
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) }.is_ok() && count > 0
        {
            let mut buf = vec![PHYSICAL_MONITOR::default(); count as usize];
            if unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, &mut buf) }.is_ok() {
                let guard = PhysicalMonitorsGuard(buf);
                if let Some(pm) = guard.0.first() {
                    let ok = unsafe { SetVCPFeature(pm.hPhysicalMonitor, vcp_code, value) };
                    if ok != 0 {
                        return Ok(());
                    }
                }
            }
        }
    }
    Err("No DDC/CI physical monitor responded".to_string())
}

#[cfg(windows)]
pub fn detect_hdr_status() -> (bool, bool) {
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_HEADER,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    };
    use windows::Win32::Foundation::ERROR_SUCCESS;

    let mut path_count = 0u32;
    let mut mode_count = 0u32;
    // SAFETY: Stack pointers for path and mode buffer counts.
    let err = unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
    };
    if err != ERROR_SUCCESS || path_count == 0 || path_count > 128 || mode_count > 512 {
        return (false, false);
    }

    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    // SAFETY: Allocated lengths match `path_count` and `mode_count`.
    let err = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if err != ERROR_SUCCESS {
        return (false, false);
    }

    let mut any_active = false;
    let mut any_supported = false;
    for path in paths.iter().take(path_count as usize) {
        let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                size: std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        // SAFETY: Initialized `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO` header.
        let rc = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
        if rc == 0 {
            // SAFETY: `value` is a plain `u32` bitfield representation.
            let bits = unsafe { info.Anonymous.value };
            if (bits & 0x1) != 0 {
                any_supported = true;
            }
            if (bits & 0x2) != 0 {
                any_active = true;
            }
        }
    }
    (any_active, any_supported)
}

#[cfg(not(windows))]
pub fn detect_hdr_status() -> (bool, bool) {
    (false, false)
}

#[cfg(windows)]
pub fn probe_monitors_snapshot() -> DdcSnapshot {
    use std::fmt::Write as _;
    use windows::Win32::Devices::Display::{
        CapabilitiesRequestAndCapabilitiesReply, GetCapabilitiesStringLength,
        GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
        GetVCPFeatureAndVCPFeatureReply, PHYSICAL_MONITOR,
    };
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::core::BOOL;

    unsafe extern "system" fn enum_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        // SAFETY: lparam points to a valid Vec<HMONITOR> on the stack.
        let list = unsafe { &mut *(lparam.0 as *mut Vec<HMONITOR>) };
        list.push(hmon);
        BOOL(1)
    }

    let (hdr_active, hdr_supported) = detect_hdr_status();
    let mut hmons: Vec<HMONITOR> = Vec::new();
    // SAFETY: EnumDisplayMonitors with valid stack pointer.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_cb),
            LPARAM(&mut hmons as *mut Vec<HMONITOR> as isize),
        );
    }

    let mut monitors = Vec::new();
    let mut summary = String::new();
    let _ = writeln!(
        summary,
        "=== Session 1 DDC/CI Probe ({} HMONITORs | HDR Active={hdr_active}, Supported={hdr_supported}) ===",
        hmons.len()
    );

    for (idx, hmon) in hmons.into_iter().enumerate() {
        let mut count = 0u32;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) }.is_ok() && count > 0
        {
            let mut buf = vec![PHYSICAL_MONITOR::default(); count as usize];
            if unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, &mut buf) }.is_ok() {
                let guard = PhysicalMonitorsGuard(buf);
                for pm in &guard.0 {
                    let desc_buf = pm.szPhysicalMonitorDescription;
                    let desc = String::from_utf16_lossy(&desc_buf)
                        .trim_end_matches('\0')
                        .to_string();

                    let mut cur_b = 0u32;
                    let mut max_b = 100u32;
                    let b_ok = unsafe {
                        GetVCPFeatureAndVCPFeatureReply(
                            pm.hPhysicalMonitor,
                            0x10,
                            None,
                            &mut cur_b,
                            Some(&mut max_b),
                        )
                    } != 0;

                    thread::sleep(Duration::from_millis(20));
                    let mut cur_c = 0u32;
                    let mut max_c = 100u32;
                    let c_ok = unsafe {
                        GetVCPFeatureAndVCPFeatureReply(
                            pm.hPhysicalMonitor,
                            0x12,
                            None,
                            &mut cur_c,
                            Some(&mut max_c),
                        )
                    } != 0;

                    let ddc_supported = b_ok || c_ok;
                    let mut color_preset = None;
                    let mut display_mode = None;
                    let mut capabilities = String::new();

                    if ddc_supported {
                        thread::sleep(Duration::from_millis(20));
                        let mut cp = 0u32;
                        if unsafe {
                            GetVCPFeatureAndVCPFeatureReply(
                                pm.hPhysicalMonitor,
                                0x14,
                                None,
                                &mut cp,
                                None,
                            )
                        } != 0
                        {
                            color_preset = Some(cp);
                        }
                        thread::sleep(Duration::from_millis(20));
                        let mut dm = 0u32;
                        if unsafe {
                            GetVCPFeatureAndVCPFeatureReply(
                                pm.hPhysicalMonitor,
                                0xDC,
                                None,
                                &mut dm,
                                None,
                            )
                        } != 0
                        {
                            display_mode = Some(dm);
                        }

                        thread::sleep(Duration::from_millis(20));
                        let mut cap_len = 0u32;
                        if unsafe { GetCapabilitiesStringLength(pm.hPhysicalMonitor, &mut cap_len) }
                            != 0
                            && (1..=4096).contains(&cap_len)
                        {
                            let mut cap_buf = vec![0u8; cap_len as usize];
                            if unsafe {
                                CapabilitiesRequestAndCapabilitiesReply(
                                    pm.hPhysicalMonitor,
                                    &mut cap_buf,
                                )
                            } != 0
                            {
                                capabilities = String::from_utf8_lossy(&cap_buf)
                                    .trim_end_matches('\0')
                                    .trim()
                                    .to_string();
                            }
                        }
                    }

                    let _ = writeln!(
                        summary,
                        "  [{idx}] {desc} | DDC={ddc_supported} | 0x10={cur_b}/{max_b} | 0x12={cur_c}/{max_c} | 0x14={color_preset:?} | 0xDC={display_mode:?}"
                    );
                    if !capabilities.is_empty() {
                        let _ = writeln!(summary, "      Caps: {capabilities}");
                    }

                    monitors.push(PhysicalMonitorInfo {
                        name: desc,
                        ddc_supported,
                        brightness_cur: cur_b.min(100),
                        brightness_max: max_b.max(100),
                        contrast_cur: cur_c.min(100),
                        contrast_max: max_c.max(100),
                        color_preset,
                        display_mode,
                        capabilities,
                    });
                }
            }
        }
    }

    DdcSnapshot {
        probed: true,
        hdr_active,
        hdr_supported,
        monitors,
        probe_summary: summary,
    }
}

#[cfg(not(windows))]
pub fn probe_monitors_snapshot() -> DdcSnapshot {
    DdcSnapshot {
        probed: true,
        hdr_active: false,
        hdr_supported: false,
        monitors: Vec::new(),
        probe_summary: "DDC/CI probing is only supported on Windows.".to_string(),
    }
}

#[cfg(windows)]
pub fn run_ddc_probe() -> Result<(), String> {
    let snap = probe_monitors_snapshot();
    print!("{}", snap.probe_summary);
    Ok(())
}

#[cfg(not(windows))]
pub fn run_ddc_probe() -> Result<(), String> {
    Err("ddc-probe is only supported on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ddc_worker_spawns_and_shuts_down_cleanly() {
        let worker = DdcMonitorWorker::spawn(None, VcpCodeRegistry::default());
        worker.send(DdcCommand::Shutdown);
    }

    #[test]
    fn ddc_debouncer_coalesces_rapid_drags_at_120ms() {
        let start = Instant::now();
        let mut debouncer = DdcDebouncer::new(Duration::from_millis(DDC_DEBOUNCE_MS));
        debouncer.enqueue_brightness(30, start);
        debouncer.enqueue_brightness(55, start + Duration::from_millis(40));
        debouncer.enqueue_brightness(78, start + Duration::from_millis(90));

        // 60 ms after final drag (150 ms total): still within 120 ms window -> empty
        assert!(
            debouncer
                .take_due(start + Duration::from_millis(150))
                .is_empty()
        );
        // 125 ms after final drag (215 ms total): emits single coalesced final value
        let due = debouncer.take_due(start + Duration::from_millis(215));
        assert_eq!(due, vec![(0x10, 78)]);
        assert!(debouncer.next_deadline().is_none());
    }

    #[test]
    fn vcp_registry_parses_aoc_json_and_blocks_unverified_writes() {
        let reg = VcpCodeRegistry::from_json_str(DEFAULT_AOC_VCP_JSON).expect("valid vcp json");
        assert!(reg.is_verified(0x10));
        assert!(reg.is_verified(0x12));
        assert!(reg.is_verified(0x14));
        assert!(reg.is_verified(0xDC));
        assert!(!reg.is_verified(0xE0));
        assert!(!reg.is_verified(0xE1));

        let mut snap = DdcSnapshot::default();
        let blocked = execute_verified_vcp_write(&reg, false, 0xE0, 50, &mut snap);
        assert!(blocked.is_err());

        let hdr_blocked = execute_verified_vcp_write(&reg, true, 0x14, 5, &mut snap);
        assert!(hdr_blocked.is_err());
    }
}
