//! rodin - Rust Odin protocol implementation for Samsung download mode
//!
//! Based on Thor (C#) and odin4 (C) implementations.

mod ioctl;
mod odin;
mod pit;
mod progress;
mod usb;

use clap::{Parser, Subcommand};
use odin::Odin;
use pit::PitData;
use usb::UsbDevice;

/// Actions that can be executed within a session
#[derive(Clone, Debug)]
enum SessionAction {
    /// Dump and print PIT table
    Pit,
    /// Dump device information
    DeviceInfo,
    /// Dump PIT to file
    DumpPit { output: String },
    /// Flash a file to a partition
    Flash { file: String, partition: Option<String>, lz4: bool },
    /// Flash a tar archive
    FlashTar { tar: String, lz4: bool },
    /// Flash a tar.md5 archive
    FlashTarMd5 { tar: String, lz4: bool },
    /// Erase a partition
    Erase { partition: String, size: u64 },
    /// Factory reset (erase userdata)
    FactoryReset,
    /// Reboot device
    Reboot,
    /// Reboot to download mode
    RebootOdin,
    /// Shutdown device
    Shutdown,
    /// Set flash option
    Option { name: String, value: bool },
    /// Set region code
    SetRegion { code: String },
}

impl std::str::FromStr for SessionAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Parse format: "action?key=value&key=value"
        let (action, params) = if let Some((a, p)) = s.split_once('?') {
            (a, p)
        } else {
            (s, "")
        };

        let mut params: std::collections::HashMap<&str, &str> = params
            .split('&')
            .filter(|p| !p.is_empty())
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k, v))
            .collect();

        match action {
            "pit" => Ok(SessionAction::Pit),
            "device-info" => Ok(SessionAction::DeviceInfo),
            "dump-pit" => {
                let output = params.remove("output").ok_or("missing output")?;
                Ok(SessionAction::DumpPit { output: output.to_string() })
            }
            "flash" => {
                let file = params.remove("file").ok_or("missing file")?;
                let partition = params.remove("partition").map(|s| s.to_string());
                let lz4 = params.remove("lz4").map(|s| s == "true").unwrap_or(true);
                Ok(SessionAction::Flash { file: file.to_string(), partition, lz4 })
            }
            "flash-tar" => {
                let tar = params.remove("tar").ok_or("missing tar")?;
                let lz4 = params.remove("lz4").map(|s| s == "true").unwrap_or(true);
                Ok(SessionAction::FlashTar { tar: tar.to_string(), lz4 })
            }
            "flash-tar-md5" => {
                let tar = params.remove("tar").ok_or("missing tar")?;
                let lz4 = params.remove("lz4").map(|s| s == "true").unwrap_or(true);
                Ok(SessionAction::FlashTarMd5 { tar: tar.to_string(), lz4 })
            }
            "erase" => {
                let partition = params.remove("partition").ok_or("missing partition")?;
                let size: u64 = params.remove("size").ok_or("missing size")?.parse().map_err(|e| format!("parse size: {}", e))?;
                Ok(SessionAction::Erase { partition: partition.to_string(), size })
            }
            "factory-reset" => Ok(SessionAction::FactoryReset),
            "reboot" => Ok(SessionAction::Reboot),
            "reboot-odin" => Ok(SessionAction::RebootOdin),
            "shutdown" => Ok(SessionAction::Shutdown),
            "option" => {
                let name = params.remove("name").ok_or("missing name")?;
                let value = params.remove("value").map(|s| s == "true").unwrap_or(true);
                Ok(SessionAction::Option { name: name.to_string(), value })
            }
            "set-region" => {
                let code = params.remove("code").ok_or("missing code")?;
                Ok(SessionAction::SetRegion { code: code.to_string() })
            }
            _ => Err(format!("unknown action: {} (valid: pit, device-info, dump-pit, flash, flash-tar, flash-tar-md5, erase, factory-reset, reboot, reboot-odin, shutdown, option, set-region)", action)),
        }
    }
}

// ─── CLI ────────────────────────────────────────────────────────────────────

#[derive(Parser)]
#[command(name = "rodin", about = "Rust Odin protocol implementation")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Connect to device and run handshake
    Connect {
        /// Device path (e.g., /dev/bus/usb/003/009)
        #[arg(short, long)]
        device: Option<String>,
    },
    /// List Samsung USB devices
    List,
    /// Dump and print PIT table
    Pit {
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Dump device information (model, serial, region, carrier)
    DeviceInfo {
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Dump PIT to file
    DumpPit {
        /// Output file path
        output: String,
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Flash a PIT file to device
    FlashPit {
        /// PIT file to flash
        pit: String,
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Flash a file to a partition
    Flash {
        /// File to flash
        file: String,
        /// Partition name (optional, auto-detected from filename)
        #[arg(short, long)]
        partition: Option<String>,
        /// Decompress .lz4 files
        #[arg(short, long, default_value_t = true)]
        lz4: bool,
        /// Device path
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Flash a tar archive
    FlashTar {
        /// Tar file to flash
        tar: String,
        /// Decompress .lz4 files
        #[arg(short, long, default_value_t = true)]
        lz4: bool,
        /// Device path
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Flash a tar.md5 archive (with MD5 verification)
    FlashTarMd5 {
        /// tar.md5 file to flash
        tar: String,
        /// Decompress .lz4 files
        #[arg(short, long, default_value_t = true)]
        lz4: bool,
        /// Device path
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Erase a partition
    Erase {
        /// Partition name
        partition: String,
        /// Size in bytes
        size: u64,
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Factory reset (erase userdata)
    FactoryReset {
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Reboot device
    Reboot {
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Reboot to download mode
    RebootOdin {
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Flash a file then reboot in a single session (EndSession → Reboot → Disconnect)
    FlashReboot {
        /// File to flash
        file: String,
        /// Partition name (optional, auto-detected from filename)
        #[arg(short, long)]
        partition: Option<String>,
        /// Decompress .lz4 files
        #[arg(short, long, default_value_t = true)]
        lz4: bool,
        /// Device path
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Shutdown device
    Shutdown {
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Set flash options
    Options {
        /// Option name: efsclear, blupdate, tflash, resetfc
        option: String,
        /// Value: true/false (optional, shows current value if omitted)
        value: Option<String>,
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Set region code
    SetRegion {
        /// 3-character region code
        code: String,
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Raw write to device
    RawWrite {
        /// Type: string, int, bytes
        r#type: String,
        /// Data (space-separated for int/bytes)
        data: Vec<String>,
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Raw read from device
    RawRead {
        /// Number of bytes to read
        amount: usize,
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Pre-handshake commands (work without session)
    PreCmd {
        /// Command: reset, dvif
        command: String,
        #[arg(short, long)]
        device: Option<String>,
    },
    /// Run multiple commands in a single session (like Thor)
    /// Keeps the session open across all commands, avoiding the stuck-bootloader issue.
    Session {
        /// Device path
        #[arg(short, long)]
        device: Option<String>,
        /// Commands to execute (can be repeated)
        #[arg(short, long)]
        commands: Vec<SessionAction>,
    },
}

fn main() {
    let cli = Cli::parse();

    match cli.command {
        Commands::Connect { device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let _odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            println!("  Connected!");
            // Drop will call end_session() to properly close the session
        }
        Commands::List => {
            let devices = UsbDevice::list_devices();
            if devices.is_empty() {
                println!("  No Samsung USB devices found");
            } else {
                for (path, name) in &devices {
                    println!("  {} - {}", path, name);
                }
            }
        }
        Commands::Pit { device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.print_pit().unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::DeviceInfo { device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.print_device_info().unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::DumpPit { output, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let pit_data = odin.dump_pit_raw().unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            std::fs::write(&output, &pit_data).unwrap_or_else(|e| {
                eprintln!("  Error writing {}: {}", output, e);
                std::process::exit(1);
            });
            println!("  PIT dumped to {} ({} bytes)", output, pit_data.len());
            // Drop will call end_session() to properly close the session
        }
        Commands::FlashPit { pit, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let pit_data = std::fs::read(&pit).unwrap_or_else(|e| {
                eprintln!("  Error reading {}: {}", pit, e);
                std::process::exit(1);
            });
            // Validate PIT
            match PitData::parse(&pit_data) {
                Ok(_) => println!("  Valid PIT file"),
                Err(e) => eprintln!("  Warning: {}", e),
            }
            odin.flash_pit(&pit_data).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::Flash { file, partition, lz4, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.flash_file(&file, partition.as_deref(), lz4).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::FlashTar { tar, lz4, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.flash_tar(&tar, lz4).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::FlashTarMd5 { tar, lz4, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.flash_tar_md5(&tar, lz4).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::Erase { partition, size, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.erase_partition(&partition, size).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::FactoryReset { device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.erase_userdata().unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::Reboot { device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // reboot() internally does: EndSession → Reboot → (Drop resets USB)
            odin.reboot().unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
        }
        Commands::RebootOdin { device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // reboot_to_odin() internally does: EndSession → RebootToOdin → (Drop resets USB)
            odin.reboot_to_odin().unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
        }
        Commands::FlashReboot { file, partition, lz4, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Flash the file
            odin.flash_file(&file, partition.as_deref(), lz4).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // reboot() internally calls EndSession before sending the reboot command
            odin.reboot().unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
        }
        Commands::Shutdown { device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.shutdown().unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
        }
        Commands::Options { option, value, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });

            match option.to_lowercase().as_str() {
                "efsclear" => {
                    if let Some(v) = &value {
                        let val = match v.to_lowercase().as_str() {
                            "true" => true,
                            "false" => false,
                            _ => {
                                eprintln!("  Error: value must be true/false");
                                std::process::exit(1);
                            }
                        };
                        odin.efs_clear = val;
                        println!("  EFS Clear set to {}", val);
                    } else {
                        println!("  EFS Clear: {}", odin.efs_clear);
                    }
                }
                "blupdate" => {
                    if let Some(v) = &value {
                        let val = match v.to_lowercase().as_str() {
                            "true" => true,
                            "false" => false,
                            _ => {
                                eprintln!("  Error: value must be true/false");
                                std::process::exit(1);
                            }
                        };
                        odin.bootloader_update = val;
                        println!("  Bootloader Update set to {}", val);
                    } else {
                        println!("  Bootloader Update: {}", odin.bootloader_update);
                    }
                }
                "tflash" => {
                    if let Some(v) = &value {
                        match v.to_lowercase().as_str() {
                            "true" => {
                                odin.enable_tflash().unwrap_or_else(|e| {
                                    eprintln!("  Error: {}", e);
                                    std::process::exit(1);
                                });
                            }
                            "false" => {
                                println!("  T-Flash cannot be disabled (reboot required)");
                            }
                            _ => {
                                eprintln!("  Error: value must be true/false");
                                std::process::exit(1);
                            }
                        }
                    } else {
                        println!("  T-Flash: {}", odin.tflash_enabled);
                    }
                }
                "resetfc" => {
                    if let Some(v) = &value {
                        let val = match v.to_lowercase().as_str() {
                            "true" => true,
                            "false" => false,
                            _ => {
                                eprintln!("  Error: value must be true/false");
                                std::process::exit(1);
                            }
                        };
                        odin.reset_flash_count = val;
                        println!("  Reset Flash Count set to {}", val);
                    } else {
                        println!("  Reset Flash Count: {}", odin.reset_flash_count);
                    }
                }
                _ => {
                    println!("  Current options:");
                    odin.options();
                    println!("\n  Options: efsclear, blupdate, tflash, resetfc");
                }
            }
            // Drop will call end_session() to properly close the session
        }
        Commands::SetRegion { code, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.set_region_code(&code).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::RawWrite { r#type, data, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });

            let bytes = match r#type.to_lowercase().as_str() {
                "string" => {
                    if data.is_empty() {
                        eprintln!("  Error: no string data");
                        std::process::exit(1);
                    }
                    data.join(" ").into_bytes()
                }
                "int" => {
                    let mut buf = Vec::new();
                    for d in &data {
                        let val: i32 = d.parse().unwrap_or_else(|e| {
                            eprintln!("  Error: {}", e);
                            std::process::exit(1);
                        });
                        buf.extend_from_slice(&val.to_le_bytes()[..2]);
                    }
                    buf
                }
                "bytes" => {
                    let mut buf = Vec::new();
                    for d in &data {
                        let val: u8 = u8::from_str_radix(d, 16).unwrap_or_else(|e| {
                            eprintln!("  Error: {}", e);
                            std::process::exit(1);
                        });
                        buf.push(val);
                    }
                    buf
                }
                _ => {
                    eprintln!("  Error: type must be string/int/bytes");
                    std::process::exit(1);
                }
            };

            odin.raw_write(&bytes).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::RawRead { amount, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            odin.raw_read(amount).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            // Drop will call end_session() to properly close the session
        }
        Commands::PreCmd { command, device } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            match command.to_lowercase().as_str() {
                "reset" => {
                    println!("  Sending RESET command...");
                    dev.pre_handshake_reset().unwrap_or_else(|e| {
                        eprintln!("  Error: {}", e);
                        std::process::exit(1);
                    });
                    println!("  RESET sent (device may reboot)");
                }
                "dvif" => {
                    println!("  Sending DVIF command...");
                    let info = dev.pre_handshake_dvif().unwrap_or_else(|e| {
                        eprintln!("  Error: {}", e);
                        std::process::exit(1);
                    });
                    println!("  DVIF: {}", info);
                }
                _ => {
                    eprintln!("  Error: command must be reset/dvif");
                    std::process::exit(1);
                }
            }
        }
        Commands::Session { device, commands } => {
            println!("Connecting to device...");
            let dev = UsbDevice::open(device.as_deref()).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            let mut odin = Odin::connect(dev).unwrap_or_else(|e| {
                eprintln!("  Error: {}", e);
                std::process::exit(1);
            });
            println!("  Session open ({} commands)", commands.len());

            // Track whether the last action was a terminal command (reboot/shutdown)
            // that already calls EndSession internally.
            let mut ended_with_terminal = false;

            for (i, action) in commands.iter().enumerate() {
                println!("  [{}] {:?}", i + 1, action);
                match action {
                    SessionAction::Pit => {
                        odin.print_pit().unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                    }
                    SessionAction::DeviceInfo => {
                        odin.print_device_info().unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                    }
                    SessionAction::DumpPit { output } => {
                        let raw = odin.dump_pit_raw().unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                        std::fs::write(output, &raw).unwrap_or_else(|e| {
                            eprintln!("    Error writing {}: {}", output, e);
                            std::process::exit(1);
                        });
                        println!("    PIT dumped to {}", output);
                    }
                    SessionAction::Flash { file, partition, lz4 } => {
                        odin.flash_file(file, partition.as_deref(), *lz4).unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                    }
                    SessionAction::FlashTar { tar, lz4 } => {
                        odin.flash_tar(tar, *lz4).unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                    }
                    SessionAction::FlashTarMd5 { tar, lz4 } => {
                        odin.flash_tar_md5(tar, *lz4).unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                    }
                    SessionAction::Erase { partition, size } => {
                        odin.erase_partition(partition, *size).unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                    }
                    SessionAction::FactoryReset => {
                        odin.erase_userdata().unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                    }
                    SessionAction::Reboot => {
                        odin.reboot().unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                        println!("    Device rebooting...");
                        ended_with_terminal = true;
                        break;
                    }
                    SessionAction::RebootOdin => {
                        odin.reboot_to_odin().unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                        println!("    Device rebooting to Android mode...");
                        ended_with_terminal = true;
                        break;
                    }
                    SessionAction::Shutdown => {
                        odin.shutdown().unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                        println!("    Device shutting down...");
                        ended_with_terminal = true;
                        break;
                    }
                    SessionAction::Option { name, value } => {
                        match name.as_str() {
                            "efsclear" => odin.efs_clear = *value,
                            "blupdate" => odin.bootloader_update = *value,
                            "tflash" => odin.tflash_enabled = *value,
                            "resetfc" => odin.reset_flash_count = *value,
                            _ => {
                                eprintln!("    Unknown option: {}", name);
                                std::process::exit(1);
                            }
                        }
                        println!("    {} = {}", name, value);
                    }
                    SessionAction::SetRegion { code } => {
                        odin.set_region_code(code).unwrap_or_else(|e| {
                            eprintln!("    Error: {}", e);
                            std::process::exit(1);
                        });
                    }
                }
            }

            // End session only if the last action wasn't a terminal command (reboot/shutdown)
            // that already calls EndSession internally.
            if ended_with_terminal {
                println!("  Session closed (terminal command)");
            } else {
                // Drop will call end_session() to properly close the session.
                println!("  Session closed (EndSession sent)");
            }
        }
    }
}
