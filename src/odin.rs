//! Odin protocol layer for Samsung download mode.

use crate::pit::{PitData, PitEntry};
use crate::progress::Progress;
use crate::usb::UsbDevice;
use md5::{Md5, Digest};
use std::fs::File;
use std::io::{Read, Cursor};
use std::path::PathBuf;

// ─── Odin protocol ──────────────────────────────────────────────────────────

pub struct Odin {
    pub dev: UsbDevice,
    pub version: u16,
    pub packet_size: usize,
    pub sequence_size: usize,
    pub flash_timeout: u32,
    pub efs_clear: bool,
    pub bootloader_update: bool,
    pub tflash_enabled: bool,
    pub reset_flash_count: bool,
    pub lz4_supported: bool,
    pub session_active: bool,
}

impl Odin {
    pub fn connect(dev: UsbDevice) -> Result<Self, String> {
        let mut odin = Odin {
            dev,
            version: 0,
            packet_size: 128 * 1024,
            sequence_size: 30 * 1024 * 1024,
            flash_timeout: 30000,
            efs_clear: false,
            bootloader_update: false,
            tflash_enabled: false,
            reset_flash_count: true,
            lz4_supported: false,
            session_active: true,
        };

        // Handshake: send "ODIN", expect "LOKE"
        // Uses bulk transfers (like Thor). On fresh sessions this works.
        // After EndSession, bulk endpoint may stall; clear_halt recovers it.
        let mut handshake_ok = false;
        for attempt in 1..=3 {
            if attempt > 1 {
                eprintln!("  Handshake attempt {}...", attempt);
                std::thread::sleep(std::time::Duration::from_secs(attempt as u64));
            }
            match odin.dev.bulk_write(b"ODIN", 5000) {
                Ok(()) => {}
                Err(e) => {
                    if attempt == 3 {
                        eprintln!("  Handshake write: {}", e);
                    }
                    continue;
                }
            }
            match odin.dev.bulk_read(4, 5000) {
                Ok(resp) => {
                    if resp == b"LOKE" {
                        println!("  Handshake: ODIN <-> LOKE");
                        handshake_ok = true;
                        break;
                    } else {
                        return Err(format!("Handshake: expected LOKE, got {:?}", String::from_utf8_lossy(&resp)));
                    }
                }
                Err(e) => {
                    if attempt == 3 {
                        eprintln!("  Handshake read: {}", e);
                    }
                }
            }
        }

        // If bulk handshake failed, try control transfer handshake (like odin4)
        // Control endpoint (ep0) may remain active even when bulk IN is stalled
        if !handshake_ok {
            eprintln!("  Trying control transfer handshake...");
            // odin4 uses control transfers for handshake:
            // - OUT: bRequestType=0x40, bRequest=0x01, wValue=0x0200, wIndex=0x0000, data="ODIN"
            // - IN:  bRequestType=0xC0, bRequest=0x01, wValue=0x0200, wIndex=0x0000, len=4
            match odin.dev.control_transfer(0x40, 0x01, 0x0200, 0x0000, b"ODIN", 5000) {
                Ok(_) => {}
                Err(e) => {
                    eprintln!("  Control handshake write: {}", e);
                }
            }
            match odin.dev.control_transfer(0xC0, 0x01, 0x0200, 0x0000, &vec![0u8; 4], 5000) {
                Ok(resp) => {
                    if resp == b"LOKE" {
                        println!("  Handshake: ODIN <-> LOKE (control transfer)");
                        handshake_ok = true;
                    } else {
                        eprintln!("  Control handshake: expected LOKE, got {:?}", String::from_utf8_lossy(&resp));
                    }
                }
                Err(e) => {
                    eprintln!("  Control handshake read: {}", e);
                }
            }
        }

        // If handshake failed, try to recover stuck bootloader
        if !handshake_ok {
            eprintln!("  Handshake failed, trying to recover...");
            // Step 1: Clear halt on bulk endpoints (may be stalled after EndSession)
            let _ = odin.dev.clear_halt(0x01);
            let _ = odin.dev.clear_halt(0x81);
            std::thread::sleep(std::time::Duration::from_millis(200));
            // Step 2: Retry handshake after clear_halt
            match odin.dev.bulk_write(b"ODIN", 5000) {
                Ok(()) => {}
                Err(e) => eprintln!("  Handshake write after clear_halt: {}", e),
            }
            match odin.dev.bulk_read(4, 5000) {
                Ok(resp) => {
                    if resp == b"LOKE" {
                        println!("  Handshake: ODIN <-> LOKE (after clear_halt)");
                        handshake_ok = true;
                    } else {
                        eprintln!("  Handshake after clear_halt: expected LOKE, got {:?}", String::from_utf8_lossy(&resp));
                    }
                }
                Err(e) => eprintln!("  Handshake read after clear_halt: {}", e),
            }
        }

        // If still stuck, try EndSession + RebootToOdin directly (no handshake needed)
        // The stuck bootloader accepts session commands (0x67) but not handshake (ODIN/LOKE)
        if !handshake_ok {
            eprintln!("  Trying EndSession + RebootToOdin recovery...");
            // Send EndSession (0x67, 0x00) directly
            let mut buf = vec![0u8; 1024];
            buf[0..4].copy_from_slice(&0x67u32.to_le_bytes());
            buf[4..8].copy_from_slice(&0x00u32.to_le_bytes());
            match odin.dev.bulk_write(&buf, 2000) {
                Ok(()) => {
                    // Read response (best-effort)
                    let _ = odin.dev.bulk_read(8, 2000);
                }
                Err(_) => {
                    // EndSession write failed, try RebootToOdin anyway
                }
            }
            // Send RebootToOdin (0x67, 0x02) directly
            buf[0..4].copy_from_slice(&0x67u32.to_le_bytes());
            buf[4..8].copy_from_slice(&0x02u32.to_le_bytes());
            match odin.dev.bulk_write(&buf, 2000) {
                Ok(()) => {
                    // Read response (best-effort, device may reboot before responding)
                    let _ = odin.dev.bulk_read(8, 2000);
                    println!("  Recovery: EndSession + RebootToOdin sent");
                }
                Err(_) => {
                    eprintln!("  Recovery: RebootToOdin write failed");
                }
            }
            // Release interface and wait for device to reboot
            let old_dev = std::mem::replace(&mut odin.dev, UsbDevice {
                fd: -1,
                interface: 1,
                write_ep: 0x01,
                read_ep: 0x81,
            });
            std::mem::drop(old_dev);
            // Device reboots to Android first, then to download mode.
            // Wait for the device to come back (poll for 60s max).
            let mut found_android = false;
            for _i in 0..60 {
                std::thread::sleep(std::time::Duration::from_secs(1));
                if let Ok(path) = UsbDevice::find_device() {
                    println!("  Device found at {}", path);
                    let new_dev = UsbDevice::open(Some(&path))?;
                    odin.dev = new_dev;
                    // Retry handshake
                    match odin.dev.bulk_write(b"ODIN", 5000) {
                        Ok(()) => {}
                        Err(e) => return Err(format!("Handshake write after recovery: {}", e)),
                    }
                    match odin.dev.bulk_read(4, 5000) {
                        Ok(resp) => {
                            if resp == b"LOKE" {
                                println!("  Handshake: ODIN <-> LOKE (after recovery)");
                                handshake_ok = true;
                            } else {
                                return Err(format!("Handshake after recovery: expected LOKE, got {:?}", String::from_utf8_lossy(&resp)));
                            }
                        }
                        Err(e) => return Err(format!("Handshake read after recovery: {}", e)),
                    }
                    break;
                }
                // Check for Android mode device
                if !found_android {
                    let devices = UsbDevice::list_devices();
                    for (path, name) in &devices {
                        if name.contains("Android") {
                            println!("  Device in Android mode ({})", path);
                            found_android = true;
                            break;
                        }
                    }
                }
            }
            if !handshake_ok {
                if found_android {
                    println!("  Device rebooted to Android mode");
                    println!("  Use 'adb reboot download' to return to download mode");
                } else {
                    println!("  Device rebooted (use 'adb reboot download' if not in download mode)");
                }
            }
        }

        // If still stuck, try pre-handshake RESET
        if !handshake_ok {
            eprintln!("  Trying pre-handshake RESET...");
            let _ = odin.dev.pre_handshake_reset();
            // Device should reboot; wait for it to come back
            std::thread::sleep(std::time::Duration::from_secs(3));
            // Drop current device (releases interface) BEFORE re-opening
            let old_dev = std::mem::replace(&mut odin.dev, UsbDevice {
                fd: -1,
                interface: 1,
                write_ep: 0x01,
                read_ep: 0x81,
            });
            // Force drop old device
            std::mem::drop(old_dev);
            // Re-open device
            let new_path = UsbDevice::find_device()?;
            let new_dev = UsbDevice::open(Some(&new_path))?;
            odin.dev = new_dev;
            // Retry handshake
            match odin.dev.bulk_write(b"ODIN", 5000) {
                Ok(()) => {}
                Err(e) => return Err(format!("Handshake write after RESET: {}", e)),
            }
            match odin.dev.bulk_read(4, 5000) {
                Ok(resp) => {
                    if resp == b"LOKE" {
                        println!("  Handshake: ODIN <-> LOKE (after RESET)");
                    } else {
                        return Err(format!("Handshake after RESET: expected LOKE, got {:?}", String::from_utf8_lossy(&resp)));
                    }
                }
                Err(e) => return Err(format!("Handshake read after RESET: {}", e)),
            }
        }

        // Begin session (0x64, 0x00) with max protocol version
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x64u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x00u32.to_le_bytes());
        buf[8..12].copy_from_slice(&0x7FFFFFFFu32.to_le_bytes()); // int.MaxValue
        odin.dev.bulk_write(&buf, 5000)?;
        let resp = odin.dev.bulk_read(8, 5000)?;
        odin.dev.check_response(&resp, "BeginSession")?;

        // Parse response: Unknown1=buf[4], Unknown2=buf[5], Version=buf[6..8]
        let version = u16::from_le_bytes([resp[6], resp[7]]);
        odin.version = version;
        println!("  Bootloader protocol version: 0x{:04X}", version);

        // Check LZ4 support: bit 0x8000 indicates bootloader supports LZ4 compressed transfers
        odin.lz4_supported = (version & 0x8000) != 0;
        if odin.lz4_supported {
            println!("  LZ4 compression: supported");
        }

        // Set parameters based on protocol version
        if version >= 2 {
            odin.packet_size = 1024 * 1024; // 1 MiB
            odin.sequence_size = 30 * 1024 * 1024; // 30 MiB
            odin.flash_timeout = 120000; // 2 minutes

            // SendFilePartSize (0x64, 0x05) — required for v2+ (matches Thor)
            let mut buf = vec![0u8; 1024];
            buf[0..4].copy_from_slice(&0x64u32.to_le_bytes());
            buf[4..8].copy_from_slice(&0x05u32.to_le_bytes());
            buf[8..12].copy_from_slice(&(odin.packet_size as u32).to_le_bytes());
            odin.dev.bulk_write(&buf, 5000)?;
            let resp = odin.dev.bulk_read(8, 5000)?;
            odin.dev.check_response(&resp, "SendFilePartSize")?;
        } else {
            odin.packet_size = 128 * 1024; // 128 KiB
            odin.sequence_size = 30 * 1024 * 1024; // 30 MiB
            odin.flash_timeout = 30000; // 30 seconds
        }

        Ok(odin)
    }

    pub fn end_session(&mut self) -> Result<(), String> {
        if !self.session_active {
            return Ok(()); // Already ended
        }
        // EndSession is best-effort: some bootloaders take a long time to respond
        // (flushing data to storage). Use a generous timeout.
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x67u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x00u32.to_le_bytes());
        self.dev.bulk_write(&buf, 5000)?;
        match self.dev.bulk_read(8, 30000) {
            Ok(resp) => {
                self.dev.check_response(&resp, "EndSession")?;
            }
            Err(e) => {
                eprintln!("  Warning: EndSession response: {} (continuing)", e);
            }
        }
        self.session_active = false;
        println!("  Session ended");
        Ok(())
    }

    /// End session and send RebootToOdin to recover bootloader state.
    /// Some Samsung bootloaders get stuck after EndSession and can't accept
    /// new sessions. Sending RebootToOdin (0x67, 0x02) reboots the device
    /// back into download mode, clearing the internal state.
    pub fn end_session_reboot_odin(&mut self) -> Result<(), String> {
        if self.session_active {
            let _ = self.end_session();
        }
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x67u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x02u32.to_le_bytes());
        self.dev.bulk_write(&buf, 5000)?;
        match self.dev.bulk_read(8, 2000) {
            Ok(resp) => {
                let _ = self.dev.check_response(&resp, "RebootToOdin");
            }
            Err(_) => {}
        }
        println!("  Rebooting to Android mode...");
        Ok(())
    }

    pub fn reboot(&mut self) -> Result<(), String> {
        // Thor flow: EndSession() → Reboot() → Disconnect()
        // end_session() is best-effort (device may not respond)
        if self.session_active {
            let _ = self.end_session();
        }
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x67u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x01u32.to_le_bytes());
        self.dev.bulk_write(&buf, 5000)?;
        // Device may reboot before responding — use short timeout
        match self.dev.bulk_read(8, 2000) {
            Ok(resp) => {
                let _ = self.dev.check_response(&resp, "Reboot");
            }
            Err(_) => {
                // Device likely already rebooting
            }
        }
        println!("  Rebooting...");
        Ok(())
    }

    pub fn reboot_to_odin(&mut self) -> Result<(), String> {
        // Thor flow: EndSession() → RebootToOdin() → Disconnect()
        if self.session_active {
            let _ = self.end_session();
        }
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x67u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x02u32.to_le_bytes());
        self.dev.bulk_write(&buf, 5000)?;
        match self.dev.bulk_read(8, 2000) {
            Ok(resp) => {
                let _ = self.dev.check_response(&resp, "RebootToOdin");
            }
            Err(_) => {}
        }
        println!("  Rebooting to Android mode...");
        Ok(())
    }

    pub fn shutdown(&mut self) -> Result<(), String> {
        // Thor flow: EndSession() → Shutdown() → Disconnect()
        if self.session_active {
            let _ = self.end_session();
        }
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x67u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x03u32.to_le_bytes());
        self.dev.bulk_write(&buf, 5000)?;
        match self.dev.bulk_read(8, 2000) {
            Ok(resp) => {
                let _ = self.dev.check_response(&resp, "Shutdown");
            }
            Err(_) => {}
        }
        println!("  Shutting down...");
        Ok(())
    }

    pub fn set_total_bytes(&mut self, total: u64) -> Result<(), String> {
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x64u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x02u32.to_le_bytes());
        buf[8..16].copy_from_slice(&total.to_le_bytes());
        self.dev.bulk_write(&buf, 5000)?;
        let resp = self.dev.bulk_read(8, 5000)?;
        self.dev.check_response(&resp, "SetTotalBytes")
    }

    pub fn enable_tflash(&mut self) -> Result<(), String> {
        // Thor uses 600000ms (10 min) timeout for EnableTFlash
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x64u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x08u32.to_le_bytes());
        self.dev.bulk_write(&buf, 5000)?;
        let resp = self.dev.bulk_read(8, 600000)?; // 10 min timeout (matches Thor)
        self.dev.check_response(&resp, "EnableTFlash")?;
        self.tflash_enabled = true;
        println!("  T-Flash enabled");
        Ok(())
    }

    pub fn set_region_code(&mut self, code: &str) -> Result<(), String> {
        if code.len() != 3 {
            return Err("Region code must be 3 characters".to_string());
        }
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x64u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x08u32.to_le_bytes());
        for (i, b) in code.bytes().enumerate() {
            buf[8 + i] = b;
        }
        self.dev.bulk_write(&buf, 5000)?;
        let resp = self.dev.bulk_read(8, 5000)?;
        self.dev.check_response(&resp, "SetRegionCode")?;
        println!("  Region code set to: {}", code);
        Ok(())
    }

    pub fn erase_userdata(&mut self) -> Result<(), String> {
        // Thor uses 600000ms (10 min) timeout for EraseUserData
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x64u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x07u32.to_le_bytes());
        self.dev.bulk_write(&buf, 5000)?;
        let resp = self.dev.bulk_read(8, 600000)?; // 10 min timeout (matches Thor)
        self.dev.check_response(&resp, "EraseUserData")?;
        println!("  Userdata erased");
        Ok(())
    }

    // ─── PIT operations ─────────────────────────────────────────────────────

    pub fn dump_pit(&mut self) -> Result<PitData, String> {
        let pit_buf = self.dump_pit_raw()?;
        PitData::parse(&pit_buf)
    }

    pub fn dump_pit_raw(&mut self) -> Result<Vec<u8>, String> {
        // Request PIT dump (0x65, 0x01)
        let resp = self.dev.send_cmd(0x65, 0x01)?;
        self.dev.check_response(&resp, "RequestPitDump")?;
        let pit_size = u32::from_le_bytes([resp[4], resp[5], resp[6], resp[7]]) as usize;
        let blocks = (pit_size + 499) / 500;
        println!("  PIT size: {} bytes ({} blocks)", pit_size, blocks);

        let mut pit_buf = vec![0u8; pit_size];

        // Read PIT blocks
        for i in 0..blocks {
            let mut buf = vec![0u8; 1024];
            buf[0..4].copy_from_slice(&0x65u32.to_le_bytes());
            buf[4..8].copy_from_slice(&0x02u32.to_le_bytes());
            buf[8..12].copy_from_slice(&(i as u32).to_le_bytes());
            self.dev.bulk_write(&buf, 5000)?;
            let block = self.dev.bulk_read(500, 5000)?;
            let end = std::cmp::min(block.len(), pit_size - i * 500);
            pit_buf[i * 500..i * 500 + end].copy_from_slice(&block[..end]);
        }

        // Read ZLP after PIT blocks (matches Thor: _handler.ReadZLP())
        // Needed when total bytes read is a multiple of endpoint maxpacket
        let _ = self.dev.read_zlp();

        // End PIT dump (0x65, 0x03)
        let resp = self.dev.send_cmd(0x65, 0x03)?;
        self.dev.check_response(&resp, "EndPitDump")?;

        Ok(pit_buf)
    }

    pub fn flash_pit(&mut self, content: &[u8]) -> Result<(), String> {
        // Request PIT flash (0x65, 0x00)
        let resp = self.dev.send_cmd(0x65, 0x00)?;
        self.dev.check_response(&resp, "RequestPitFlash")?;

        // Begin PIT flash (0x65, 0x02)
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&0x65u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x02u32.to_le_bytes());
        buf[8..12].copy_from_slice(&(content.len() as u32).to_le_bytes());
        self.dev.bulk_write(&buf, 5000)?;
        let resp = self.dev.bulk_read(8, 5000)?;
        self.dev.check_response(&resp, "BeginPitFlash")?;

        // Send PIT data
        self.dev.bulk_write(content, 5000)?;
        let resp = self.dev.bulk_read(8, 120000)?;
        self.dev.check_response(&resp, "SendPitFile")?;

        // End PIT flash (0x65, 0x03)
        let resp = self.dev.send_cmd(0x65, 0x03)?;
        self.dev.check_response(&resp, "EndPitFlash")?;

        println!("  PIT flashed");
        Ok(())
    }

    pub fn print_pit(&mut self) -> Result<(), String> {
        let pit = self.dump_pit()?;
        println!("\n  {:<20} {:<15} {:>10} {:>10}", "Partition", "Filename", "Size", "Blocks");
        println!("  {}", "-".repeat(65));
        for entry in &pit.entries {
            let size = (entry.block_size as u64) * (entry.block_count as u64);
            println!(
                "  {:<20} {:<15} {:>10} {:>10}",
                entry.partition,
                entry.file_name,
                size,
                entry.block_count
            );
        }
        Ok(())
    }

    // ─── Device Info operations (0x69) ──────────────────────────────────────

    /// Dump raw device info blob from bootloader
    pub fn dump_device_info_raw(&mut self) -> Result<Vec<u8>, String> {
        // Request device info dump (0x69, 0x00)
        let resp = self.dev.send_cmd(0x69, 0x00)?;
        self.dev.check_response(&resp, "RequestDevInfo")?;
        let info_size = u32::from_le_bytes([resp[4], resp[5], resp[6], resp[7]]) as usize;
        let blocks = (info_size + 499) / 500;
        println!("  Device info size: {} bytes ({} blocks)", info_size, blocks);

        let mut info_buf = vec![0u8; info_size];

        // Read blocks (500 bytes each)
        for i in 0..blocks {
            let mut buf = vec![0u8; 1024];
            buf[0..4].copy_from_slice(&0x69u32.to_le_bytes());
            buf[4..8].copy_from_slice(&0x01u32.to_le_bytes());
            buf[8..12].copy_from_slice(&(i as u32).to_le_bytes());
            self.dev.bulk_write(&buf, 5000)?;
            let block = self.dev.bulk_read(500, 5000)?;
            let end = std::cmp::min(block.len(), info_size - i * 500);
            info_buf[i * 500..i * 500 + end].copy_from_slice(&block[..end]);
        }

        // End dump (0x69, 0x02)
        // Note: Thor only calls ReadZLP after PIT dump, not device-info dump
        let resp = self.dev.send_cmd(0x69, 0x02)?;
        self.dev.check_response(&resp, "EndDevInfo")?;

        Ok(info_buf)
    }

    /// Parse and print device info
    pub fn print_device_info(&mut self) -> Result<(), String> {
        let info_buf = self.dump_device_info_raw()?;

        // Parse header: magic (4) + count (4) + location array + data array
        if info_buf.len() < 8 {
            return Err("Device info too small".to_string());
        }
        let magic = u32::from_le_bytes([info_buf[0], info_buf[1], info_buf[2], info_buf[3]]);
        let count = u32::from_le_bytes([info_buf[4], info_buf[5], info_buf[6], info_buf[7]]);

        if magic != 0x12345678 {
            println!("  Warning: unexpected magic 0x{:08X} (expected 0x12345678)", magic);
        }

        // Parse location array (12 bytes per entry: type, offset, size)
        let loc_start = 8;
        let loc_end = loc_start + (count as usize) * 12;
        let mut locations = Vec::new();

        for i in 0..count as usize {
            let base = loc_start + i * 12;
            if base + 12 > info_buf.len() {
                break;
            }
            let loc_type = u32::from_le_bytes([info_buf[base], info_buf[base+1], info_buf[base+2], info_buf[base+3]]);
            let offset = u32::from_le_bytes([info_buf[base+4], info_buf[base+5], info_buf[base+6], info_buf[base+7]]);
            let size = u32::from_le_bytes([info_buf[base+8], info_buf[base+9], info_buf[base+10], info_buf[base+11]]);
            locations.push((loc_type, offset as usize, size as usize));
        }

        // Data array starts after location array
        let data_base = loc_end;

        // Parse each data entry
        println!("\n  Device Information:");
        println!("  {}", "-".repeat(40));

        let mut pos = data_base;
        for &(_loc_type, _offset, _size) in &locations {
            if pos + 8 > info_buf.len() {
                break;
            }
            let entry_type = u32::from_le_bytes([info_buf[pos], info_buf[pos+1], info_buf[pos+2], info_buf[pos+3]]);
            let entry_size = u32::from_le_bytes([info_buf[pos+4], info_buf[pos+5], info_buf[pos+6], info_buf[pos+7]]);
            pos += 8;

            if pos + entry_size as usize > info_buf.len() {
                break;
            }

            let data = &info_buf[pos..pos + entry_size as usize];
            let raw = String::from_utf8_lossy(data);
            let value = raw.trim_end_matches('\0');

            let name = match entry_type {
                0x00 => "Model",
                0x01 => "Serial",
                0x02 => "Region Code",
                0x03 => "Carrier ID",
                _ => "Unknown",
            };

            println!("  {:<15} {}", name, value);
            pos += entry_size as usize;
        }

        Ok(())
    }

    // ─── Flash operations ───────────────────────────────────────────────────

    pub fn flash_partition(
        &mut self,
        stream: &mut dyn Read,
        entry: &PitEntry,
        total_bytes: u64,
        erase: bool,
    ) -> Result<(), String> {
        println!("  Flashing {} -> {} ({} bytes)", entry.file_name, entry.partition, total_bytes);

        // Set total bytes
        self.set_total_bytes(total_bytes)?;

        // Request file flash (0x66, 0x00)
        let resp = self.dev.send_cmd(0x66, 0x00)?;
        self.dev.check_response(&resp, "RequestFileFlash")?;

        let sequence = self.sequence_size;
        let sequences = ((total_bytes + sequence as u64 - 1) / sequence as u64) as usize;
        let mut progress = Progress::new(total_bytes, sequences);

        let mut offset = 0u64;
        let mut seq_num = 0;

        while offset < total_bytes {
            let remaining = total_bytes - offset;
            let seq_len = std::cmp::min(remaining, sequence as u64);
            let aligned_len = ((seq_len + self.packet_size as u64 - 1) & !(self.packet_size as u64 - 1)) as usize;
            let is_last = offset + seq_len >= total_bytes;

            // Request sequence (0x66, 0x02)
            let mut buf = vec![0u8; 1024];
            buf[0..4].copy_from_slice(&0x66u32.to_le_bytes());
            buf[4..8].copy_from_slice(&0x02u32.to_le_bytes());
            buf[8..12].copy_from_slice(&(aligned_len as u32).to_le_bytes());
            self.dev.bulk_write(&buf, 5000)?;
            let resp = self.dev.bulk_read(8, 5000)?;
            self.dev.check_response(&resp, &format!("RequestSeq/{}", seq_num))?;

            // Send data in packets
            let mut pkt_offset = offset;
            let mut pkt_num = 0;
            while pkt_offset < offset + seq_len {
                let pkt_len = std::cmp::min(self.packet_size as u64, offset + seq_len - pkt_offset);
                let mut pkt = vec![0u8; self.packet_size];
                if !erase {
                    stream.read_exact(&mut pkt[..pkt_len as usize]).map_err(|e| format!("Read: {}", e))?;
                }
                self.dev.bulk_write(&pkt, 5000)?;
                let resp = self.dev.bulk_read(8, 5000)?;
                self.dev.check_response(&resp, &format!("SendPkt/{}", pkt_num))?;
                pkt_offset += pkt_len as u64;
                pkt_num += 1;
            }

            offset += seq_len;
            progress.update(offset, seq_num);

            // End sequence (0x66, 0x03)
            // Thor uses different payload layouts for PHONE vs MODEM (binary_type == 1)
            let mut buf = vec![0u8; 1024];
            buf[0..4].copy_from_slice(&0x66u32.to_le_bytes());
            buf[4..8].copy_from_slice(&0x03u32.to_le_bytes());
            if entry.binary_type == 1 {
                // MODEM/CP layout (matches Thor)
                buf[8..12].copy_from_slice(&1u32.to_le_bytes()); // 0x01 = modem firmware
                buf[12..16].copy_from_slice(&(seq_len as u32).to_le_bytes());
                buf[16..20].copy_from_slice(&entry.binary_type.to_le_bytes());
                buf[20..24].copy_from_slice(&entry.device_type.to_le_bytes());
                buf[24..28].copy_from_slice(&(if is_last { 1u32 } else { 0u32 }).to_le_bytes());
            } else {
                // PHONE/AP layout (matches Thor)
                buf[8..12].copy_from_slice(&0u32.to_le_bytes()); // 0x00 = phone firmware
                buf[12..16].copy_from_slice(&(seq_len as u32).to_le_bytes());
                buf[16..20].copy_from_slice(&entry.binary_type.to_le_bytes());
                buf[20..24].copy_from_slice(&entry.device_type.to_le_bytes());
                buf[24..28].copy_from_slice(&entry.partition_id.to_le_bytes());
                buf[28..32].copy_from_slice(&(if is_last { 1u32 } else { 0u32 }).to_le_bytes());
                buf[32..36].copy_from_slice(&(if self.efs_clear { 1u32 } else { 0u32 }).to_le_bytes());
                buf[36..40].copy_from_slice(&(if self.bootloader_update { 1u32 } else { 0u32 }).to_le_bytes());
            }
            self.dev.bulk_write(&buf, 5000)?;
            let resp = self.dev.bulk_read(8, self.flash_timeout)?;
            self.dev.check_response(&resp, &format!("EndSeq/{}", seq_num))?;

            seq_num += 1;
        }

        progress.finish();

        // Reset flash count (0x64, 0x01)
        if self.reset_flash_count {
            let resp = self.dev.send_cmd(0x64, 0x01)?;
            self.dev.check_response(&resp, "ResetFlashCount")?;
        }

        println!("  Flash complete!");
        Ok(())
    }

    pub fn flash_file(&mut self, file_path: &str, partition: Option<&str>, decompress_lz4: bool) -> Result<(), String> {
        // Read file
        let mut file = File::open(file_path).map_err(|e| format!("Open file: {}", e))?;
        let metadata = file.metadata().map_err(|e| format!("Metadata: {}", e))?;
        let file_size = metadata.len();
        let filename = PathBuf::from(file_path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();

        // Find PIT entry
        let pit = self.dump_pit()?;
        let entry = if let Some(p) = partition {
            pit.find_by_partition(p)
                .or_else(|| pit.find_by_filename(p))
                .ok_or(format!("Partition '{}' not found in PIT", p))?
        } else {
            pit.find_by_filename(&filename)
                .ok_or(format!("Filename '{}' not found in PIT. Use --partition to specify.", filename))?
        };

        // Decompress lz4 if needed
        let stream: Box<dyn Read> = if decompress_lz4 && filename.ends_with(".lz4") {
            let mut data = Vec::new();
            file.read_to_end(&mut data).map_err(|e| format!("Read file: {}", e))?;
            let decompressed = lz4_flex::block::decompress(&data, file_size as usize)
                .map_err(|e| format!("LZ4 decompress: {}", e))?;
            Box::new(Cursor::new(decompressed))
        } else {
            Box::new(file)
        };

        let total = if decompress_lz4 && filename.ends_with(".lz4") {
            // For lz4, we need to know the decompressed size
            // Use the PIT entry's expected size
            (entry.block_size as u64) * (entry.block_count as u64)
        } else {
            file_size
        };

        let mut stream = stream;
        self.flash_partition(&mut stream, entry, total, false)
    }

    pub fn erase_partition(&mut self, partition: &str, size: u64) -> Result<(), String> {
        let pit = self.dump_pit()?;
        let entry = pit.find_by_partition(partition)
            .ok_or(format!("Partition '{}' not found in PIT", partition))?;

        println!("  Erasing {} ({} bytes)", entry.partition, size);

        let stream = Cursor::new(vec![]);
        let mut stream = Box::new(stream) as Box<dyn Read>;
        self.flash_partition(&mut stream, entry, size, true)
    }

    pub fn flash_tar(&mut self, tar_path: &str, decompress_lz4: bool) -> Result<(), String> {
        let file = File::open(tar_path).map_err(|e| format!("Open tar: {}", e))?;
        let mut archive = tar::Archive::new(file);
        let mut entries = Vec::new();

        for entry in archive.entries().map_err(|e| format!("Tar entries: {}", e))? {
            let mut entry = entry.map_err(|e| format!("Tar entry: {}", e))?;
            let name = entry.path()
                .map_err(|e| format!("Tar path: {}", e))?
                .to_string_lossy()
                .to_string();
            // Only top-level files
            if name.contains('/') {
                continue;
            }
            let mut data = Vec::new();
            entry.read_to_end(&mut data).map_err(|e| format!("Read tar entry: {}", e))?;
            entries.push((name, data));
        }

        let pit = self.dump_pit()?;

        for (name, data) in &entries {
            let entry = pit.find_by_filename(name)
                .ok_or(format!("Filename '{}' not found in PIT", name))?;

            // Decompress lz4 if needed
            let (stream_data, total) = if decompress_lz4 && name.ends_with(".lz4") {
                let decompressed = lz4_flex::block::decompress(data, data.len())
                    .map_err(|e| format!("LZ4 decompress {}: {}", name, e))?;
                (decompressed, (entry.block_size as u64) * (entry.block_count as u64))
            } else {
                (data.clone(), data.len() as u64)
            };

            let mut stream = Box::new(Cursor::new(stream_data)) as Box<dyn Read>;
            self.flash_partition(&mut stream, entry, total, false)?;
        }

        Ok(())
    }

    pub fn flash_tar_md5(&mut self, tar_md5_path: &str, decompress_lz4: bool) -> Result<(), String> {
        let data = std::fs::read(tar_md5_path).map_err(|e| format!("Read tar.md5: {}", e))?;

        // Verify MD5: last 16 bytes are the hash
        if data.len() < 16 {
            return Err("tar.md5 too small".to_string());
        }
        let expected_md5 = &data[data.len() - 16..];
        let tar_data = &data[..data.len() - 16];
        let mut hasher = Md5::new();
        hasher.input(tar_data);
        let actual_md5 = hasher.result();

        if actual_md5.as_ref() != expected_md5 {
            println!("  MD5 mismatch: expected {:02x?}, got {:02x?}", expected_md5, actual_md5);
        } else {
            println!("  MD5 verified");
        }

        // Parse tar
        let mut archive = tar::Archive::new(Cursor::new(tar_data));
        let mut entries = Vec::new();

        for entry in archive.entries().map_err(|e| format!("Tar entries: {}", e))? {
            let mut entry = entry.map_err(|e| format!("Tar entry: {}", e))?;
            let name = entry.path()
                .map_err(|e| format!("Tar path: {}", e))?
                .to_string_lossy()
                .to_string();
            if name.contains('/') {
                continue;
            }
            let mut data = Vec::new();
            entry.read_to_end(&mut data).map_err(|e| format!("Read tar entry: {}", e))?;
            entries.push((name, data));
        }

        let pit = self.dump_pit()?;

        for (name, data) in &entries {
            let entry = pit.find_by_filename(name)
                .ok_or(format!("Filename '{}' not found in PIT", name))?;

            let (stream_data, total) = if decompress_lz4 && name.ends_with(".lz4") {
                let decompressed = lz4_flex::block::decompress(data, data.len())
                    .map_err(|e| format!("LZ4 decompress {}: {}", name, e))?;
                (decompressed, (entry.block_size as u64) * (entry.block_count as u64))
            } else {
                (data.clone(), data.len() as u64)
            };

            let mut stream = Box::new(Cursor::new(stream_data)) as Box<dyn Read>;
            self.flash_partition(&mut stream, entry, total, false)?;
        }

        Ok(())
    }

    // ─── Raw I/O ────────────────────────────────────────────────────────────

    pub fn raw_write(&mut self, data: &[u8]) -> Result<(), String> {
        // Align to 1024 bytes
        let mut buf = vec![0u8; 1024];
        buf[..std::cmp::min(data.len(), 1024)].copy_from_slice(&data[..std::cmp::min(data.len(), 1024)]);
        self.dev.bulk_write(&buf, 5000)?;
        println!("  Raw write: {} bytes", data.len());
        Ok(())
    }

    pub fn raw_read(&mut self, len: usize) -> Result<Vec<u8>, String> {
        let data = self.dev.bulk_read(len, 5000)?;
        println!("  Raw read: {} bytes", data.len());
        println!("  Hex: {}", data.iter().map(|b| format!("{:02X}", b)).collect::<Vec<_>>().join(" "));
        println!("  ASCII: {}", String::from_utf8_lossy(&data));
        Ok(data)
    }

    // ─── Options ────────────────────────────────────────────────────────────

    pub fn options(&self) {
        println!("  Flash options:");
        println!("    EFS Clear:          {}", self.efs_clear);
        println!("    Bootloader Update:  {}", self.bootloader_update);
        println!("    T-Flash:            {}", self.tflash_enabled);
        println!("    Reset Flash Count:  {}", self.reset_flash_count);
    }
}

impl Drop for Odin {
    fn drop(&mut self) {
        // Always send EndSession + RebootToOdin to properly close the session
        // and clear the bootloader's internal state. This prevents the bootloader
        // from entering a stuck state where it can't accept new sessions.
        // Terminal commands (reboot/reboot-odin/shutdown) set session_active = false
        // after calling EndSession internally, so this is a no-op for them.
        // Note: RebootToOdin reboots the device to Android mode (not download mode).
        // Use 'adb reboot download' to return to download mode.
        if self.session_active {
            let _ = self.end_session_reboot_odin();
        }
    }
}
