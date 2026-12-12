//! The Qingjian link on Android (see `copym-qingjian`): copym pairs with the
//! Qingjian keyboard on the same phone over loopback (or, in LAN mode, with
//! Qingjian on other devices, announced by the app's NsdManager).

use crate::app::{App, MAX_IMAGE_BYTES, MAX_TEXT_BYTES};
use copym_core::model::Content;
pub use copym_qingjian::{Qingjian, LISTEN_PORT, QINGJIAN_PORT};
use copym_qingjian::{Options, Sink};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Weak};

struct AppSink(Weak<App>);

impl Sink for AppSink {
    fn receive(&self, content: Content, at: i64) -> Result<Option<i64>, String> {
        match self.0.upgrade() {
            Some(app) => app.receive_from_qingjian(content, at),
            None => Ok(None),
        }
    }

    fn inventory(&self, limit: usize) -> Vec<(u64, i64)> {
        self.0.upgrade().map(|a| a.qingjian_inventory(limit)).unwrap_or_default()
    }

    fn content(&self, hash: u64) -> Option<Content> {
        self.0.upgrade()?.content_by_hash(hash)
    }

    fn changed(&self) {
        if let Some(app) = self.0.upgrade() {
            app.bump();
        }
    }
}

/// `port`: where to listen (0 = any, for tests); `lan`: on all interfaces
/// instead of loopback only; `send`: offer copym's items to Qingjian too.
pub fn start(dir: &Path, name: &str, app: Weak<App>, port: u16, lan: bool, send: bool) -> Result<Qingjian, String> {
    let ip = if lan { IpAddr::V4(Ipv4Addr::UNSPECIFIED) } else { IpAddr::V4(Ipv4Addr::LOCALHOST) };
    Qingjian::start(
        Options {
            dir: dir.join("qingjian"),
            name: name.to_string(),
            listen: SocketAddr::new(ip, port),
            own_discovery: false,
            max_text_bytes: MAX_TEXT_BYTES,
            max_image_bytes: MAX_IMAGE_BYTES,
            send,
        },
        Arc::new(AppSink(app)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use qingjian_clipboard_sync::{Record, Replica, Stamp, SyncError, SyncEvent, SyncOptions, SyncService};
    use copym_core::model::now_secs;
    use serde_json::Value;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::mpsc::{channel, Sender};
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

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("copym-qj-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn fake_qingjian(dir: &Path, items: Memory, events: Sender<SyncEvent>) -> SyncService {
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

    fn wait(mut f: impl FnMut() -> bool) -> bool {
        for _ in 0..100 {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    fn now_ms() -> i64 {
        now_secs() * 1000
    }

    #[test]
    fn receives_from_qingjian() {
        let items = Memory::default();
        let add = |r: Record| {
            items.0.lock().unwrap().insert(r.stamp.id.clone(), r);
        };
        // history from before pairing comes over with its time
        add(Record::text("old copy".into(), now_ms() - 86_400_000));
        let (tx, _rx) = channel();
        let qj = fake_qingjian(&tmp("qj"), items.clone(), tx);
        let phone = App::open(tmp("copym").to_str().unwrap(), "phone", 0, "", false, 0, false, true).unwrap();
        let link = phone.qingjian().unwrap();

        assert!(link.pair("12345").is_err(), "five digits");
        let code = qj.begin_pairing().unwrap();
        link.pair(&format!("{code}@127.0.0.1:{}", qj.port())).unwrap();
        assert!(wait(|| link.status_json().contains("\"pairing\":\"paired\"")), "{}", link.status_json());
        let st: Value = serde_json::from_str(&link.status_json()).unwrap();
        assert_eq!(st["pairedName"], "青简 Pixel");
        // Qingjian knows copym by its loopback address
        assert_eq!(qj.peers()[0].last_address.as_deref(), Some(format!("127.0.0.1:{}", link.port()).as_str()));

        let found = |needle: &str| phone.list(needle, false, 0, 10).unwrap() != "[]";
        assert!(wait(|| found("old copy")), "catch-up after pairing");
        let list: Value = serde_json::from_str(&phone.list("old copy", false, 0, 10).unwrap()).unwrap();
        assert_eq!(list[0]["source"], "青简");
        assert!(list[0]["created"].as_i64().unwrap() < now_secs() - 80_000, "keeps its time");

        // a new copy in Qingjian is pushed right away
        add(Record::text("copied in the background".into(), now_ms()));
        qj.notify_changed();
        assert!(wait(|| found("copied in the background")), "live push");

        // a JPEG becomes a PNG item
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(8, 6, image::Rgb([200, 30, 30]))
            .write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .unwrap();
        add(Record::image(jpeg, "jpg".into(), now_ms()));
        qj.notify_changed();
        assert!(wait(|| phone.list("", false, 2, 10).unwrap().contains("\"w\":8")), "image");

        // deleting in copym does not delete in Qingjian, and the item does not come back
        let id = serde_json::from_str::<Value>(&phone.list("copied in the background", false, 0, 10).unwrap()).unwrap()[0]["id"].as_u64().unwrap();
        phone.delete(id).unwrap();
        qj.notify_changed();
        link.sync_now();
        std::thread::sleep(Duration::from_millis(800));
        assert!(!found("copied in the background"));
        {
            let qj_items = items.0.lock().unwrap();
            assert_eq!(qj_items.len(), 3, "the JPEG does not come back as a PNG");
            assert!(qj_items.values().all(|r| !r.stamp.deleted), "nothing deleted in Qingjian");
        }

        // copym's own items go to Qingjian
        phone.add_text("copied on the computer".into(), Some("Mac".into())).unwrap();
        assert!(wait(|| items.0.lock().unwrap().values().any(|r| r.text == "copied on the computer")), "sent to Qingjian");
        assert_eq!(items.0.lock().unwrap().len(), 4);
    }

    /// LAN mode: copym shows a code, the other Qingjian enters it; the
    /// pairing survives restarting the link.
    #[test]
    fn qingjian_pairs_with_copym() {
        let items = Memory::default();
        let (tx, _rx) = channel();
        let qj = fake_qingjian(&tmp("qj-lan"), items.clone(), tx);
        let phone = App::open(tmp("copym-lan").to_str().unwrap(), "phone", 0, "", false, 0, true, true).unwrap();
        let link = phone.qingjian().unwrap();
        let st: Value = serde_json::from_str(&link.status_json()).unwrap();
        assert_eq!(st["lan"], true);
        let code = link.begin_pairing().unwrap();
        assert!(link.status_json().contains("\"pairing\":\"showing\""));
        qj.join_pairing(SocketAddr::from((Ipv4Addr::LOCALHOST, link.port())), code);
        assert!(wait(|| link.status_json().contains("\"pairing\":\"paired\"")), "{}", link.status_json());

        // NsdManager's findings go into the nearby list (minus copym itself)
        link.found("someone-else", "青简 MacBook", "MacBook", "192.168.1.9:53319").unwrap();
        link.found(&link.device_id(), "copym", "copym", "192.168.1.2:53329").unwrap();
        let st: Value = serde_json::from_str(&link.status_json()).unwrap();
        assert_eq!(st["nearby"].as_array().unwrap().len(), 1);
        assert_eq!(st["nearby"][0]["name"], "青简 MacBook");
        assert!(link.found("x", "x", "x", "not an address").is_err());

        drop(link);
        phone.start_qingjian(false, true).unwrap();
        let link = phone.qingjian().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&link.status_json()).unwrap()["peers"].as_array().unwrap().len(), 1, "still paired");
        // the new link listens elsewhere (port 0 in tests): Qingjian learns it when copym connects
        let r = Record::text("after the restart".into(), now_ms());
        items.0.lock().unwrap().insert(r.stamp.id.clone(), r);
        link.sync_now();
        assert!(wait(|| phone.list("after the restart", false, 0, 10).unwrap() != "[]"));
    }
}
