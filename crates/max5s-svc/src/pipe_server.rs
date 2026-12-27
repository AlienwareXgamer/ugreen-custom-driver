use max5s_ipc::{IpcRequest, IpcResponse, PIPE_NAME, PIPE_SDDL, ServiceSnapshot};
use max5s_proto::state::HeadphoneState;
use std::path::Path;

#[cfg(windows)]
struct ImpersonationGuard;

#[cfg(windows)]
impl Drop for ImpersonationGuard {
    fn drop(&mut self) {
        // SAFETY: Balances a successful `ImpersonateNamedPipeClient` on the current thread.
        unsafe {
            let _ = windows::Win32::Security::RevertToSelf();
        }
    }
}

#[cfg(windows)]
fn check_well_known_sid(
    token: Option<windows::Win32::Foundation::HANDLE>,
    sid_type: windows::Win32::Security::WELL_KNOWN_SID_TYPE,
) -> Result<bool, String> {
    use windows::Win32::Security::{
        CheckTokenMembership, CreateWellKnownSid, PSID, SECURITY_MAX_SID_SIZE,
    };
    use windows::core::BOOL;

    let mut sid_buf = [0u8; SECURITY_MAX_SID_SIZE as usize];
    let mut cb_sid = sid_buf.len() as u32;
    let psid = PSID(sid_buf.as_mut_ptr().cast());

    // SAFETY: `sid_buf` is sized to `SECURITY_MAX_SID_SIZE` and `cb_sid` is initialized to its length.
    unsafe {
        CreateWellKnownSid(sid_type, None, Some(psid), &mut cb_sid).map_err(|e| e.to_string())?;
        let mut is_member = BOOL(0);
        CheckTokenMembership(token, psid, &mut is_member).map_err(|e| e.to_string())?;
        Ok(is_member.as_bool())
    }
}

#[cfg(windows)]
fn verify_client_admin_or_system(pipe: windows::Win32::Foundation::HANDLE) -> Result<(), String> {
    use std::mem::size_of;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        DuplicateToken, GetTokenInformation, SecurityIdentification, TOKEN_DUPLICATE,
        TOKEN_ELEVATION_TYPE, TOKEN_LINKED_TOKEN, TOKEN_QUERY, TokenElevationType,
        TokenElevationTypeDefault, TokenElevationTypeFull, TokenElevationTypeLimited,
        TokenLinkedToken, WinBuiltinAdministratorsSid, WinLocalSystemSid,
    };
    use windows::Win32::System::Pipes::ImpersonateNamedPipeClient;
    use windows::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};

    // SAFETY: `pipe` is a connected server-side Named Pipe handle; `_guard` guarantees `RevertToSelf`.
    unsafe {
        ImpersonateNamedPipeClient(pipe).map_err(|e| e.to_string())?;
    }
    let _guard = ImpersonationGuard;

    let mut thread_token = HANDLE::default();
    // SAFETY: `GetCurrentThread` is a pseudo-handle; `OpenThreadToken` opens the impersonation token.
    unsafe {
        OpenThreadToken(
            GetCurrentThread(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            true,
            &mut thread_token,
        )
        .map_err(|e| e.to_string())?;
    }

    let auth_res = (|| -> Result<(), String> {
        let mut elevation = TOKEN_ELEVATION_TYPE::default();
        let mut ret_len = 0u32;
        // SAFETY: `elevation` is a valid out-buffer of size `size_of::<TOKEN_ELEVATION_TYPE>()`.
        unsafe {
            GetTokenInformation(
                thread_token,
                TokenElevationType,
                Some((&mut elevation as *mut TOKEN_ELEVATION_TYPE).cast()),
                size_of::<TOKEN_ELEVATION_TYPE>() as u32,
                &mut ret_len,
            )
            .map_err(|e| e.to_string())?;
        }

        if elevation == TokenElevationTypeLimited {
            let mut linked = TOKEN_LINKED_TOKEN::default();
            let mut linked_len = 0u32;
            // SAFETY: `linked` is a valid out-buffer for `TokenLinkedToken`.
            unsafe {
                GetTokenInformation(
                    thread_token,
                    TokenLinkedToken,
                    Some((&mut linked as *mut TOKEN_LINKED_TOKEN).cast()),
                    size_of::<TOKEN_LINKED_TOKEN>() as u32,
                    &mut linked_len,
                )
                .map_err(|e| e.to_string())?;
            }
            let mut imp_token = HANDLE::default();
            // SAFETY: `linked.LinkedToken` is closed right after `DuplicateToken`.
            let dup_res = unsafe {
                DuplicateToken(linked.LinkedToken, SecurityIdentification, &mut imp_token)
            };
            unsafe {
                let _ = CloseHandle(linked.LinkedToken);
            }
            dup_res.map_err(|e| e.to_string())?;
            let member = check_well_known_sid(Some(imp_token), WinBuiltinAdministratorsSid);
            unsafe {
                let _ = CloseHandle(imp_token);
            }
            if member? {
                return Ok(());
            }
            return Err("Unauthorized split-token client".to_string());
        }

        if (elevation == TokenElevationTypeFull || elevation == TokenElevationTypeDefault)
            && (check_well_known_sid(None, WinLocalSystemSid)?
                || check_well_known_sid(None, WinBuiltinAdministratorsSid)?)
        {
            return Ok(());
        }

        Err("Unauthorized pipe client".to_string())
    })();

    // SAFETY: `thread_token` was opened by `OpenThreadToken`.
    unsafe {
        let _ = CloseHandle(thread_token);
    }
    auth_res
}

#[cfg(windows)]
pub fn run_pipe_server_once(journal_path: &Path) -> Result<(), String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::FileSystem::{
        FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_MESSAGE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT,
    };
    use windows::core::HSTRING;

    let sddl_h = HSTRING::from(PIPE_SDDL);
    let mut sd = PSECURITY_DESCRIPTOR::default();

    // SAFETY: Win32 SDDL conversion, Named Pipe creation, and explicit handle/SD cleanup.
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
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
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
        let authorized = verify_client_admin_or_system(pipe);

        let mut buf = [0u8; 4096];
        let mut read = 0u32;
        if ReadFile(pipe, Some(&mut buf), Some(&mut read), None).is_ok() && read > 0 {
            let resp = match authorized {
                Err(reason) => IpcResponse::Error(reason),
                Ok(()) => {
                    let req_str = String::from_utf8_lossy(&buf[..read as usize]);
                    match serde_json::from_str::<IpcRequest>(&req_str) {
                        Ok(IpcRequest::GetSnapshot) => IpcResponse::Snapshot(ServiceSnapshot {
                            headphone: HeadphoneState::default(),
                            hfp_locked_stereo: false,
                            apo_bound: false,
                        }),
                        Ok(IpcRequest::RestoreDefaults) => {
                            match crate::ax210::restore_all(journal_path) {
                                Ok(()) => IpcResponse::Ack(HeadphoneState::default()),
                                Err(e) => IpcResponse::Error(e),
                            }
                        }
                        Ok(IpcRequest::SendCommand(_))
                        | Ok(IpcRequest::SetOverdriveProfile(_))
                        | Ok(IpcRequest::SetAcousticDriveDb(_))
                        | Ok(IpcRequest::SetAutomationConfig(_))
                        | Ok(IpcRequest::NotifyMatchMode(_)) => IpcResponse::Error(
                            "Use verified HP208 opcodes to send live commands".to_string(),
                        ),
                        Err(e) => IpcResponse::Error(format!("Invalid IPC request: {e}")),
                    }
                }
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

#[cfg(all(test, windows))]
mod tests {
    use max5s_ipc::{PIPE_SDDL, SHMEM_CONTROL_SDDL, SHMEM_TELEMETRY_SDDL};
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::PSECURITY_DESCRIPTOR;
    use windows::core::HSTRING;

    #[test]
    fn sddl_strings_parse_and_free_cleanly() {
        for sddl in [PIPE_SDDL, SHMEM_CONTROL_SDDL, SHMEM_TELEMETRY_SDDL] {
            let h = HSTRING::from(sddl);
            let mut sd = PSECURITY_DESCRIPTOR::default();
            // SAFETY: Valid SDDL string and valid output descriptor pointer; freed immediately.
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    &h,
                    SDDL_REVISION_1,
                    &mut sd,
                    None,
                )
                .expect("production SDDL must parse");
                assert!(!sd.0.is_null());
                let _ = LocalFree(Some(HLOCAL(sd.0)));
            }
        }
    }
}
