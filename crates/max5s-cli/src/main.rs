use clap::{Parser, Subcommand};
use max5s_ipc::{IpcRequest, IpcResponse, OverdriveProfile, PIPE_NAME};
use max5s_proto::sdk::validate_device_profile_v2;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::PathBuf;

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
    Overdrive {
        profile: String,
    },
    Restore,
    Device {
        #[command(subcommand)]
        action: DeviceAction,
    },
}

#[derive(Subcommand)]
enum DeviceAction {
    /// Validate a schema_version=2 multi-vendor device profile JSON file
    Validate { path: PathBuf },
}

fn main() {
    let cli = Cli::parse();

    if let Commands::Device {
        action: DeviceAction::Validate { path },
    } = &cli.command
    {
        let Ok(raw) = std::fs::read_to_string(path) else {
            eprintln!("Failed to read {}", path.display());
            std::process::exit(1);
        };
        match validate_device_profile_v2(&raw) {
            Ok(prof) => {
                if cli.json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "valid": true,
                            "vendor": prof.vendor,
                            "model": prof.model,
                            "model_id": prof.model_id,
                            "write_verified": prof.write_verified
                        })
                    );
                } else {
                    println!(
                        "VALID: {} {} ({}) [protocols: {:?}, write_verified: {}]",
                        prof.vendor,
                        prof.model,
                        prof.model_id,
                        prof.transport_protocols,
                        prof.write_verified
                    );
                }
                return;
            }
            Err(e) => {
                if cli.json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "valid": false,
                            "error": e.to_string()
                        })
                    );
                } else {
                    eprintln!("INVALID profile {}: {e}", path.display());
                }
                std::process::exit(1);
            }
        }
    }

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
        Commands::Device { .. } => unreachable!(),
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
