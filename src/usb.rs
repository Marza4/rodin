//! USB device layer for Samsung download mode.

use crate::ioctl::{usb_bulk_transfer, usb_control_transfer, USBDEVFS_BULK, USBDEVFS_CONTROL, USBDEVFS_CLAIMINTERFACE, USBDEVFS_RELEASEINTERFACE, USBDEVFS_CLEAR_HALT};
use libc::{c_uint, c_void, ioctl, open, close};
use std::ffi::CString;
use std::io;
use std::os::fd::RawFd;
use std::path::PathBuf;

// ─── USB device ─────────────────────────────────────────────────────────────

pub const SAMSUNG_VENDOR: u16 = 0x04E8;
pub const DOWNLOAD_PRODUCT: u16 = 0x685D;

pub struct UsbDevice {
    pub fd: RawFd,
    pub interface: c_uint,
    pub write_ep: c_uint,
    pub read_ep: c_uint,
}

impl UsbDevice {
    /// Find and open a Samsung download mode device
    pub fn open(device_path: Option<&str>) -> Result<Self, String> {
        let path = if let Some(p) = device_path {
            p.to_string()
        } else {
            Self::find_device()?
        };

        // Parse USB descriptor to find endpoints
        let (interface, write_ep, read_ep) = Self::parse_endpoints(&path)?;

        // Open device
        let c_path = CString::new(&path[..]).map_err(|e| format!("Path CString: {}", e))?;
        let fd = unsafe { open(c_path.as_ptr(), libc::O_RDWR) };
        if fd < 0 {
            return Err(format!("Failed to open {}: errno {}", path, io::Error::last_os_error()));
        }

        // Claim interface
        let mut iface = interface;
        let ret = unsafe { ioctl(fd, USBDEVFS_CLAIMINTERFACE as _, &mut iface) };
        if ret < 0 {
            unsafe { close(fd) };
            return Err(format!("Failed to claim interface {}: errno {}", interface, io::Error::last_os_error()));
        }

        // Clear halt on both endpoints (recover from any stale endpoint state)
        for &ep in &[write_ep, read_ep] {
            let mut ep_val = ep;
            let _ = unsafe { ioctl(fd, USBDEVFS_CLEAR_HALT as _, &mut ep_val) };
        }
        // Delay to let bootloader settle
        std::thread::sleep(std::time::Duration::from_millis(300));

        Ok(UsbDevice {
            fd,
            interface,
            write_ep,
            read_ep,
        })
    }

    pub fn find_device() -> Result<String, String> {
        let bus_dir = PathBuf::from("/dev/bus/usb");
        if !bus_dir.exists() {
            return Err("USBFS not mounted at /dev/bus/usb".to_string());
        }

        for bus in std::fs::read_dir(&bus_dir).map_err(|e| format!("Read USBFS: {}", e))? {
            let bus = bus.map_err(|e| format!("Dir entry: {}", e))?;
            for dev in std::fs::read_dir(bus.path()).map_err(|e| format!("Read bus: {}", e))? {
                let dev = dev.map_err(|e| format!("Dev entry: {}", e))?;
                let path = dev.path();
                if let Ok(desc) = std::fs::read(&path) {
                    if desc.len() >= 12 {
                        let vendor = u16::from_le_bytes([desc[8], desc[9]]);
                        let product = u16::from_le_bytes([desc[10], desc[11]]);
                        if vendor == SAMSUNG_VENDOR && product == DOWNLOAD_PRODUCT {
                            return Ok(path.to_string_lossy().to_string());
                        }
                    }
                }
            }
        }
        Err("No Samsung download mode device found (04e8:685d)".to_string())
    }

    pub fn list_devices() -> Vec<(String, String)> {
        let mut devices = Vec::new();
        let bus_dir = PathBuf::from("/dev/bus/usb");
        if !bus_dir.exists() {
            return devices;
        }

        if let Ok(buses) = std::fs::read_dir(&bus_dir) {
            for bus in buses {
                let bus = match bus {
                    Ok(b) => b,
                    Err(_) => continue,
                };
                if let Ok(devs) = std::fs::read_dir(bus.path()) {
                    for dev in devs {
                        let dev = match dev {
                            Ok(d) => d,
                            Err(_) => continue,
                        };
                        let path = dev.path();
                        if let Ok(desc) = std::fs::read(&path) {
                            if desc.len() >= 12 {
                                let vendor = u16::from_le_bytes([desc[8], desc[9]]);
                                let product = u16::from_le_bytes([desc[10], desc[11]]);
                                if vendor == SAMSUNG_VENDOR {
                                    let name = match product {
                                        DOWNLOAD_PRODUCT => "Download mode".to_string(),
                                        0x6860 => "Android/Recovery".to_string(),
                                        _ => format!("0x{:04X}", product),
                                    };
                                    devices.push((path.to_string_lossy().to_string(), name));
                                }
                            }
                        }
                    }
                }
            }
        }
        devices
    }

    pub fn parse_endpoints(path: &str) -> Result<(c_uint, c_uint, c_uint), String> {
        let desc = std::fs::read(path).map_err(|e| format!("Read descriptor: {}", e))?;

        // Skip device descriptor
        if desc.len() < 18 {
            return Err("Descriptor too short".to_string());
        }
        let mut pos = desc[0] as usize;

        // Parse config descriptor
        if desc[pos + 1] != 0x02 {
            return Err("Config descriptor mismatch".to_string());
        }
        let num_interfaces = desc[pos + 4];
        pos += desc[pos] as usize;

        // Parse interface descriptors
        for _ in 0..num_interfaces {
            // Skip any class-specific descriptors before interface descriptor
            while pos < desc.len() && desc[pos + 1] != 0x04 {
                pos += desc[pos] as usize;
            }
            if pos >= desc.len() {
                return Err("Descriptor: no interface descriptor found".to_string());
            }
            let iface = desc[pos + 2] as c_uint;
            let num_endpoints = desc[pos + 4];
            let class = desc[pos + 5];
            pos += desc[pos] as usize;

            let mut write_ep: Option<c_uint> = None;
            let mut read_ep: Option<c_uint> = None;

            // Parse endpoints and class-specific descriptors
            for _ in 0..num_endpoints {
                // Skip class-specific descriptors (0x24, 0x25, 0x26, 0x27)
                while pos < desc.len() && desc[pos + 1] >= 0x24 && desc[pos + 1] <= 0x27 {
                    pos += desc[pos] as usize;
                }
                if pos < desc.len() && desc[pos + 1] == 0x05 {
                    let addr = desc[pos + 2];
                    let xfer = desc[pos + 3];
                    if (xfer & 0x03) == 0x02 {
                        // Bulk endpoint
                        if addr > 0x80 {
                            read_ep = Some(addr as c_uint);
                        } else {
                            write_ep = Some(addr as c_uint);
                        }
                    }
                }
                pos += desc[pos] as usize;
            }

            // Skip any remaining class-specific descriptors for this interface
            while pos < desc.len() && desc[pos + 1] >= 0x24 && desc[pos + 1] <= 0x27 {
                pos += desc[pos] as usize;
            }

            // CDC-Data class (0x0a) with valid endpoints
            if class == 0x0a && write_ep.is_some() && read_ep.is_some() {
                return Ok((iface, write_ep.unwrap(), read_ep.unwrap()));
            }
        }

        Err("No valid CDC-Data interface found".to_string())
    }

    pub fn bulk_write(&self, data: &[u8], timeout_ms: u32) -> Result<(), String> {
        let mut buf = data.to_vec();
        let ret = unsafe {
            let transfer = usb_bulk_transfer {
                ep: self.write_ep,
                len: buf.len() as c_uint,
                timeout: timeout_ms,
                data: buf.as_mut_ptr() as *mut c_void,
            };
            ioctl(self.fd, USBDEVFS_BULK as _, &transfer)
        };
        if ret < 0 {
            Err(format!("Bulk write: errno {}", io::Error::last_os_error()))
        } else {
            Ok(())
        }
    }

    pub fn bulk_read(&self, len: usize, timeout_ms: u32) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; len];
        let ret = unsafe {
            let transfer = usb_bulk_transfer {
                ep: self.read_ep,
                len: len as c_uint,
                timeout: timeout_ms,
                data: buf.as_mut_ptr() as *mut c_void,
            };
            ioctl(self.fd, USBDEVFS_BULK as _, &transfer)
        };
        if ret < 0 {
            Err(format!("Bulk read: errno {}", io::Error::last_os_error()))
        } else {
            buf.truncate(ret as usize);
            Ok(buf)
        }
    }

    pub fn send_cmd(&self, region: u32, sub: u32) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; 1024];
        buf[0..4].copy_from_slice(&region.to_le_bytes());
        buf[4..8].copy_from_slice(&sub.to_le_bytes());
        self.bulk_write(&buf, 5000)?;
        self.bulk_read(8, 5000)
    }

    /// Send a control transfer on endpoint 0.
    /// Used by odin4 for the handshake (ODIN/LOKE) before bulk transfers.
    pub fn control_transfer(&self, req_type: u8, request: u8, value: u16, index: u16, data: &[u8], timeout_ms: u32) -> Result<Vec<u8>, String> {
        let mut buf = data.to_vec();
        let ret = unsafe {
            let transfer = usb_control_transfer {
                brequesttype: req_type,
                brequest: request,
                wvalue: value,
                windex: index,
                wlength: buf.len() as u16,
                timeout: timeout_ms,
                data: buf.as_mut_ptr() as *mut c_void,
            };
            ioctl(self.fd, USBDEVFS_CONTROL as _, &transfer)
        };
        if ret < 0 {
            Err(format!("Control transfer: errno {}", io::Error::last_os_error()))
        } else {
            buf.truncate(ret as usize);
            Ok(buf)
        }
    }

    /// Read a zero-length packet (ZLP) from the read endpoint.
    /// Used after bulk reads where total bytes is a multiple of endpoint size.
    pub fn read_zlp(&self) -> Result<(), String> {
        let _ = self.bulk_read(1, 100); // Read 1 byte (will return 0 or timeout)
        Ok(())
    }

    /// Send a pre-handshake command (before ODIN/LOKE handshake).
    /// These commands work on the bulk endpoint without prior handshake.
    /// Known commands: RESET, DVIF, ROOTING, ATQ0, PROMPT, SECCMD
    pub fn pre_handshake_cmd(&self, cmd: &str) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; 1024];
        let cmd_bytes = cmd.as_bytes();
        buf[..cmd_bytes.len()].copy_from_slice(cmd_bytes);
        self.bulk_write(&buf, 5000)?;
        // Read response (variable length, up to 1024 bytes)
        self.bulk_read(1024, 5000)
    }

    /// Send RESET command to reboot the device.
    /// Works before handshake; device reboots to normal mode.
    /// Response: "+RESET: OK\n" (may timeout on stuck bootloader)
    pub fn pre_handshake_reset(&self) -> Result<(), String> {
        let mut buf = vec![0u8; 1024];
        buf[..5].copy_from_slice(b"RESET");
        self.bulk_write(&buf, 5000)?;
        // Read response (may timeout on stuck bootloader)
        match self.bulk_read(1024, 2000) {
            Ok(resp) => {
                let resp_str = String::from_utf8_lossy(&resp);
                println!("  RESET response: {}", resp_str.trim());
            }
            Err(_) => {
                println!("  RESET response: timeout (device may be rebooting)");
            }
        }
        Ok(())
    }

    /// Clear halt on a specific endpoint.
    /// Used to recover from stalled endpoints after EndSession.
    pub fn clear_halt(&self, ep: c_uint) -> Result<(), String> {
        let mut ep_val = ep;
        let ret = unsafe { ioctl(self.fd, USBDEVFS_CLEAR_HALT as _, &mut ep_val) };
        if ret < 0 {
            Err(format!("Clear halt ep 0x{:02X}: errno {}", ep, io::Error::last_os_error()))
        } else {
            Ok(())
        }
    }

    /// Send DVIF command to get device info.
    /// Works before handshake; returns device info string.
    /// Response: "@#MODEL=...;VENDOR=...;FWVER=...;SALES=...;VER=...;DID=...;RAND=...;TMU_TEMP=...@#"
    pub fn pre_handshake_dvif(&self) -> Result<String, String> {
        let resp = self.pre_handshake_cmd("DVIF")?;
        let resp_str = String::from_utf8_lossy(&resp).trim().to_string();
        Ok(resp_str)
    }

    pub fn check_response(&self, resp: &[u8], label: &str) -> Result<(), String> {
        if resp.len() < 8 {
            return Err(format!("{}: short response ({} bytes)", label, resp.len()));
        }
        if resp[0] == 0xFF {
            let code = i32::from_le_bytes([resp[4], resp[5], resp[6], resp[7]]);
            let detail = match code {
                -7 => "Ext4",
                -6 => "Size",
                -5 => "Auth",
                -4 => "Write",
                -3 => "Erase",
                -2 => "WP",
                _ => "",
            };
            if !detail.is_empty() {
                return Err(format!("{}: 0xFF error (code {}, {})", label, code, detail));
            }
            return Err(format!("{}: 0xFF error (code {})", label, code));
        }
        Ok(())
    }
}

impl Drop for UsbDevice {
    fn drop(&mut self) {
        let mut iface = self.interface;
        unsafe { ioctl(self.fd, USBDEVFS_RELEASEINTERFACE as _, &mut iface) };
        unsafe { close(self.fd) };
    }
}
