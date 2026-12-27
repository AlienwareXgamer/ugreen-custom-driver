use clap::{Parser, Subcommand};
use max5s_dsp::autoeq::parse_autoeq_txt;
use max5s_dsp::peq::PeqEngine;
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
    Eq {
        #[command(subcommand)]
        action: EqAction,
    },
}

#[derive(Subcommand)]
enum DeviceAction {
    /// Validate a schema_version=2 multi-vendor device profile JSON file
    Validate { path: PathBuf },
}

#[derive(Subcommand)]
enum EqAction {
    /// Validate an AutoEQ / Equalizer APO .txt preset for finite bounds and soft-clip safety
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

    if let Commands::Eq {
        action: EqAction::Validate { path },
    } = &cli.command
    {
        let Ok(raw) = std::fs::read_to_string(path) else {
            eprintln!("Failed to read {}", path.display());
            std::process::exit(1);
        };
        let preset = parse_autoeq_txt(&raw);
        let bounds_ok = preset.active_count > 0
            && preset.preamp_db.is_finite()
            && (-24.0..=24.0).contains(&preset.preamp_db)
            && preset.bands[..preset.active_count].iter().all(|b| {
                b.freq_hz.is_finite()
                    && (10.0..=22_000.0).contains(&b.freq_hz)
                    && b.q.is_finite()
                    && (0.1..=20.0).contains(&b.q)
                    && b.gain_db.is_finite()
                    && (-24.0..=24.0).contains(&b.gain_db)
            });
        let mut engine = PeqEngine::new(48_000.0);
        engine.set_bands(&preset.bands, Some(preset.preamp_db));
        let mut l = [0.5_f32; 256];
        let mut r = [-0.5_f32; 256];
        let m = engine.process_stereo_f32_with_metrics(&mut l, &mut r);
        let dsp_ok =
            m.peak_l.is_finite() && m.peak_r.is_finite() && m.peak_l <= 0.99 && m.peak_r <= 0.99;

        if bounds_ok && dsp_ok {
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "valid": true,
                        "active_bands": preset.active_count,
                        "preamp_db": preset.preamp_db
                    })
                );
            } else {
                println!(
                    "VALID EQ preset: {} bands, Preamp {:.2} dB (peak {:.3})",
                    preset.active_count,
                    preset.preamp_db,
                    m.peak_l.max(m.peak_r)
                );
            }
            return;
        }
        eprintln!("INVALID EQ preset {}", path.display());
        std::process::exit(1);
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
        Commands::Device { .. } | Commands::Eq { .. } => unreachable!(),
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
