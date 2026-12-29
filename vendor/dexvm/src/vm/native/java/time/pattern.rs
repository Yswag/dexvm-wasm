//! Date patterns shared by `DateTimeFormatter` and `SimpleDateFormat`.
//!
//! Besides the pattern letters there are four private markers for what
//! patterns cannot express: [`FRACTION`], [`GMT_OFFSET`], [`TEXT`] and [`DEFAULT`]. Text is
//! English; `M` also reads `1月` and `1월`.

use super::super::civil::{
    components, days_from_civil, zone_offset_at, zone_offset_ms, DAY_MS,
};

/// `.` and one to nine digits, left out when zero.
pub(crate) const FRACTION: char = '\u{1}';
/// `+0900`, or `GMT` for zero, as RFC 1123 has it.
pub(crate) const GMT_OFFSET: char = '\u{2}';
/// `appendText(field, map)`: marker, field letter, `value=text` entries that end
/// in [`TEXT_END`], marker.
pub(crate) const TEXT: char = '\u{3}';
pub(crate) const TEXT_END: char = '\u{4}';
/// `parseDefaulting(field, value)`: marker, field letter, value, marker.
pub(crate) const DEFAULT: char = '\u{5}';

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];
const DAYS: [&str; 7] = [
    "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday",
];

/// The fields a text supplied.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fields {
    pub year: Option<i64>,
    pub month: Option<i64>,
    pub day: Option<i64>,
    pub day_of_year: Option<i64>,
    pub hour: Option<i64>,
    /// Hour of the half day, 0 to 11.
    pub hour12: Option<i64>,
    pub pm: Option<bool>,
    pub minute: Option<i64>,
    pub second: Option<i64>,
    pub milli: i64,
    pub offset: Option<i64>,
    pub zone: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    /// java.time: the whole text has to match and fields have to be in range.
    Time,
    /// SimpleDateFormat: lenient, and whatever follows the match is ignored.
    Simple,
}

struct Reader<'a> {
    text: &'a str,
    pos: usize,
    style: Style,
    fields: Fields,
    defaults: Vec<(char, i64)>,
}

impl Reader<'_> {
    fn rest(&self) -> &str {
        &self.text[self.pos..]
    }

    fn literal(&mut self, c: char) -> Option<()> {
        let next = self.rest().chars().next()?;
        if next != c && !(self.style == Style::Simple && c == ' ' && next == '\u{a0}') {
            return None;
        }
        self.pos += next.len_utf8();
        Some(())
    }

    fn number(&mut self, min: usize, max: usize) -> Option<i64> {
        if self.style == Style::Simple {
            self.pos += self.rest().len() - self.rest().trim_start_matches([' ', '\t']).len();
        }
        let negative = self.rest().starts_with('-') && max > 4;
        let digits = &self.rest()[usize::from(negative)..];
        let len = digits.bytes().take(max).take_while(u8::is_ascii_digit).count();
        if len < min.max(1) {
            return None;
        }
        let value: i64 = digits[..len].parse().ok()?;
        self.pos += len + usize::from(negative);
        Some(if negative { -value } else { value })
    }

    /// The index of the name the text goes on with: in full, or its first three letters.
    fn name(&mut self, names: &[&str], full: bool, short: bool) -> Option<usize> {
        let rest = self.rest();
        let starts = |name: &str| {
            rest.get(..name.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(name))
        };
        let found = names.iter().enumerate().find_map(|(index, name)| {
            if full && starts(name) {
                Some((index, name.len()))
            } else if short && starts(&name[..3]) {
                Some((index, 3))
            } else {
                None
            }
        });
        let (index, len) = found?;
        self.pos += len;
        Some(index)
    }

    fn offset(&mut self) -> Option<i64> {
        let sign = match self.rest().chars().next()? {
            '+' => 1,
            '-' => -1,
            _ => return None,
        };
        self.pos += 1;
        let hours = self.number(1, 2)?;
        let colon = self.rest().starts_with(':');
        let digits = &self.rest()[usize::from(colon)..];
        let minutes = if digits.len() >= 2 && digits.bytes().take(2).all(|b| b.is_ascii_digit()) {
            self.pos += usize::from(colon);
            self.number(2, 2)?
        } else {
            0
        };
        Some(sign * (hours * 60 + minutes) * 60_000)
    }

    /// An offset, `Z`, or a zone name such as `GMT`, `PST` or `Asia/Tokyo`.
    fn zone(&mut self) -> Option<()> {
        if let Some(offset) = self.offset() {
            self.fields.offset = Some(offset);
            return Some(());
        }
        let len = self
            .rest()
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_'))
            .count();
        let name = self.rest()[..len].to_string();
        if name.is_empty() {
            return None;
        }
        self.pos += len;
        if matches!(name.as_str(), "GMT" | "UTC" | "UT" | "Z" | "z") {
            let offset = self.offset().unwrap_or(0);
            self.fields.offset = Some(offset);
        } else {
            self.fields.zone = Some(name);
        }
        Some(())
    }

    fn fraction(&mut self, max: usize) -> Option<()> {
        let len = self.rest().bytes().take(max).take_while(u8::is_ascii_digit).count();
        if len == 0 {
            return None;
        }
        self.fields.milli = format!("{:0<3}", &self.rest()[..len])[..3].parse().ok()?;
        self.pos += len;
        Some(())
    }

    fn set(&mut self, letter: char, value: i64) {
        let fields = &mut self.fields;
        match letter {
            'y' => fields.year = Some(value),
            'M' => fields.month = Some(value),
            'd' => fields.day = Some(value),
            'D' => fields.day_of_year = Some(value),
            'H' => fields.hour = Some(value),
            'k' => fields.hour = Some(value % 24),
            'K' => fields.hour12 = Some(value),
            'h' => fields.hour12 = Some(value % 12),
            'm' => fields.minute = Some(value),
            's' => fields.second = Some(value),
            _ => {}
        }
    }

    fn pattern(&mut self, pattern: &str) -> Option<()> {
        let mut chars = pattern.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            match c {
                '\'' => {
                    if chars.next_if(|(_, c)| *c == '\'').is_some() {
                        self.literal('\'')?;
                        continue;
                    }
                    while let Some((_, c)) = chars.next() {
                        if c == '\'' && chars.next_if(|(_, c)| *c == '\'').is_none() {
                            break;
                        }
                        self.literal(c)?;
                    }
                }
                '[' if self.style == Style::Time => {
                    let end = section_end(pattern, at)?;
                    let (pos, fields) = (self.pos, self.fields.clone());
                    if self.pattern(&pattern[at + 1..end]).is_none() {
                        (self.pos, self.fields) = (pos, fields);
                    }
                    while chars.next_if(|(index, _)| *index <= end).is_some() {}
                }
                FRACTION => {
                    if self.rest().starts_with('.') {
                        self.pos += 1;
                        self.fraction(9)?;
                    }
                }
                GMT_OFFSET => self.zone()?,
                DEFAULT => {
                    let body = &pattern[at + 1..];
                    let end = body.find(DEFAULT)?;
                    self.defaults.push((body.chars().next()?, body[1..end].parse().ok()?));
                    while chars.next_if(|(index, _)| *index <= at + 1 + end).is_some() {}
                }
                TEXT => {
                    let body = &pattern[at + 1..];
                    let end = body.find(TEXT)?;
                    let letter = body.chars().next()?;
                    let entries = body[1..end].split(TEXT_END).filter_map(|e| e.split_once('='));
                    // The longest text wins, as "Mars" does over "Mar".
                    let best = entries
                        .filter(|(_, text)| {
                            let start: String =
                                self.rest().chars().take(text.chars().count()).collect();
                            start.to_lowercase() == text.to_lowercase()
                        })
                        .max_by_key(|(_, text)| text.len());
                    let (value, text) = best?;
                    self.pos += self
                        .rest()
                        .chars()
                        .take(text.chars().count())
                        .map(char::len_utf8)
                        .sum::<usize>();
                    self.set(letter, value.parse().ok()?);
                    while chars.next_if(|(index, _)| *index <= at + 1 + end).is_some() {}
                }
                c if c.is_ascii_alphabetic() => {
                    let mut run = 1;
                    while chars.next_if(|(_, next)| *next == c).is_some() {
                        run += 1;
                    }
                    let adjacent = chars.peek().is_some_and(|(_, c)| c.is_ascii_alphabetic());
                    self.letter(c, run, adjacent)?;
                }
                c => self.literal(c)?,
            }
        }
        Some(())
    }

    fn letter(&mut self, c: char, run: usize, adjacent: bool) -> Option<()> {
        let simple = self.style == Style::Simple;
        // Fields without a separator are as wide as their pattern.
        let (min, max) = match (adjacent, simple) {
            (true, _) => (run, run),
            (false, true) => (1, 9),
            (false, false) => (run.min(2), run.max(2)),
        };
        match c {
            'y' | 'Y' | 'u' if c != 'u' || !simple => {
                let start = self.pos;
                let year = match (adjacent, run) {
                    (true, _) => self.number(run, run)?,
                    (false, 2) if !simple => self.number(2, 2)?,
                    _ => self.number(1, 9)?,
                };
                let two_digits = run <= 2 && self.pos - start == 2;
                self.fields.year = Some(match (two_digits, simple) {
                    (true, true) if year >= 50 => 1900 + year,
                    (true, _) => 2000 + year,
                    _ => year,
                });
            }
            'M' | 'L' if run >= 3 => {
                let month = match self.name(&MONTHS, run != 3 || simple, run == 3 || simple) {
                    Some(index) => index as i64 + 1,
                    None => {
                        let month = self.number(1, 2)?;
                        if self.rest().starts_with(['月', '월']) {
                            self.pos += '月'.len_utf8();
                        }
                        month
                    }
                };
                self.fields.month = Some(month);
            }
            'E' | 'c' if run >= 3 || simple => {
                self.name(&DAYS, run > 3 || simple, run <= 3 || simple)?;
            }
            'a' => {
                let is_pm = match self.rest().get(..2) {
                    Some(half) if half.eq_ignore_ascii_case("am") => false,
                    Some(half) if half.eq_ignore_ascii_case("pm") => true,
                    _ => return None,
                };
                self.pos += 2;
                self.fields.pm = Some(is_pm);
            }
            'S' if simple => {
                // A number of milliseconds, not a fraction.
                self.fields.milli = self.number(min, max)?;
            }
            'S' => {
                let start = self.pos;
                self.fraction(run)?;
                if self.pos - start != run {
                    return None;
                }
            }
            'X' | 'x' | 'Z' | 'z' | 'O' | 'V' | 'v' => self.zone()?,
            'M' | 'L' => {
                let month = self.number(min, max)?;
                self.set('M', month);
            }
            'd' | 'D' | 'H' | 'k' | 'K' | 'h' | 'm' | 's' => {
                let max = if c == 'D' { max.max(3) } else { max };
                let value = self.number(min, max)?;
                self.set(c, value);
            }
            'G' => {
                self.pos += 2;
                self.text.get(self.pos..)?;
            }
            _ => {
                self.number(1, 2)?;
            }
        }
        Some(())
    }
}

/// The `]` that closes the `[` at `start`.
fn section_end(pattern: &str, start: usize) -> Option<usize> {
    let mut depth = 0;
    let mut quoted = false;
    for (index, c) in pattern[start..].char_indices() {
        match c {
            '\'' => quoted = !quoted,
            '[' if !quoted => depth += 1,
            ']' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(start + index);
                }
            }
            _ => {}
        }
    }
    None
}

/// Reads `text` from `start` and returns the fields and where the match ended.
pub(crate) fn parse(
    text: &str,
    pattern: &str,
    start: usize,
    style: Style,
) -> Option<(Fields, usize)> {
    text.get(start..)?;
    let mut reader = Reader {
        text,
        pos: start,
        style,
        fields: Fields::default(),
        defaults: Vec::new(),
    };
    reader.pattern(pattern)?;
    for (letter, value) in std::mem::take(&mut reader.defaults) {
        let fields = &reader.fields;
        let missing = match letter {
            'y' => fields.year.is_none(),
            'M' => fields.month.is_none() && fields.day_of_year.is_none(),
            'd' => fields.day.is_none() && fields.day_of_year.is_none(),
            'H' => fields.hour.is_none() && fields.hour12.is_none(),
            'm' => fields.minute.is_none(),
            's' => fields.second.is_none(),
            _ => false,
        };
        if missing {
            reader.set(letter, value);
        }
    }
    if style == Style::Time && reader.pos != text.len() {
        return None;
    }
    Some((reader.fields, reader.pos))
}

fn days_in_month(year: i64, month: i64) -> i64 {
    let next = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    days_from_civil(next.0 as i32, next.1 as i32, 1)
        - days_from_civil(year as i32, month as i32, 1)
}

impl Fields {
    fn hour_of_day(&self) -> Option<i64> {
        self.hour.or_else(|| {
            let half = if self.pm.unwrap_or(false) { 12 } else { 0 };
            self.hour12.map(|hour| hour + half)
        })
    }

    /// Epoch day of a complete and valid date. Days past the end of the month
    /// are only an error when `strict`, as with the predefined ISO formatters.
    pub(crate) fn epoch_day(&self, strict: bool) -> Option<i64> {
        let year = self.year?;
        if let Some(day) = self.day_of_year {
            return Some(days_from_civil(year as i32, 1, 1) + day - 1);
        }
        let (month, day) = (self.month?, self.day?);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        let last = days_in_month(year, month);
        if strict && day > last {
            return None;
        }
        Some(days_from_civil(year as i32, month as i32, day.min(last) as i32))
    }

    /// Milliseconds since midnight; needs at least the hour.
    pub(crate) fn milli_of_day(&self) -> Option<i64> {
        let hour = self.hour_of_day()?;
        let (minute, second) = (self.minute.unwrap_or(0), self.second.unwrap_or(0));
        let valid = (0..24).contains(&hour) && (0..60).contains(&minute) && (0..60).contains(&second);
        valid.then_some((hour * 3600 + minute * 60 + second) * 1000 + self.milli)
    }

    /// The instant as SimpleDateFormat computes it: missing fields count from
    /// 1970-01-01T00:00 and fields out of range carry over.
    pub(crate) fn lenient_millis(&self, default_zone: &str) -> i64 {
        let months = self.year.unwrap_or(1970) * 12 + self.month.unwrap_or(1) - 1;
        let (year, month) = (months.div_euclid(12), months.rem_euclid(12) + 1);
        let day = match self.day_of_year {
            Some(day) => days_from_civil(year as i32, 1, 1) + day - 1,
            None => days_from_civil(year as i32, month as i32, 1) + self.day.unwrap_or(1) - 1,
        };
        let seconds = self.hour_of_day().unwrap_or(0) * 3600
            + self.minute.unwrap_or(0) * 60
            + self.second.unwrap_or(0);
        let local = day * DAY_MS + seconds * 1000 + self.milli;
        local - self.offset.unwrap_or_else(|| {
            zone_offset_ms(self.zone.as_deref().unwrap_or(default_zone), local)
        })
    }
}

fn offset_text(offset: i64, colon: &str, minutes: bool) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let total = offset.abs() / 60_000;
    if minutes {
        format!("{sign}{:02}{colon}{:02}", total / 60, total % 60)
    } else {
        format!("{sign}{:02}", total / 60)
    }
}

/// `Z` or `+09:00`.
pub(crate) fn offset_id(offset: i64) -> String {
    if offset == 0 {
        "Z".into()
    } else {
        offset_text(offset, ":", true)
    }
}

fn is_region(zone: &str) -> bool {
    !zone.is_empty() && zone != "Z" && !zone.starts_with(['+', '-'])
}

/// `2024-01-02T03:04:05+08:00[Asia/Taipei]`, as `ZonedDateTime.toString()`.
pub(crate) fn zoned_text(utc: i64, zone: &str) -> String {
    let offset = zone_offset_at(zone, utc);
    let local = crate::vm::native::iso_date_time(utc + offset);
    let region = if is_region(zone) {
        format!("[{zone}]")
    } else {
        String::new()
    };
    format!("{local}{}{region}", offset_id(offset))
}

/// Renders `local`, a wall clock time in milliseconds that is `offset` ahead of
/// UTC in `zone`.
pub(crate) fn format(pattern: &str, local: i64, offset: i64, zone: &str) -> String {
    let (year, month, day, hour, minute, second, milli) = components(local);
    let days = local.div_euclid(DAY_MS);
    let weekday = DAYS[(days + 3).rem_euclid(7) as usize];
    let month_name = MONTHS[(month - 1) as usize];
    let value_of = |letter: char| match letter {
        'y' => i64::from(year),
        'M' => i64::from(month),
        'd' => i64::from(day),
        _ => 0,
    };
    let mut out = String::new();
    let mut chars = pattern.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '\'' => {
                if chars.next_if(|(_, c)| *c == '\'').is_some() {
                    out.push('\'');
                    continue;
                }
                while let Some((_, c)) = chars.next() {
                    if c == '\'' && chars.next_if(|(_, c)| *c == '\'').is_none() {
                        break;
                    }
                    out.push(c);
                }
                continue;
            }
            // Optional sections: all of their fields are known here, except the
            // zone id of a plain offset.
            '[' | ']' => {
                if c == '[' && pattern[at..].contains("VV") && !is_region(zone) {
                    let end = section_end(pattern, at).unwrap_or(at);
                    while chars.next_if(|(index, _)| *index <= end).is_some() {}
                }
                continue;
            }
            DEFAULT => {
                let end = pattern[at + 1..].find(DEFAULT).unwrap_or(0);
                while chars.next_if(|(index, _)| *index <= at + 1 + end).is_some() {}
                continue;
            }
            FRACTION => {
                if milli != 0 {
                    out.push_str(&format!(".{milli:03}"));
                }
                continue;
            }
            GMT_OFFSET => {
                out.push_str(&if offset == 0 {
                    "GMT".to_string()
                } else {
                    offset_text(offset, "", true)
                });
                continue;
            }
            TEXT => {
                let body = &pattern[at + 1..];
                let end = body.find(TEXT).unwrap_or(body.len());
                let value = value_of(body.chars().next().unwrap_or(' ')).to_string();
                let text = body[..end]
                    .get(1..)
                    .unwrap_or("")
                    .split(TEXT_END)
                    .filter_map(|entry| entry.split_once('='))
                    .find(|(key, _)| *key == value)
                    .map_or(value.clone(), |(_, text)| text.to_string());
                out.push_str(&text);
                while chars.next_if(|(index, _)| *index <= at + 1 + end).is_some() {}
                continue;
            }
            c if !c.is_ascii_alphabetic() => {
                out.push(c);
                continue;
            }
            _ => {}
        }
        let mut run = 1;
        while chars.next_if(|(_, next)| *next == c).is_some() {
            run += 1;
        }
        let number = |value: i32| format!("{value:0run$}");
        out.push_str(&match c {
            'y' | 'Y' | 'u' if run == 2 => format!("{:02}", year.rem_euclid(100)),
            'y' | 'Y' | 'u' => number(year),
            'M' | 'L' => match run {
                1 | 2 => number(month),
                3 => month_name[..3].to_string(),
                4 => month_name.to_string(),
                _ => month_name[..1].to_string(),
            },
            'd' => number(day),
            'D' => number((days - days_from_civil(year, 1, 1) + 1) as i32),
            'E' | 'c' => match run {
                1..=3 => weekday[..3].to_string(),
                4 => weekday.to_string(),
                _ => weekday[..1].to_string(),
            },
            'H' => number(hour),
            'k' => number(if hour == 0 { 24 } else { hour }),
            'K' => number(hour % 12),
            'h' => number(if hour % 12 == 0 { 12 } else { hour % 12 }),
            'm' => number(minute),
            's' => number(second),
            'S' => format!("{:0<run$}", format!("{milli:03}"))[..run].to_string(),
            'a' => (if hour < 12 { "AM" } else { "PM" }).to_string(),
            'X' if offset == 0 => "Z".into(),
            'X' | 'x' => match run {
                1 => offset_text(offset, "", offset % 3_600_000 != 0),
                2 | 4 => offset_text(offset, "", true),
                _ => offset_text(offset, ":", true),
            },
            'Z' if run <= 3 => offset_text(offset, "", true),
            'Z' if run == 5 => offset_id(offset),
            'Z' | 'O' if offset == 0 => "GMT".into(),
            'Z' => format!("GMT{}", offset_text(offset, ":", true)),
            'O' => format!("GMT{}", offset_text(offset, ":", true)),
            'V' if is_region(zone) => zone.to_string(),
            'V' => offset_id(offset),
            'z' | 'v' if offset == 0 => (if is_region(zone) { zone } else { "UTC" }).to_string(),
            'z' | 'v' => format!("GMT{}", offset_text(offset, ":", true)),
            'G' => "AD".into(),
            other => other.to_string().repeat(run),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::super::civil::civil_from_days;
    use super::*;

    fn day(text: &str, pattern: &str) -> Option<(i32, i32, i32)> {
        parse(text, pattern, 0, Style::Time)
            .and_then(|(fields, _)| fields.epoch_day(false))
            .map(civil_from_days)
    }

    #[test]
    fn java_time_is_exact() {
        assert_eq!(day("2024-02-29", "yyyy-MM-dd"), Some((2024, 2, 29)));
        assert_eq!(day("2023-02-31", "yyyy-MM-dd"), Some((2023, 2, 28)));
        assert_eq!(day("2023-13-01", "yyyy-MM-dd"), None);
        assert_eq!(day("2024-02-29 x", "yyyy-MM-dd"), None);
        assert_eq!(day("20240102", "yyyyMMdd"), Some((2024, 1, 2)));
        assert_eq!(day("2024年3月5日", "yyyy年M月d日"), Some((2024, 3, 5)));
        assert_eq!(day("3月 5, 2024", "MMM d, yyyy"), Some((2024, 3, 5)));
        let ere = format!("{TEXT}M1=enero{TEXT_END}3=marzo{TEXT_END}{TEXT} d yyyy");
        assert_eq!(day("Marzo 7 2024", &ere), Some((2024, 3, 7)));
        let optional = "yyyy-MM-dd['T'HH:mm]";
        assert_eq!(day("2024-01-02", optional), Some((2024, 1, 2)));
        assert_eq!(day("2024-01-02T03:04", optional), Some((2024, 1, 2)));
    }

    #[test]
    fn simple_date_format_is_lenient() {
        let millis = |text: &str, pattern: &str, zone: &str| {
            parse(text, pattern, 0, Style::Simple).map(|(f, _)| f.lenient_millis(zone))
        };
        // 2024-07-01T12:00 in New York is 16:00 UTC in summer.
        assert_eq!(
            millis("2024-07-01 12:00", "yyyy-MM-dd HH:mm", "America/New_York"),
            Some(1_719_849_600_000)
        );
        assert_eq!(millis("2024-13-45", "yyyy-MM-dd", "UTC"), Some(1_739_491_200_000));
        assert_eq!(millis("2024-01-02 x", "yyyy-MM-dd", "UTC"), Some(1_704_153_600_000));
        assert_eq!(millis("nope", "yyyy-MM-dd", "UTC"), None);
    }
}
