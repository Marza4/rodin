//! Progress tracking for flash operations.

use std::io::{self, Write};
use std::time::Instant;

// ─── Progress tracking ──────────────────────────────────────────────────────

pub struct Progress {
    total_bytes: u64,
    sent_bytes: u64,
    sequence_index: usize,
    total_sequences: usize,
    start_time: Instant,
    #[allow(dead_code)]
    last_update: Instant,
    #[allow(dead_code)]
    last_sent: u64,
}

impl Progress {
    pub fn new(total_bytes: u64, total_sequences: usize) -> Self {
        let now = Instant::now();
        Progress {
            total_bytes,
            sent_bytes: 0,
            sequence_index: 0,
            total_sequences,
            start_time: now,
            last_update: now,
            last_sent: 0,
        }
    }

    pub fn update(&mut self, sent_bytes: u64, sequence_index: usize) {
        self.sent_bytes = sent_bytes;
        self.sequence_index = sequence_index;
        let now = Instant::now();
        let elapsed = now.duration_since(self.start_time).as_secs_f64();
        let speed = if elapsed > 0.0 {
            sent_bytes as f64 / elapsed
        } else {
            0.0
        };
        let remaining = if speed > 0.0 {
            (self.total_bytes - sent_bytes) as f64 / speed
        } else {
            0.0
        };
        let pct = if self.total_bytes > 0 {
            (sent_bytes * 100) / self.total_bytes
        } else {
            0
        };
        let speed_str = format_speed(speed);
        let remaining_str = format_time(remaining);
        print!("\r  [{}/{}] {} bytes ({}%)  {}  ETA {}",
            sequence_index + 1,
            self.total_sequences,
            format_size(sent_bytes),
            pct,
            speed_str,
            remaining_str);
        io::stdout().flush().ok();
    }

    pub fn finish(&self) {
        let elapsed = self.start_time.elapsed().as_secs_f64();
        let speed = if elapsed > 0.0 {
            self.sent_bytes as f64 / elapsed
        } else {
            0.0
        };
        println!("\r  [{}] {} bytes (100%)  {}  {:.1}s",
            self.total_sequences,
            format_size(self.sent_bytes),
            format_speed(speed),
            elapsed);
    }
}

// ─── Formatting helpers ─────────────────────────────────────────────────────

pub fn format_size(bytes: u64) -> String {
    if bytes > 1_048_576 {
        format!("{:.1} MiB", bytes as f64 / 1_048_576.0)
    } else if bytes > 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{} B", bytes)
    }
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    if bytes_per_sec > 1_048_576.0 {
        format!("{:.1} MiB/s", bytes_per_sec / 1_048_576.0)
    } else if bytes_per_sec > 1024.0 {
        format!("{:.1} KiB/s", bytes_per_sec / 1024.0)
    } else {
        format!("{:.0} B/s", bytes_per_sec)
    }
}

pub fn format_time(seconds: f64) -> String {
    if seconds > 60.0 {
        format!("{:.0}m {:.0}s", seconds / 60.0, seconds % 60.0)
    } else {
        format!("{:.0}s", seconds)
    }
}
