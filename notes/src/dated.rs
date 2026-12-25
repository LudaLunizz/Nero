//! The date a board item is sorted by: when the thing itself was made, not when it was
//! pasted. In this order: a date in the text's header (an e-mail's `Date:` line, never
//! a date the text only mentions), the file's own metadata (EXIF, PDF), the file's
//! times, and last the moment it was pasted. Dates are local `YYYY-MM-DD HH:MM`, so
//! they sort as plain text.

#![forbid(unsafe_code)]

use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use std::path::Path;

/// Header labels whose line holds the date, when the settings give none
/// (`date_headers` in settings.json): e-mail in English, Dutch, French, German.
pub const DEFAULT_HEADERS: &[&str] = &[
    "Date",
    "Sent",
    "Datum",
    "Verzonden",
    "Verstuurd",
    "Envoyé",
    "Gesendet",
];

/// How far into a text its header can go: the lines before the first empty line,
/// at most this many.
const HEADER_LINES: usize = 25;

pub fn fmt(d: NaiveDateTime) -> String {
    d.format("%Y-%m-%d %H:%M").to_string()
}

/// A time at UTC offset `minutes`, in local time.
fn local_from(d: NaiveDateTime, minutes: i32) -> NaiveDateTime {
    match chrono::FixedOffset::east_opt(minutes * 60).and_then(|o| d.and_local_timezone(o).single())
    {
        Some(t) => t.with_timezone(&chrono::Local).naive_local(),
        None => d,
    }
}

/// `+0100`, `-05:00`, `Z`, `GMT`, `UTC` after the time: minutes east of UTC.
fn offset_in(s: &str) -> Option<i32> {
    let t = s.trim_start();
    if t.starts_with('Z') || t.starts_with("GMT") || t.starts_with("UTC") {
        let rest = t
            .trim_start_matches(['Z'])
            .trim_start_matches("GMT")
            .trim_start_matches("UTC");
        // "GMT+01:00"
        return Some(if rest.starts_with(['+', '-']) {
            offset_in(rest)?
        } else {
            0
        });
    }
    let sign = match t.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let d: String = t[1..]
        .chars()
        .filter(|c| *c != ':' && *c != '\'')
        .take(4)
        .collect();
    if d.len() != 4 || !d.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(sign * (d[..2].parse::<i32>().ok()? * 60 + d[2..].parse::<i32>().ok()?))
}

pub fn now() -> String {
    fmt(chrono::Local::now().naive_local())
}

/// The date on a header line (`Label: value`) at the top of `text`. Only the top
/// block counts, so a date mentioned in the body is never taken.
pub fn header_date(text: &str, labels: &[String]) -> Option<String> {
    let labels: Vec<String> = if labels.is_empty() {
        DEFAULT_HEADERS.iter().map(|s| s.to_lowercase()).collect()
    } else {
        labels.iter().map(|s| s.trim().to_lowercase()).collect()
    };
    text.trim_start()
        .lines()
        .take_while(|l| !l.trim().is_empty())
        .take(HEADER_LINES)
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            labels
                .contains(&k.trim().to_lowercase())
                .then(|| parse_date(v))
                .flatten()
        })
        .map(fmt)
}

fn month_of(word: &str) -> Option<u32> {
    let w = word.to_lowercase();
    // a word counts when it starts a month's name: "dec", "déc", "sept", "maart"; never
    // "mardi" (Tuesday), which only shares the start of "mars"
    const M: [&[&str]; 12] = [
        &["january", "januari", "janvier", "januar"],
        &["february", "februari", "février", "fevrier", "februar"],
        &["march", "maart", "mars", "märz", "maerz"],
        &["april", "avril"],
        &["may", "mei", "mai"],
        &["june", "juni", "juin"],
        &["july", "juli", "juillet"],
        &["august", "augustus", "août", "aout"],
        &["september", "septembre"],
        &["october", "oktober", "octobre"],
        &["november", "novembre"],
        &["december", "décembre", "decembre", "dezember"],
    ];
    if w.chars().count() < 3 {
        return None;
    }
    (1..=12)
        .zip(M)
        .find(|(_, names)| names.iter().any(|n| n.starts_with(&w)))
        .map(|(m, _)| m)
}

/// A date written the usual ways: `Thu, 17 Dec 2026 14:05:00 +0100`,
/// `donderdag 17 december 2026 14:05`, `17/12/2026 14:05`, `2026-12-17T14:05`,
/// `December 17, 2026 2:05 PM`. Numbers only: day first, unless that cannot be.
pub fn parse_date(s: &str) -> Option<NaiveDateTime> {
    // the ISO "T" between date and time, not the T of "Thu" or "Oct"
    let c: Vec<char> = s.chars().collect();
    let digit = |j: Option<&char>| j.is_some_and(|c| c.is_ascii_digit());
    let mut s = String::with_capacity(s.len() + 2);
    let mut in_time = false; // in a word with a ':'
    for (i, &ch) in c.iter().enumerate() {
        let after_digit = i > 0 && digit(c.get(i - 1));
        if ch == 'T' && after_digit && digit(c.get(i + 1)) {
            s.push(' ');
            in_time = false;
            continue;
        }
        in_time = ch == ':' || (in_time && ch.is_alphanumeric());
        // "14:05:00Z", "2:05PM": the time ends where the letters start
        if in_time && after_digit && ch.is_alphabetic() {
            s.push(' ');
        }
        s.push(ch);
    }
    let toks: Vec<&str> = s
        .split(|c: char| !(c.is_alphanumeric() || c == ':'))
        .filter(|t| !t.is_empty())
        .collect();
    let year_at = toks
        .iter()
        .position(|t| t.len() == 4 && t.parse::<i32>().is_ok_and(|y| (1900..=2200).contains(&y)))?;
    let year: i32 = toks[year_at].parse().ok()?;
    let small: Vec<(usize, u32)> = toks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.len() <= 2)
        .filter_map(|(i, t)| Some((i, t.parse().ok()?)))
        .collect();
    // the month word right after or before the day: in "mar. 15 déc." the "mar" is
    // Tuesday, not March
    let word_month = small.first().and_then(|&(i, _)| {
        [i + 1, i.wrapping_sub(1)]
            .iter()
            .find_map(|&j| toks.get(j).and_then(|t| month_of(t)))
    });
    let (month, day) = match word_month {
        Some(m) => (m, small.first()?.1),
        None => {
            let (a, b) = (small.first()?.1, small.get(1)?.1);
            if year_at < small[0].0 {
                (a, b) // 2026-12-17
            } else if a > 12 || b <= 12 {
                (b, a) // day first: 17/12/2026, and 05/03/2026 is 5 March
            } else {
                (a, b) // 12/17/2026
            }
        }
    };
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let time_at = toks
        .iter()
        .position(|t| t.contains(':') && t.split(':').all(|p| p.parse::<u32>().is_ok()));
    let time_tok = time_at.map(|i| toks[i]);
    // AM/PM only right after the time: the German "am" (on) elsewhere is no clock
    let half = time_at
        .and_then(|i| toks.get(i + 1))
        .map(|t| t.to_ascii_lowercase());
    let time = time_tok
        .and_then(|t| {
            let mut p = t.split(':');
            let h: u32 = p.next()?.parse().ok()?;
            let m: u32 = p.next()?.parse().ok()?;
            let h = match (half.as_deref(), h) {
                (Some("pm"), 1..=11) => h + 12,
                (Some("am"), 12) => 0,
                _ => h,
            };
            chrono::NaiveTime::from_hms_opt(h, m, 0)
        })
        .unwrap_or_default();
    let at = date.and_time(time);
    // a zone written after the time (`14:05:00 +0100`, `GMT`): turned into local time
    let zone = time_tok
        .and_then(|t| s.find(t).map(|i| &s[i + t.len()..]))
        // a fraction of a second in between: "14:05:00.000Z"
        .map(|r| {
            r.strip_prefix('.')
                .map_or(r, |f| f.trim_start_matches(|c: char| c.is_ascii_digit()))
        })
        .and_then(offset_in);
    Some(zone.map_or(at, |m| local_from(at, m)))
}

/// The earliest `YYYY:MM:DD HH:MM:SS` in the bytes (EXIF, in photos and many other
/// files), or a PDF's `/CreationDate (D:YYYYMMDDHHmm`.
pub fn embedded_date(bytes: &[u8]) -> Option<String> {
    // shortcut: no EXIF parser; the earliest EXIF stamp is the original one (the others are later edits), good enough until a file proves otherwise
    let exif = bytes
        .windows(19)
        .filter(|w| w[4] == b':' && w[7] == b':' && w[10] == b' ' && w[13] == b':')
        .filter_map(|w| {
            let s = std::str::from_utf8(w).ok()?;
            NaiveDateTime::parse_from_str(s, "%Y:%m:%d %H:%M:%S").ok()
        })
        .filter(|d| d.year() > 1900)
        .min();
    if let Some(d) = exif {
        return Some(fmt(d));
    }
    let key = b"/CreationDate";
    let at = bytes.windows(key.len()).position(|w| w == key)?;
    let rest = &bytes[at + key.len()..bytes.len().min(at + key.len() + 40)];
    let rest = String::from_utf8_lossy(rest);
    let digits: String = rest
        .split_once("D:")?
        .1
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let d = NaiveDateTime::parse_from_str(
        &format!("{:0<12}", digits.get(..12.min(digits.len()))?),
        "%Y%m%d%H%M",
    )
    .ok()?;
    // D:YYYYMMDDHHmmSS then Z or +01'00'; none is local time
    let zone = rest
        .split_once("D:")
        .and_then(|(_, r)| offset_in(&r[digits.len()..]));
    Some(fmt(zone.map_or(d, |m| local_from(d, m))))
}

/// A file's own time: the earlier of when it was made here and last changed (a copy
/// keeps the change time, so that one is often the older).
pub fn file_time(p: &Path) -> Option<String> {
    // lint-allow(swallowed-error): a file gone or unreadable has no time of its own, so the paste time is used
    let m = std::fs::metadata(p).ok()?;
    // a file system without birth times gives the change time only
    let t = [m.created().ok(), m.modified().ok()]
        .into_iter()
        .flatten()
        .min()?;
    let d = chrono::DateTime::<chrono::Local>::from(t).naive_local();
    Some(fmt(d.with_second(0)?))
}

/// The date of a file and where it came from: its header (text files, saved e-mail),
/// its metadata, its file times.
pub fn of_file(p: &Path, bytes: &[u8], labels: &[String]) -> Option<(String, &'static str)> {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|t| header_date(t, labels))
        .map(|d| (d, "header"))
        .or_else(|| embedded_date(bytes).map(|d| (d, "metadata")))
        .or_else(|| file_time(p).map(|d| (d, "file time")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> String {
        fmt(parse_date(s).unwrap())
    }

    #[test]
    fn dates_in_the_usual_forms() {
        let at = |s: &str, m: i32| {
            fmt(local_from(
                NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap(),
                m,
            ))
        };
        assert_eq!(
            p("Thu, 17 Dec 2026 14:05:00 +0100"),
            at("2026-12-17 14:05", 60)
        );
        assert_eq!(
            p("Thu, 17 Dec 2026 14:05:00 -0500 (EST)"),
            at("2026-12-17 14:05", -300)
        );
        assert_eq!(p("17 Dec 2026 13:05 GMT"), at("2026-12-17 13:05", 0));
        assert_ne!(at("2026-12-17 14:05", 60), at("2026-12-17 14:05", -300));
        assert_eq!(p("donderdag 17 december 2026 14:05"), "2026-12-17 14:05");
        assert_eq!(p("jeudi 2 juillet 2026 09:30"), "2026-07-02 09:30");
        assert_eq!(p("17/12/2026 14:05"), "2026-12-17 14:05");
        assert_eq!(p("05/03/2026"), "2026-03-05 00:00"); // day first
        assert_eq!(p("12/17/2026"), "2026-12-17 00:00");
        assert_eq!(p("2026-12-17T14:05:00"), "2026-12-17 14:05");
        let utc = at("2026-12-17 14:05", 0);
        assert_eq!(p("2026-12-17T14:05Z"), utc);
        assert_eq!(p("2026-12-17T14:05:00Z"), utc);
        assert_eq!(p("2026-12-17T14:05:00.000Z"), utc);
        assert_eq!(
            p("2026-12-17T14:05:00.25+01:00"),
            at("2026-12-17 14:05", 60)
        );
        assert_eq!(p("12/17/2026 2:05PM"), "2026-12-17 14:05");
        assert_eq!(p("December 17, 2026 2:05 PM"), "2026-12-17 14:05");
        assert_eq!(p("December 17, 2026 12:30 AM"), "2026-12-17 00:30");
        assert_eq!(p("December 17, 2026 12:30 PM"), "2026-12-17 12:30");
        assert_eq!(
            p("Gesendet: Donnerstag, am 17. Dezember 2026 12:30"),
            "2026-12-17 12:30"
        );
        assert_eq!(p("mardi 15 décembre 2026 10:00"), "2026-12-15 10:00");
        assert_eq!(p("mar. 15 déc. 2026 10:00"), "2026-12-15 10:00");
        assert_eq!(p("Gesendet: Mi., 2. Mär. 2026 08:00"), "2026-03-02 08:00");
        assert_eq!(p("Sat, 3 Oct 2026 07:00"), "2026-10-03 07:00");
        assert!(parse_date("no date here").is_none());
        assert!(parse_date("31/02/2026").is_none());
    }

    #[test]
    fn only_the_header_counts() {
        let mail = "From: An <a@x.org>\nSent: Thursday, 17 December 2026 14:05\n\
                    Subject: the meeting\n\nLet's meet on 5 January 2027.";
        assert_eq!(header_date(mail, &[]).as_deref(), Some("2026-12-17 14:05"));
        let body = "Hi,\n\nDate: 5 January 2027 is fine for me.";
        assert_eq!(header_date(body, &[]), None);
        let plain = "We met on 3 March 2025 at 10:00.";
        assert_eq!(header_date(plain, &[]), None);
        // own header labels replace the default ones
        let own = "Gestuurd op: 1 mei 2026 08:00\n\nhoi";
        assert_eq!(header_date(own, &[]), None);
        assert_eq!(
            header_date(own, &["Gestuurd op".into()]).as_deref(),
            Some("2026-05-01 08:00")
        );
    }

    #[test]
    fn metadata_dates() {
        let mut jpg = b"\xff\xd8Exif..2026:12:01 10:00:00..2024:06:15 08:30:12..".to_vec();
        jpg.extend_from_slice(&[0u8; 8]);
        assert_eq!(embedded_date(&jpg).as_deref(), Some("2024-06-15 08:30"));
        let pdf = b"%PDF-1.7 ... /CreationDate (D:20250304112233+01'00') ...";
        let t = NaiveDateTime::parse_from_str("2025-03-04 11:22", "%Y-%m-%d %H:%M").unwrap();
        assert_eq!(embedded_date(pdf), Some(fmt(local_from(t, 60))));
        let utc = b"/CreationDate (D:20250304112233Z)";
        assert_eq!(embedded_date(utc), Some(fmt(local_from(t, 0))));
        let plain = b"/CreationDate (D:20250304112233)";
        assert_eq!(embedded_date(plain).as_deref(), Some("2025-03-04 11:22"));
        assert_eq!(embedded_date(b"nothing"), None);
    }
}
