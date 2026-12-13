//! Interop with the Qingjian input method (青简输入法) through its own LAN sync
//! protocol (`qingjian-clipboard-sync`), shared by copym desktop and Android.
//!
//! Android lets only the focused app and the default input method read the
//! clipboard. Qingjian is an input method, so it sees every copy, even while
//! copym is in the background, and pushes it to its paired devices. copym
//! becomes one of those devices: on the phone over loopback, on a computer
//! over the LAN.
//!
//! Two-way when [`Options::send`] is enabled: copym offers its recent items
//! under Qingjian's content ids and stores what arrives through [`Sink`].
//! Deletions stay local on both sides: items deleted in copym (or no longer
//! offered) are marked `forgotten`, and deletions made in Qingjian are kept in
//! the ledger without deleting from copym.

use copym_core::imgutil;
use copym_core::model::{now_secs, Content};
use copym_core::store::Store;
use qingjian_clipboard_sync::discovery::Found;
use qingjian_clipboard_sync::{PeerStatus, Record, RecordKind, Replica, Stamp, SyncError, SyncEvent, SyncOptions, SyncService};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

/// Where Qingjian listens (its preferred port).
pub const QINGJIAN_PORT: u16 = 53319;
/// Where copym listens for Qingjian: a different port, so the two never
/// fight over 53319 on one device.
pub const LISTEN_PORT: u16 = 53329;
/// Received stamps kept; Qingjian keeps far fewer items than this.
const MAX_STAMPS: usize = 20_000;
/// A newer copy of an item we already have moves it to the top when it is
/// this recent (it was copied again); older ones are history catching up.
const RECOPY_WINDOW_SECS: i64 = 3600;

/// Where received items go.
pub trait Sink: Send + Sync + 'static {
    /// An item Qingjian saw on the clipboard; `at`: Unix seconds. Returns
    /// the item's time in copym afterwards (`None` = not kept: filtered out,
    /// or deleted here after it was copied).
    fn receive(&self, content: Content, at: i64) -> Result<Option<i64>, String>;
    /// Recent items to offer Qingjian, newest first: (hash, created).
    fn inventory(&self, _limit: usize) -> Vec<(u64, i64)> {
        Vec::new()
    }
    /// An item's content by hash.
    fn content(&self, _hash: u64) -> Option<Content> {
        None
    }
    /// Pairing or connection state changed (redraw).
    fn changed(&self) {}
}

pub struct Options {
    /// Identity, paired devices and received stamps.
    pub dir: PathBuf,
    /// Shown in Qingjian's device list.
    pub name: String,
    pub listen: SocketAddr,
    /// Announce and find devices with mDNS ourselves (desktop); Android does
    /// it with NsdManager and reports through [`Qingjian::found`].
    pub own_discovery: bool,
    pub max_text_bytes: usize,
    pub max_image_bytes: usize,
    /// Also offer copym's recent items ([`Sink::inventory`]) to Qingjian.
    pub send: bool,
}

/// Recent items offered to Qingjian.
const OFFER_ITEMS: usize = 100;

/// What the settings show; camelCase JSON for the Android app.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub port: u16,
    /// Reachable from the LAN (not only loopback).
    pub lan: bool,
    pub id: String,
    /// "idle" | "pairing" (entering a code) | "showing" (showing one) | "paired" | "failed"
    pub pairing: String,
    pub paired_name: Option<String>,
    /// Unix seconds of the last item received.
    pub last_received: Option<i64>,
    /// Items received since start.
    pub received: u64,
    /// copym's items are offered to Qingjian too.
    pub send: bool,
    /// Items Qingjian fetched from copym since start.
    pub sent: u64,
    /// `ip:port` other devices can enter by hand ("手动输入地址"); LAN mode only.
    pub lan_address: Option<String>,
    pub peers: Vec<PeerInfo>,
    /// Qingjian devices found on the LAN, not paired.
    pub nearby: Vec<NearbyInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerInfo {
    pub id: String,
    pub name: String,
    pub address: Option<String>,
    /// "connected" | "connecting" | "unreachable"
    pub status: String,
    /// Unix seconds.
    pub last_seen: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyInfo {
    pub id: String,
    pub name: String,
    pub model: String,
    pub address: String,
}

pub struct Qingjian {
    service: SyncService,
    state: Arc<Mutex<State>>,
    lan: bool,
    send: bool,
}

#[derive(Default)]
struct State {
    pairing: &'static str,
    /// When a code we show stops working (the library says nothing then).
    code_expires: Option<std::time::Instant>,
    paired_name: Option<String>,
    last_received: Option<i64>,
    received: u64,
    sent: u64,
}

impl Qingjian {
    pub fn start(opts: Options, sink: Arc<dyn Sink>) -> Result<Self, String> {
        std::fs::create_dir_all(&opts.dir).map_err(|e| e.to_string())?;
        let ledger = Ledger::open(opts.dir.join("received.jsonl"));
        let state = Arc::new(Mutex::new(State { pairing: "idle", ..Default::default() }));
        let (events, inbox) = channel();
        let lan = !opts.listen.ip().is_loopback();
        let replica = CopymReplica {
            sink: sink.clone(),
            state: state.clone(),
            ledger: Mutex::new(ledger),
            ids: Mutex::new(HashMap::new()),
            max_text: opts.max_text_bytes,
            max_image: opts.max_image_bytes,
            send: opts.send,
        };
        let send = opts.send;
        let service = SyncService::start(
            SyncOptions {
                directory: opts.dir,
                name: opts.name,
                model: "copym".into(),
                own_discovery: opts.own_discovery,
                listen: Some(opts.listen),
                scan: false,
            },
            Box::new(replica),
            events,
        )
        .map_err(|e| e.to_string())?;
        spawn_events(inbox, state.clone(), sink);
        Ok(Qingjian { service, state, lan, send })
    }

    pub fn device_id(&self) -> String {
        self.service.device_id()
    }

    /// Show a pairing code for another Qingjian device to enter (LAN mode).
    pub fn begin_pairing(&self) -> Result<String, String> {
        let code = self.service.begin_pairing().map_err(|e| e.to_string())?;
        let mut st = self.state.lock().unwrap();
        st.pairing = "showing";
        st.paired_name = None;
        st.code_expires = Some(std::time::Instant::now() + std::time::Duration::from_secs(120));
        Ok(code)
    }

    pub fn cancel_pairing(&self) {
        self.service.cancel_pairing();
        let mut st = self.state.lock().unwrap();
        if st.pairing == "showing" {
            st.pairing = "idle";
        }
    }

    /// A Qingjian device found on the LAN by the app (Android's NsdManager).
    pub fn found(&self, device_id: &str, name: &str, model: &str, address: &str) -> Result<(), String> {
        let address: SocketAddr = address.parse().map_err(|_| copym_core::tf!("地址无效：{address}", "invalid address: {address}"))?;
        if device_id != self.device_id() {
            self.service.report(Found::Seen { device_id: device_id.into(), name: name.into(), model: model.into(), address });
        }
        Ok(())
    }

    pub fn gone(&self, device_id: &str) {
        self.service.report(Found::Gone { device_id: device_id.into() });
    }

    pub fn port(&self) -> u16 {
        self.service.port()
    }

    /// Pair with the Qingjian showing `code`; `code` may carry an address
    /// (`123456@192.168.1.5:53319`), by default the one on this device. The
    /// result comes later through [`Qingjian::status_json`].
    pub fn pair(&self, code: &str) -> Result<(), String> {
        let (code, address) = match code.trim().split_once('@') {
            Some((c, a)) => (c.trim(), a.trim().parse().map_err(|_| copym_core::tf!("地址无效：{a}", "invalid address: {a}"))?),
            None => (code.trim(), SocketAddr::from((Ipv4Addr::LOCALHOST, QINGJIAN_PORT))),
        };
        let code: String = code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
        if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
            return Err(copym_core::t!("配对码是 6 位数字", "the pairing code has 6 digits").into());
        }
        {
            let mut st = self.state.lock().unwrap();
            st.pairing = "pairing";
            st.paired_name = None;
        }
        self.service.join_pairing(address, code);
        Ok(())
    }

    pub fn unpair(&self, device_id: &str) -> Result<(), String> {
        self.service.unpair(device_id).map_err(|e| e.to_string())
    }

    /// copym has a new item: offer it now (when sending).
    pub fn local_changed(&self) {
        if self.send {
            self.service.notify_changed();
        }
    }

    /// Fetch what Qingjian has now (it also pushes by itself).
    pub fn sync_now(&self) {
        self.service.notify_changed();
    }

    pub fn status(&self) -> Status {
        let mut st = self.state.lock().unwrap();
        if st.pairing == "showing" && st.code_expires.is_some_and(|t| t <= std::time::Instant::now()) {
            st.pairing = "idle";
        }
        let peers: Vec<PeerInfo> = self
            .service
            .peer_states()
            .into_iter()
            .map(|p| PeerInfo {
                id: p.peer.device_id,
                name: p.peer.name,
                address: p.peer.last_address,
                status: match p.status {
                    PeerStatus::Connected => "connected",
                    PeerStatus::Connecting => "connecting",
                    PeerStatus::Unreachable => "unreachable",
                }
                .into(),
                last_seen: p.peer.last_seen.map(|ms| ms / 1000),
            })
            .collect();
        let nearby = self
            .service
            .nearby()
            .into_iter()
            .filter(|n| !peers.iter().any(|p| p.id == n.device_id))
            .map(|n| NearbyInfo { id: n.device_id, name: n.name, model: n.model, address: n.address.to_string() })
            .collect();
        Status {
            port: self.port(),
            lan: self.lan,
            id: self.device_id(),
            pairing: st.pairing.into(),
            paired_name: st.paired_name.clone(),
            last_received: st.last_received,
            received: st.received,
            send: self.send,
            sent: st.sent,
            lan_address: self.lan.then(|| local_ip().map(|ip| SocketAddr::new(ip, self.port()).to_string())).flatten(),
            peers,
            nearby,
        }
    }

    pub fn status_json(&self) -> String {
        serde_json::to_string(&self.status()).unwrap_or_default()
    }
}

/// This device's address on the LAN: the source address of a route to a
/// private network (a UDP "connect" sends nothing).
pub fn local_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(192, 168, 0, 1), 9)).ok()?;
    Some(s.local_addr().ok()?.ip()).filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
}

/// What [`store_received`] did.
pub struct Received {
    /// A new item, or one moved to the top: (id, created).
    pub stored: Option<(u64, i64)>,
    /// The item's time in copym now (`None` = deleted here since).
    pub created: Option<i64>,
}

/// Store a received item: a new one keeps its time; one we have already
/// moves to the top when it was copied again recently.
pub fn store_received(store: &mut Store, content: &Content, at: i64, source: Option<String>) -> Result<Received, String> {
    Ok(match store.get_by_hash(content.hash())? {
        None => {
            let stored = store.insert_synced(content.clone(), source, at)?.map(|id| (id, copym_core::store::id_created(id)));
            Received { stored, created: stored.map(|s| s.1) }
        }
        Some((_, have)) if at > have && at >= now_secs() - RECOPY_WINDOW_SECS => {
            let id = store.insert(content.clone(), source)?;
            let created = copym_core::store::id_created(id);
            Received { stored: Some((id, created)), created: Some(created) }
        }
        Some((_, have)) => Received { stored: None, created: Some(have) },
    })
}

fn spawn_events(inbox: Receiver<SyncEvent>, state: Arc<Mutex<State>>, sink: Arc<dyn Sink>) {
    // a weak link: the sink (the app) must not be kept alive by this thread
    let sink = Arc::downgrade(&sink);
    std::thread::Builder::new()
        .name("copym-qingjian-events".into())
        .spawn(move || {
            for event in inbox {
                let mut st = state.lock().unwrap();
                match event {
                    SyncEvent::Paired { name } => {
                        st.pairing = "paired";
                        st.paired_name = Some(name);
                    }
                    SyncEvent::PairFailed => st.pairing = "failed",
                    SyncEvent::ReceiveFinished { .. } => st.last_received = Some(now_secs()),
                    _ => {}
                }
                drop(st);
                match sink.upgrade() {
                    Some(s) => s.changed(),
                    None => return,
                }
            }
        })
        .expect("spawn the Qingjian event thread");
}

// ---------------------------------------------------------------- replica --

struct CopymReplica {
    sink: Arc<dyn Sink>,
    state: Arc<Mutex<State>>,
    ledger: Mutex<Ledger>,
    /// Qingjian ids of copym items (a SHA-256 of the content), by hash.
    ids: Mutex<HashMap<u64, String>>,
    max_text: usize,
    max_image: usize,
    send: bool,
}

impl CopymReplica {
    /// The Qingjian id of a copym item; `None` when it can't be offered.
    fn id_of(&self, hash: u64) -> Option<String> {
        if let Some(id) = self.ids.lock().unwrap().get(&hash) {
            return Some(id.clone());
        }
        let record = from_content(self.sink.content(hash)?, 0, self.max_text, self.max_image)?;
        let id = record.stamp.id;
        let mut ids = self.ids.lock().unwrap();
        if ids.len() > 4 * OFFER_ITEMS {
            ids.clear();
        }
        ids.insert(hash, id.clone());
        Some(id)
    }
}

impl Replica for CopymReplica {
    /// copym's recent items as they are; everything else exchanged before is
    /// "forgotten": Qingjian keeps it, deletes nothing because of copym, and
    /// does not send it again (unless it is copied again there).
    fn stamps(&self) -> Result<Vec<Stamp>, SyncError> {
        let mut live: HashMap<String, Stamp> = HashMap::new();
        if self.send {
            for (hash, created) in self.sink.inventory(OFFER_ITEMS) {
                let known = {
                    let ledger = self.ledger.lock().unwrap();
                    ledger.by_hash.get(&hash).and_then(|id| ledger.entries.get(id)).cloned()
                };
                let (id, at) = match known {
                    // came from Qingjian in another format: never offered back
                    Some(e) if e.converted => continue,
                    // deleted in Qingjian and not copied again here: reported
                    // as Qingjian has it (below), so neither side wants it
                    Some(e) if e.stamp.deleted && e.local == Some(created) => continue,
                    Some(e) => (e.stamp.id.clone(), local_at(&e, created)),
                    None => match self.id_of(hash) {
                        Some(id) => {
                            let by_id = self.ledger.lock().unwrap().entries.get(&id).cloned();
                            match by_id {
                                Some(e) if e.converted => continue,
                                // Qingjian deleted this content before we ever exchanged it
                                // (so the ledger has no hash/local): keep it deleted there
                                // unless it was copied again here after the deletion.
                                Some(e) if e.stamp.deleted && (e.local == Some(created) || (e.local.is_none() && created * 1000 <= e.stamp.at)) => continue,
                                Some(e) => (id, local_at(&e, created)),
                                None => (id, created * 1000),
                            }
                        }
                        None => continue,
                    },
                };
                live.insert(id.clone(), Stamp { id, at, deleted: false, forgotten: false });
            }
        }
        let ledger = self.ledger.lock().unwrap();
        let mut out: Vec<Stamp> = ledger
            .entries
            .values()
            .filter(|e| !live.contains_key(&e.stamp.id))
            .map(|e| Stamp { forgotten: true, ..e.stamp.clone() })
            .collect();
        out.extend(live.into_values());
        Ok(out)
    }

    fn record(&self, id: &str) -> Result<Option<Record>, SyncError> {
        if !self.send {
            return Ok(None);
        }
        let found = self.sink.inventory(OFFER_ITEMS).into_iter().find(|(hash, _)| self.id_of(*hash).as_deref() == Some(id));
        let Some((hash, created)) = found else { return Ok(None) };
        let Some(content) = self.sink.content(hash) else { return Ok(None) };
        let mut ledger = self.ledger.lock().unwrap();
        let prev = ledger.entries.get(id).cloned();
        let at = prev.as_ref().map_or(created * 1000, |e| local_at(e, created));
        let Some(record) = from_content(content, at, self.max_text, self.max_image) else { return Ok(None) };
        if record.stamp.id != id {
            return Ok(None);
        }
        // `qingjian-clipboard-sync`'s Watcher::finish() also calls `record()`
        // locally on the newest received item to inspect its RecordKind. That
        // entry is already recorded with the exact same stamp and local time,
        // so skip rewriting the ledger and avoid inflating `sent`.
        let already_recorded = prev.as_ref().is_some_and(|e| {
            e.stamp == record.stamp && e.hash == Some(hash) && e.local == Some(created) && !e.converted
        });
        if !already_recorded {
            // remembered, so it is not taken back after it is deleted here
            ledger.put(Entry { stamp: record.stamp.clone(), hash: Some(hash), local: Some(created), converted: false }).map_err(|e| SyncError::Storage(e.to_string()))?;
            self.state.lock().unwrap().sent += 1;
        }
        Ok(Some(record))
    }

    fn apply(&mut self, record: Record) -> Result<(), SyncError> {
        let stamp = record.stamp.clone();
        let mut entry = Entry { stamp: stamp.clone(), hash: None, local: None, converted: false };
        if !stamp.deleted {
            let original = (record.kind == RecordKind::Image).then(|| record.image.clone());
            if let Some(content) = to_content(record, self.max_text, self.max_image) {
                entry.hash = Some(content.hash());
                entry.converted = matches!((&content, original), (Content::Image { png, .. }, Some(o)) if *png != o);
                entry.local = self.sink.receive(content, stamp.at.div_euclid(1000)).map_err(SyncError::Storage)?;
                let mut st = self.state.lock().unwrap();
                st.received += 1;
                st.last_received = Some(now_secs());
            }
        } else if let Some(old) = self.ledger.lock().unwrap().entries.get(&stamp.id) {
            // a deletion in Qingjian deletes nothing here; keep what we know
            entry = Entry { stamp, ..old.clone() };
        }
        self.ledger.lock().unwrap().put(entry).map_err(|e| SyncError::Storage(e.to_string()))
    }
}

/// The time to report for an item exchanged before: Qingjian's (in ms) while
/// copym's is unchanged, copym's once it was copied again here.
fn local_at(e: &Entry, created: i64) -> i64 {
    if e.local == Some(created) {
        e.stamp.at
    } else if e.stamp.deleted {
        // copied again after Qingjian deleted it: newer than the deletion
        (created * 1000).max(e.stamp.at + 1)
    } else {
        (created * 1000).max(e.stamp.at)
    }
}

/// A Qingjian record as copym content: texts as they are, images as PNG.
fn to_content(record: Record, max_text: usize, max_image: usize) -> Option<Content> {
    match record.kind {
        RecordKind::Text => (!record.text.trim().is_empty() && record.text.len() <= max_text).then_some(Content::Text(record.text)),
        RecordKind::Image => {
            let png = to_png(record.image)?;
            if png.len() > max_image {
                return None;
            }
            let (width, height) = imgutil::png_size(&png)?;
            Some(Content::Image { png, width, height })
        }
    }
}

/// copym content as a Qingjian record (`at`: Unix ms).
fn from_content(content: Content, at: i64, max_text: usize, max_image: usize) -> Option<Record> {
    match content {
        Content::Text(t) => (!t.trim().is_empty() && t.len() <= max_text).then(|| Record::text(t, at)),
        Content::Image { png, .. } => (png.len() <= max_image).then(|| Record::image(png, "png".into(), at)),
    }
}

/// Qingjian sends images as they were copied (PNG, JPEG, WebP, …).
fn to_png(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(bytes);
    }
    let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
    imgutil::encode_png(img.width(), img.height(), img.as_raw())
}

// ----------------------------------------------------------------- ledger --

/// One item exchanged with Qingjian.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    #[serde(flatten)]
    stamp: Stamp,
    /// copym's content hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hash: Option<u64>,
    /// The item's time in copym then (Unix seconds); when it differs now,
    /// the item was copied again here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local: Option<i64>,
    /// Stored in another format (a JPEG became a PNG): its id is not ours.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    converted: bool,
}

/// Everything exchanged with Qingjian, so it is not asked for again (also
/// after it was deleted in copym). Append-only JSON lines, compacted when
/// it grows.
struct Ledger {
    path: PathBuf,
    entries: HashMap<String, Entry>,
    by_hash: HashMap<u64, String>,
    lines: usize,
}

impl Ledger {
    fn open(path: PathBuf) -> Self {
        let mut ledger = Ledger { path, entries: HashMap::new(), by_hash: HashMap::new(), lines: 0 };
        if let Ok(f) = std::fs::File::open(&ledger.path) {
            for line in std::io::BufReader::new(f).lines().map_while(Result::ok) {
                if let Ok(e) = serde_json::from_str::<Entry>(&line) {
                    ledger.insert(e);
                    ledger.lines += 1;
                }
            }
        }
        if ledger.lines > ledger.entries.len() * 2 + 100 {
            let _ = ledger.compact();
        }
        ledger
    }

    fn insert(&mut self, e: Entry) {
        if let Some(h) = e.hash {
            self.by_hash.insert(h, e.stamp.id.clone());
        }
        self.entries.insert(e.stamp.id.clone(), e);
    }

    fn put(&mut self, entry: Entry) -> std::io::Result<()> {
        let line = serde_json::to_string(&entry)?;
        self.insert(entry);
        if self.entries.len() > MAX_STAMPS {
            let mut ats: Vec<i64> = self.entries.values().map(|e| e.stamp.at).collect();
            ats.sort_unstable();
            let cut = ats[ats.len() - MAX_STAMPS];
            self.entries.retain(|_, e| e.stamp.at >= cut);
            let entries = &self.entries;
            self.by_hash.retain(|_, id| entries.contains_key(id));
            return self.compact();
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        writeln!(f, "{line}")?;
        self.lines += 1;
        Ok(())
    }

    fn compact(&mut self) -> std::io::Result<()> {
        let tmp = self.path.with_extension("jsonl.tmp");
        let mut out = String::new();
        for e in self.entries.values() {
            out.push_str(&serde_json::to_string(e)?);
            out.push('\n');
        }
        std::fs::write(&tmp, out)?;
        std::fs::rename(&tmp, &self.path)?;
        self.lines = self.entries.len();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use copym_core::model::Filter;
    use copym_core::store::Query;
    use std::sync::mpsc::Sender;
    use std::time::Duration;

    /// Qingjian's side: an in-memory history.
    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<HashMap<String, Record>>>);

    impl Replica for Memory {
        fn stamps(&self) -> Result<Vec<Stamp>, SyncError> {
            Ok(self.0.lock().unwrap().values().map(|r| r.stamp.clone()).collect())
        }
        fn record(&self, id: &str) -> Result<Option<Record>, SyncError> {
            Ok(self.0.lock().unwrap().get(id).cloned())
        }
        fn apply(&mut self, record: Record) -> Result<(), SyncError> {
            self.0.lock().unwrap().insert(record.stamp.id.clone(), record);
            Ok(())
        }
    }

    fn fake_qingjian(dir: &std::path::Path, items: Memory, events: Sender<SyncEvent>) -> SyncService {
        SyncService::start(
            SyncOptions {
                directory: dir.to_path_buf(),
                name: "青简 Pixel".into(),
                model: "Pixel".into(),
                own_discovery: false,
                listen: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
                scan: false,
            },
            Box::new(items),
            events,
        )
        .unwrap()
    }

    /// The desktop: a store behind a sink.
    struct StoreSink(Mutex<Store>);

    impl Sink for StoreSink {
        fn receive(&self, content: Content, at: i64) -> Result<Option<i64>, String> {
            store_received(&mut self.0.lock().unwrap(), &content, at, Some("青简".into())).map(|r| r.created)
        }
        fn inventory(&self, limit: usize) -> Vec<(u64, i64)> {
            self.0.lock().unwrap().sync_inventory(limit, true, 1 << 20)
        }
        fn content(&self, hash: u64) -> Option<Content> {
            self.0.lock().unwrap().get_by_hash(hash).ok().flatten().map(|(c, _)| c)
        }
    }

    impl StoreSink {
        fn texts(&self) -> Vec<String> {
            self.0.lock().unwrap().list(&Query::All, Filter::All, 50).into_iter().map(|m| m.preview).collect()
        }
    }

    fn wait(mut f: impl FnMut() -> bool) -> bool {
        for _ in 0..100 {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    /// The phone's Qingjian enters the code copym shows (desktop flow), then
    /// pushes what it copies; copying an old item again moves it to the top.
    #[test]
    fn phone_qingjian_pairs_with_the_desktop() {
        let dir = tmp("desktop");
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("history.db"), 1000).unwrap();
        let sink = Arc::new(StoreSink(Mutex::new(store)));
        let opts = Options {
            dir: dir.join("qingjian"),
            name: "copym · desk".into(),
            listen: SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            own_discovery: false,
            max_text_bytes: 1 << 20,
            max_image_bytes: 1 << 20,
            send: true,
        };
        // already in copym before pairing
        sink.0.lock().unwrap().insert(Content::Text("copied on the computer".into()), None).unwrap();
        let link = Qingjian::start(opts, sink.clone()).unwrap();
        let st = link.status();
        assert!(st.lan && st.peers.is_empty());

        let items = Memory::default();
        let add = |text: &str, at: i64| {
            let r = Record::text(text.into(), at);
            items.0.lock().unwrap().insert(r.stamp.id.clone(), r);
        };
        let now = now_secs() * 1000;
        add("from yesterday", now - 86_400_000);
        let (tx, _rx) = std::sync::mpsc::channel();
        let qj = fake_qingjian(&tmp("phone"), items.clone(), tx);

        let code = link.begin_pairing().unwrap();
        assert_eq!(link.status().pairing, "showing");
        qj.join_pairing(SocketAddr::from((Ipv4Addr::LOCALHOST, link.port())), code);
        assert!(wait(|| link.status().pairing == "paired"), "{:?}", link.status());
        assert_eq!(link.status().peers.len(), 1);
        assert!(wait(|| sink.texts().contains(&"from yesterday".to_string())), "catch-up");

        add("on the phone", now);
        qj.notify_changed();
        assert!(wait(|| sink.texts().first().map(String::as_str) == Some("on the phone")), "live push");

        // copied again on the phone (Qingjian gives it a new id and time)
        std::thread::sleep(Duration::from_millis(1100));
        add("from yesterday", now_secs() * 1000);
        qj.notify_changed();
        assert!(wait(|| sink.texts().first().map(String::as_str) == Some("from yesterday")), "{:?}", sink.texts());
        assert_eq!(sink.texts().len(), 3);
        assert_eq!(link.status().received, 3);

        // two-way: copym's items reach Qingjian, with their time
        let qj_has = |t: &str| items.0.lock().unwrap().values().any(|r| r.text == t);
        assert!(wait(|| qj_has("copied on the computer")), "offered at pairing");
        sink.0.lock().unwrap().insert(Content::Text("new on the computer".into()), None).unwrap();
        link.local_changed();
        assert!(wait(|| qj_has("new on the computer")), "pushed right away");
        assert_eq!(items.0.lock().unwrap().len(), 4, "nothing of Qingjian's comes back twice");
        assert_eq!(link.status().sent, 2, "receiving from Qingjian must not inflate sent");

        // deleting in copym deletes nothing in Qingjian, and nothing comes back
        let id = sink.0.lock().unwrap().list(&Query::All, Filter::All, 50).into_iter().find(|m| m.preview == "on the phone").unwrap().id;
        sink.0.lock().unwrap().delete(id).unwrap();
        let id = sink.0.lock().unwrap().list(&Query::All, Filter::All, 50).into_iter().find(|m| m.preview == "new on the computer").unwrap().id;
        sink.0.lock().unwrap().delete(id).unwrap();
        link.sync_now();
        qj.notify_changed();
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(items.0.lock().unwrap().len(), 4);
        assert!(items.0.lock().unwrap().values().all(|r| !r.stamp.deleted));
        assert!(!sink.texts().iter().any(|t| t == "on the phone" || t == "new on the computer"), "{:?}", sink.texts());

        // the rounds settle: nothing is sent again and again
        let (got, sent) = (link.status().received, link.status().sent);
        link.sync_now();
        qj.notify_changed();
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!((link.status().received, link.status().sent), (got, sent));

        // deleted in Qingjian: kept here, stays deleted there, and settles
        {
            let mut m = items.0.lock().unwrap();
            let r = m.values().find(|r| r.text == "from yesterday").unwrap().clone();
            let stamp = Stamp { at: now_secs() * 1000 + 5000, ..r.stamp.clone() };
            m.insert(r.stamp.id.clone(), Record::tombstone(stamp, RecordKind::Text));
        }
        qj.notify_changed();
        std::thread::sleep(Duration::from_millis(1000));
        assert!(sink.texts().contains(&"from yesterday".to_string()));
        let lines = || std::fs::read_to_string(dir.join("qingjian/received.jsonl")).unwrap().lines().count();
        let before = lines();
        for _ in 0..3 {
            link.sync_now();
            qj.notify_changed();
            std::thread::sleep(Duration::from_millis(700));
        }
        assert_eq!(lines(), before, "the deletion is not fetched again and again");
        assert!(items.0.lock().unwrap().values().any(|r| r.stamp.deleted), "not undone in Qingjian");

        // item existed locally before ever entering the ledger, while Qingjian
        // has a newer tombstone for the same content: settles without looping,
        // and copying it again later still sends it back to Qingjian.
        let both_text = "copied on both sides before delete";
        sink.0.lock().unwrap().insert(Content::Text(both_text.into()), None).unwrap();
        let tomb_at = now_secs() * 1000 + 1500;
        let rec = Record::text(both_text.into(), tomb_at);
        items.0.lock().unwrap().insert(rec.stamp.id.clone(), Record::tombstone(rec.stamp, RecordKind::Text));
        qj.notify_changed();
        std::thread::sleep(Duration::from_millis(900));
        assert!(sink.texts().contains(&both_text.to_string()));
        let before_unseen = lines();
        for _ in 0..3 {
            link.sync_now();
            qj.notify_changed();
            std::thread::sleep(Duration::from_millis(700));
        }
        assert_eq!(lines(), before_unseen, "unexchanged local item with newer Qingjian tombstone settles");
        assert!(items.0.lock().unwrap().get(&Record::text(both_text.into(), 0).stamp.id).is_some_and(|r| r.stamp.deleted));

        // copy something else, then copy it again strictly after the tombstone
        // time -> reaches Qingjian (Store::insert skips when already on top)
        sink.0.lock().unwrap().insert(Content::Text("something in between".into()), None).unwrap();
        std::thread::sleep(Duration::from_millis(2200));
        sink.0.lock().unwrap().insert(Content::Text(both_text.into()), None).unwrap();
        link.local_changed();
        assert!(wait(|| items.0.lock().unwrap().get(&Record::text(both_text.into(), 0).stamp.id).is_some_and(|r| !r.stamp.deleted)), "re-copy after tombstone reaches Qingjian");
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("copym-qingjian-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn ledger_survives_a_restart() {
        let path = tmp("ledger").with_extension("jsonl");
        let _ = std::fs::remove_file(&path);
        // a line written by 0.2.7 (a bare stamp)
        std::fs::write(&path, "{\"id\":\"old\",\"at\":1,\"deleted\":false,\"forgotten\":false}\n").unwrap();
        let mut l = Ledger::open(path.clone());
        for i in 0..5 {
            let stamp = Stamp { id: format!("id{i}"), at: i, deleted: false, forgotten: false };
            l.put(Entry { stamp, hash: Some(i as u64), local: Some(i), converted: false }).unwrap();
        }
        let stamp = Stamp { id: "id0".into(), at: 9, deleted: false, forgotten: false };
        l.put(Entry { stamp, hash: Some(0), local: Some(9), converted: true }).unwrap();
        let l = Ledger::open(path);
        assert_eq!(l.entries.len(), 6);
        assert!(l.entries["id0"].converted && l.entries["id0"].stamp.at == 9);
        assert_eq!(l.by_hash[&3], "id3");
        assert_eq!(l.entries["old"].hash, None);
    }
}
