//! java.time.LocalDate, LocalTime and DayOfWeek host shims. A date carries its
//! days since epoch.

use super::super::civil::{civil_from_days, days_from_civil, DAY_MS};
use crate::vm::native::*;

/// `LocalDate.parse(text, formatter)`.
pub(crate) fn localdate_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let days = match payload(vm, args[1]) {
        Some(Native::DateFormatter { pattern, .. }) => {
            super::zoned_date_time::parse_pattern_millis(&text, pattern)
                .map(|millis| millis.div_euclid(DAY_MS))
        }
        _ => return Err(npe(vm)),
    };
    let Some(days) = days else {
        return Err(NatErr::Throw(
            vm.err_iae(format!("unparseable date: {text}")),
        ));
    };
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

pub(crate) fn localdate_at_start_of_day(vm: &mut Vm, args: &[JValue]) -> R {
    let days = local_day(vm, args[0])?;
    let millis = days * DAY_MS - super::zone_id::offset_of(vm, args[1]);
    alloc(vm, "Ljava/time/ZonedDateTime;", Native::EpochMillis(millis))
}

fn local_day(vm: &mut Vm, date: JValue) -> Result<i64, NatErr> {
    match payload(vm, date) {
        Some(Native::LocalDay(days)) => Ok(*days),
        _ => Err(npe(vm)),
    }
}

/// `LocalTime.parse(text, formatter)`: millis since midnight.
fn localtime_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let millis = match payload(vm, args[1]) {
        Some(Native::DateFormatter { pattern, .. }) => {
            super::zoned_date_time::parse_pattern_millis(&text, pattern)
        }
        _ => return Err(npe(vm)),
    };
    let Some(millis) = millis else {
        return Err(NatErr::Throw(
            vm.err_iae(format!("unparseable time: {text}")),
        ));
    };
    let time = Native::EpochMillis(millis.rem_euclid(DAY_MS));
    alloc(vm, "Ljava/time/LocalTime;", time)
}

fn localdate_at_time(vm: &mut Vm, args: &[JValue]) -> R {
    let days = local_day(vm, args[0])?;
    let time = match payload(vm, args[1]) {
        Some(Native::EpochMillis(millis)) => *millis,
        _ => return Err(npe(vm)),
    };
    let millis = days * DAY_MS + time;
    alloc(vm, "Ljava/time/LocalDateTime;", Native::EpochMillis(millis))
}

fn localdate_get_day_of_week(vm: &mut Vm, args: &[JValue]) -> R {
    const NAMES: [&str; 7] = [
        "MONDAY",
        "TUESDAY",
        "WEDNESDAY",
        "THURSDAY",
        "FRIDAY",
        "SATURDAY",
        "SUNDAY",
    ];
    // 1970-01-01 was a Thursday.
    let ordinal = (local_day(vm, args[0])? + 3).rem_euclid(7);
    alloc(
        vm,
        "Ljava/time/DayOfWeek;",
        Native::Enum {
            name: NAMES[ordinal as usize].into(),
            ordinal: ordinal as i32,
        },
    )
}

fn day_of_week_get_value(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Enum { ordinal, .. }) => Ok(JValue::Int(ordinal + 1)),
        _ => Err(npe(vm)),
    }
}

fn localdate_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let (year, month, day) = civil_from_days(local_day(vm, args[0])?);
    Ok(new_str(vm, &format!("{year:04}-{month:02}-{day:02}")))
}

/// `LocalDate.now()` / `now(ZoneId)`.
pub(crate) fn localdate_now(vm: &mut Vm, args: &[JValue]) -> R {
    let offset = args
        .first()
        .map_or(0, |zone| super::zone_id::offset_of(vm, *zone));
    let days = (now_millis() + offset).div_euclid(DAY_MS);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

pub(crate) fn localdate_of(vm: &mut Vm, args: &[JValue]) -> R {
    let y = int_of(vm, args[0]);
    let m = int_of(vm, args[1]);
    let d = int_of(vm, args[2]);
    let days = days_from_civil(y, m, d);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

pub(crate) fn localdate_parse_iso(vm: &mut Vm, args: &[JValue]) -> R {
    let text = charseq_of(vm, args[0])?;
    let parts: Vec<&str> = text.trim().split('-').collect();
    let (Some(y), Some(m), Some(d)) = (
        parts.first().and_then(|p| p.parse::<i32>().ok()),
        parts.get(1).and_then(|p| p.parse::<i32>().ok()),
        parts.get(2).and_then(|p| p.parse::<i32>().ok()),
    ) else {
        return Err(NatErr::Throw(
            vm.err_iae(format!("unparseable date: {text}")),
        ));
    };
    let days = days_from_civil(y, m, d);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

pub(crate) fn localdate_minus_days(vm: &mut Vm, args: &[JValue]) -> R {
    let days = match payload(vm, args[0]) {
        Some(Native::LocalDay(d)) => *d,
        _ => return Err(npe(vm)),
    };
    let amount = long_of(vm, args[1]);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days - amount))
}

pub(crate) fn localdate_plus_days(vm: &mut Vm, args: &[JValue]) -> R {
    let days = match payload(vm, args[0]) {
        Some(Native::LocalDay(d)) => *d,
        _ => return Err(npe(vm)),
    };
    let amount = long_of(vm, args[1]);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days + amount))
}

fn local_days_in_month(year: i32, month: i32) -> i32 {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => 31,
    }
}

fn localdate_add_months_impl(vm: &mut Vm, args: &[JValue], sign: i64) -> R {
    let days = match payload(vm, args[0]) {
        Some(Native::LocalDay(d)) => *d,
        _ => return Err(npe(vm)),
    };
    let amount = sign * long_of(vm, args[1]);
    let (year, month, day) = civil_from_days(days);
    let total = i64::from(year) * 12 + i64::from(month - 1) + amount;
    let new_year = total.div_euclid(12) as i32;
    let new_month = total.rem_euclid(12) as i32 + 1;
    let new_day = day.min(local_days_in_month(new_year, new_month));
    let new_days = days_from_civil(new_year, new_month, new_day);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(new_days))
}

pub(crate) fn localdate_plus_months(vm: &mut Vm, args: &[JValue]) -> R {
    localdate_add_months_impl(vm, args, 1)
}

pub(crate) fn localdate_minus_months(vm: &mut Vm, args: &[JValue]) -> R {
    localdate_add_months_impl(vm, args, -1)
}

pub(crate) fn localdate_plus_years(vm: &mut Vm, args: &[JValue]) -> R {
    let days = match payload(vm, args[0]) {
        Some(Native::LocalDay(d)) => *d,
        _ => return Err(npe(vm)),
    };
    let amount = long_of(vm, args[1]);
    let (year, month, day) = civil_from_days(days);
    let new_year = (i64::from(year) + amount) as i32;
    let new_day = day.min(local_days_in_month(new_year, month));
    let new_days = days_from_civil(new_year, month, new_day);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(new_days))
}

pub(crate) fn localdate_minus_years(vm: &mut Vm, args: &[JValue]) -> R {
    let days = match payload(vm, args[0]) {
        Some(Native::LocalDay(d)) => *d,
        _ => return Err(npe(vm)),
    };
    let amount = long_of(vm, args[1]);
    let (year, month, day) = civil_from_days(days);
    let new_year = (i64::from(year) - amount) as i32;
    let new_day = day.min(local_days_in_month(new_year, month));
    let new_days = days_from_civil(new_year, month, new_day);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(new_days))
}

pub(crate) fn localdate_get_year(vm: &mut Vm, args: &[JValue]) -> R {
    let days = match payload(vm, args[0]) {
        Some(Native::LocalDay(d)) => *d,
        _ => return Err(npe(vm)),
    };
    Ok(JValue::Int(civil_from_days(days).0))
}

pub(crate) fn localdate_at_start_of_day_noarg(vm: &mut Vm, args: &[JValue]) -> R {
    let days = match payload(vm, args[0]) {
        Some(Native::LocalDay(d)) => *d,
        _ => return Err(npe(vm)),
    };
    let millis = days * DAY_MS;
    alloc(vm, "Ljava/time/LocalDateTime;", Native::EpochMillis(millis))
}

/// Native methods for Ljava/time/LocalDate;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/time/LocalDate;", "atTime", "(Ljava/time/LocalTime;)Ljava/time/LocalDateTime;", true, localdate_at_time),
    ne!("Ljava/time/LocalDate;", "getDayOfWeek", "()Ljava/time/DayOfWeek;", true, localdate_get_day_of_week),
    ne!("Ljava/time/LocalDate;", "toString", "()Ljava/lang/String;", true, localdate_to_string),
    ne!("Ljava/time/DayOfWeek;", "getValue", "()I", true, day_of_week_get_value),
    ne!("Ljava/time/LocalTime;", "parse", "(Ljava/lang/CharSequence;Ljava/time/format/DateTimeFormatter;)Ljava/time/LocalTime;", false, localtime_parse),
    ne!(
        "Ljava/time/LocalDate;",
        "parse",
        "(Ljava/lang/CharSequence;Ljava/time/format/DateTimeFormatter;)Ljava/time/LocalDate;",
        false,
        localdate_parse
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "atStartOfDay",
        "(Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;",
        true,
        localdate_at_start_of_day
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "atStartOfDay",
        "()Ljava/time/LocalDateTime;",
        true,
        localdate_at_start_of_day_noarg
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "now",
        "()Ljava/time/LocalDate;",
        false,
        localdate_now
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "now",
        "(Ljava/time/ZoneId;)Ljava/time/LocalDate;",
        false,
        localdate_now
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "of",
        "(III)Ljava/time/LocalDate;",
        false,
        localdate_of
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "parse",
        "(Ljava/lang/CharSequence;)Ljava/time/LocalDate;",
        false,
        localdate_parse_iso
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "minusDays",
        "(J)Ljava/time/LocalDate;",
        true,
        localdate_minus_days
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "plusDays",
        "(J)Ljava/time/LocalDate;",
        true,
        localdate_plus_days
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "plusMonths",
        "(J)Ljava/time/LocalDate;",
        true,
        localdate_plus_months
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "minusMonths",
        "(J)Ljava/time/LocalDate;",
        true,
        localdate_minus_months
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "plusYears",
        "(J)Ljava/time/LocalDate;",
        true,
        localdate_plus_years
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "minusYears",
        "(J)Ljava/time/LocalDate;",
        true,
        localdate_minus_years
    ),
    ne!(
        "Ljava/time/LocalDate;",
        "getYear",
        "()I",
        true,
        localdate_get_year
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL_DATE: &str = "Ljava/time/LocalDate;";
    const FORMATTER: &str = "Ljava/time/format/DateTimeFormatter;";

    fn parse_in_zone(vm: &mut Vm, text: &str, pattern: &str, zone: &str) -> i64 {
        let (text, pattern) = (vm.alloc_string(text), vm.alloc_string(pattern));
        let zone = vm.alloc_string(zone);
        let sig = format!("(Ljava/lang/String;){FORMATTER}");
        let formatter = vm
            .invoke_static(FORMATTER, "ofPattern", &sig, vec![pattern])
            .unwrap();
        let sig = format!("(Ljava/lang/CharSequence;{FORMATTER}){LOCAL_DATE}");
        let date = vm
            .invoke_static(LOCAL_DATE, "parse", &sig, vec![text, formatter])
            .unwrap();
        let sig = "(Ljava/lang/String;)Ljava/time/ZoneId;";
        let zone = vm
            .invoke_static("Ljava/time/ZoneId;", "of", sig, vec![zone])
            .unwrap();
        let sig = "(Ljava/time/ZoneId;)Ljava/time/ZonedDateTime;";
        let start = vm
            .invoke_virtual_args(date, "atStartOfDay", sig, vec![zone])
            .unwrap();
        match vm.payload_of(start) {
            Some(Native::EpochMillis(millis)) => millis,
            _ => panic!("expected a date-time"),
        }
    }

    #[test]
    fn parse_honours_pattern_and_zone() {
        let mut vm = Vm::new(Vec::new(), Box::new(Vec::new())).unwrap();
        // 2024-03-05T00:00Z
        let utc = 1_709_596_800_000;
        assert_eq!(parse_in_zone(&mut vm, "2024-03-05", "yyyy-MM-dd", "UTC"), utc);
        for (text, pattern) in [
            ("05/03/2024", "dd/MM/yyyy"),
            ("20240305", "yyyyMMdd"),
            ("2024年3月5日", "yyyy年M月d日"),
        ] {
            assert_eq!(
                parse_in_zone(&mut vm, text, pattern, "Asia/Shanghai"),
                utc - 8 * 3_600_000,
                "{pattern}"
            );
        }
    }
}
