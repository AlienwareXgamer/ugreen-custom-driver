mod apo_bind;
mod audio_calibrator;
mod auto_ldac;
mod ax210;
mod bt_scan;
mod bt_transport;
mod btsnoop;
#[cfg(test)]
mod chaos_tests;
mod diag_bundle;
mod drift_guard;
mod endpoints;
mod etw_orchestrator;
mod guardrails;
mod overdrive;
mod pipe_server;
mod service;
mod smart_anc;
mod voice_shield;

use clap::{Parser, Subcommand};
use max5s_ipc::StateJournal;
use max5s_proto::opcodes::OpcodeRegistry;
use max5s_proto::state::AncMode;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "max5s-svc",
    about = "Ugreen custom Driver (HP208) service & hardware control CLI"
)]
struct Cli {
    #[arg(long, default_value = "state_journal.json")]
    journal: PathBuf,

    #[arg(long, default_value = "config/hp208_opcodes.json")]
    opcodes: PathBuf,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Read-only scan of paired Bluetooth Classic (RFCOMM), BLE (GATT), and Core Audio endpoints
    BtScan,
    /// Decode an Android btsnoop_hci.log capture for UGREEN UG1 and JieLi RCSP frames
    DecodeBtsnoop {
        path: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        /// Also print raw ATT / RFCOMM payloads (automatically shown if 0 known frames match)
        #[arg(long)]
        dump_raw: bool,
    },
    /// Run the Windows Service (or --console for foreground testing)
    RunService {
        #[arg(long)]
        console: bool,
    },
    /// Check Intel AX210 Wi-Fi band, USB power, AVRCP, and PnP battery telemetry
    Ax210Check,
    /// Toggle reversible AVRCP DisableAbsoluteVolume in HKLM
    AvrcpAbsVol {
        #[arg(long)]
        disable: bool,
    },
    /// Toggle reversible Intel USB\VID_8087 EnhancedPowerManagementEnabled=0
    Ax210Power {
        #[arg(long)]
        disable_sleep: bool,
    },
    /// Read HP208 battery percentage from PnP devnode fallback
    Battery,
    /// Toggle reversible HFP Stereo-Lock (disable/enable Hands-Free Profile)
    HfpLock {
        #[arg(long)]
        enable: bool,
    },
    /// Set ANC mode on HP208 (off | transparency | adaptive | 1..5)
    SetAnc { mode: String },
    /// Enable or disable LDAC in HP208 firmware (on | off)
    SetLdac { state: String },
    /// Enable or disable 0.08s Game Mode (on | off)
    SetGameMode { state: String },
    /// Flatten 8-band onboard EQ to 0 dB
    SetEqFlat,
    /// Atomically restore all OS/registry/HFP changes from state_journal.json
    Restore,
    /// Show EFX sAPO binding & audiodg.exe watchdog status
    ApoStatus,
    /// Bind Ugreen EFX sAPO reversibly to active HP208 BT/USB-C endpoints (composite15 | split1314 | classic7)
    ApoBind {
        #[arg(long, default_value = "composite15")]
        slot: String,
        #[arg(long)]
        tier1_testing: bool,
    },
    /// Unbind EFX sAPO and restore journaled endpoint FxProperties
    ApoUnbind,
    /// Set Audio Overdrive profile (off | hires990 | gaming)
    Overdrive { profile: String },
    /// Simulate Valorant ETW Match Mode Enter/Exit orchestration
    SimulateMatch {
        action: String,
        #[arg(long, default_value = "VALORANT-Win64-Shipping.exe")]
        exe: String,
    },
    /// Run stepped-sine digital loopback transfer calibration
    AudioCalibrate,
    /// Audit Windows Update / driver drift passively
    HealthCheck,
    /// Heal auto-healable drift items atomically
    Heal,
    /// Export privacy-redacted diagnostic bundle
    ExportDiagnostics {
        #[arg(long)]
        out: PathBuf,
    },
}

fn main() {
    let cli = Cli::parse();
    let res = match cli.command {
        Commands::BtScan => bt_scan::run_bt_scan(),
        Commands::DecodeBtsnoop {
            path,
            out,
            dump_raw,
        } => btsnoop::run_decode_btsnoop(&path, out.as_deref(), dump_raw),
        Commands::RunService { console } => {
            service::run_service_main(console, &cli.journal, &cli.opcodes)
        }
        Commands::Ax210Check => {
            let report = ax210::check_ax210_hygiene();
            let link = endpoints::detect_hp208_transport()
                .unwrap_or(max5s_proto::state::TransportLink::Disconnected);
            let usbc_ms = overdrive::query_usbc_min_period_ms();
            println!("=== Intel AX210 & HP208 Hygiene ===");
            println!("Active HP208 Link: {link:?}");
            println!(
                "HP208 PnP Battery: {}",
                report
                    .hp208_pnp_battery_percent
                    .map(|p| format!("{p}%"))
                    .unwrap_or_else(|| "Unavailable (disconnected)".to_string())
            );
            println!(
                "USB-C IAudioClient3 Min Period: {}",
                usbc_ms
                    .map(|m| format!("{m:.2} ms"))
                    .unwrap_or_else(|| "N/A (not on usbaudio2.sys USB-C)".to_string())
            );
            println!(
                "AVRCP DisableAbsoluteVolume: {}",
                report.avrcp_abs_vol_disabled
            );
            println!(
                "Wi-Fi Band ({:?}): {}",
                report.wifi_band, report.wifi_band_note
            );
            println!(
                "USB Sleep Disabled (VID_8087): {:?} ({} node(s)) -- {}",
                report.usb_power_sleep_disabled, report.usb_power_nodes, report.usb_power_note
            );
            Ok(())
        }
        Commands::AvrcpAbsVol { disable } => {
            let mut journal = StateJournal::load(&cli.journal).unwrap_or_default();
            ax210::set_avrcp_disable_absolute_volume(disable, &mut journal, &cli.journal).map(
                |()| {
                    println!(
                        "AVRCP DisableAbsoluteVolume set to {} (journaled).",
                        u8::from(disable)
                    );
                },
            )
        }
        Commands::Ax210Power { disable_sleep } => {
            let mut journal = StateJournal::load(&cli.journal).unwrap_or_default();
            ax210::set_ax210_usb_power_hygiene(disable_sleep, &mut journal, &cli.journal).map(
                |()| {
                    println!(
                        "Intel VID_8087 USB power sleep disabled={disable_sleep} (journaled)."
                    );
                },
            )
        }
        Commands::Battery => {
            match ax210::query_hp208_pnp_battery_percent() {
                Some(pct) => println!("HP208 PnP Battery: {pct}%"),
                None => println!("HP208 PnP Battery: Unavailable (connect HP208 over Bluetooth)"),
            }
            Ok(())
        }
        Commands::HfpLock { enable } => {
            let mut journal = StateJournal::load(&cli.journal).unwrap_or_default();
            ax210::set_hfp_stereo_lock(enable, &mut journal, &cli.journal)
        }
        Commands::SetAnc { mode } => run_bt_cmd(&cli.opcodes, |session| {
            let parsed = match mode.to_ascii_lowercase().as_str() {
                "off" => AncMode::Off,
                "transparency" => AncMode::Transparency,
                "adaptive" => AncMode::Adaptive,
                other => {
                    let lvl: u8 = other
                        .parse()
                        .map_err(|_| format!("invalid ANC mode '{other}'"))?;
                    AncMode::Manual(lvl)
                }
            };
            session.set_anc(parsed)
        }),
        Commands::SetLdac { state } => run_bt_cmd(&cli.opcodes, |session| {
            session.set_ldac(parse_on_off(&state)?)
        }),
        Commands::SetGameMode { state } => run_bt_cmd(&cli.opcodes, |session| {
            session.set_game_mode(parse_on_off(&state)?)
        }),
        Commands::SetEqFlat => run_bt_cmd(&cli.opcodes, |session| session.set_onboard_eq([0; 8])),
        Commands::Restore => ax210::restore_all(&cli.journal),
        Commands::ApoStatus => {
            let journal = StateJournal::load(&cli.journal).unwrap_or_default();
            println!("=== EFX sAPO & audiodg.exe Watchdog Status ===");
            println!(
                "Backed up FxProperties entries: {}",
                journal.endpoint_fx_backups.len()
            );
            println!(
                "Watchdog policy: {} faults / {}s -> auto-restore",
                apo_bind::MAX_FAULTS_IN_WINDOW,
                apo_bind::FAULT_WINDOW.as_secs()
            );
            match apo_bind::read_live_apo_telemetry() {
                Some((hb, pl, pr, clips)) => println!(
                    "Live APO Telemetry: heartbeat={hb}, peak_l={pl:.3}, peak_r={pr:.3}, clipper_hits={clips}"
                ),
                None => println!(
                    "Live APO Telemetry: shared memory offline (service / playback inactive)"
                ),
            }
            Ok(())
        }
        Commands::ApoBind {
            slot,
            tier1_testing,
        } => apo_bind::ApoSlotStrategy::parse(&slot).and_then(|strat| {
            let mut journal = StateJournal::load(&cli.journal).unwrap_or_default();
            let bound =
                apo_bind::bind_hp208_endpoints(strat, tier1_testing, &mut journal, &cli.journal)?;
            println!("Bound Max5s EFX sAPO ({strat:?}) to: {bound:?}");
            Ok(())
        }),
        Commands::ApoUnbind => {
            let mut journal = StateJournal::load(&cli.journal).unwrap_or_default();
            apo_bind::restore_endpoint_fx_backups(&journal);
            journal.endpoint_fx_backups.clear();
            journal
                .save_atomic(&cli.journal)
                .map_err(|e| e.to_string())
                .map(|()| println!("Restored endpoint FxProperties from state journal."))
        }
        Commands::Overdrive { profile } => {
            let parsed = match profile.to_ascii_lowercase().as_str() {
                "off" | "stock" => Ok(max5s_ipc::OverdriveProfile::OffStock),
                "hires990" | "990" => Ok(max5s_ipc::OverdriveProfile::HiRes990k),
                "gaming" | "lowlatency" => Ok(max5s_ipc::OverdriveProfile::LowLatencyGaming),
                other => Err(format!(
                    "invalid overdrive profile '{other}' (expected off | hires990 | gaming)"
                )),
            };
            parsed.and_then(|p| {
                let mut journal = StateJournal::load(&cli.journal).unwrap_or_default();
                let mut engine = overdrive::OverdriveEngine::new();
                let t = engine.apply_profile(p, &mut journal, &cli.journal)?;
                println!(
                    "Overdrive Profile: {:?} | +6dB Headroom: {} | USB-C Buffer ms: {:?}",
                    t.profile, t.headroom_6db_unlocked, t.usb_buffer_ms
                );
                Ok(())
            })
        }
        Commands::SimulateMatch { action, exe } => {
            let mut journal = StateJournal::load(&cli.journal).unwrap_or_default();
            let mut engine = overdrive::OverdriveEngine::new();
            let link = endpoints::detect_hp208_transport()
                .unwrap_or(max5s_proto::state::TransportLink::Bluetooth);
            match action.to_ascii_lowercase().as_str() {
                "enter" => etw_orchestrator::MatchModeOrchestrator::on_game_start(
                    &exe,
                    link,
                    &mut engine,
                    &mut journal,
                    &cli.journal,
                )
                .map(|tr| println!("Match Enter ({link:?}): {tr:?}")),
                "exit" => etw_orchestrator::MatchModeOrchestrator::on_game_exit(
                    &exe,
                    &mut engine,
                    &mut journal,
                    &cli.journal,
                )
                .map(|tr| println!("Match Exit: {tr:?}")),
                other => Err(format!("expected 'enter' or 'exit', got '{other}'")),
            }
        }
        Commands::AudioCalibrate => {
            let mut engine = max5s_dsp::peq::PeqEngine::new(48000.0);
            let report = audio_calibrator::run_digital_loopback_sweep(&mut engine, 48000.0);
            println!("=== Studio Loopback Transfer Calibration (48 kHz) ===");
            for p in &report.points {
                println!(
                    "  {:>6.0} Hz | target={:+.2} dB | measured={:+.4} dB | err={:+.4} dB",
                    p.freq_hz, p.target_db, p.measured_db, p.error_db
                );
            }
            println!(
                "Max |err|: {:.4} dB | Limiter Pumping: {} | NaN Faults: {} | Result: {}",
                report.max_abs_error_db,
                report.limiter_pumping_detected,
                report.nan_faults,
                if report.passed { "PASS" } else { "FAIL" }
            );
            Ok(())
        }
        Commands::HealthCheck => {
            let journal = StateJournal::load(&cli.journal).unwrap_or_default();
            let report = drift_guard::audit_stack(
                std::path::Path::new(r"C:\Program Files\Max5sStudio\max5s_eq_apo.dll"),
                &journal,
            );
            println!("Drift items: {}", report.items.len());
            for item in &report.items {
                println!(
                    "  [{:?}] {}: {}",
                    item.severity, item.component, item.observed
                );
            }
            Ok(())
        }
        Commands::Heal => {
            let mut journal = StateJournal::load(&cli.journal).unwrap_or_default();
            let report = drift_guard::audit_stack(
                std::path::Path::new(r"C:\Program Files\Max5sStudio\max5s_eq_apo.dll"),
                &journal,
            );
            drift_guard::heal_stack(&report, &mut journal, &cli.journal)
                .map(|healed| println!("Healed {healed} drift item(s)."))
        }
        Commands::ExportDiagnostics { out } => {
            diag_bundle::export_sanitized_diagnostics(&out, &cli.journal)
                .map(|()| println!("Exported sanitized diagnostics to {}", out.display()))
        }
    };

    if let Err(e) = res {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

fn parse_on_off(s: &str) -> Result<bool, String> {
    match s.to_ascii_lowercase().as_str() {
        "on" | "true" | "1" => Ok(true),
        "off" | "false" | "0" => Ok(false),
        _ => Err(format!("expected 'on' or 'off', got '{s}'")),
    }
}

#[cfg(windows)]
fn run_bt_cmd<F>(opcodes_path: &std::path::Path, f: F) -> Result<(), String>
where
    F: FnOnce(&mut bt_transport::BtSession<bt_transport::DualBtTransport>) -> Result<(), String>,
{
    let json = std::fs::read_to_string(opcodes_path)
        .map_err(|e| format!("failed to read {}: {e}", opcodes_path.display()))?;
    let reg = OpcodeRegistry::from_json_str(&json).map_err(|e| e.to_string())?;
    let mut transport = bt_transport::DualBtTransport::new("HP208");
    if matches!(
        endpoints::detect_hp208_transport(),
        Ok(max5s_proto::state::TransportLink::UsbC)
    ) {
        transport.pause_for_usbc();
        return Err("Bluetooth commands paused while USB-C digital audio is active".to_string());
    }
    transport.connect()?;
    let mut session = bt_transport::BtSession::new(transport, reg, "ug1");
    f(&mut session)
}

#[cfg(not(windows))]
fn run_bt_cmd<F>(_opcodes_path: &std::path::Path, _f: F) -> Result<(), String>
where
    F: FnOnce(&mut bt_transport::BtSession<DummyTransport>) -> Result<(), String>,
{
    Err("Bluetooth control is only supported on Windows 11".to_string())
}
