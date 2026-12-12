use std::io::Write;

#[cfg(target_os = "linux")]
use jiff::ZonedDateTime;
#[cfg(target_os = "linux")]
use jiff::fmt::strtime::BrokenDownTime;
use jiff::tz::Offset;

fn offset_sign(offset: Offset) -> char {
    if offset.is_negative() { '-' } else { '+' }
}

pub(super) fn write_minute_offset(output: &mut Vec<u8>, offset: Offset, separator: &str) {
    // Minute-only formats round historical offsets that have a seconds component.
    let minutes = (offset.seconds().unsigned_abs() + 30) / 60;
    let sign = offset_sign(offset);
    let (hours, minutes) = (minutes / 60, minutes % 60);
    write!(output, "{sign}{hours:02}{separator}{minutes:02}").unwrap();
}

#[cfg(target_os = "linux")]
fn write_auto_fraction(output: &mut Vec<u8>, nanoseconds: i32) {
    if nanoseconds == 0 {
        return;
    }
    if nanoseconds % 1_000_000 == 0 {
        write!(output, ".{:03}", nanoseconds / 1_000_000).unwrap();
    } else if nanoseconds % 1_000 == 0 {
        write!(output, ".{:06}", nanoseconds / 1_000).unwrap();
    } else {
        write!(output, ".{nanoseconds:09}").unwrap();
    }
}

#[cfg(target_os = "linux")]
pub(super) fn write_watch_timestamp(
    output: &mut Vec<u8>,
    time: &ZonedDateTime,
    mut format: &str,
) -> Result<(), String> {
    // --timefmt uses Chrono's directive grammar. Delegate matching directives to Jiff;
    // keep the existing fractional widths, numeric zone, and composite formats.
    let fields = BrokenDownTime::from(time);
    while let Some(percent) = format.find('%') {
        output.extend_from_slice(&format.as_bytes()[..percent]);
        format = &format[percent..];
        let len = match &format.as_bytes()[1..] {
            [b'.', b'3' | b'6' | b'9', b'f', ..] | [b':', b':', b'z', ..] => 4,
            [b':', b':', b':', b'z', ..] => 5,
            [b'.' | b'3' | b'6' | b'9', b'f', ..] | [b':', b'z', ..] => 3,
            [b'-' | b'_' | b'0', code, ..] if b"CGHIMSUVWYdefgjklmqsuwy".contains(code) => 3,
            [code, ..] if b"%+ABCDFGHIMPRSTUVWXYZabcdefghjklmnpqrstuvwxyz".contains(code) => 2,
            _ => return Err(format!("invalid --timefmt directive near {format:?}")),
        };
        let (directive, rest) = format.split_at(len);
        let nanoseconds = time.subsec_nanosecond();
        let offset = time.offset();
        let replacement = match directive {
            "%+" => {
                fields
                    .format("%FT%T", &mut *output)
                    .map_err(|error| error.to_string())?;
                write_auto_fraction(output, nanoseconds);
                write_minute_offset(output, offset, ":");
                ""
            }
            "%.f" => {
                write_auto_fraction(output, nanoseconds);
                ""
            }
            "%-f" => {
                write!(output, "{nanoseconds}").unwrap();
                ""
            }
            "%_f" => {
                write!(output, "{nanoseconds:9}").unwrap();
                ""
            }
            "%s" | "%-s" | "%0s" | "%_s" => {
                let timestamp = time.timestamp();
                let seconds = timestamp.as_second() - i64::from(timestamp.subsec_nanosecond() < 0);
                match directive {
                    "%0s" => write!(output, "{seconds:09}"),
                    "%_s" => write!(output, "{seconds:9}"),
                    _ => write!(output, "{seconds}"),
                }
                .unwrap();
                ""
            }
            "%z" | "%:z" => {
                write_minute_offset(output, offset, if directive == "%z" { "" } else { ":" });
                ""
            }
            "%:::z" => {
                let sign = offset_sign(offset);
                let hours = offset.seconds().unsigned_abs() / 3600;
                write!(output, "{sign}{hours:02}").unwrap();
                ""
            }
            "%f" | "%0f" => "%9f",
            "%C" | "%0C" => "%02C",
            "%_C" => "%_2C",
            "%Z" => "%:z",
            "%c" => "%a %b %e %T %Y",
            "%r" => "%I:%M:%S %p",
            "%v" => "%e-%b-%Y",
            "%x" => "%D",
            "%X" => "%T",
            _ => directive,
        };
        if !replacement.is_empty() {
            fields
                .format(replacement, &mut *output)
                .map_err(|error| error.to_string())?;
        }
        format = rest;
    }
    output.extend_from_slice(format.as_bytes());
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn watcher_composite_formats_and_fractions_keep_their_layout() {
        let time = date(2024, 7, 8)
            .at(4, 5, 6, 120_000_000)
            .to_zoned_datetime(Offset::from_seconds(19_800).unwrap().to_time_zone())
            .unwrap();
        let mut output = Vec::new();
        write_watch_timestamp(
            &mut output,
            &time,
            "☀ %%f %c|%x|%X|%r|%v|%+|%f/%-f/%.f/%.9f/%3f/%.6f",
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "☀ %f Mon Jul  8 04:05:06 2024|07/08/24|04:05:06|04:05:06 AM| 8-Jul-2024|2024-07-08T04:05:06.120+05:30|120000000/120000000/.120/.120000000/120/.120000",
        );
    }

    #[test]
    fn watcher_offsets_keep_the_requested_precision() {
        let time = date(2024, 7, 8)
            .at(0, 0, 0, 0)
            .to_zoned_datetime(Offset::from_seconds(-19_831).unwrap().to_time_zone())
            .unwrap();
        let mut output = Vec::new();
        write_watch_timestamp(&mut output, &time, "%z|%:z|%::z|%:::z|%Z|%.f/%f").unwrap();
        assert_eq!(output, b"-0531|-05:31|-05:30:31|-05|-05:30:31|/000000000");
    }

    #[test]
    fn watcher_epoch_seconds_round_down_before_the_epoch() {
        let time = "1969-12-31T23:59:59.9Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC);
        let mut output = Vec::new();
        write_watch_timestamp(&mut output, &time, "%s").unwrap();
        assert_eq!(output, b"-1");
    }

    #[test]
    fn watcher_rejects_invalid_time_directives() {
        let time = ZonedDateTime::UNIX_EPOCH;
        for format in ["%", "%K", "%_b", "%.2f"] {
            assert!(write_watch_timestamp(&mut Vec::new(), &time, format).is_err());
        }
    }
}
