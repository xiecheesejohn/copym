//! Daemon-side policy for the structured CLI and MCP. Project complete rows
//! before taking previews or slices, never trusting the client to filter.
use crate::config::{self, Config};
use crate::groups::Groups;
use crate::model::{Content, ItemMeta, Kind, OcrAccess, QueryFilter, Request, Response, now_secs};
use crate::store::{GroupMatcher, OCR_VIEW_CHARS, Query, Store};
use regex_lite::Regex;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::io::Write;
use std::sync::{LazyLock, Mutex};

const DISABLED: &str = "Agent access is off. Enable Settings > Privacy > Agent access (agent_access = true in config.toml).";
const READ_ONLY: &str =
    "Agent access is read-only. Enable Settings > Privacy > Allow agent writes (agent_allow_write = true in config.toml).";
const NOT_FOUND: &str = "Item not found or outside the agent privacy policy.";

static SECRETS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"-----BEGIN [^\r\n]*?PRIVATE KEY-----(?s:.*?)(?:-----END [^\r\n]*?PRIVATE KEY-----|\z)",
        r"|(?:AKIA|ASIA)[A-Z0-9]{16}",
        r"|(?:gh[pousr]_|github_pat_)[A-Za-z0-9_]{20,}",
        r"|sk-[A-Za-z0-9_-]{20,}",
        r"|eyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+",
    ))
    .expect("built-in agent redaction patterns")
});

struct Policy<'a> {
    groups: &'a Groups,
    excluded: Vec<GroupMatcher>,
    apps: Vec<String>,
    patterns: Vec<Regex>,
    since: Option<i64>,
    redact: bool,
}

impl<'a> Policy<'a> {
    fn new(cfg: &Config, groups: &'a Groups, now: i64) -> Result<Self, String> {
        if !cfg.agent_access {
            return Err(DISABLED.into());
        }
        let mut excluded = Vec::new();
        for name in cfg.agent_exclude_groups.iter().filter(|s| !s.trim().is_empty()) {
            let mut found = false;
            for (i, _) in groups.list.iter().enumerate().filter(|(_, g)| g.named(name)) {
                found = true;
                excluded.push(GroupMatcher::new(&groups.rule(i)).map_err(|_| "Invalid excluded group rule")?);
            }
            if !found {
                return Err("Unknown agent_exclude_groups entry. Check Settings > Privacy.".into());
            }
        }
        let patterns = cfg
            .agent_ignore_patterns
            .iter()
            .filter(|p| !p.trim().is_empty())
            .map(|p| Regex::new(p).map_err(|_| "Invalid agent_ignore_patterns rule"))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            groups,
            excluded,
            patterns,
            apps: cfg.agent_ignore_apps.iter().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect(),
            since: (cfg.agent_max_age_days > 0).then(|| now.saturating_sub(i64::from(cfg.agent_max_age_days) * 86_400)),
            redact: cfg.agent_redact_secrets,
        })
    }

    fn visible(&self, m: &ItemMeta, body: &str) -> bool {
        if self.since.is_some_and(|t| m.created < t) || self.excluded.iter().any(|g| g.contains(m, body)) {
            return false;
        }
        if let Some(src) = &m.source {
            let src = src.to_lowercase();
            if self.apps.iter().any(|a| src.contains(a)) {
                return false;
            }
        }
        !self.patterns.iter().any(|p| p.is_match(body) || m.note.as_ref().is_some_and(|n| p.is_match(n)))
    }

    fn mask<'b>(&self, s: &'b str, count: &mut usize) -> Cow<'b, str> {
        if !self.redact {
            return Cow::Borrowed(s);
        }
        SECRETS.replace_all(s, |_: &regex_lite::Captures<'_>| {
            *count += 1;
            "[REDACTED]"
        })
    }

    fn item(&self, m: &ItemMeta, body: &str, view: &View) -> Option<Output> {
        if !self.visible(m, body) {
            return None;
        }
        let mut redacted = 0;
        let body = self.mask(body, &mut redacted);
        let sensitive_image = m.kind == Kind::Image && redacted > 0;
        let source = m.source.as_deref().map(|s| self.mask(s, &mut redacted));
        let note = m.note.as_deref().map(|s| self.mask(s, &mut redacted));
        // Never expose a content hash, even for previews.
        let mut value = json!({
            "id":m.id, "created":m.created, "kind":if m.kind == Kind::Text {"text"} else {"image"},
            "chars":m.chars, "lines":m.lines, "bytes":m.bytes, "width":m.width, "height":m.height,
            "pinned":m.pinned, "board":m.board, "source":source, "note":note
        });
        match view {
            View::List { full, query, source_filter } => {
                // Recheck after masking so probes for secret substrings don't
                // turn the search API into a way to recover masked values.
                if redacted > 0 {
                    let src = source.as_deref().unwrap_or("");
                    if !query.matches_fields(&body, src, note.as_deref().unwrap_or(""))
                        || source_filter.as_ref().is_some_and(|s| !src.to_lowercase().contains(s))
                    {
                        return None;
                    }
                }
                if m.kind == Kind::Text {
                    value["preview"] = Value::String(body.chars().take(600).collect());
                    if *full {
                        value["text"] = Value::String(body.into_owned());
                    }
                } else {
                    value["ocr"] = json!(m.ocr.as_ref().map(|_| body.chars().take(OCR_VIEW_CHARS).collect::<String>()));
                }
            }
            View::Get { offset, max } => {
                if m.kind == Kind::Text {
                    let mut chars = body.chars().skip(*offset);
                    let text: String = chars.by_ref().take(*max).collect();
                    value["truncated"] = json!(chars.next().is_some());
                    value["offset_chars"] = json!(offset);
                    value["text"] = Value::String(text);
                } else {
                    value["ocr"] = if m.ocr.is_some() { Value::String(body.into_owned()) } else { Value::Null };
                }
            }
        }
        Some(Output { value, redacted, sensitive_image })
    }

    fn list(&self, store: &Store, mut filter: QueryFilter, full: bool) -> Result<Reply, String> {
        filter.since = filter.since.max(self.since);
        let view = View::List {
            full,
            query: Query::parse(&filter.query, filter.regex)?,
            source_filter: filter.source.as_ref().map(|s| s.to_lowercase()),
        };
        let page = store.query_items(&filter, self.groups, |m, text| self.item(m, text, &view))?;
        let redacted = page.items.iter().map(|o| o.redacted).sum();
        let entries: Vec<_> = page.items.into_iter().map(|o| o.value).collect();
        let count = entries.len();
        Ok(Reply::json(json!({"items":entries, "next_before_id":page.next}), count, redacted, None))
    }

    fn groups(&self, store: &Store, cfg: &Config) -> Result<Reply, String> {
        let groups: Vec<_> = self
            .groups
            .list
            .iter()
            .enumerate()
            .filter(|(_, g)| !cfg.agent_exclude_groups.iter().any(|s| g.named(s)))
            .map(|(i, g)| (g, GroupMatcher::new(&self.groups.rule(i)).ok()))
            .collect();
        let mut counts = vec![0usize; groups.len()];
        // One bounded scan across all groups, counting only visible rows.
        let filter = QueryFilter { since: self.since, limit: u32::MAX, ..Default::default() };
        let page = store.query_items(&filter, self.groups, |m, text| {
            if !self.visible(m, text) {
                return None;
            }
            for (n, (_, rule)) in counts.iter_mut().zip(&groups) {
                if rule.as_ref().is_some_and(|g| g.contains(m, text)) {
                    *n += 1;
                }
            }
            Some(())
        })?;
        let mut redacted = 0;
        let entries: Vec<_> = groups
            .iter()
            .zip(counts)
            .map(|((g, rule), n)| {
                json!({
                    "name": self.mask(&g.name, &mut redacted), "key": g.key, "board": g.board,
                    "kind": if g.kind.is_empty() {"all"} else {&g.kind},
                    "pinned": g.pinned || g.board > 0, "rest": g.rest, "count":rule.as_ref().map(|_| n)
                })
            })
            .collect();
        Ok(Reply::json(json!({"groups":entries, "approximate":page.next.is_some()}), groups.len(), redacted, None))
    }
}

struct Output {
    value: Value,
    redacted: usize,
    sensitive_image: bool,
}

enum View {
    List { full: bool, query: Query, source_filter: Option<String> },
    Get { offset: usize, max: usize },
}

pub(crate) struct Reply {
    pub response: Response,
    count: usize,
    redacted: usize,
}

impl Reply {
    fn json(mut value: Value, count: usize, redacted: usize, png: Option<Vec<u8>>) -> Self {
        value["redacted_count"] = json!(redacted);
        let response = Response::Agent { json: value.to_string(), png };
        Self { response, count, redacted }
    }
}

pub(crate) fn execute(
    req: Request,
    cfg: &Config,
    groups: &Groups,
    store: &Mutex<Store>,
    copy: impl FnOnce(String, bool) -> Result<(), String>,
) -> Result<Reply, String> {
    let policy = Policy::new(cfg, groups, now_secs())?;
    match req {
        Request::AgentCopy { text, record } => {
            if !cfg.agent_allow_write {
                return Err(READ_ONLY.into());
            }
            if text.is_empty() || text.len() > cfg.max_text_bytes {
                return Err("Text is empty or exceeds max_text_bytes".into());
            }
            copy(text, record)?;
            Ok(Reply::json(json!({"copied":true,"recorded":record}), 1, 0, None))
        }
        Request::QueryItems { filter, include_full_text } => policy.list(&store.lock().unwrap(), filter, include_full_text),
        Request::AgentGroups => policy.groups(&store.lock().unwrap(), cfg),
        Request::AgentGet { id, offset_chars, max_chars, include_image } => {
            let view = View::Get {
                offset: usize::try_from(offset_chars).unwrap_or(usize::MAX),
                max: usize::try_from(max_chars).unwrap_or(usize::MAX),
            };
            let store = store.lock().unwrap();
            let mut out = store.query_item(id, |m, body| policy.item(m, body, &view))?.ok_or(NOT_FOUND)?;
            let mut png = None;
            if include_image && out.sensitive_image {
                out.value["image_omitted"] = json!("OCR contains a secret");
            } else if include_image
                && out.value["kind"] == "image"
                && let Some(Content::Image { png: bytes, .. }) = store.get(id)?
            {
                png = Some(bytes);
            }
            Ok(Reply::json(out.value, 1, out.redacted, png))
        }
        Request::GetOcr { id, access: OcrAccess::Agent } => {
            let mut redacted = 0;
            let ocr = store
                .lock()
                .unwrap()
                .query_item(id, |m, text| {
                    policy.visible(m, text).then(|| m.ocr.as_ref().map(|_| policy.mask(text, &mut redacted).into_owned()))
                })?
                .ok_or(NOT_FOUND)?;
            Ok(Reply { response: Response::Ocr(ocr), count: 1, redacted })
        }
        _ => Err("Unsupported agent request".into()),
    }
}

// Whitelist only static names, flags and numbers. Never log a request, search
// string, app, group, clipboard payload, or even error text.
fn summary(req: &Request) -> String {
    match req {
        Request::QueryItems { filter: f, include_full_text } => format!(
            "query_items kind={:?} query={} regex={} group={} pinned={} source={} since={:?} until={:?} cursor={} limit={} full={}",
            f.kind,
            !f.query.is_empty(),
            f.regex,
            f.group.is_some(),
            f.pinned_only,
            f.source.is_some(),
            f.since,
            f.until,
            f.before_id.is_some(),
            f.limit,
            include_full_text
        ),
        Request::AgentCopy { record, .. } => format!("clipboard_copy record={record}"),
        Request::AgentGet { include_image, max_chars, offset_chars, .. } => {
            format!("clipboard_get image={include_image} max={max_chars} offset={offset_chars}")
        }
        Request::AgentGroups => "clipboard_groups".into(),
        Request::GetOcr { .. } => "get_ocr".into(),
        _ => "unknown".into(),
    }
}

pub fn handle(req: Request, store: &Mutex<Store>, copy: impl FnOnce(String, bool) -> Result<(), String>) -> Response {
    let interface = summary(&req);
    let result = (|| -> Result<Reply, String> {
        // Re-read on each call, including in a long-lived MCP session. A bad
        // file must not leave an earlier, more permissive policy in effect.
        let text = std::fs::read_to_string(config::config_path()).map_err(|_| DISABLED)?;
        let cfg: Config = toml::from_str(&text).map_err(|_| "Invalid config.toml. Agent access disabled.")?;
        if !cfg.agent_access {
            return Err(DISABLED.into());
        }
        let groups = match std::fs::read_to_string(crate::groups::path()) {
            Ok(s) => copym_core::groups::from_toml(&s).map_err(|_| "Invalid groups.toml. Agent access disabled.")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Groups::default(),
            Err(_) => return Err("Cannot read groups.toml. Agent access disabled.".into()),
        };
        execute(req, &cfg, &groups, store, copy)
    })();
    let (count, redacted) = result.as_ref().map(|r| (r.count, r.redacted)).unwrap_or_default();
    let line = format!("[{}] agent {interface} ok={} count={count} redacted_count={redacted}\n", now_secs(), result.is_ok());
    if let Err(e) =
        std::fs::OpenOptions::new().create(true).append(true).open(config::log_path()).and_then(|mut file| file.write_all(line.as_bytes()))
    {
        eprintln!("copym: agent audit unavailable: {e}");
    }
    result.map(|r| r.response).unwrap_or_else(Response::Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::groups::GroupDef;
    use crate::query::Output;
    use std::path::Path;

    fn get(id: u64) -> Request {
        Request::AgentGet { id, offset_chars: 0, max_chars: 10000, include_image: true }
    }

    fn search(query: &str) -> Request {
        Request::QueryItems { filter: QueryFilter { query: query.into(), since: Some(0), ..Default::default() }, include_full_text: true }
    }

    #[test]
    fn policy_applies_to_every_read_including_known_ids_and_group_counts() {
        let mut store = Store::open(Path::new(":memory:"), 50).unwrap();
        let now = now_secs();
        let mut add =
            |s: &str, age: i64, src: &str| store.insert_synced(Content::Text(s.into()), Some(src.into()), now - age).unwrap().unwrap();
        let old = add("old", 8 * 86400, "ok");
        let app = add("hidden app", 300, "My Vault");
        let group = add("private", 200, "ok");
        let note = add("note", 100, "ok");
        let pattern = add(&("x".repeat(900) + "hidden"), 50, "ok");
        let pin = add("pin", 15, "ok");
        let visible = add("visible", 10, "ok");
        store.set_pin(pin, 1).unwrap();
        store.set_note(note, "HIDDEN").unwrap();
        let store = Mutex::new(store);
        let mut groups = Groups::default();
        groups.list.push(GroupDef { name: "Work".into(), key: "w".into(), patterns: vec!["private".into()], ..Default::default() });
        let mut cfg = Config {
            agent_access: true,
            agent_exclude_groups: vec!["w".into(), "Pinned".into()],
            agent_ignore_apps: vec!["vault".into()],
            agent_ignore_patterns: vec!["(?i)hidden".into()],
            ignore_apps: vec!["ok".into()],
            ignore_patterns: vec!["visible".into()],
            ..Default::default()
        };
        let read = |req, cfg: &Config| {
            execute(req, cfg, &groups, &store, |_, _| unreachable!()).and_then(|r| Output::decode(r.response)).map(|r| r.data)
        };
        assert_eq!(Policy::new(&cfg, &groups, now).unwrap().since, Some(now - 7 * 86400));
        for id in [old, app, group, note, pattern, pin] {
            assert_eq!(read(get(id), &cfg).unwrap_err(), NOT_FOUND);
            assert_eq!(read(Request::GetOcr { id, access: OcrAccess::Agent }, &cfg).unwrap_err(), NOT_FOUND);
        }
        let result = read(search(""), &cfg).unwrap();
        assert_eq!(result["items"].as_array().unwrap().len(), 1);
        assert_eq!(result["items"][0]["id"], visible);
        let result = read(Request::AgentGroups, &cfg).unwrap();
        assert_eq!(result["groups"].as_array().unwrap().len(), 4);
        assert_eq!(result["groups"][0]["count"], 1);
        assert!(!result.to_string().contains("Work"));
        cfg.agent_max_age_days = 0;
        assert_eq!(read(get(old), &cfg).unwrap()["text"], "old");
        cfg.agent_ignore_patterns = vec!["(".into()];
        assert!(read(get(visible), &cfg).is_err());
        cfg.agent_ignore_patterns.clear();
        cfg.agent_exclude_groups = vec!["unknown".into()];
        assert!(read(get(visible), &cfg).is_err());
    }

    #[test]
    fn masks_before_preview_and_slicing_and_never_logs_input() {
        let cfg = Config { agent_access: true, ..Default::default() };
        let groups = Groups::default();
        let policy = Policy::new(&cfg, &groups, now_secs()).unwrap();
        let secrets = [
            "-----BEGIN RSA PRIVATE KEY-----\nprivate bytes\n-----END RSA PRIVATE KEY-----",
            "-----BEGIN PRIVATE KEY-----\nprivate bytes\n-----END PRIVATE KEY-----",
            "AKIA1234567890ABCDEF",
            "ghp_123456789012345678901234567890123456",
            "github_pat_123456789012345678901234567890123456",
            "sk-proj-abcdefghijklmnopqrstuvwxyz123456",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.MySignature",
        ];
        let mut count = 0;
        let masked = policy.mask(&secrets.join("\n"), &mut count).into_owned();
        assert_eq!(count, secrets.len());
        assert_eq!(masked, vec!["[REDACTED]"; secrets.len()].join("\n"));
        let mut store = Store::open(Path::new(":memory:"), 5).unwrap();
        let body = "a".repeat(595) + secrets[5];
        let id = store.insert(Content::Text(body.clone()), None).unwrap();
        store.set_note(id, secrets[2]).unwrap();
        let store = Mutex::new(store);
        let read = |req, cfg: &Config| {
            let r = execute(req, cfg, &groups, &store, |_, _| unreachable!()).unwrap();
            Output::decode(r.response).unwrap().data
        };
        let page = read(search(""), &cfg);
        assert_eq!(page["redacted_count"], 2);
        assert!(!page.to_string().contains("sk-"));
        assert_eq!(page["items"][0]["note"], "[REDACTED]");
        assert!(read(search("abcdefg"), &cfg)["items"].as_array().unwrap().is_empty());
        let slice = Request::AgentGet { id, offset_chars: 596, max_chars: 3, include_image: false };
        assert_eq!(read(slice, &cfg)["text"], "RED");
        let unmasked = Config { agent_redact_secrets: false, ..cfg };
        assert_eq!(read(get(id), &unmasked)["text"], body);
        for req in [search(secrets[5]), Request::AgentCopy { text: body, record: true }] {
            assert!(!summary(&req).contains(secrets[5]));
        }
    }

    #[test]
    fn protected_image_and_untruncated_ocr() {
        let mut store = Store::open(Path::new(":memory:"), 5).unwrap();
        let png = crate::imgutil::encode_png(1, 1, &[255; 4]).unwrap();
        let id = store.insert(Content::Image { png, width: 1, height: 1 }, None).unwrap();
        let prefix = "字".repeat(5000);
        store.set_ocr(store.hash_of(id).unwrap(), prefix.clone() + "AKIA1234567890ABCDEF").unwrap();
        let store = Mutex::new(store);
        let mut cfg = Config { agent_access: true, ..Default::default() };
        let read = |req, cfg: &Config| {
            execute(req, cfg, &Groups::default(), &store, |_, _| unreachable!()).and_then(|r| Output::decode(r.response))
        };
        let item = read(get(id), &cfg).unwrap();
        assert!(item.png.is_none());
        assert_eq!(item.data["redacted_count"], 1);
        assert_eq!(item.data["ocr"], prefix + "[REDACTED]");
        assert_eq!(read(Request::GetOcr { id, access: OcrAccess::Agent }, &cfg).unwrap().data["ocr"], item.data["ocr"]);
        cfg.agent_ignore_patterns.push("AKIA".into());
        assert!(read(Request::GetOcr { id, access: OcrAccess::Agent }, &cfg).is_err());
        assert!(read(get(id), &cfg).is_err());
        assert!(read(search(""), &cfg).unwrap().data["items"].as_array().unwrap().is_empty());
    }
}
