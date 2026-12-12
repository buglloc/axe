// This file is part of the uutils util-linux package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use jiff::{SignedDuration, Span, Timestamp, Zoned};
use std::sync::OnceLock;
use uucore::error::{UResult, USimpleError};

pub fn raw(timestamp_us: i64) -> String {
    let seconds = timestamp_us / 1000000;
    let sub_seconds = timestamp_us % 1000000;
    format!("{seconds:>5}.{sub_seconds:0>6}")
}

pub fn ctime(timestamp_us: i64) -> UResult<String> {
    Ok(message_time(timestamp_us)?
        .strftime("%a %b %e %H:%M:%S %Y")
        .to_string())
}

pub fn iso(timestamp_us: i64) -> UResult<String> {
    Ok(message_time(timestamp_us)?
        .strftime("%Y-%m-%dT%H:%M:%S,%6f%:z")
        .to_string())
}

#[derive(Default)]
pub struct ReltimeFormatter {
    previous_minute: Option<i64>,
}

impl ReltimeFormatter {
    pub fn format(&mut self, timestamp_us: i64, delta_us: i64) -> UResult<String> {
        let time = message_time(timestamp_us)?;
        let minute = time.timestamp().as_second().div_euclid(60);
        if self.previous_minute.replace(minute) == Some(minute) {
            Ok(delta(delta_us, true))
        } else {
            Ok(time.strftime("%b%e %H:%M").to_string())
        }
    }
}

pub fn delta(micros: i64, signed: bool) -> String {
    let sign = if micros < 0 {
        "-"
    } else if signed {
        "+"
    } else {
        ""
    };
    let magnitude = micros.unsigned_abs();
    let seconds = magnitude / 1_000_000;
    let fraction = magnitude % 1_000_000;
    let width: usize = if signed { 11 } else { 12 };
    let digits = seconds.checked_ilog10().unwrap_or(0) as usize + 1;
    let padding = width.saturating_sub(sign.len() + digits + 7);
    format!("{:padding$}{sign}{seconds}.{fraction:06}", "")
}

fn parse_bound(s: &str, now: Zoned) -> Option<Timestamp> {
    let s = s.trim();
    if s.starts_with(['+', '-']) || s.ends_with(" ago") {
        if let Ok(span) = s.parse::<Span>() {
            return now.checked_add(span).ok().map(|time| time.timestamp());
        }
    }
    let time = parse_datetime::parse_datetime_at_date(now, s)
        .ok()?
        .into_zoned()?;
    if matches!(s, "today" | "yesterday" | "tomorrow") {
        return time.start_of_day().ok().map(|day| day.timestamp());
    }
    Some(time.timestamp())
}

pub fn time_since_boot(s: &str, now: &Zoned) -> UResult<Option<i64>> {
    let bound = parse_bound(s, now.clone())
        .ok_or_else(|| USimpleError::new(1, format!("invalid time value \"{s}\"")))?;
    // util-linux uses a zero Unix timestamp to disable either bound.
    if bound == Timestamp::UNIX_EPOCH {
        return Ok(None);
    }
    Ok(Some(
        bound.as_microsecond() - boot_time()?.timestamp().as_microsecond(),
    ))
}

fn message_time(microseconds: i64) -> UResult<Zoned> {
    boot_time()?
        .checked_add(SignedDuration::from_micros(microseconds))
        .map_err(|_| USimpleError::new(1, "message timestamp out of range"))
}

static BOOT_TIME: OnceLock<Option<Zoned>> = OnceLock::new();

/// Wall-clock time corresponding to kernel timestamp zero.
fn boot_time() -> UResult<&'static Zoned> {
    BOOT_TIME
        .get_or_init(lookup_boot_time)
        .as_ref()
        .ok_or_else(|| USimpleError::new(1, "cannot get the system boot time"))
}

#[cfg(feature = "fixed-boot-time")]
fn lookup_boot_time() -> Option<Zoned> {
    "2024-11-18T19:34:12.866807+07:00[+07:00]".parse().ok()
}

// KMSG timestamps exclude suspend time. Subtracting CLOCK_MONOTONIC is
// equivalent to adding the time spent suspended to the system boot time.
#[cfg(not(feature = "fixed-boot-time"))]
#[cfg(any(target_os = "linux", target_os = "android"))]
fn lookup_boot_time() -> Option<Zoned> {
    use uucore::libc;

    let mut uptime = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let now = Timestamp::now();
    // SAFETY: `uptime` is a valid timespec for clock_gettime to write.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut uptime) } != 0 {
        return None;
    }
    let uptime = SignedDuration::new(time_t_secs(uptime.tv_sec), uptime.tv_nsec as i32);
    let boot = now.checked_sub(uptime).ok()?;
    Some(boot.to_zoned(jiff::tz::TimeZone::system()))
}

// time_t is 32 bits on some targets, such as 32-bit Android.
#[cfg(not(feature = "fixed-boot-time"))]
#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "freebsd"
))]
#[allow(clippy::useless_conversion)]
fn time_t_secs(secs: uucore::libc::time_t) -> i64 {
    secs.into()
}

// kern.boottime, which `uptime` and `who -b` read there too.
#[cfg(not(feature = "fixed-boot-time"))]
#[cfg(any(target_os = "macos", target_os = "freebsd"))]
fn lookup_boot_time() -> Option<Zoned> {
    use uucore::libc;

    let mut mib = [libc::CTL_KERN, libc::KERN_BOOTTIME];
    let mut boot = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut len = std::mem::size_of::<libc::timeval>();
    // SAFETY: kern.boottime is a timeval, and `boot` and `len` describe a
    // buffer of that size for sysctl to write.
    let res = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            &mut boot as *mut libc::timeval as *mut libc::c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if res != 0 {
        return None;
    }
    let nanos = i32::try_from(boot.tv_usec).ok()? * 1000;
    let boot = jiff::Timestamp::new(time_t_secs(boot.tv_sec), nanos).ok()?;
    Some(boot.to_zoned(jiff::tz::TimeZone::system()))
}

#[cfg(not(feature = "fixed-boot-time"))]
#[cfg(unix)]
#[cfg(not(any(
    target_os = "openbsd",
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "freebsd"
)))]
fn lookup_boot_time() -> Option<Zoned> {
    for record in uucore::utmpx::Utmpx::iter_all_records() {
        if record.record_type() == uucore::utmpx::BOOT_TIME {
            let boot = jiff::Timestamp::from_nanosecond(record.login_time().unix_timestamp_nanos())
                .ok()?;
            return Some(boot.to_zoned(jiff::tz::TimeZone::system()));
        }
    }
    None
}

#[cfg(not(feature = "fixed-boot-time"))]
#[cfg(any(windows, target_os = "openbsd"))]
fn lookup_boot_time() -> Option<Zoned> {
    None
}

#[cfg(test)]
#[cfg(not(feature = "fixed-boot-time"))]
mod tests {
    use super::*;

    #[test]
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn message_time_tracks_the_kernel_monotonic_clock() {
        let mut clock = uucore::libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let before = Timestamp::now();
        let origin = lookup_boot_time().unwrap();
        // SAFETY: `clock` points to writable storage for the returned time.
        assert_eq!(
            unsafe { uucore::libc::clock_gettime(uucore::libc::CLOCK_MONOTONIC, &mut clock) },
            0
        );
        let elapsed = SignedDuration::new(time_t_secs(clock.tv_sec), clock.tv_nsec as i32);
        let message = origin.timestamp().checked_add(elapsed).unwrap();
        assert!(message >= before && message <= Timestamp::now());
    }

    #[test]
    fn relative_bounds_distinguish_calendar_days_from_elapsed_hours() {
        let now: Zoned = "2024-07-14T12:34:56+05:45[+05:45]".parse().unwrap();
        for (input, expected) in [
            ("today", "2024-07-14T00:00:00+05:45"),
            ("yesterday", "2024-07-13T00:00:00+05:45"),
            ("tomorrow", "2024-07-15T00:00:00+05:45"),
            ("-1h30m", "2024-07-14T11:04:56+05:45"),
            ("5m ago", "2024-07-14T12:29:56+05:45"),
            ("-60s", "2024-07-14T12:33:56+05:45"),
        ] {
            assert_eq!(
                parse_bound(input, now.clone()),
                Some(expected.parse().unwrap()),
                "{input}"
            );
        }
        assert!(parse_bound("-60", now).is_none());
    }

    #[test]
    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    fn boot_time_comes_from_kern_boottime() {
        let since_boot = Zoned::now().duration_since(boot_time().unwrap());
        assert!(
            since_boot > SignedDuration::ZERO && since_boot < SignedDuration::from_hours(87600)
        );
    }
}
