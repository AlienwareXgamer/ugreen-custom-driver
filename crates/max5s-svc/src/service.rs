use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
use std::sync::Mutex;

static STOP_FLAG: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
static SVC_PATHS: Mutex<Option<(std::path::PathBuf, std::path::PathBuf)>> = Mutex::new(None);
#[cfg(windows)]
static SVC_STATUS_HANDLE: Mutex<isize> = Mutex::new(0);

#[cfg(windows)]
fn report_service_status(
    state: windows::Win32::System::Services::SERVICE_STATUS_CURRENT_STATE,
    win32_exit: u32,
    wait_hint_ms: u32,
) {
    use windows::Win32::System::Services::{
        SERVICE_ACCEPT_STOP, SERVICE_RUNNING, SERVICE_STATUS, SERVICE_STATUS_HANDLE,
        SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
    };

    let raw_handle = SVC_STATUS_HANDLE.lock().map(|g| *g).unwrap_or(0);
    if raw_handle == 0 {
        return;
    }
    let controls = if state == SERVICE_RUNNING {
        SERVICE_ACCEPT_STOP
    } else {
        0
    };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: controls,
        dwWin32ExitCode: win32_exit,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: wait_hint_ms,
    };
    // SAFETY: `raw_handle` was obtained from `RegisterServiceCtrlHandlerExW` for this service lifetime.
    unsafe {
        let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(raw_handle as *mut _), &status);
    }
}

#[cfg(windows)]
unsafe extern "system" fn service_ctrl_handler(
    dwcontrol: u32,
    _dweventtype: u32,
    _lpeventdata: *mut core::ffi::c_void,
    _lpcontext: *mut core::ffi::c_void,
) -> u32 {
    use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
    use windows::Win32::System::Services::{
        SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
        SERVICE_STOP_PENDING,
    };

    match dwcontrol {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            STOP_FLAG.store(true, Ordering::Release);
            report_service_status(SERVICE_STOP_PENDING, 0, 2000);
            crate::pipe_server::wake_pipe_server();
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

#[cfg(windows)]
unsafe extern "system" fn service_main(_argc: u32, _argv: *mut windows::core::PWSTR) {
    use windows::Win32::System::Services::{
        RegisterServiceCtrlHandlerExW, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STOPPED,
    };
    use windows::core::HSTRING;

    let svc_name = HSTRING::from(max5s_ipc::SERVICE_NAME);
    // SAFETY: Registers service control handler with SCM; handle stored for subsequent status updates.
    let handle_res =
        unsafe { RegisterServiceCtrlHandlerExW(&svc_name, Some(service_ctrl_handler), None) };
    let Ok(status_handle) = handle_res else {
        return;
    };
    if let Ok(mut guard) = SVC_STATUS_HANDLE.lock() {
        *guard = status_handle.0 as isize;
    }

    report_service_status(SERVICE_START_PENDING, 0, 1000);
    STOP_FLAG.store(false, Ordering::Release);

    let (journal_path, opcodes_path) = SVC_PATHS
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_else(|| {
            (
                std::path::PathBuf::from(r"C:\ProgramData\Max5sStudio\state_journal.json"),
                std::path::PathBuf::from(r"C:\ProgramData\Max5sStudio\hp208_opcodes.json"),
            )
        });

    report_service_status(SERVICE_RUNNING, 0, 0);
    let exit_code = match crate::pipe_server::run_pipe_server_loop(
        &journal_path,
        &opcodes_path,
        false,
        &STOP_FLAG,
    ) {
        Ok(()) => 0,
        Err(_) => 1,
    };
    report_service_status(SERVICE_STOPPED, exit_code, 0);
}

pub fn run_service_main(
    console_mode: bool,
    journal_path: &Path,
    opcodes_path: &Path,
) -> Result<(), String> {
    if console_mode {
        STOP_FLAG.store(false, Ordering::Release);
        println!("max5s-svc running in console mode (Named Pipe: \\\\.\\pipe\\Max5sStudioSvc)...");
        return crate::pipe_server::run_pipe_server_loop(
            journal_path,
            opcodes_path,
            true,
            &STOP_FLAG,
        );
    }

    #[cfg(windows)]
    {
        use windows::Win32::System::Services::{SERVICE_TABLE_ENTRYW, StartServiceCtrlDispatcherW};
        use windows::core::PWSTR;

        if let Ok(mut guard) = SVC_PATHS.lock() {
            *guard = Some((journal_path.to_path_buf(), opcodes_path.to_path_buf()));
        }
        let mut svc_name_w: Vec<u16> = max5s_ipc::SERVICE_NAME
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: PWSTR(svc_name_w.as_mut_ptr()),
                lpServiceProc: Some(service_main),
            },
            SERVICE_TABLE_ENTRYW::default(),
        ];
        // SAFETY: `table` is null-terminated and `svc_name_w` lives for the entire dispatcher call.
        unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }
            .map_err(|e| format!("StartServiceCtrlDispatcherW failed (pass --console for interactive console mode): {e}"))
    }

    #[cfg(not(windows))]
    {
        let _ = (journal_path, opcodes_path);
        Err("Windows Service mode is only supported on Windows".to_string())
    }
}
