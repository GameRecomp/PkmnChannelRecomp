// SPDX-License-Identifier: MIT
//! The game's times: seconds from the beginning of 2050 on, so mostly negative. The console knows no time zones.

const DAY: i64 = 24 * 60 * 60;
/// Days from 1970 to 2050.
const FROM: i64 = 29_220;

/// `2004-07-01 12:06:14`
pub fn told(seconds: i32) -> String {
    let all = i64::from(seconds) + FROM * DAY;
    let (days, s) = (all.div_euclid(DAY), all.rem_euclid(DAY));
    // Years from March on, in periods of 400: the leap day is the last of one.
    let z = days + 719_468;
    let (era, day) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let d = of_year - (153 * month + 2) / 5 + 1;
    let m = if month < 10 { month + 3 } else { month - 9 };
    let y = year + era * 400 + i64::from(m <= 2);
    let (h, min, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}")
}

/// Back again; none if it is no time, or none the game can keep.
pub fn read(text: &str) -> Option<i32> {
    let parts: Vec<i64> = text
        .trim()
        .split(['-', ' ', 'T', ':'])
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let &[y, m, d, h, min, s] = &parts[..] else {
        return None;
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 59 {
        return None;
    }
    let y = y - i64::from(m <= 2);
    let (era, year) = (y.div_euclid(400), y.rem_euclid(400));
    let month = if m > 2 { m - 3 } else { m + 9 };
    let day = year * 365 + year / 4 - year / 100 + (153 * month + 2) / 5 + d - 1;
    let days = era * 146_097 + day - 719_468;
    i32::try_from((days - FROM) * DAY + h * 3600 + min * 60 + s).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(told(-1_435_924_426), "2004-07-01 12:06:14");
        assert_eq!(told(0), "2050-01-01 00:00:00");
        for t in [-1_435_924_426, 0, -1, i32::MIN, i32::MAX, 5_097_600] {
            assert_eq!(read(&told(t)), Some(t));
        }
        assert_eq!(read("2004-07-01T12:06:14"), Some(-1_435_924_426));
        assert_eq!(read("2004-13-01 12:06:14"), None);
        assert_eq!(read("yesterday"), None);
    }
}
