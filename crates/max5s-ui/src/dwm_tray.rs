use std::path::{Path, PathBuf};

#[cfg(windows)]
use std::sync::atomic::{AtomicIsize, Ordering};
#[cfg(windows)]
use std::thread::JoinHandle;

pub const APP_WINDOW_TITLE: &str = "Ugreen custom Driver";

/// Applies Windows 11 DWM dark titlebar (`DWMWA_USE_IMMERSIVE_DARK_MODE`) and Obsidian
/// hairline window border (`#22252D`) once the native viewport HWND is created.
#[cfg(windows)]
pub fn apply_win11_obsidian_chrome() -> bool {
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
    };
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::{PCWSTR, w};

    // SAFETY: Finds our own top-level viewport by exact window title and sets DWM dark attributes.
    unsafe {
        let Ok(hwnd) = FindWindowW(PCWSTR::null(), w!("Ugreen custom Driver")) else {
            return false;
        };
        if hwnd.0.is_null() {
            return false;
        }
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        // COLORREF uses 0x00BBGGRR for Obsidian hairline #22252D
        let border_color: u32 = 0x002D_2522;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const border_color).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        true
    }
}

#[cfg(not(windows))]
pub fn apply_win11_obsidian_chrome() -> bool {
    false
}

/// Reads live APO telemetry counters from split shared memory (`Global\Max5sStudioEqTelem_v1`).
/// Only call when the window is visible; pauses cleanly when minimized to tray.
#[cfg(windows)]
pub fn read_live_apo_telemetry() -> Option<(u64, f32, f32, u64)> {
    use max5s_dsp::shmem::TelemetryBlock;
    use max5s_ipc::SHMEM_TELEMETRY_NAME;
    use std::sync::atomic::Ordering as AtomicOrdering;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Memory::{
        FILE_MAP_READ, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
    };
    use windows::core::HSTRING;

    let name_h = HSTRING::from(SHMEM_TELEMETRY_NAME);
    // SAFETY: Non-blocking read-only view of service-created telemetry page.
    unsafe {
        let Ok(handle) = OpenFileMappingW(FILE_MAP_READ.0, false, &name_h) else {
            return None;
        };
        let view = MapViewOfFile(
            handle,
            FILE_MAP_READ,
            0,
            0,
            std::mem::size_of::<TelemetryBlock>(),
        );
        if view.Value.is_null() {
            let _ = CloseHandle(handle);
            return None;
        }
        let blk = &*(view.Value.cast::<TelemetryBlock>());
        let hb = blk.heartbeat.load(AtomicOrdering::Acquire);
        let pl = f64::from_bits(blk.peak_l_bits.load(AtomicOrdering::Relaxed)) as f32;
        let pr = f64::from_bits(blk.peak_r_bits.load(AtomicOrdering::Relaxed)) as f32;
        let clips = blk.clipper_hits.load(AtomicOrdering::Relaxed);
        let _ = UnmapViewOfFile(view);
        let _ = CloseHandle(handle);
        Some((hb, pl, pr, clips))
    }
}

#[cfg(not(windows))]
pub fn read_live_apo_telemetry() -> Option<(u64, f32, f32, u64)> {
    let _ = max5s_dsp::shmem::TelemetryBlock::default;
    let _ = max5s_ipc::SHMEM_TELEMETRY_NAME;
    None
}

#[cfg(windows)]
const WM_TRAY_CALLBACK: u32 = 0x0401; // WM_USER + 1

#[cfg(windows)]
static TRAY_HWND_RAW: AtomicIsize = AtomicIsize::new(0);

#[cfg(windows)]
unsafe extern "system" fn tray_wnd_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, DestroyWindow, FindWindowW, PostQuitMessage, SW_RESTORE,
        SetForegroundWindow, ShowWindowAsync, WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP,
    };
    use windows::core::{PCWSTR, w};

    match msg {
        WM_TRAY_CALLBACK => {
            let ev = lparam.0 as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                // SAFETY: Restores our main window when the user clicks the system tray icon.
                unsafe {
                    if let Ok(main_hwnd) = FindWindowW(PCWSTR::null(), w!("Ugreen custom Driver"))
                        && !main_hwnd.0.is_null()
                    {
                        let _ = ShowWindowAsync(main_hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(main_hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: Destroys our hidden message-only tray window cleanly on shutdown.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: Terminates the tray thread's blocking `GetMessageW` loop.
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Pure Win32 system tray icon guardian blocking cleanly on `GetMessageW` (`0%` CPU idle).
#[allow(dead_code)]
pub struct TrayIconGuard {
    #[cfg(windows)]
    thread: Option<JoinHandle<()>>,
}

impl TrayIconGuard {
    pub fn spawn() -> Self {
        #[cfg(windows)]
        {
            let thread = std::thread::spawn(|| {
                use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                use windows::Win32::UI::Shell::{
                    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                    Shell_NotifyIconW,
                };
                use windows::Win32::UI::WindowsAndMessaging::{
                    CreateWindowExW, DispatchMessageW, GetMessageW, HWND_MESSAGE, IDI_APPLICATION,
                    LoadIconW, MSG, RegisterClassW, TranslateMessage, WINDOW_EX_STYLE,
                    WINDOW_STYLE, WNDCLASSW,
                };
                use windows::core::w;

                // SAFETY: Registers hidden `HWND_MESSAGE` tray window, adds tray icon, and runs idle `GetMessageW`.
                unsafe {
                    let cls_name = w!("Max5sTrayMsgWindow");
                    let wc = WNDCLASSW {
                        lpfnWndProc: Some(tray_wnd_proc),
                        lpszClassName: cls_name,
                        ..Default::default()
                    };
                    RegisterClassW(&wc);

                    let Ok(hwnd) = CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        cls_name,
                        w!("Max5sTrayHidden"),
                        WINDOW_STYLE(0),
                        0,
                        0,
                        0,
                        0,
                        Some(HWND_MESSAGE),
                        None,
                        None,
                        None,
                    ) else {
                        return;
                    };

                    TRAY_HWND_RAW.store(hwnd.0 as isize, Ordering::Release);

                    let mut nid = NOTIFYICONDATAW {
                        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                        hWnd: hwnd,
                        uID: 1,
                        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                        uCallbackMessage: WM_TRAY_CALLBACK,
                        hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
                        ..Default::default()
                    };
                    for (slot, unit) in nid
                        .szTip
                        .iter_mut()
                        .take(127)
                        .zip("Ugreen custom Driver (Max5s Studio)".encode_utf16())
                    {
                        *slot = unit;
                    }
                    let _ = Shell_NotifyIconW(NIM_ADD, &nid);

                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }

                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    TRAY_HWND_RAW.store(0, Ordering::Release);
                    let _ = (WPARAM(0), LPARAM(0), HWND::default());
                }
            });
            Self {
                thread: Some(thread),
            }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }
}

impl Drop for TrayIconGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let raw = TRAY_HWND_RAW.load(Ordering::Acquire);
            if raw != 0 {
                use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
                // SAFETY: Posts `WM_CLOSE` to our hidden message-only tray window to trigger `NIM_DELETE`.
                unsafe {
                    let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            if let Some(h) = self.thread.take() {
                let _ = h.join();
            }
        }
    }
}

/// Resolves sibling `max5s-svc.exe` beside the UI binary (with `Program Files\Max5sStudio` + PATH fallbacks).
pub fn resolve_sibling_svc_exe() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("max5s-svc.exe");
        if sibling.is_file() {
            return sibling;
        }
    }
    let installed = Path::new(max5s_ipc::INSTALL_DIR).join("max5s-svc.exe");
    if installed.is_file() {
        return installed;
    }
    PathBuf::from("max5s-svc.exe")
}

/// Resolves `tools/verify-ldac-etw.ps1` across install folder, current dir, or repo ancestors.
pub fn resolve_verify_ldac_script() -> PathBuf {
    let candidates = [
        Path::new(max5s_ipc::INSTALL_DIR)
            .join("tools")
            .join("verify-ldac-etw.ps1"),
        PathBuf::from("tools/verify-ldac-etw.ps1"),
    ];
    for c in candidates {
        if c.is_file() {
            return c;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent().map(Path::to_path_buf);
        for _ in 0..4 {
            if let Some(dir) = cur {
                let p = dir.join("tools").join("verify-ldac-etw.ps1");
                if p.is_file() {
                    return p;
                }
                cur = dir.parent().map(Path::to_path_buf);
            } else {
                break;
            }
        }
    }
    PathBuf::from("tools/verify-ldac-etw.ps1")
}

/// Resolves `state_journal.json` preferring the service deployment folder when present.
pub fn resolve_journal_path() -> PathBuf {
    let prog_data = Path::new(r"C:\ProgramData\Max5sStudio\state_journal.json");
    if prog_data.is_file() {
        return prog_data.to_path_buf();
    }
    PathBuf::from("state_journal.json")
}

/// Resolves `aoc_24g50z_vcp.json` across ProgramData, Program Files, repo CWD, and exe ancestors.
pub fn resolve_aoc_vcp_config_path() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from(r"C:\ProgramData\Max5sStudio\devices\aoc_24g50z_vcp.json"),
        PathBuf::from(r"C:\Program Files\Max5sStudio\config\devices\aoc_24g50z_vcp.json"),
        PathBuf::from("config/devices/aoc_24g50z_vcp.json"),
    ];
    for c in candidates {
        if c.is_file() {
            return Some(c);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent().map(Path::to_path_buf);
        for _ in 0..4 {
            if let Some(dir) = cur {
                let p = dir
                    .join("config")
                    .join("devices")
                    .join("aoc_24g50z_vcp.json");
                if p.is_file() {
                    return Some(p);
                }
                cur = dir.parent().map(Path::to_path_buf);
            } else {
                break;
            }
        }
    }
    None
}

/// Resolves default user-writable output path for sanitized diagnostics exports.
pub fn resolve_diagnostics_export_path() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(local)
            .join("Max5sStudio")
            .join("exports")
            .join("max5s_diagnostics_sanitized.json");
    }
    std::env::temp_dir().join("max5s_diagnostics_sanitized.json")
}

/// Resolves user-writable directory for `.tufprofile.json` exports.
pub fn resolve_profiles_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(local).join("Max5sStudio").join("profiles");
    }
    std::env::temp_dir().join("max5s_profiles")
}
