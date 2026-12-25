use max5s_ipc::{IpcRequest, IpcResponse, PIPE_NAME};
use std::fs::OpenOptions;
use std::io::{Read, Write};

pub fn send_ipc_request(req: &IpcRequest) -> Result<IpcResponse, String> {
    let payload = serde_json::to_vec(req).map_err(|e| e.to_string())?;
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .open(PIPE_NAME)
        .map_err(|e| format!("Service offline ({PIPE_NAME}): {e}"))?;

    pipe.write_all(&payload).map_err(|e| e.to_string())?;
    pipe.flush().map_err(|e| e.to_string())?;

    let mut buf = [0u8; 4096];
    let n = pipe.read(&mut buf).map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("Empty response from max5s-svc".to_string());
    }
    serde_json::from_slice(&buf[..n]).map_err(|e| e.to_string())
}
