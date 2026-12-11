use crate::{BusError, MemAttrs, MemOps, MemResult};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const RTC_SIZE: u64 = 48;

/// Host wall-clock time, read-only. Reading `unix_lo` (offset 0)
/// latches a snapshot; the remaining registers report that same
/// instant, so a guest never sees a torn date across a second
/// boundary. Broken-down fields are UTC. Reset clears the latch.
#[derive(Debug, Default)]
pub struct Rtc {
    latched: Mutex<Option<Snapshot>>,
}

#[derive(Debug, Clone, Copy)]
struct Snapshot {
    unix: u64,
    nanos: u32,
}

impl Snapshot {
    fn now() -> Self {
        let d = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Self {
            unix: d.as_secs(),
            nanos: d.subsec_nanos(),
        }
    }

    fn register(&self, offset: u64) -> Option<u32> {
        let (year, month, day, weekday, day_of_year) = civil(self.unix);
        let secs = self.unix % 86_400;
        Some(match offset {
            0 => self.unix as u32,
            4 => (self.unix >> 32) as u32,
            8 => self.nanos,
            12 => 0, // UTC offset minutes; fields are UTC.
            16 => year,
            20 => month,
            24 => day,
            28 => (secs / 3600) as u32,
            32 => ((secs / 60) % 60) as u32,
            36 => (secs % 60) as u32,
            40 => weekday,
            44 => day_of_year,
            _ => return None,
        })
    }
}

/// Days-to-civil conversion (Howard Hinnant's algorithm).
/// Returns (year, month, day, weekday 0=Sunday, day of year 1-based).
fn civil(unix: u64) -> (u32, u32, u32, u32, u32) {
    let days = (unix / 86_400) as i64;
    let weekday = (days + 4).rem_euclid(7) as u32; // 1970-01-01 was Thursday.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    // Day of year from month/day with the Gregorian leap rule.
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let day_of_year: i64 = month_days[..(month - 1) as usize].iter().sum::<i64>() + day;
    (
        year as u32,
        month as u32,
        day as u32,
        weekday,
        day_of_year as u32,
    )
}

impl Rtc {
    pub fn reset(&self) {
        *self.latched.lock().unwrap() = None;
    }
}

impl MemOps for Rtc {
    fn read(&self, o: u64, d: &mut [u8], _: MemAttrs) -> MemResult {
        let mut latched = self.latched.lock().unwrap();
        if o == 0 || latched.is_none() {
            *latched = Some(Snapshot::now());
        }
        let snap = latched.unwrap();
        match d.len() {
            4 => {
                let v = snap.register(o).ok_or(BusError::BadAccess)?;
                d.copy_from_slice(&v.to_le_bytes());
            }
            8 if o == 0 => d.copy_from_slice(&snap.unix.to_le_bytes()),
            _ => return Err(BusError::BadAccess),
        }
        Ok(())
    }

    fn write(&self, _: u64, _: &[u8], _: MemAttrs) -> MemResult {
        Err(BusError::BadAccess)
    }
}
