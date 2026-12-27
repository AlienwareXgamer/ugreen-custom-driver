use crate::{dwm_tray, ipc_client};
use eframe::egui;
use max5s_ipc::{IpcRequest, IpcResponse};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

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
}

/// Non-blocking background worker executing Named Pipe IPC and `max5s-svc.exe` CLI tasks
/// off the `egui` render thread, waking the UI exactly once per completed response (`0 Hz` idle).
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
                        let (success, output) = match Command::new(&exe).args(&args).output() {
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
        let _ = self.tx.send(WorkerTask::RunSvcCli {
            label: label.into(),
            args: args.iter().map(|s| (*s).to_string()).collect(),
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_spawns_and_shuts_down_cleanly() {
        let w = UiWorker::spawn(None);
        assert!(w.poll_results().is_empty());
        drop(w);
    }
}
