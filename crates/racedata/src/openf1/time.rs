// OpenF1 gives every time as text, like "2023-07-28T15:11:48.141000+00:00". the import works in
// microseconds: this turns the text into microseconds since 1970 (unix time)

// "YYYY-MM-DDTHH:MM:SS", then maybe "." and 1 to 6 digits, then "Z" or "+HH:MM" / "-HH:MM".
// None for anything else
pub fn parse_date(text: &str) -> Option<i64> {
    let bytes: &[u8] = text.as_bytes();

    // the fixed part: "YYYY-MM-DDTHH:MM:SS", separators checked by position
    if bytes.len() < 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year: i64 = number(text, 0, 4)?;
    let month: i64 = number(text, 5, 2)?;
    let day: i64 = number(text, 8, 2)?;
    let hour: i64 = number(text, 11, 2)?;
    let minute: i64 = number(text, 14, 2)?;
    let second: i64 = number(text, 17, 2)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }

    // the fraction, if there is one: 1 to 6 digits after the '.', padded to microseconds
    let mut end: usize = 19;
    let mut fraction_us: i64 = 0;
    if bytes.get(19) == Some(&b'.') {
        let digits: usize = bytes[20..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if !(1..=6).contains(&digits) {
            return None;
        }
        fraction_us = number(text, 20, digits)? * 10_i64.pow((6 - digits) as u32);
        end = 20 + digits;
    }

    // the offset: "Z", or "+HH:MM" / "-HH:MM" (local time = UTC + offset, so it's taken off)
    let offset_s: i64 = match &text[end..] {
        "Z" => 0,
        rest if rest.len() == 6 && rest.as_bytes()[3] == b':' => {
            let sign: i64 = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            sign * (number(rest, 1, 2)? * 3600 + number(rest, 4, 2)? * 60)
        }
        _ => return None,
    };

    let days: i64 = days_from_civil(year, month, day);
    let seconds: i64 = days * 86_400 + hour * 3600 + minute * 60 + second - offset_s;
    Some(seconds * 1_000_000 + fraction_us)
}

// the digits text[start..start + len] as a number. None if that's past the end or not all digits
// (str::parse alone would accept "+5")
fn number(text: &str, start: usize, len: usize) -> Option<i64> {
    let part: &str = text.get(start..start + len)?;
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

// days from 1970-01-01 to a date (Howard Hinnant's days_from_civil, valid for any year).
// the year is counted from March, so February's leap day falls at the end of the year
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y: i64 = if month <= 2 { year - 1 } else { year };
    let era: i64 = y.div_euclid(400);
    let year_of_era: i64 = y - era * 400; // 0..=399
    let month_from_march: i64 = (month + 9) % 12; // March = 0
    let day_of_year: i64 = (153 * month_from_march + 2) / 5 + day - 1; // 0..=365
    let day_of_era: i64 = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests;
