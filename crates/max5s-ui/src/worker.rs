use crate::{dwm_tray, ipc_client};
use eframe::egui;
use max5s_ipc::{INSTALL_DIR, IpcRequest, IpcResponse};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn hidden_cmd(program: impl AsRef<std::ffi::OsStr>) -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(not(windows))]
fn hidden_cmd(program: impl AsRef<std::ffi::OsStr>) -> Command {
    Command::new(program)
}

const RUN_REG_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "Max5sStudioTray";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComplianceSnapshot {
    pub checked: bool,
    pub secure_boot_enabled: Option<bool>,
    pub testsigning_on: Option<bool>,
    pub hvci_enabled: Option<bool>,
    pub unsigned_sys_count: usize,
    pub apo_dll_present: bool,
    pub vanguard_status: String,
}

pub enum WorkerTask {
    Ipc {
        label: String,
        req: IpcRequest,
        refresh_after_ack: bool,
    },
    RunSvcCli {
        label: String,
        args: Vec<String>,
    },
    RunComplianceCheck,
    QueryAutoStart,
    SetAutoStart(bool),
    Shutdown,
}

pub enum WorkerResult {
    Ipc {
        label: String,
        result: Result<IpcResponse, String>,
    },
    CliOutput {
        label: String,
        success: bool,
        output: String,
    },
    Compliance(ComplianceSnapshot),
    AutoStartState {
        enabled: bool,
        status: Option<String>,
    },
}

/// Non-blocking background worker executing Named Pipe IPC, `max5s-svc.exe` CLI tasks,
/// and read-only OS attestation checks off the `egui` render thread (`0 Hz` idle).
pub struct UiWorker {
    tx: Sender<WorkerTask>,
    rx: Receiver<WorkerResult>,
    handle: Option<JoinHandle<()>>,
}

impl UiWorker {
    pub fn spawn(ctx: Option<egui::Context>) -> Self {
        let (task_tx, task_rx) = mpsc::channel::<WorkerTask>();
        let (res_tx, res_rx) = mpsc::channel::<WorkerResult>();

        let handle = thread::spawn(move || {
            while let Ok(task) = task_rx.recv() {
                match task {
                    WorkerTask::Shutdown => break,
                    WorkerTask::Ipc {
                        label,
                        req,
                        refresh_after_ack,
                    } => {
                        let res = ipc_client::send_ipc_request(&req);
                        let should_refresh =
                            refresh_after_ack && matches!(res, Ok(IpcResponse::Ack(_)));
                        let _ = res_tx.send(WorkerResult::Ipc { label, result: res });
                        if should_refresh {
                            let snap_res = ipc_client::send_ipc_request(&IpcRequest::GetSnapshot);
                            let _ = res_tx.send(WorkerResult::Ipc {
                                label: "State Sync".to_string(),
                                result: snap_res,
                            });
                        }
                        if let Some(ref c) = ctx {
                            c.request_repaint();
                        }
                    }
                    WorkerTask::RunSvcCli { label, args } => {
                        let exe = dwm_tray::resolve_sibling_svc_exe();
                        let (success, output) = match hidden_cmd(&exe).args(&args).output() {
                            Ok(out) => {
                                let stdout = String::from_utf8_lossy(&out.stdout);
                                let stderr = String::from_utf8_lossy(&out.stderr);
                                (
                                    out.status.success(),
                                    format!("{stdout}{stderr}").trim().to_string(),
                                )
                            }
                            Err(e) => (false, format!("Failed to invoke {}: {e}", exe.display())),
                        };
                        let _ = res_tx.send(WorkerResult::CliOutput {
                            label,
                            success,
                            output,
                        });
                        if let Some(ref c) = ctx {
                            c.request_repaint();
                        }
                    }
                    WorkerTask::RunComplianceCheck => {
                        let comp = collect_compliance_snapshot();
                        let _ = res_tx.send(WorkerResult::Compliance(comp));
                        if let Some(ref c) = ctx {
                            c.request_repaint();
                        }
                    }
                    WorkerTask::QueryAutoStart => {
                        let enabled = query_auto_start_enabled();
                        let _ = res_tx.send(WorkerResult::AutoStartState {
                            enabled,
                            status: None,
                        });
                        if let Some(ref c) = ctx {
                            c.request_repaint();
                        }
                    }
                    WorkerTask::SetAutoStart(enable) => {
                        let (enabled, msg) = apply_auto_start(enable);
                        let _ = res_tx.send(WorkerResult::AutoStartState {
                            enabled,
                            status: Some(msg),
                        });
                        if let Some(ref c) = ctx {
                            c.request_repaint();
                        }
                    }
                }
            }
        });

        Self {
            tx: task_tx,
            rx: res_rx,
            handle: Some(handle),
        }
    }

    pub fn send_ipc(&self, label: impl Into<String>, req: IpcRequest, refresh_after_ack: bool) {
        let _ = self.tx.send(WorkerTask::Ipc {
            label: label.into(),
            req,
            refresh_after_ack,
        });
    }

    pub fn run_svc_cli(&self, label: impl Into<String>, args: &[&str]) {
        self.run_svc_cli_owned(label, args.iter().map(|s| (*s).to_string()).collect());
    }

    pub fn run_svc_cli_owned(&self, label: impl Into<String>, args: Vec<String>) {
        let _ = self.tx.send(WorkerTask::RunSvcCli {
            label: label.into(),
            args,
        });
    }

    pub fn run_compliance_check(&self) {
        let _ = self.tx.send(WorkerTask::RunComplianceCheck);
    }

    pub fn query_auto_start(&self) {
        let _ = self.tx.send(WorkerTask::QueryAutoStart);
    }

    pub fn set_auto_start(&self, enable: bool) {
        let _ = self.tx.send(WorkerTask::SetAutoStart(enable));
    }

    pub fn poll_results(&self) -> Vec<WorkerResult> {
        let mut out = Vec::new();
        while let Ok(item) = self.rx.try_recv() {
            out.push(item);
        }
        out
    }
}

impl Drop for UiWorker {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerTask::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Parses `reg.exe query ... /v <value_name>` output into `Some(bool)` without panics.
pub fn parse_reg_dword_bool(output: &str, value_name: &str) -> Option<bool> {
    for line in output.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() >= 3
            && tokens[0].eq_ignore_ascii_case(value_name)
            && tokens[1].eq_ignore_ascii_case("REG_DWORD")
        {
            let raw = tokens[2].trim();
            let parsed =
                if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    raw.parse::<u32>().ok()
                };
            if let Some(val) = parsed {
                return Some(val != 0);
            }
        }
    }
    None
}

fn collect_compliance_snapshot() -> ComplianceSnapshot {
    let secure_boot_enabled = query_reg_dword_bool(
        r"HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot\State",
        "UEFISecureBootEnabled",
    );
    let testsigning_on = query_testsigning_on();
    let hvci_enabled = query_reg_dword_bool(
        r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
        "Enabled",
    );

    let install_path = Path::new(INSTALL_DIR);
    let mut unsigned_sys_count = 0usize;
    if let Ok(entries) = std::fs::read_dir(install_path) {
        for entry in entries.flatten() {
            if entry
                .path()
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("sys"))
            {
                unsigned_sys_count += 1;
            }
        }
    }
    let apo_dll_present = install_path.join("max5s_eq_apo.dll").is_file();
    let vanguard_status = query_vanguard_status();

    ComplianceSnapshot {
        checked: true,
        secure_boot_enabled,
        testsigning_on,
        hvci_enabled,
        unsigned_sys_count,
        apo_dll_present,
        vanguard_status,
    }
}

#[cfg(windows)]
fn query_auto_start_enabled() -> bool {
    let hkcu = hidden_cmd("reg.exe")
        .args(["query", RUN_REG_KEY, "/v", RUN_VALUE_NAME])
        .output()
        .is_ok_and(|o| o.status.success());
    if hkcu {
        return true;
    }
    hidden_cmd("schtasks.exe")
        .args(["/Query", "/TN", RUN_VALUE_NAME, "/FO", "LIST"])
        .output()
        .is_ok_and(|o| {
            o.status.success()
                && !String::from_utf8_lossy(&o.stdout)
                    .to_ascii_uppercase()
                    .contains("DISABLED")
        })
}

#[cfg(not(windows))]
fn query_auto_start_enabled() -> bool {
    false
}

#[cfg(windows)]
fn apply_auto_start(enable: bool) -> (bool, String) {
    if enable {
        let exe = std::env::current_exe()
            .ok()
            .unwrap_or_else(|| Path::new(INSTALL_DIR).join("max5s-ui.exe"));
        let cmd_val = format!("\"{}\" --minimized", exe.display());
        let ok = hidden_cmd("reg.exe")
            .args([
                "add",
                RUN_REG_KEY,
                "/v",
                RUN_VALUE_NAME,
                "/t",
                "REG_SZ",
                "/d",
                &cmd_val,
                "/f",
            ])
            .output()
            .is_ok_and(|o| o.status.success());
        if ok {
            (true, "Auto-start enabled (HKCU Run, minimized)".to_string())
        } else {
            (
                query_auto_start_enabled(),
                "Failed to enable HKCU Run auto-start".to_string(),
            )
        }
    } else {
        let _ = hidden_cmd("reg.exe")
            .args(["delete", RUN_REG_KEY, "/v", RUN_VALUE_NAME, "/f"])
            .output();
        let _ = hidden_cmd("schtasks.exe")
            .args(["/Change", "/TN", RUN_VALUE_NAME, "/DISABLE"])
            .output();
        let still_on = query_auto_start_enabled();
        if !still_on {
            (false, "Auto-start disabled cleanly".to_string())
        } else {
            (
                true,
                "Disabled HKCU Run; run elevated to disable Max5sStudioTray scheduled task"
                    .to_string(),
            )
        }
    }
}

#[cfg(not(windows))]
fn apply_auto_start(enable: bool) -> (bool, String) {
    (enable, "Auto-start is Windows-only".to_string())
}

#[cfg(windows)]
fn query_reg_dword_bool(key: &str, value_name: &str) -> Option<bool> {
    let out = hidden_cmd("reg.exe")
        .args(["query", key, "/v", value_name])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_reg_dword_bool(&text, value_name)
}

#[cfg(not(windows))]
fn query_reg_dword_bool(_key: &str, _value_name: &str) -> Option<bool> {
    None
}

#[cfg(windows)]
fn query_testsigning_on() -> Option<bool> {
    let out = hidden_cmd("reg.exe")
        .args([
            "query",
            r"HKLM\SYSTEM\CurrentControlSet\Control",
            "/v",
            "SystemStartOptions",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if text.contains("REG_SZ") {
        Some(text.to_ascii_uppercase().contains("TESTSIGNING"))
    } else {
        None
    }
}

#[cfg(not(windows))]
fn query_testsigning_on() -> Option<bool> {
    None
}

#[cfg(windows)]
fn query_vanguard_status() -> String {
    let Ok(out) = hidden_cmd("sc.exe").args(["query", "vgk"]).output() else {
        return "Query Unavailable".to_string();
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .to_ascii_uppercase();
    if text.contains("RUNNING") {
        "Running (vgk.sys)".to_string()
    } else if text.contains("STOPPED") {
        "Stopped (Installed)".to_string()
    } else {
        "Not Installed".to_string()
    }
}

#[cfg(not(windows))]
fn query_vanguard_status() -> String {
    "Windows Only".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_spawns_and_shuts_down_cleanly() {
        let w = UiWorker::spawn(None);
        assert!(w.poll_results().is_empty());
        drop(w);
    }

    #[test]
    fn reg_dword_parser_handles_hex_and_missing_values() {
        let sample_on = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State\r\n    UEFISecureBootEnabled    REG_DWORD    0x1\r\n";
        assert_eq!(
            parse_reg_dword_bool(sample_on, "UEFISecureBootEnabled"),
            Some(true)
        );
        let sample_off = "    Enabled    REG_DWORD    0x0\r\n";
        assert_eq!(parse_reg_dword_bool(sample_off, "Enabled"), Some(false));
        assert_eq!(
            parse_reg_dword_bool("ERROR: unable to find", "Enabled"),
            None
        );
    }
}
