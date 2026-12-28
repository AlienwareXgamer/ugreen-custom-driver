use crate::etw_orchestrator::MatchModeOrchestrator;
use crate::overdrive::OverdriveEngine;
use max5s_ipc::{
    AudioAutomationConfig, HeadphoneCommand, HostEqConfig, INSTALL_DIR, IpcRequest, IpcResponse,
    PIPE_NAME, PIPE_SDDL, ServiceSnapshot, StateJournal, clamp_acoustic_drive_db,
};
use max5s_proto::opcodes::OpcodeRegistry;
use max5s_proto::state::HeadphoneState;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub fn normalize_win_path(p: &Path) -> String {
    let raw = p.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
}

/// Enforces that connecting Medium/High-IL pipe clients reside inside `C:\Program Files\Max5sStudio\`
/// (or the service executable's own directory only when `allow_dev_sibling == true` in `--console` dev mode).
pub fn is_allowed_client_image_path(
    client_exe: &Path,
    trusted_install_dir: &Path,
    service_exe_dir: Option<&Path>,
    allow_dev_sibling: bool,
) -> bool {
    let norm_client = normalize_win_path(client_exe);
    if !norm_client.ends_with(".exe") || norm_client.contains("..") {
        return false;
    }

    let mut trusted_prefix = normalize_win_path(trusted_install_dir);
    if !trusted_prefix.ends_with('\\') {
        trusted_prefix.push('\\');
    }
    if norm_client.starts_with(&trusted_prefix) {
        return true;
    }

    if allow_dev_sibling && let Some(svc_dir) = service_exe_dir {
        let mut dev_prefix = normalize_win_path(svc_dir);
        if !dev_prefix.ends_with('\\') {
            dev_prefix.push('\\');
        }
        return norm_client.starts_with(&dev_prefix);
    }

    false
}

#[allow(dead_code)]
pub struct ServiceRuntime {
    pub journal_path: PathBuf,
    pub opcodes_path: PathBuf,
    pub journal: StateJournal,
    pub headphone: HeadphoneState,
    pub overdrive: OverdriveEngine,
    pub automation: AudioAutomationConfig,
    pub host_eq: HostEqConfig,
    pub in_match_mode: bool,
    #[cfg(windows)]
    shmem_host: Option<crate::apo_bind::ApoShmemHost>,
}

#[allow(dead_code)]
impl ServiceRuntime {
    pub fn load(journal_path: &Path, opcodes_path: &Path) -> Self {
        let journal = StateJournal::load(journal_path).unwrap_or_default();
        Self {
            journal_path: journal_path.to_path_buf(),
            opcodes_path: opcodes_path.to_path_buf(),
            journal,
            headphone: HeadphoneState::default(),
            overdrive: OverdriveEngine::new(),
            automation: AudioAutomationConfig::default(),
            host_eq: HostEqConfig::default(),
            in_match_mode: false,
            #[cfg(windows)]
            shmem_host: None,
        }
    }

    pub fn effective_bs2b(&self) -> max5s_dsp::bs2b::Bs2bPreset {
        if self.in_match_mode {
            max5s_dsp::bs2b::Bs2bPreset::Off
        } else {
            self.host_eq.bs2b
        }
    }

    pub fn attach_shmem_host(&mut self) {
        #[cfg(windows)]
        {
            self.shmem_host = crate::apo_bind::ApoShmemHost::create().ok();
            self.publish_shmem_control();
        }
    }

    fn publish_shmem_control(&mut self) {
        #[cfg(windows)]
        {
            let (low_db, high_db) = self.host_eq.loudness_shelves_db();
            let eff_bs2b = self.effective_bs2b();
            let snap = max5s_dsp::shmem::ControlSnapshot {
                enabled: self.host_eq.enabled,
                preamp_db: self.host_eq.manual_preamp_db.unwrap_or(0.0),
                acoustic_drive_db: self.overdrive.telemetry.acoustic_drive_db as f64,
                bands: self.host_eq.bands,
                bs2b_preset: eff_bs2b.to_u8(),
                loudness_enabled: self.host_eq.loudness_enabled,
                loudness_low_db: low_db,
                loudness_high_db: high_db,
                trim_l_db: self.host_eq.trim_l_db as f64,
                trim_r_db: self.host_eq.trim_r_db as f64,
            };
            if let Some(host) = self.shmem_host.as_mut() {
                host.publish_control(&snap);
            }
        }
    }

    fn count_verified_write_opcodes(&self) -> usize {
        let Ok(raw) = std::fs::read_to_string(&self.opcodes_path) else {
            return 0;
        };
        let Ok(reg) = OpcodeRegistry::from_json_str(&raw) else {
            return 0;
        };
        reg.ug1
            .opcodes
            .values()
            .chain(reg.rcsp.opcodes.values())
            .filter(|entry| !entry.read_only && entry.verified)
            .count()
    }

    fn build_snapshot(&mut self) -> ServiceSnapshot {
        if let Ok(link) = crate::endpoints::detect_hp208_transport() {
            self.headphone.link = link;
        }
        if matches!(
            self.headphone.link,
            max5s_proto::state::TransportLink::Bluetooth
                | max5s_proto::state::TransportLink::BluetoothLeAudio
        ) {
            if let Some(pct) = crate::ax210::query_hp208_pnp_battery_percent() {
                self.headphone.battery_percent = Some(pct);
            }
        } else {
            self.headphone.battery_percent = None;
        }
        self.overdrive.telemetry.wifi_24ghz_risk =
            crate::ax210::query_active_wifi_band().is_24ghz_risk();
        if self.headphone.link == max5s_proto::state::TransportLink::UsbC {
            self.overdrive.telemetry.usb_buffer_ms = crate::overdrive::query_usbc_min_period_ms();
        } else {
            self.overdrive.telemetry.usb_buffer_ms = None;
        }
        ServiceSnapshot {
            headphone: self.headphone.clone(),
            hfp_locked_stereo: self.journal.hfp_disabled,
            apo_bound: !self.journal.endpoint_fx_backups.is_empty(),
            overdrive: self.overdrive.telemetry.clone(),
            automation: self.automation.clone(),
            host_eq: self.host_eq.clone(),
            verified_write_opcodes: self.count_verified_write_opcodes(),
        }
    }

    pub fn handle_request(&mut self, req: IpcRequest) -> IpcResponse {
        match req {
            IpcRequest::GetSnapshot => IpcResponse::Snapshot(Box::new(self.build_snapshot())),
            IpcRequest::RestoreDefaults => match crate::ax210::restore_all(&self.journal_path) {
                Ok(()) => {
                    self.journal = StateJournal::load(&self.journal_path).unwrap_or_default();
                    let _ = self.overdrive.apply_profile(
                        max5s_ipc::OverdriveProfile::OffStock,
                        &mut self.journal,
                        &self.journal_path,
                    );
                    self.host_eq = HostEqConfig::default();
                    self.in_match_mode = false;
                    self.publish_shmem_control();
                    IpcResponse::Ack(self.headphone.clone())
                }
                Err(e) => IpcResponse::Error(e),
            },
            IpcRequest::SetOverdriveProfile(prof) => {
                match self
                    .overdrive
                    .apply_profile(prof, &mut self.journal, &self.journal_path)
                {
                    Ok(_) => {
                        self.publish_shmem_control();
                        IpcResponse::Ack(self.headphone.clone())
                    }
                    Err(e) => IpcResponse::Error(e),
                }
            }
            IpcRequest::SetAcousticDriveDb(db) => {
                let clamped = clamp_acoustic_drive_db(db);
                self.overdrive.telemetry.acoustic_drive_db = clamped;
                self.publish_shmem_control();
                IpcResponse::Ack(self.headphone.clone())
            }
            IpcRequest::SetAutomationConfig(cfg) => {
                self.automation = cfg;
                IpcResponse::Ack(self.headphone.clone())
            }
            IpcRequest::SetHfpStereoLock(enable) => {
                match crate::ax210::set_hfp_stereo_lock(
                    enable,
                    &mut self.journal,
                    &self.journal_path,
                ) {
                    Ok(()) => IpcResponse::Snapshot(Box::new(self.build_snapshot())),
                    Err(e) => IpcResponse::Error(e),
                }
            }
            IpcRequest::ApplyHostEq(cfg) => {
                self.host_eq = cfg.sanitized();
                self.publish_shmem_control();
                IpcResponse::Ack(self.headphone.clone())
            }
            IpcRequest::NotifyMatchMode(ev) => {
                self.in_match_mode = ev.in_match;
                self.publish_shmem_control();
                let link = crate::endpoints::detect_hp208_transport()
                    .unwrap_or(max5s_proto::state::TransportLink::Disconnected);
                let res = if ev.in_match {
                    MatchModeOrchestrator::on_game_start(
                        &ev.exe_name,
                        link,
                        &mut self.overdrive,
                        &mut self.journal,
                        &self.journal_path,
                    )
                } else {
                    MatchModeOrchestrator::on_game_exit(
                        &ev.exe_name,
                        &mut self.overdrive,
                        &mut self.journal,
                        &self.journal_path,
                    )
                };
                match res {
                    Ok(_) => IpcResponse::Ack(self.headphone.clone()),
                    Err(e) => IpcResponse::Error(e),
                }
            }
            IpcRequest::SendCommand(cmd) => self.dispatch_bt_command(cmd),
        }
    }

    #[cfg(windows)]
    fn dispatch_bt_command(&mut self, cmd: HeadphoneCommand) -> IpcResponse {
        let json = match std::fs::read_to_string(&self.opcodes_path) {
            Ok(s) => s,
            Err(e) => {
                return IpcResponse::Error(format!(
                    "Failed to read {}: {e}",
                    self.opcodes_path.display()
                ));
            }
        };
        let reg = match OpcodeRegistry::from_json_str(&json) {
            Ok(r) => r,
            Err(e) => return IpcResponse::Error(e.to_string()),
        };

        let mut transport = crate::bt_transport::DualBtTransport::new("HP208");
        if matches!(
            crate::endpoints::detect_hp208_transport(),
            Ok(max5s_proto::state::TransportLink::UsbC)
        ) {
            transport.pause_for_usbc();
            return IpcResponse::Error(
                "Bluetooth commands paused while USB-C digital audio is active".to_string(),
            );
        }

        let mut session = crate::bt_transport::BtSession::new(transport, reg, "ug1");
        session.state = self.headphone.clone();

        let res = match cmd {
            HeadphoneCommand::QueryStatus => session.query_status(),
            HeadphoneCommand::SetAnc(mode) => session.set_anc(mode),
            HeadphoneCommand::SetLdac(en) => session.set_ldac(en),
            HeadphoneCommand::SetMultipoint(en) => session.set_multipoint(en),
            HeadphoneCommand::SetGameMode(en) => session.set_game_mode(en),
            HeadphoneCommand::SetSpatialAudio(en) => session.set_spatial_audio(en),
            HeadphoneCommand::SetVoicePrompt(vp) => session.set_voice_prompt(vp),
            HeadphoneCommand::SetOnboardEq(bands) => session.set_onboard_eq(bands),
            HeadphoneCommand::SetButtonRemap {
                left_action,
                right_action,
            } => session.set_button_remap(left_action, right_action),
        };

        match res {
            Ok(()) => {
                self.headphone = session.state;
                IpcResponse::Ack(self.headphone.clone())
            }
            Err(e) => IpcResponse::Error(e),
        }
    }

    #[cfg(not(windows))]
    fn dispatch_bt_command(&mut self, _cmd: HeadphoneCommand) -> IpcResponse {
        let _ = OpcodeRegistry::from_json_str;
        IpcResponse::Error("Bluetooth transport is only supported on Windows 11".to_string())
    }
}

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
fn verify_client_image_path(
    pipe: windows::Win32::Foundation::HANDLE,
    allow_dev_sibling: bool,
) -> Result<(), String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Pipes::GetNamedPipeClientProcessId;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;

    let mut pid = 0u32;
    // SAFETY: Queries client PID and full Win32 executable path with closed process handle.
    let client_path = unsafe {
        GetNamedPipeClientProcessId(pipe, &mut pid).map_err(|e| e.to_string())?;
        let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .map_err(|e| e.to_string())?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let qres = QueryFullProcessImageNameW(
            hproc,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(hproc);
        qres.map_err(|e| e.to_string())?;
        PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]))
    };

    let svc_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    if is_allowed_client_image_path(
        &client_path,
        Path::new(INSTALL_DIR),
        svc_dir.as_deref(),
        allow_dev_sibling,
    ) {
        Ok(())
    } else {
        Err(format!(
            "Rejected pipe client outside trusted install path: {}",
            client_path.display()
        ))
    }
}

#[cfg(windows)]
fn verify_client_admin_or_system(
    pipe: windows::Win32::Foundation::HANDLE,
    allow_dev_sibling: bool,
) -> Result<(), String> {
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

    verify_client_image_path(pipe, allow_dev_sibling)?;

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
pub fn wake_pipe_server() {
    let _ = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(PIPE_NAME);
}

#[cfg(not(windows))]
pub fn wake_pipe_server() {}

#[cfg(windows)]
pub fn run_pipe_server_loop(
    journal_path: &Path,
    opcodes_path: &Path,
    allow_dev_sibling: bool,
    stop_flag: &AtomicBool,
) -> Result<(), String> {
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

    let mut runtime = ServiceRuntime::load(journal_path, opcodes_path);
    runtime.attach_shmem_host();

    let sddl_h = HSTRING::from(PIPE_SDDL);
    let mut sd = PSECURITY_DESCRIPTOR::default();

    // SAFETY: Win32 SDDL conversion, Named Pipe creation, and explicit handle/SD cleanup per loop iteration.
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

        while !stop_flag.load(Ordering::Acquire) {
            let _ = ConnectNamedPipe(pipe, None);
            if stop_flag.load(Ordering::Acquire) {
                let _ = DisconnectNamedPipe(pipe);
                break;
            }

            let mut buf = [0u8; 4096];
            let mut read = 0u32;
            if ReadFile(pipe, Some(&mut buf), Some(&mut read), None).is_ok() && read > 0 {
                let authorized = verify_client_admin_or_system(pipe, allow_dev_sibling);
                let resp = match authorized {
                    Err(reason) => IpcResponse::Error(reason),
                    Ok(()) => {
                        let req_str = String::from_utf8_lossy(&buf[..read as usize]);
                        match serde_json::from_str::<IpcRequest>(&req_str) {
                            Ok(req) => runtime.handle_request(req),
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
        }

        let _ = CloseHandle(pipe);
    }

    Ok(())
}

#[cfg(not(windows))]
pub fn run_pipe_server_loop(
    _journal_path: &Path,
    _opcodes_path: &Path,
    _allow_dev_sibling: bool,
    _stop_flag: &AtomicBool,
) -> Result<(), String> {
    Err("Named pipe server is only supported on Windows".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_install_dir_and_dev_sibling_boundaries() {
        let install = Path::new(INSTALL_DIR);
        let dev = Path::new(r"C:\repo\target\release");

        assert!(is_allowed_client_image_path(
            Path::new(r"C:\Program Files\Max5sStudio\max5s-ui.exe"),
            install,
            Some(dev),
            false
        ));
        assert!(!is_allowed_client_image_path(
            Path::new(r"C:\Users\Public\evil.exe"),
            install,
            Some(dev),
            true
        ));
        assert!(!is_allowed_client_image_path(
            Path::new(r"C:\repo\target\release\max5s-cli.exe"),
            install,
            Some(dev),
            false
        ));
        assert!(is_allowed_client_image_path(
            Path::new(r"C:\repo\target\release\max5s-cli.exe"),
            install,
            Some(dev),
            true
        ));
        assert!(!is_allowed_client_image_path(
            Path::new(r"C:\Program Files\Max5sStudio\..\evil.exe"),
            install,
            None,
            false
        ));
    }

    #[test]
    fn runtime_handles_snapshot_overdrive_and_blocks_unverified_writes() {
        let dir = std::env::temp_dir().join("max5s_runtime_test");
        let _ = std::fs::create_dir_all(&dir);
        let jpath = dir.join("state_journal.json");
        let oppath = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/hp208_opcodes.json");

        let mut rt = ServiceRuntime::load(&jpath, &oppath);
        match rt.handle_request(IpcRequest::SetAcousticDriveDb(12.0)) {
            IpcResponse::Ack(_) => assert_eq!(rt.overdrive.telemetry.acoustic_drive_db, 6.0),
            other => panic!("unexpected response: {other:?}"),
        }
        match rt.handle_request(IpcRequest::SendCommand(HeadphoneCommand::SetLdac(true))) {
            IpcResponse::Error(e) => {
                assert!(e.contains("not verified") || e.contains("USB-C"));
            }
            other => panic!("unverified command must be blocked: {other:?}"),
        }
        let _ = std::fs::remove_file(&jpath);
    }

    #[test]
    fn runtime_applies_sanitized_host_eq_and_match_mode_bypasses_bs2b() {
        let dir = std::env::temp_dir().join("max5s_runtime_eq_test");
        let _ = std::fs::create_dir_all(&dir);
        let jpath = dir.join("state_journal.json");
        let oppath = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/hp208_opcodes.json");

        let mut rt = ServiceRuntime::load(&jpath, &oppath);
        let mut cfg = HostEqConfig {
            bs2b: max5s_dsp::bs2b::Bs2bPreset::ChuMoy700Hz60dB,
            loudness_enabled: true,
            loudness_ref_vol: 0.05,
            trim_l_db: 12.0,
            trim_r_db: -15.0,
            ..Default::default()
        };
        cfg.bands[0].gain_db = 40.0;
        assert!(matches!(
            rt.handle_request(IpcRequest::ApplyHostEq(Box::new(cfg))),
            IpcResponse::Ack(_)
        ));
        assert_eq!(rt.host_eq.loudness_ref_vol, 0.25);
        assert_eq!(rt.host_eq.trim_l_db, 6.0);
        assert_eq!(rt.host_eq.trim_r_db, -6.0);
        assert_eq!(rt.host_eq.bands[0].gain_db, 18.0);
        assert_eq!(
            rt.effective_bs2b(),
            max5s_dsp::bs2b::Bs2bPreset::ChuMoy700Hz60dB
        );

        let _ = rt.handle_request(IpcRequest::NotifyMatchMode(max5s_ipc::MatchModeEvent {
            in_match: true,
            exe_name: "VALORANT-Win64-Shipping.exe".to_string(),
        }));
        assert_eq!(rt.effective_bs2b(), max5s_dsp::bs2b::Bs2bPreset::Off);

        let _ = rt.handle_request(IpcRequest::NotifyMatchMode(max5s_ipc::MatchModeEvent {
            in_match: false,
            exe_name: "VALORANT-Win64-Shipping.exe".to_string(),
        }));
        assert_eq!(
            rt.effective_bs2b(),
            max5s_dsp::bs2b::Bs2bPreset::ChuMoy700Hz60dB
        );
        let _ = std::fs::remove_file(&jpath);
    }

    #[cfg(windows)]
    #[test]
    fn sddl_strings_parse_and_free_cleanly() {
        use max5s_ipc::{SHMEM_CONTROL_SDDL, SHMEM_TELEMETRY_SDDL};
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        use windows::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows::Win32::Security::PSECURITY_DESCRIPTOR;
        use windows::core::HSTRING;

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
