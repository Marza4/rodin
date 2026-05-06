//! PIT (Partition Information Table) parsing.

use std::io::{Read, Cursor};

// ─── PIT parsing ────────────────────────────────────────────────────────────

#[derive(Debug)]
pub struct PitEntry {
    pub binary_type: i32,
    pub device_type: i32,
    pub partition_id: i32,
    #[allow(dead_code)]
    pub attributes: i32,
    #[allow(dead_code)]
    pub update_attributes: i32,
    pub block_size: i32,
    pub block_count: i32,
    #[allow(dead_code)]
    pub file_offset: i32,
    #[allow(dead_code)]
    pub file_size: i32,
    pub partition: String,
    pub file_name: String,
    #[allow(dead_code)]
    pub delta_name: String,
}

#[derive(Debug)]
pub struct PitData {
    pub entries: Vec<PitEntry>,
}

impl PitData {
    pub fn parse(buf: &[u8]) -> Result<Self, String> {
        let mut cursor = Cursor::new(buf);
        let magic = read_le32(&mut cursor)?;
        if magic != 0x12349876 {
            return Err(format!("PIT magic mismatch: 0x{:08X}", magic));
        }
        let num_entries = read_le32(&mut cursor)? as usize;
        // Extra header fields (matches Thor)
        let _unknown = read_ascii_string(&mut cursor, 8)?;
        let _project = read_ascii_string(&mut cursor, 8)?;
        let _reserved = read_le32(&mut cursor)?;
        let mut entries = Vec::with_capacity(num_entries);
        for _ in 0..num_entries {
            let entry = PitEntry {
                binary_type: read_le32(&mut cursor)?,
                device_type: read_le32(&mut cursor)?,
                partition_id: read_le32(&mut cursor)?,
                attributes: read_le32(&mut cursor)?,
                update_attributes: read_le32(&mut cursor)?,
                block_size: read_le32(&mut cursor)?,
                block_count: read_le32(&mut cursor)?,
                file_offset: read_le32(&mut cursor)?,
                file_size: read_le32(&mut cursor)?,
                partition: read_ascii_string(&mut cursor, 32)?,
                file_name: read_ascii_string(&mut cursor, 32)?,
                delta_name: read_ascii_string(&mut cursor, 32)?,
            };
            entries.push(entry);
        }
        Ok(PitData { entries })
    }

    pub fn find_by_filename(&self, filename: &str) -> Option<&PitEntry> {
        self.entries.iter().find(|e| e.file_name == filename)
    }

    pub fn find_by_partition(&self, partition: &str) -> Option<&PitEntry> {
        self.entries
            .iter()
            .find(|e| e.partition == partition || e.partition == partition.to_lowercase())
    }
}

// ─── Helpers ────────────────────────────────────────────────────────────────

pub fn read_le32(cursor: &mut Cursor<&[u8]>) -> Result<i32, String> {
    let mut buf = [0u8; 4];
    cursor.read_exact(&mut buf).map_err(|e| format!("Read: {}", e))?;
    Ok(i32::from_le_bytes(buf))
}

pub fn read_ascii_string(cursor: &mut Cursor<&[u8]>, len: usize) -> Result<String, String> {
    let mut buf = vec![0u8; len];
    cursor.read_exact(&mut buf).map_err(|e| format!("Read: {}", e))?;
    let end = buf.iter().position(|&b| b == 0).unwrap_or(len);
    Ok(String::from_utf8_lossy(&buf[..end]).to_string())
}
