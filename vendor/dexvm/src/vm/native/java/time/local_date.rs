//! java.time.LocalDate, LocalTime and DayOfWeek host shims. A date carries its
//! days since epoch.

use super::super::civil::{civil_from_days, days_from_civil, DAY_MS};
use super::date_time_formatter::{parse_with, text_error};
use crate::vm::native::*;

/// `LocalDate.parse(text, formatter)`.
pub(crate) fn localdate_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let (fields, _, strict) = parse_with(vm, args[0], args[1])?;
    match fields.epoch_day(strict) {
        Some(days) => alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days)),
        None => Err(text_error(vm, args[0])),
    }
}

pub(crate) fn localdate_at_start_of_day(vm: &mut Vm, args: &[JValue]) -> R {
    let local = local_day(vm, args[0])? * DAY_MS;
    let utc = local - super::zone_id::offset_of(vm, args[1], local);
    super::zoned_date_time::zoned_alloc(vm, "Ljava/time/ZonedDateTime;", utc, args[1])
}

fn local_day(vm: &mut Vm, date: JValue) -> Result<i64, NatErr> {
    match payload(vm, date) {
        Some(Native::LocalDay(days)) => Ok(*days),
        _ => Err(npe(vm)),
    }
}

/// `LocalTime.parse(text, formatter)`: millis since midnight.
fn localtime_parse(vm: &mut Vm, args: &[JValue]) -> R {
    let (fields, _, _) = parse_with(vm, args[0], args[1])?;
    match fields.milli_of_day() {
        Some(millis) => alloc(vm, "Ljava/time/LocalTime;", Native::EpochMillis(millis)),
        None => Err(text_error(vm, args[0])),
    }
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

const DOW_NAMES: [&str; 7] = [
    "MONDAY",
    "TUESDAY",
    "WEDNESDAY",
    "THURSDAY",
    "FRIDAY",
    "SATURDAY",
    "SUNDAY",
];

fn lazy_day_of_week(vm: &mut Vm, ordinal: i32) -> JValue {
    alloc(
        vm,
        "Ljava/time/DayOfWeek;",
        Native::Enum {
            name: DOW_NAMES[ordinal as usize].into(),
            ordinal,
        },
    )
    .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_day_of_week_monday(vm: &mut Vm) -> JValue {
    lazy_day_of_week(vm, 0)
}
pub(crate) fn lazy_day_of_week_tuesday(vm: &mut Vm) -> JValue {
    lazy_day_of_week(vm, 1)
}
pub(crate) fn lazy_day_of_week_wednesday(vm: &mut Vm) -> JValue {
    lazy_day_of_week(vm, 2)
}
pub(crate) fn lazy_day_of_week_thursday(vm: &mut Vm) -> JValue {
    lazy_day_of_week(vm, 3)
}
pub(crate) fn lazy_day_of_week_friday(vm: &mut Vm) -> JValue {
    lazy_day_of_week(vm, 4)
}
pub(crate) fn lazy_day_of_week_saturday(vm: &mut Vm) -> JValue {
    lazy_day_of_week(vm, 5)
}
pub(crate) fn lazy_day_of_week_sunday(vm: &mut Vm) -> JValue {
    lazy_day_of_week(vm, 6)
}

pub(crate) fn lazy_text_style_full(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Ljava/time/format/TextStyle;",
        Native::Enum {
            name: "FULL".into(),
            ordinal: 0,
        },
    )
    .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_text_style_short(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Ljava/time/format/TextStyle;",
        Native::Enum {
            name: "SHORT".into(),
            ordinal: 1,
        },
    )
    .unwrap_or(JValue::Null)
}
pub(crate) fn lazy_text_style_narrow(vm: &mut Vm) -> JValue {
    alloc(
        vm,
        "Ljava/time/format/TextStyle;",
        Native::Enum {
            name: "NARROW".into(),
            ordinal: 2,
        },
    )
    .unwrap_or(JValue::Null)
}

fn day_of_week_values(vm: &mut Vm, _args: &[JValue]) -> R {
    let mut items = Vec::with_capacity(7);
    for name in DOW_NAMES {
        let fr = crate::vm::FieldRef {
            class_desc: vm.intern("Ljava/time/DayOfWeek;"),
            name: vm.intern(name),
            ty: vm.intern("Ljava/time/DayOfWeek;"),
        };
        items.push(vm.static_field_get(fr).map_err(nat_fatal)?);
    }
    alloc_arr(vm, "Ljava/time/DayOfWeek;", items.len(), move || {
        ArrayData::Obj(items)
    })
}

fn day_of_week_display_name(vm: &mut Vm, args: &[JValue]) -> R {
    let ordinal = match payload(vm, args[0]) {
        Some(Native::Enum { ordinal, .. }) => (*ordinal).clamp(0, 6) as usize,
        _ => return Err(npe(vm)),
    };
    let style = match payload(vm, args[1]) {
        Some(Native::Enum { name, ordinal }) => {
            if name == "NARROW" || *ordinal == 2 {
                2
            } else if name == "SHORT" || *ordinal == 1 {
                1
            } else {
                0
            }
        }
        _ => 0,
    };
    let locale = match payload(vm, args[2]) {
        Some(Native::Str(s)) => s.clone(),
        _ => String::new(),
    };
    let lang = locale
        .split(['_', '-'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let en_full = [
        "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday",
    ];
    let en_short = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let en_narrow = ["M", "T", "W", "T", "F", "S", "S"];
    let text = match lang.as_str() {
        "zh" => {
            let traditional = locale.contains("TW") || locale.contains("HK") || locale.contains("Hant");
            if style == 2 {
                ["一", "二", "三", "四", "五", "六", "日"][ordinal].to_string()
            } else if style == 1 {
                let prefix = if traditional { "週" } else { "周" };
                format!("{prefix}{}", ["一", "二", "三", "四", "五", "六", "日"][ordinal])
            } else {
                format!(
                    "星期{}",
                    ["一", "二", "三", "四", "五", "六", "日"][ordinal]
                )
            }
        }
        "ja" => {
            if style == 2 {
                ["月", "火", "水", "木", "金", "土", "日"][ordinal].to_string()
            } else {
                let prefix = if style == 1 { "" } else { "" };
                format!(
                    "{prefix}{}曜日",
                    ["月", "火", "水", "木", "金", "土", "日"][ordinal]
                )
            }
        }
        "ko" => {
            if style == 2 {
                ["월", "화", "수", "목", "금", "토", "일"][ordinal].to_string()
            } else {
                ["월요일", "화요일", "수요일", "목요일", "금요일", "토요일", "일요일"][ordinal]
                    .to_string()
            }
        }
        _ => match style {
            1 => en_short[ordinal].to_string(),
            2 => en_narrow[ordinal].to_string(),
            _ => en_full[ordinal].to_string(),
        },
    };
    Ok(new_str(vm, &text))
}

fn localdate_to_string(vm: &mut Vm, args: &[JValue]) -> R {
    let (year, month, day) = civil_from_days(local_day(vm, args[0])?);
    Ok(new_str(vm, &format!("{year:04}-{month:02}-{day:02}")))
}

/// `LocalDate.now()` / `now(ZoneId)`.
pub(crate) fn localdate_now(vm: &mut Vm, args: &[JValue]) -> R {
    let days = super::local_date_time::local_now(vm, args).div_euclid(DAY_MS);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

pub(crate) fn localdate_of(vm: &mut Vm, args: &[JValue]) -> R {
    let (year, month, day) = (int_of(vm, args[0]), int_of(vm, args[1]), int_of(vm, args[2]));
    if !(1..=12).contains(&month) || day < 1 || day > local_days_in_month(year, month) {
        let class = "Ljava/time/DateTimeException;";
        let message = format!("Invalid date {year}-{month}-{day}");
        return Err(NatErr::Throw(vm.throwable_of(class, message)));
    }
    let days = days_from_civil(year, month, day);
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

pub(crate) fn localdate_parse_iso(vm: &mut Vm, args: &[JValue]) -> R {
    let formatter = lazy_iso_local_date(vm);
    localdate_parse(vm, &[args[0], formatter])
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

fn localdate_to_epoch_day(vm: &mut Vm, args: &[JValue]) -> R {
    Ok(JValue::Long(local_day(vm, args[0])?))
}

fn localdate_compare_to(vm: &mut Vm, args: &[JValue]) -> R {
    let a = civil_from_days(local_day(vm, args[0])?);
    let b = civil_from_days(local_day(vm, args[1])?);
    let order = [a.0 - b.0, a.1 - b.1, a.2 - b.2];
    Ok(JValue::Int(
        order.into_iter().find(|difference| *difference != 0).unwrap_or(0),
    ))
}

fn localdate_is_after(vm: &mut Vm, args: &[JValue]) -> R {
    let after = local_day(vm, args[0])? > local_day(vm, args[1])?;
    Ok(JValue::Int(i32::from(after)))
}

/// `MonthDay.of(month, day)`, kept as a day of the leap year 2000.
fn month_day_of(vm: &mut Vm, args: &[JValue]) -> R {
    let (month, day) = (int_of(vm, args[0]), int_of(vm, args[1]));
    if !(1..=12).contains(&month) || day < 1 || day > local_days_in_month(2000, month) {
        let error = vm.throwable_of(
            "Ljava/time/DateTimeException;",
            format!("Invalid month-day: {month}-{day}"),
        );
        return Err(NatErr::Throw(error));
    }
    let days = days_from_civil(2000, month, day);
    alloc(vm, "Ljava/time/MonthDay;", Native::LocalDay(days))
}

fn month_day_at_year(vm: &mut Vm, args: &[JValue]) -> R {
    let (_, month, day) = civil_from_days(local_day(vm, args[0])?);
    let year = int_of(vm, args[1]);
    let days = days_from_civil(year, month, day.min(local_days_in_month(year, month)));
    alloc(vm, "Ljava/time/LocalDate;", Native::LocalDay(days))
}

/// Native methods for Ljava/time/LocalDate;
pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Ljava/time/LocalDate;", "toEpochDay", "()J", true, localdate_to_epoch_day),
    ne!("Ljava/time/LocalDate;", "compareTo", "(Ljava/time/chrono/ChronoLocalDate;)I", true, localdate_compare_to),
    ne!("Ljava/time/LocalDate;", "isAfter", "(Ljava/time/chrono/ChronoLocalDate;)Z", true, localdate_is_after),
    ne!("Ljava/time/MonthDay;", "of", "(II)Ljava/time/MonthDay;", false, month_day_of),
    ne!("Ljava/time/MonthDay;", "atYear", "(I)Ljava/time/LocalDate;", true, month_day_at_year),
    ne!("Ljava/time/LocalDate;", "atTime", "(Ljava/time/LocalTime;)Ljava/time/LocalDateTime;", true, localdate_at_time),
    ne!("Ljava/time/LocalDate;", "getDayOfWeek", "()Ljava/time/DayOfWeek;", true, localdate_get_day_of_week),
    ne!("Ljava/time/LocalDate;", "toString", "()Ljava/lang/String;", true, localdate_to_string),
    ne!("Ljava/time/DayOfWeek;", "getValue", "()I", true, day_of_week_get_value),
    ne!("Ljava/time/DayOfWeek;", "values", "()[Ljava/time/DayOfWeek;", false, day_of_week_values),
    ne!("Ljava/time/DayOfWeek;", "getDisplayName", "(Ljava/time/format/TextStyle;Ljava/util/Locale;)Ljava/lang/String;", true, day_of_week_display_name),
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
