//! Shared argument conversion and daemon transport for JSON CLI and MCP.
use crate::model::{Kind, Request, Response};
use serde_json::{Value, json};

pub fn kind(s: &str) -> Result<Option<Kind>, String> {
    match s {
        "all" => Ok(None),
        "text" => Ok(Some(Kind::Text)),
        "image" => Ok(Some(Kind::Image)),
        _ => Err("Expected all, text or image".into()),
    }
}

/// Relative times count backwards from one snapshot of "now". Use the
/// existing TOML RFC 3339 parser for calendar validation and time offsets.
/// Date-only or zone-less input is UTC; history has second precision.
pub fn time(s: &str, now: i64) -> Result<i64, String> {
    const INVALID: &str = "Expected a duration (1h, 7d) or an ISO date/time (2026-01-01T12:00:00Z)";
    let s = s.trim();
    let unit = match s.as_bytes().last() {
        Some(b's') => Some(1),
        Some(b'm') => Some(60),
        Some(b'h') => Some(3600),
        Some(b'd') => Some(86400),
        _ => None,
    };
    if let Some(unit) = unit {
        return s[..s.len() - 1]
            .parse::<i64>()
            .ok()
            .filter(|n| *n >= 0)
            .and_then(|n| n.checked_mul(unit))
            .and_then(|n| now.checked_sub(n))
            .ok_or_else(|| INVALID.into());
    }
    let dt: toml::value::Datetime = s.parse().map_err(|_| INVALID)?;
    let date = dt.date.ok_or(INVALID)?;
    // Inverse of gui::civil (Gregorian calendar, March-based year).
    let month = i64::from(date.month);
    let year = i64::from(date.year) - i64::from(month <= 2);
    let y = year.rem_euclid(400);
    let m = if month > 2 { month - 3 } else { month + 9 };
    let days = year.div_euclid(400) * 146_097 + 365 * y + y / 4 - y / 100 + (153 * m + 2) / 5 + i64::from(date.day) - 1 - 719_468;
    let secs = dt.time.map_or(0, |t| i64::from(t.hour) * 3600 + i64::from(t.minute) * 60 + i64::from(t.second.unwrap_or(0)));
    let offset = match dt.offset {
        Some(toml::value::Offset::Custom { minutes }) => i64::from(minutes) * 60,
        _ => 0,
    };
    Ok(days * 86_400 + secs - offset)
}

pub struct Output {
    pub data: Value,
    pub png: Option<Vec<u8>>,
}

impl Output {
    pub fn decode(response: Response) -> Result<Self, String> {
        match response {
            Response::Err(e) => Err(e),
            Response::Agent { json, png } => Ok(Self { data: serde_json::from_str(&json).map_err(|e| e.to_string())?, png }),
            Response::Ocr(ocr) => Ok(Self { data: json!({"ocr":ocr}), png: None }),
            _ => Err("Unexpected daemon response".into()),
        }
    }
}

pub fn send(request: Request) -> Result<Output, String> {
    let response = crate::client()?
        .request(&request)
        .map_err(|e| format!("Agent IPC failed ({e}). Check that the daemon is up to date and run copym restart."))?;
    Output::decode(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_and_iso_times() {
        assert_eq!(time("1h", 5000), Ok(1400));
        assert_eq!(time("7d", 700000), Ok(95200));
        assert_eq!(time("1970-01-01", 0), Ok(0));
        assert_eq!(time("2000-02-29T00:00:00Z", 0), Ok(951782400));
        assert_eq!(time("2000-02-29T08:00:00.123+08:00", 0), Ok(951782400));
        assert_eq!(time("1969-12-31T19:00:00-05:00", 0), Ok(0));
        for invalid in ["", "7", "2025-02-29", "25:01:00", "-1h", "18446744073709551615d", "now"] {
            assert!(time(invalid, 0).is_err(), "{invalid}");
        }
    }
}
