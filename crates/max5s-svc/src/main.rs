mod bt_scan;
mod btsnoop;

use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "max5s-svc",
    about = "Ugreen custom Driver (HP208) service & Phase 0 hardware discovery CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Read-only scan of paired Bluetooth Classic (RFCOMM), BLE (GATT), and Core Audio endpoints
    BtScan,
    /// Decode an Android btsnoop_hci.log capture for UGREEN UG1 and JieLi RCSP frames
    DecodeBtsnoop {
        /// Path to btsnoop_hci.log
        path: PathBuf,
        /// Optional output path to write a generated hp208_opcodes.json
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn main() {
    let cli = Cli::parse();
    let code = match cli.command {
        Commands::BtScan => match bt_scan::run_bt_scan() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("bt-scan error: {e}");
                1
            }
        },
        Commands::DecodeBtsnoop { path, out } => {
            match btsnoop::run_decode_btsnoop(&path, out.as_deref()) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("decode-btsnoop error: {e}");
                    1
                }
            }
        }
    };
    std::process::exit(code);
}
