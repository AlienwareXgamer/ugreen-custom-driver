use clap::{Parser, Subcommand};
use max5s_ipc::{IpcRequest, IpcResponse, OverdriveProfile, PIPE_NAME};
use std::fs::OpenOptions;
use std::io::{Read, Write};

#[derive(Parser)]
#[command(name = "max5s-cli", about = "Headless CLI for Ugreen custom Driver")]
struct Cli {
    #[arg(long)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Status,
    Overdrive { profile: String },
    Restore,
}

fn main() {
    let cli = Cli::parse();
    let req = match cli.command {
        Commands::Status => IpcRequest::GetSnapshot,
        Commands::Overdrive { profile } => match profile.to_ascii_lowercase().as_str() {
            "off" | "stock" => IpcRequest::SetOverdriveProfile(OverdriveProfile::OffStock),
            "hires" | "hires990" => IpcRequest::SetOverdriveProfile(OverdriveProfile::HiRes990k),
            "gaming" => IpcRequest::SetOverdriveProfile(OverdriveProfile::LowLatencyGaming),
            other => {
                eprintln!("Invalid overdrive profile '{other}'");
                std::process::exit(1);
            }
        },
        Commands::Restore => IpcRequest::RestoreDefaults,
    };

    match send_ipc(&req) {
        Ok(resp) => {
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string())
                );
            } else {
                println!("{resp:?}");
            }
        }
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }
}

fn send_ipc(req: &IpcRequest) -> Result<IpcResponse, String> {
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
    serde_json::from_slice(&buf[..n]).map_err(|e| e.to_string())
}
