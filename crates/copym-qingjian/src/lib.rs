//! Interop with the Qingjian input method (青简输入法) through its own LAN sync
//! protocol (`qingjian-clipboard-sync`), shared by copym desktop and Android.
//!
//! Android lets only the focused app and the default input method read the
//! clipboard. Qingjian is an input method, so it sees every copy, even while
//! copym is in the background, and pushes it to its paired devices. copym
//! becomes one of those devices: on the phone over loopback, on a computer
//! over the LAN.
//!
//! copym only receives: what it lists back is marked `forgotten`, so Qingjian
//! never asks copym for anything and never deletes because of copym. Deletions
//! made in Qingjian are not applied either. The [`Sink`] stores what arrives.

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
    /// An item Qingjian saw on the clipboard; `at`: Unix seconds.
    fn receive(&self, content: Content, at: i64) -> Result<(), String>;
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
}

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
}

#[derive(Default)]
struct State {
    pairing: &'static str,
    /// When a code we show stops working (the library says nothing then).
    code_expires: Option<std::time::Instant>,
    paired_name: Option<String>,
    last_received: Option<i64>,
    received: u64,
}

impl Qingjian {
    pub fn start(opts: Options, sink: Arc<dyn Sink>) -> Result<Self, String> {
        std::fs::create_dir_all(&opts.dir).map_err(|e| e.to_string())?;
        let ledger = Ledger::open(opts.dir.join("received.jsonl"));
        let state = Arc::new(Mutex::new(State { pairing: "idle", ..Default::default() }));
        let (events, inbox) = channel();
        let lan = !opts.listen.ip().is_loopback();
        let replica = CopymReplica { sink: sink.clone(), state: state.clone(), ledger, max_text: opts.max_text_bytes, max_image: opts.max_image_bytes };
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
        Ok(Qingjian { service, state, lan })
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

/// Store a received item: a new one keeps its time; one we have already
/// moves to the top when it was copied again recently. Returns the id and
/// time it got, or `None` when nothing changed (or it was deleted here after
/// it was copied).
pub fn store_received(store: &mut Store, content: &Content, at: i64, source: Option<String>) -> Result<Option<(u64, i64)>, String> {
    Ok(match store.get_by_hash(content.hash())? {
        None => store.insert_synced(content.clone(), source, at)?.map(|id| (id, at)),
        Some((_, have)) if at > have && at >= now_secs() - RECOPY_WINDOW_SECS => Some((store.insert(content.clone(), source)?, now_secs())),
        Some(_) => None,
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
    ledger: Ledger,
    max_text: usize,
    max_image: usize,
}

impl Replica for CopymReplica {
    fn stamps(&self) -> Result<Vec<Stamp>, SyncError> {
        // all "forgotten": Qingjian neither asks for them nor deletes them,
        // and we don't ask for them again
        Ok(self.ledger.stamps.values().map(|s| Stamp { forgotten: true, ..s.clone() }).collect())
    }

    fn record(&self, _id: &str) -> Result<Option<Record>, SyncError> {
        Ok(None) // we never offer anything (see stamps)
    }

    fn apply(&mut self, record: Record) -> Result<(), SyncError> {
        let stamp = record.stamp.clone();
        if !stamp.deleted {
            if let Some(content) = to_content(record, self.max_text, self.max_image) {
                self.sink.receive(content, stamp.at.div_euclid(1000)).map_err(SyncError::Storage)?;
                let mut st = self.state.lock().unwrap();
                st.received += 1;
                st.last_received = Some(now_secs());
            }
        }
        self.ledger.put(stamp).map_err(|e| SyncError::Storage(e.to_string()))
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

/// Qingjian sends images as they were copied (PNG, JPEG, WebP, …).
fn to_png(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(bytes);
    }
    let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
    imgutil::encode_png(img.width(), img.height(), img.as_raw())
}

// ----------------------------------------------------------------- ledger --

/// Stamps of everything received, so it is not asked for again (also after
/// it was deleted in copym). Append-only JSON lines, compacted when it grows.
struct Ledger {
    path: PathBuf,
    stamps: HashMap<String, Stamp>,
    lines: usize,
}

impl Ledger {
    fn open(path: PathBuf) -> Self {
        let mut stamps = HashMap::new();
        let mut lines = 0;
        if let Ok(f) = std::fs::File::open(&path) {
            for line in std::io::BufReader::new(f).lines().map_while(Result::ok) {
                if let Ok(s) = serde_json::from_str::<Stamp>(&line) {
                    stamps.insert(s.id.clone(), s);
                    lines += 1;
                }
            }
        }
        let mut ledger = Ledger { path, stamps, lines };
        if ledger.lines > ledger.stamps.len() * 2 + 100 {
            let _ = ledger.compact();
        }
        ledger
    }

    fn put(&mut self, stamp: Stamp) -> std::io::Result<()> {
        let line = serde_json::to_string(&stamp)?;
        self.stamps.insert(stamp.id.clone(), stamp);
        if self.stamps.len() > MAX_STAMPS {
            let mut ats: Vec<i64> = self.stamps.values().map(|s| s.at).collect();
            ats.sort_unstable();
            let cut = ats[ats.len() - MAX_STAMPS];
            self.stamps.retain(|_, s| s.at >= cut);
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
        for s in self.stamps.values() {
            out.push_str(&serde_json::to_string(s)?);
            out.push('\n');
        }
        std::fs::write(&tmp, out)?;
        std::fs::rename(&tmp, &self.path)?;
        self.lines = self.stamps.len();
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
        fn receive(&self, content: Content, at: i64) -> Result<(), String> {
            store_received(&mut self.0.lock().unwrap(), &content, at, Some("青简".into())).map(|_| ())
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
        };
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
        assert_eq!(sink.texts().len(), 2);
        assert_eq!(link.status().received, 3);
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
        let mut l = Ledger::open(path.clone());
        for i in 0..5 {
            l.put(Stamp { id: format!("id{i}"), at: i, deleted: false, forgotten: false }).unwrap();
        }
        l.put(Stamp { id: "id0".into(), at: 9, deleted: true, forgotten: false }).unwrap();
        let l = Ledger::open(path);
        assert_eq!(l.stamps.len(), 5);
        assert!(l.stamps["id0"].deleted);
    }
}
