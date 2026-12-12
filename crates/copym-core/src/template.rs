//! Snippet templates: pinned texts with `{{…}}` placeholders that are filled
//! in when the snippet is copied or pasted.
//!
//! | placeholder              | becomes                                   |
//! |--------------------------|-------------------------------------------|
//! | `{{date}}`               | 2026-12-02                                |
//! | `{{time}}`               | 14:05                                     |
//! | `{{datetime}}`           | 2026-12-02 14:05                          |
//! | `{{date:%Y/%m/%d %H:%M}}`| a custom format (%Y %m %d %H %M %S %y %%) |
//! | `{{weekday}}`            | 星期三 / Wednesday                         |
//! | `{{clipboard}}`          | the current clipboard text                |
//! | `{{uuid}}`               | a random UUID                             |
//! | `{{input:name}}`         | asked when used (`{{input:name=default}}`)|
//!
//! Only these names are replaced, so `{{ user.name }}` (Jinja, Vue…) is left
//! alone; `{{{{` writes a literal `{{`.

use std::collections::HashMap;

/// One `{{input:…}}` field, in order of first use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub default: String,
}

/// What a placeholder can be replaced with.
pub struct Env<'a> {
    /// Local time: unix seconds plus the zone offset.
    pub local_secs: i64,
    pub clipboard: &'a str,
    pub inputs: &'a HashMap<String, String>,
}

enum Part<'a> {
    Text(&'a str),
    Slot(&'a str),
}

/// Split into text and known placeholders.
fn parse(s: &str) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    let mut rest = s;
    let mut text_start = 0usize;
    let base = s.as_ptr() as usize;
    while let Some(i) = rest.find("{{") {
        let at = rest.as_ptr() as usize - base + i;
        if rest[i..].starts_with("{{{{") {
            out.push(Part::Text(&s[text_start..at]));
            out.push(Part::Text("{{"));
            text_start = at + 4;
            rest = &s[text_start..];
            continue;
        }
        let after = &rest[i + 2..];
        match after.find("}}") {
            Some(j) if is_known(&after[..j]) => {
                out.push(Part::Text(&s[text_start..at]));
                out.push(Part::Slot(&after[..j]));
                text_start = at + 2 + j + 2;
                rest = &s[text_start..];
            }
            _ => rest = &rest[i + 2..],
        }
    }
    out.push(Part::Text(&s[text_start..]));
    out.retain(|p| !matches!(p, Part::Text("")));
    out
}

fn is_known(slot: &str) -> bool {
    let (name, arg) = slot.split_once(':').map_or((slot, None), |(n, a)| (n, Some(a)));
    match name {
        "date" => arg.is_none_or(|a| !a.is_empty()),
        "time" | "datetime" | "weekday" | "clipboard" | "uuid" => arg.is_none(),
        "input" => arg.is_some_and(|a| !a.split('=').next().unwrap_or("").trim().is_empty() && !a.contains('\n')),
        _ => false,
    }
}

/// Does this text have placeholders?
pub fn is_template(s: &str) -> bool {
    s.contains("{{") && parse(s).iter().any(|p| matches!(p, Part::Slot(_)))
}

/// The `{{input:…}}` fields to ask for (each name once).
pub fn fields(s: &str) -> Vec<Field> {
    let mut out: Vec<Field> = Vec::new();
    for p in parse(s) {
        if let Part::Slot(slot) = p {
            if let Some(arg) = slot.strip_prefix("input:") {
                let (name, default) = arg.split_once('=').unwrap_or((arg, ""));
                let name = name.trim();
                if !out.iter().any(|f| f.name == name) {
                    out.push(Field { name: name.to_string(), default: default.to_string() });
                }
            }
        }
    }
    out
}

/// Fill in the placeholders.
pub fn expand(s: &str, env: &Env) -> String {
    let mut out = String::with_capacity(s.len());
    for p in parse(s) {
        match p {
            Part::Text(t) => out.push_str(t),
            Part::Slot(slot) => {
                let (name, arg) = slot.split_once(':').map_or((slot, None), |(n, a)| (n, Some(a)));
                match name {
                    "date" => out.push_str(&format_time(arg.unwrap_or("%Y-%m-%d"), env.local_secs)),
                    "time" => out.push_str(&format_time("%H:%M", env.local_secs)),
                    "datetime" => out.push_str(&format_time("%Y-%m-%d %H:%M", env.local_secs)),
                    "weekday" => out.push_str(weekday(env.local_secs)),
                    "clipboard" => out.push_str(env.clipboard),
                    "uuid" => out.push_str(&uuid()),
                    "input" => {
                        let arg = arg.unwrap_or("");
                        let (name, default) = arg.split_once('=').unwrap_or((arg, ""));
                        out.push_str(env.inputs.get(name.trim()).map_or(default, String::as_str));
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// (year, month, day, hour, minute, second) of local seconds.
fn civil(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    // Howard Hinnant's days -> civil
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + (m <= 2) as i64;
    (y, m, d, (sod / 3600) as u32, (sod % 3600 / 60) as u32, (sod % 60) as u32)
}

fn format_time(fmt: &str, secs: i64) -> String {
    let (y, mo, d, h, mi, s) = civil(secs);
    let mut out = String::new();
    let mut chars = fmt.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('Y') => out.push_str(&y.to_string()),
            Some('y') => out.push_str(&format!("{:02}", y.rem_euclid(100))),
            Some('m') => out.push_str(&format!("{mo:02}")),
            Some('d') => out.push_str(&format!("{d:02}")),
            Some('H') => out.push_str(&format!("{h:02}")),
            Some('M') => out.push_str(&format!("{mi:02}")),
            Some('S') => out.push_str(&format!("{s:02}")),
            Some('%') => out.push('%'),
            Some(o) => {
                out.push('%');
                out.push(o);
            }
            None => out.push('%'),
        }
    }
    out
}

fn weekday(secs: i64) -> &'static str {
    // 1970-01-01 was a Thursday
    let i = (secs.div_euclid(86_400) + 3).rem_euclid(7) as usize; // 0 = Monday
    const ZH: [&str; 7] = ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"];
    const EN: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    crate::t!(ZH[i], EN[i])
}

/// A version 4 UUID (random enough for snippets: time and a counter, hashed).
fn uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut b = [0u8; 16];
    for (i, chunk) in b.chunks_mut(8).enumerate() {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        h.write_usize(i);
        chunk.copy_from_slice(&h.finish().to_le_bytes());
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(inputs: &'a HashMap<String, String>) -> Env<'a> {
        // 2026-12-02 14:05:09 (a Wednesday)
        Env { local_secs: 1_796_220_309, clipboard: "CLIP", inputs }
    }

    #[test]
    fn expands_known_placeholders_only() {
        let none = HashMap::new();
        let e = env(&none);
        assert_eq!(civil(e.local_secs), (2026, 12, 2, 14, 5, 9));
        assert_eq!(expand("{{date}} {{time}} | {{datetime}}", &e), "2026-12-02 14:05 | 2026-12-02 14:05");
        assert_eq!(expand("{{date:%y%m%d-%H%M%S 100%%}}", &e), "261202-140509 100%");
        assert_eq!(expand("re: {{clipboard}}!", &e), "re: CLIP!");
        // not ours: left alone
        for s in ["{{ user.name }}", "{{name}}", "{{date:}}", "{{", "a }} b", "{{input:}}", "${date}"] {
            assert_eq!(expand(s, &e), s);
            assert!(!is_template(s), "{s}");
        }
        assert_eq!(expand("{{{{date}}", &e), "{{date}}");
        let u = expand("{{uuid}}", &e);
        assert_eq!((u.len(), &u[14..15]), (36, "4"));
        assert_ne!(u, expand("{{uuid}}", &e));
        assert!(is_template("hi {{weekday}}"));
        assert!(["星期三", "Wednesday"].contains(&expand("{{weekday}}", &e).as_str()));
    }

    #[test]
    fn input_fields() {
        let t = "Hi {{input:name}}, order {{input:order=#1}} for {{input:name}}.";
        assert_eq!(
            fields(t),
            vec![Field { name: "name".into(), default: "".into() }, Field { name: "order".into(), default: "#1".into() }]
        );
        let mut inputs = HashMap::new();
        inputs.insert("name".to_string(), "Ann".to_string());
        assert_eq!(expand(t, &env(&inputs)), "Hi Ann, order #1 for Ann.");
    }
}
