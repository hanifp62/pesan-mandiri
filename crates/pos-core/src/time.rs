//! Outlet-local business dates, opening hours, Indonesian date labels and the Midtrans
//! `order_time` (05 3.16). All inputs are Unix milliseconds UTC plus the outlet's
//! `utc_offset_minutes` (default 420 = WIB).

use ::time::macros::format_description;
use ::time::{Date, Duration, OffsetDateTime, Time, UtcOffset};

use crate::api::OpeningHours;
use crate::error::{AppError, ErrorCode};

/// A timestamp or offset outside the supported range.
#[derive(Debug, thiserror::Error)]
pub enum TimeError {
    /// Out of range for the `time` crate or the outlet offset limits.
    #[error("timestamp or offset out of range")]
    OutOfRange,
}

fn offset(utc_offset_minutes: i32) -> Result<UtcOffset, TimeError> {
    UtcOffset::from_whole_seconds(utc_offset_minutes.saturating_mul(60))
        .map_err(|_| TimeError::OutOfRange)
}

fn local(now_ms: i64, utc_offset_minutes: i32) -> Result<OffsetDateTime, TimeError> {
    let offset = offset(utc_offset_minutes)?;
    let utc = OffsetDateTime::from_unix_timestamp_nanos(i128::from(now_ms) * 1_000_000)
        .map_err(|_| TimeError::OutOfRange)?;
    Ok(utc.to_offset(offset))
}

fn to_ms(dt: OffsetDateTime) -> Result<i64, TimeError> {
    i64::try_from(dt.unix_timestamp_nanos() / 1_000_000).map_err(|_| TimeError::OutOfRange)
}

/// `YYYY-MM-DD` in outlet local time.
pub fn business_date(now_ms: i64, utc_offset_minutes: i32) -> Result<String, TimeError> {
    let fmt = format_description!("[year]-[month]-[day]");
    local(now_ms, utc_offset_minutes)?
        .date()
        .format(&fmt)
        .map_err(|_| TimeError::OutOfRange)
}

const DAYS_ID: [&str; 7] = [
    "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu", "Minggu",
];
const MONTHS_ID: [&str; 12] = [
    "Januari",
    "Februari",
    "Maret",
    "April",
    "Mei",
    "Juni",
    "Juli",
    "Agustus",
    "September",
    "Oktober",
    "November",
    "Desember",
];

/// `Jumat, 27 November 2026`.
pub fn long_date_id(now_ms: i64, utc_offset_minutes: i32) -> Result<String, TimeError> {
    let dt = local(now_ms, utc_offset_minutes)?;
    let day = DAYS_ID[usize::from(dt.weekday().number_days_from_monday())];
    let month = MONTHS_ID[usize::from(u8::from(dt.month()) - 1)];
    Ok(format!("{day}, {} {month} {}", dt.day(), dt.year()))
}

const MONTHS_SHORT_ID: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
];

/// `Kamis, 26 Nov 2026` (3.7): weekday, day, short month, year in outlet local time.
pub fn short_date_id(now_ms: i64, utc_offset_minutes: i32) -> Result<String, TimeError> {
    let dt = local(now_ms, utc_offset_minutes)?;
    let day = DAYS_ID[usize::from(dt.weekday().number_days_from_monday())];
    let month = MONTHS_SHORT_ID[usize::from(u8::from(dt.month()) - 1)];
    Ok(format!("{day}, {} {month} {}", dt.day(), dt.year()))
}

/// Zone suffix of opening hours (3.7): 420 `WIB`, 480 `WITA`, 540 `WIT`, otherwise `UTC+H`
/// (`UTC+5:30`, `UTC-3` for offsets that are not whole hours or are negative).
pub fn zone_suffix(utc_offset_minutes: i32) -> String {
    match utc_offset_minutes {
        420 => "WIB".to_owned(),
        480 => "WITA".to_owned(),
        540 => "WIT".to_owned(),
        other => {
            let sign = if other < 0 { '-' } else { '+' };
            let abs = other.unsigned_abs();
            let (h, m) = (abs / 60, abs % 60);
            if m == 0 {
                format!("UTC{sign}{h}")
            } else {
                format!("UTC{sign}{h}:{m:02}")
            }
        }
    }
}

/// `14.35`: Indonesian time notation uses a dot (PUEBI).
pub fn local_hhmm(ms: i64, utc_offset_minutes: i32) -> Result<String, TimeError> {
    let dt = local(ms, utc_offset_minutes)?;
    Ok(format!("{:02}.{:02}", dt.hour(), dt.minute()))
}

/// ISO weekday (1 = Senin .. 7 = Minggu) and minute of the day (0 to 1439) in local time.
pub fn local_weekday_minute(ms: i64, utc_offset_minutes: i32) -> Result<(u8, u16), TimeError> {
    let dt = local(ms, utc_offset_minutes)?;
    let weekday = dt.weekday().number_from_monday();
    let minute = u16::from(dt.hour()) * 60 + u16::from(dt.minute());
    Ok((weekday, minute))
}

/// `"08:00"` -> 480, `"24:00"` -> 1440. `None` when malformed or out of range.
pub fn parse_hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let h: u16 = h.parse().ok()?;
    let m: u16 = m.parse().ok()?;
    let total = h.checked_mul(60)?.checked_add(m)?;
    (m < 60 && total <= 1440).then_some(total)
}

/// 480 -> `"08:00"`, 1440 -> `"24:00"`.
pub fn format_hhmm(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// `true` when `ms` falls inside an opening-hours row of its local weekday. An outlet with no
/// rows is always open. Malformed rows never open the outlet.
pub fn is_open(hours: &[OpeningHours], ms: i64, utc_offset_minutes: i32) -> bool {
    if hours.is_empty() {
        return true;
    }
    let Ok((weekday, minute)) = local_weekday_minute(ms, utc_offset_minutes) else {
        return false;
    };
    hours.iter().any(|h| {
        h.weekday == weekday
            && matches!(
                (parse_hhmm(&h.open), parse_hhmm(&h.close)),
                (Some(open), Some(close)) if open <= minute && minute < close
            )
    })
}

/// The next opening instant after `ms` (Unix ms UTC) within 8 days; `None` when open now,
/// when there are no rows (always open), or when no row ever opens.
pub fn next_open_at(hours: &[OpeningHours], ms: i64, utc_offset_minutes: i32) -> Option<i64> {
    if hours.is_empty() || is_open(hours, ms, utc_offset_minutes) {
        return None;
    }
    let now = local(ms, utc_offset_minutes).ok()?;
    let mut best: Option<i64> = None;
    for day in 0..=7_i64 {
        let date = now.date().checked_add(Duration::days(day))?;
        let weekday = date.weekday().number_from_monday();
        for h in hours.iter().filter(|h| h.weekday == weekday) {
            let Some(open) = parse_hhmm(&h.open) else {
                continue;
            };
            if open >= 1440 {
                continue;
            }
            let time = Time::from_hms(
                u8::try_from(open / 60).ok()?,
                u8::try_from(open % 60).ok()?,
                0,
            )
            .ok()?;
            let candidate = to_ms(date.with_time(time).assume_offset(now.offset())).ok()?;
            if candidate > ms && best.is_none_or(|b| candidate < b) {
                best = Some(candidate);
            }
        }
        if best.is_some() {
            return best;
        }
    }
    best
}

/// `"2026-11-27 11:54:12 +0700"`, the Midtrans `custom_expiry.order_time` format.
pub fn midtrans_order_time(ms: i64, utc_offset_minutes: i32) -> Result<String, TimeError> {
    let fmt = format_description!(
        "[year]-[month]-[day] [hour]:[minute]:[second] [offset_hour sign:mandatory][offset_minute]"
    );
    local(ms, utc_offset_minutes)?
        .format(&fmt)
        .map_err(|_| TimeError::OutOfRange)
}

/// Validates a real calendar date `YYYY-MM-DD` (06 SEC-66); REPORT_DATE_INVALID otherwise.
pub fn parse_business_date(s: &str) -> Result<String, AppError> {
    let fmt = format_description!("[year]-[month]-[day]");
    let invalid = || AppError::coded(ErrorCode::ReportDateInvalid);
    if s.len() != 10 {
        return Err(invalid());
    }
    let date = Date::parse(s, &fmt).map_err(|_| invalid())?;
    date.format(&fmt).map_err(|_| invalid())
}

/// `[start, end)` of a business date in Unix ms UTC (local midnight to the next midnight).
pub fn business_day_bounds(
    business_date: &str,
    utc_offset_minutes: i32,
) -> Result<(i64, i64), TimeError> {
    let fmt = format_description!("[year]-[month]-[day]");
    let date = Date::parse(business_date, &fmt).map_err(|_| TimeError::OutOfRange)?;
    let offset = offset(utc_offset_minutes)?;
    let start = date.midnight().assume_offset(offset);
    let end = start
        .checked_add(Duration::days(1))
        .ok_or(TimeError::OutOfRange)?;
    Ok((to_ms(start)?, to_ms(end)?))
}

/// The business date `days` days before the one containing `now_ms` (PII purge cut-off).
pub fn business_date_days_before(
    now_ms: i64,
    utc_offset_minutes: i32,
    days: i64,
) -> Result<String, TimeError> {
    let fmt = format_description!("[year]-[month]-[day]");
    local(now_ms, utc_offset_minutes)?
        .date()
        .checked_sub(Duration::days(days))
        .ok_or(TimeError::OutOfRange)?
        .format(&fmt)
        .map_err(|_| TimeError::OutOfRange)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-11-26T17:30:00Z is 2026-11-27 00:30 WIB (UTC+7), a Friday (Jumat)
    const MS: i64 = 1_795_714_200_000;

    fn hours(rows: &[(u8, &str, &str)]) -> Vec<OpeningHours> {
        rows.iter()
            .map(|(weekday, open, close)| OpeningHours {
                weekday: *weekday,
                open: (*open).to_owned(),
                close: (*close).to_owned(),
            })
            .collect()
    }

    #[test]
    fn wib_midnight_rollover() {
        // 2026-11-26T17:30:00Z is 2026-11-27 00:30 WIB (UTC+7)
        let ms = 1_795_714_200_000;
        assert_eq!(business_date(ms, 0).unwrap(), "2026-11-26");
        assert_eq!(business_date(ms, 420).unwrap(), "2026-11-27");
        assert_eq!(long_date_id(ms, 420).unwrap(), "Jumat, 27 November 2026");
        assert_eq!(short_date_id(ms, 0).unwrap(), "Kamis, 26 Nov 2026");
        assert_eq!(short_date_id(ms, 420).unwrap(), "Jumat, 27 Nov 2026");
    }

    #[test]
    fn zone_suffixes() {
        assert_eq!(zone_suffix(420), "WIB");
        assert_eq!(zone_suffix(480), "WITA");
        assert_eq!(zone_suffix(540), "WIT");
        assert_eq!(zone_suffix(0), "UTC+0");
        assert_eq!(zone_suffix(600), "UTC+10");
        assert_eq!(zone_suffix(330), "UTC+5:30");
        assert_eq!(zone_suffix(-180), "UTC-3");
    }

    #[test]
    fn local_clock_and_weekday() {
        assert_eq!(local_hhmm(MS, 420).unwrap(), "00.30");
        assert_eq!(local_hhmm(MS, 0).unwrap(), "17.30");
        assert_eq!(local_weekday_minute(MS, 420).unwrap(), (5, 30));
        assert_eq!(local_weekday_minute(MS, 0).unwrap(), (4, 17 * 60 + 30));
        assert!(local_hhmm(MS, 100_000).is_err());
    }

    #[test]
    fn hhmm_parsing() {
        assert_eq!(parse_hhmm("08:00"), Some(480));
        assert_eq!(parse_hhmm("24:00"), Some(1440));
        assert_eq!(parse_hhmm("24:01"), None);
        assert_eq!(parse_hhmm("8:00"), None);
        assert_eq!(parse_hhmm("08:60"), None);
        assert_eq!(format_hhmm(1439), "23:59");
    }

    #[test]
    fn opening_hours_edges() {
        assert!(is_open(&[], MS, 420), "no rows means always open");
        // Friday 00:30 WIB
        let h = hours(&[(5, "00:30", "01:00")]);
        assert!(is_open(&h, MS, 420), "open minute is inclusive");
        let h = hours(&[(5, "00:00", "00:30")]);
        assert!(!is_open(&h, MS, 420), "close minute is exclusive");
        let h = hours(&[(4, "00:00", "24:00")]);
        assert!(!is_open(&h, MS, 420), "another weekday");
        let h = hours(&[(5, "xx", "24:00")]);
        assert!(!is_open(&h, MS, 420), "malformed rows never open");
    }

    #[test]
    fn next_opening() {
        // Friday 00:30 WIB; opens Friday 08:00 WIB = 01:00Z
        let h = hours(&[(5, "08:00", "17:00"), (6, "09:00", "15:00")]);
        let next = next_open_at(&h, MS, 420).unwrap();
        assert_eq!(local_hhmm(next, 420).unwrap(), "08.00");
        assert_eq!(business_date(next, 420).unwrap(), "2026-11-27");
        // Friday 18:00 WIB: next is Saturday 09:00
        let evening = MS + (17 * 60 + 30) * 60_000;
        let next = next_open_at(&h, evening, 420).unwrap();
        assert_eq!(business_date(next, 420).unwrap(), "2026-11-28");
        assert_eq!(local_hhmm(next, 420).unwrap(), "09.00");
        assert_eq!(next_open_at(&h, MS + 8 * 3_600_000, 420), None, "open now");
        assert_eq!(next_open_at(&[], MS, 420), None);
    }

    #[test]
    fn midtrans_time() {
        assert_eq!(
            midtrans_order_time(MS, 420).unwrap(),
            "2026-11-27 00:30:00 +0700"
        );
        assert_eq!(
            midtrans_order_time(MS, -150).unwrap(),
            "2026-11-26 15:00:00 -0230"
        );
    }

    #[test]
    fn report_dates() {
        assert_eq!(parse_business_date("2026-11-27").unwrap(), "2026-11-27");
        for bad in [
            "2026-02-30",
            "2026-13-01",
            "27-11-2026",
            "2026-11-7",
            "2026-11-27x",
            "",
        ] {
            assert_eq!(
                parse_business_date(bad).unwrap_err().error_code(),
                ErrorCode::ReportDateInvalid,
                "{bad}"
            );
        }
        let (start, end) = business_day_bounds("2026-11-27", 420).unwrap();
        assert_eq!(start, MS - 30 * 60_000);
        assert_eq!(end - start, 86_400_000);
        assert_eq!(
            business_date_days_before(MS, 420, 30).unwrap(),
            "2026-10-28"
        );
    }
}
