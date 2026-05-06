//! USB ioctl constants and structs for Linux USBFS.

use libc::{c_uint, c_void};

// ─── USB ioctl constants (Linux) ────────────────────────────────────────────

const USBDEVFS_TYPE: u8 = b'U';

macro_rules! _IO {
    ($t:expr, $n:expr) => {
        // Linux _IO(type, nr) = _IOC(_IOC_NONE, type, nr, 0)
        // No direction bits, no size
        ((($t as u32) << 8) | (($n as u32) << 0))
    };
}

macro_rules! _IOWR {
    ($t:expr, $n:expr, $s:expr) => {
        ((3u32 << 30) | (($t as u32) << 8) | (($n as u32) << 0) | (($s as u32) << 16))
    };
}

macro_rules! _IOR {
    ($t:expr, $n:expr, $s:expr) => {
        ((2u32 << 30) | (($t as u32) << 8) | (($n as u32) << 0) | (($s as u32) << 16))
    };
}

pub const USBDEVFS_CLAIMINTERFACE: u32 = _IOR!(USBDEVFS_TYPE, 15, std::mem::size_of::<c_uint>());
pub const USBDEVFS_RELEASEINTERFACE: u32 = _IOR!(USBDEVFS_TYPE, 16, std::mem::size_of::<c_uint>());
pub const USBDEVFS_BULK: u32 = _IOWR!(USBDEVFS_TYPE, 2, std::mem::size_of::<usb_bulk_transfer>());
pub const USBDEVFS_CONTROL: u32 = _IOWR!(USBDEVFS_TYPE, 0, std::mem::size_of::<usb_control_transfer>());
pub const USBDEVFS_CLEAR_HALT: u32 = _IOR!(USBDEVFS_TYPE, 21, std::mem::size_of::<c_uint>()); // _IOR('U', 21, unsigned int) per usbdevice_fs.h

// ─── USB structs ────────────────────────────────────────────────────────────

/// Matches kernel struct usbdevfs_bulktransfer (linux/usbdevice_fs.h).
/// NOTE: The kernel struct has NO actual_length field. The return value of
/// the ioctl call IS the actual number of bytes transferred.
/// Size must be exactly 20 bytes on 64-bit.
#[repr(C)]
pub struct usb_bulk_transfer {
    pub ep: c_uint,
    pub len: c_uint,
    pub timeout: c_uint,
    pub data: *mut c_void,
}

/// Matches kernel struct usbdevfs_ctrltransfer (linux/usbdevice_fs.h).
/// NOTE: wLength is __u16 (16-bit), not __u32. Size must be exactly 20 bytes on 64-bit.
#[repr(C)]
pub struct usb_control_transfer {
    pub brequesttype: u8,
    pub brequest: u8,
    pub wvalue: u16,
    pub windex: u16,
    pub wlength: u16,
    pub timeout: c_uint,
    pub data: *mut c_void,
}

// Compile-time assertions: struct sizes must match kernel headers exactly
// On 64-bit, both are 24 bytes due to pointer alignment padding
const _: () = {
    assert!(std::mem::size_of::<usb_bulk_transfer>() == 24);
    assert!(std::mem::size_of::<usb_control_transfer>() == 24);
};
