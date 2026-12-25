use max5s_ipc::{IpcRequest, IpcResponse, PIPE_NAME, PIPE_SDDL, ServiceSnapshot};
use max5s_proto::state::HeadphoneState;
use std::path::Path;

#[cfg(windows)]
pub fn run_pipe_server_once(journal_path: &Path) -> Result<(), String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, RevertToSelf, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::FileSystem::{
        FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, ImpersonateNamedPipeClient,
        PIPE_READMODE_MESSAGE, PIPE_TYPE_MESSAGE, PIPE_WAIT,
    };
    use windows::core::HSTRING;

    let sddl_h = HSTRING::from(PIPE_SDDL);
    let mut sd = PSECURITY_DESCRIPTOR::default();

    // SAFETY: Win32 SDDL conversion and named pipe creation with explicit cleanup.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &sddl_h,
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .map_err(|e| e.to_string())?;

        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };

        let pipe_name_h = HSTRING::from(PIPE_NAME);
        let pipe: HANDLE = CreateNamedPipeW(
            &pipe_name_h,
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT,
            1,
            4096,
            4096,
            0,
            Some(&sa),
        );
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(sd.0)));

        if pipe == INVALID_HANDLE_VALUE {
            return Err("CreateNamedPipeW failed".to_string());
        }

        let _ = ConnectNamedPipe(pipe, None);
        if ImpersonateNamedPipeClient(pipe).is_ok() {
            let _ = RevertToSelf();
        }

        let mut buf = [0u8; 4096];
        let mut read = 0u32;
        if ReadFile(pipe, Some(&mut buf), Some(&mut read), None).is_ok() && read > 0 {
            let req_str = String::from_utf8_lossy(&buf[..read as usize]);
            let resp = match serde_json::from_str::<IpcRequest>(&req_str) {
                Ok(IpcRequest::GetSnapshot) => IpcResponse::Snapshot(ServiceSnapshot {
                    headphone: HeadphoneState::default(),
                    hfp_locked_stereo: false,
                    apo_bound: false,
                }),
                Ok(IpcRequest::RestoreDefaults) => match crate::ax210::restore_all(journal_path) {
                    Ok(()) => IpcResponse::Ack(HeadphoneState::default()),
                    Err(e) => IpcResponse::Error(e),
                },
                Ok(IpcRequest::SendCommand(_))
                | Ok(IpcRequest::SetOverdriveProfile(_))
                | Ok(IpcRequest::SetAcousticDriveDb(_))
                | Ok(IpcRequest::SetAutomationConfig(_))
                | Ok(IpcRequest::NotifyMatchMode(_)) => {
                    IpcResponse::Error("Use verified HP208 opcodes to send live commands".to_string())
                }
                Err(e) => IpcResponse::Error(format!("Invalid IPC request: {e}")),
            };
            if let Ok(resp_bytes) = serde_json::to_vec(&resp) {
                let mut written = 0u32;
                let _ = WriteFile(pipe, Some(&resp_bytes), Some(&mut written), None);
                let _ = FlushFileBuffers(pipe);
            }
        }

        let _ = DisconnectNamedPipe(pipe);
        let _ = CloseHandle(pipe);
    }

    Ok(())
}

#[cfg(not(windows))]
pub fn run_pipe_server_once(_journal_path: &Path) -> Result<(), String> {
    Err("Named pipe server is only supported on Windows".to_string())
}
