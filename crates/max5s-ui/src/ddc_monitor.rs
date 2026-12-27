use max5s_ipc::MonitorVcpProfile;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum DdcCommand {
    SetBrightness(u32),
    SetContrast(u32),
    ApplyProfile(MonitorVcpProfile),
    Shutdown,
}

#[allow(dead_code)]
pub struct DdcMonitorWorker {
    tx: mpsc::Sender<DdcCommand>,
    handle: Option<JoinHandle<()>>,
}

#[allow(dead_code)]
impl DdcMonitorWorker {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<DdcCommand>();
        let handle = thread::spawn(move || {
            while let Ok(cmd) = rx.recv() {
                match cmd {
                    DdcCommand::Shutdown => break,
                    DdcCommand::SetBrightness(val) => {
                        let _ = set_vcp_with_retry(0x10, val);
                    }
                    DdcCommand::SetContrast(val) => {
                        let _ = set_vcp_with_retry(0x12, val);
                    }
                    DdcCommand::ApplyProfile(prof) => {
                        let _ = set_vcp_with_retry(0x10, prof.brightness);
                        thread::sleep(Duration::from_millis(50));
                        let _ = set_vcp_with_retry(0x12, prof.contrast);
                        if let Some(mode) = prof.display_mode {
                            thread::sleep(Duration::from_millis(50));
                            let _ = set_vcp_with_retry(0xDC, mode);
                        }
                    }
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
        Self {
            tx,
            handle: Some(handle),
        }
    }

    pub fn send(&self, cmd: DdcCommand) {
        let _ = self.tx.send(cmd);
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
pub fn run_ddc_probe() -> Result<(), String> {
    use windows::Win32::Devices::Display::{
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

    let mut hmons: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_cb),
            LPARAM(&mut hmons as *mut Vec<HMONITOR> as isize),
        );
    }

    println!(
        "=== Session 1 DDC/CI Monitor Probe ({} HMONITORs) ===",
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
                    let mut max_b = 0u32;
                    let b_ok = unsafe {
                        GetVCPFeatureAndVCPFeatureReply(
                            pm.hPhysicalMonitor,
                            0x10,
                            None,
                            &mut cur_b,
                            Some(&mut max_b),
                        )
                    };
                    let mut cur_c = 0u32;
                    let mut max_c = 0u32;
                    let c_ok = unsafe {
                        GetVCPFeatureAndVCPFeatureReply(
                            pm.hPhysicalMonitor,
                            0x12,
                            None,
                            &mut cur_c,
                            Some(&mut max_c),
                        )
                    };
                    println!(
                        "  [{idx}] {desc} | Brightness(0x10)={}: {cur_b}/{max_b} | Contrast(0x12)={}: {cur_c}/{max_c}",
                        b_ok != 0,
                        c_ok != 0
                    );
                }
            }
        }
    }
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
        let worker = DdcMonitorWorker::spawn();
        worker.send(DdcCommand::Shutdown);
    }
}
