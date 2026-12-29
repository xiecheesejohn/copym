//! Background daemon: clipboard monitor + history store + IPC server + hotkey.

use crate::clip::{self, ClipEvent, ClipWriter, MonitorOptions};
use crate::config::{self, Config};
use crate::filter::Filters;
use crate::ipc;
use crate::model::{Content, OcrAccess, Request, Response};
use crate::ocr::Ocr;
use crate::store::{GroupMatcher, Query, Store};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

struct Shared {
    store: Mutex<Store>,
    writer: Mutex<Box<dyn ClipWriter>>,
    paused: AtomicBool,
    /// The popup: a one-shot process, or the long-lived popup host.
    gui: Mutex<Option<Child>>,
    keep_popup_loaded: bool,
    paste_shortcut: Mutex<String>,
    backend: &'static str,
    /// Image ids waiting for text recognition.
    ocr_tx: Option<mpsc::Sender<u64>>,
    ocr_name: Option<String>,
    filters: std::sync::RwLock<Filters>,
    sync: OnceLock<copym_sync::Engine>,
    /// Receives what the Qingjian input method copies (`qingjian_sync`).
    qingjian: OnceLock<copym_qingjian::Qingjian>,
    sync_images: bool,
    sync_max_image: usize,
    /// Newer release found by the update check.
    update: Mutex<Option<copym_core::model::UpdateInfo>>,
    /// Content we put on the clipboard that must not be recorded (hash, when).
    skip: Mutex<Option<(u64, std::time::Instant)>>,
    queue: Mutex<PasteQueue>,
    paste_next_hotkey: String,
}

#[derive(Default)]
struct PasteQueue {
    ids: std::collections::VecDeque<u64>,
    total: usize,
}

impl Shared {
    fn handle(&self, req: Request) -> Response {
        let r = || -> Result<Response, String> {
            Ok(match req {
                Request::QueryItems { .. } | Request::GetOcr { access: OcrAccess::Agent, .. } | Request::AgentGet { .. }
                | Request::AgentGroups | Request::AgentCopy { .. } => {
                    crate::agent::handle(req, &self.store, |text, record| self.copy_text(text, record))
                }
                Request::List { query, filter, regex, limit } => {
                    let q = Query::parse(&query, regex)?;
                    Response::Items(self.store.lock().unwrap().list(&q, filter, limit as usize))
                }
                Request::ListGroup { query, regex, group, before, limit } => {
                    let q = Query::parse(&query, regex)?;
                    let g = group.as_ref().map(GroupMatcher::new).transpose()?;
                    let page = self.store.lock().unwrap().list_group(&q, g.as_ref(), before, limit as usize);
                    Response::Page { items: page.items, next: page.next }
                }
                Request::GroupCounts { query, regex, groups } => {
                    let q = Query::parse(&query, regex)?;
                    let gs: Vec<_> = groups.iter().map(|g| GroupMatcher::new(g).ok()).collect();
                    let c = self.store.lock().unwrap().group_counts(&q, &gs);
                    Response::GroupCounts { counts: c.counts, more: c.more }
                }
                Request::RedoOcr => {
                    let Some(tx) = &self.ocr_tx else { return Err(t!("图片文字识别未启用", "text recognition is off").into()) };
                    let mut store = self.store.lock().unwrap();
                    let n = store.reset_ocr()?;
                    for id in store.pending_ocr() {
                        let _ = tx.send(id);
                    }
                    Response::Counts(vec![Some(n as u32)])
                }
                Request::Get { id } => Response::Content(self.store.lock().unwrap().get(id)?),
                Request::GetOcr { id, access: OcrAccess::Popup } => Response::Ocr(self.store.lock().unwrap().ocr(id)?),
                Request::Thumb { id } => Response::Thumb(self.store.lock().unwrap().thumb(id)?),
                Request::Activate { id } => {
                    let mut store = self.store.lock().unwrap();
                    let Some(content) = store.get(id)? else { return Err("item not found".into()) };
                    self.set_clipboard(&content)?;
                    let source = store.source(id);
                    let new_id = store.insert(content, source)?; // move to top
                    if store.needs_ocr(new_id) {
                        if let Some(tx) = &self.ocr_tx {
                            let _ = tx.send(new_id);
                        }
                    }
                    drop(store);
                    self.qingjian_changed();
                    Response::Ok
                }
                Request::Delete { id } => {
                    let tombs = self.store.lock().unwrap().delete(id)?;
                    if let Some(s) = self.sync.get() {
                        s.broadcast_delete(tombs);
                    }
                    Response::Ok
                }
                Request::TogglePin { id } => {
                    self.store.lock().unwrap().toggle_pin(id)?;
                    Response::Ok
                }
                Request::SetNote { id, note } => {
                    let change = self.store.lock().unwrap().set_note(id, &note)?;
                    if let (Some(s), Some(c)) = (self.sync.get(), change) {
                        s.broadcast_notes(vec![c]);
                    }
                    Response::Ok
                }
                Request::EditText { id, text, copy } => {
                    let tombs = self.store.lock().unwrap().edit_text(id, text.clone())?;
                    if let Some(s) = self.sync.get() {
                        if !tombs.is_empty() {
                            s.broadcast_delete(tombs);
                            let item = Content::Text(text.clone());
                            let hash = item.hash();
                            if let Some(item) = self.to_sync_item(&item, copym_core::store::id_created(id)) {
                                s.broadcast_item(item);
                            }
                            if let Some((note, at)) = self.store.lock().unwrap().sync_note_of(hash) {
                                s.broadcast_notes(vec![(hash, note, at)]);
                            }
                        }
                    }
                    if copy {
                        let content = Content::Text(text);
                        self.set_clipboard(&content)?;
                        let source = self.store.lock().unwrap().source(id);
                        self.store.lock().unwrap().insert(content, source)?;
                    }
                    self.qingjian_changed();
                    Response::Ok
                }
                Request::CopyText { text, record } => {
                    self.copy_text(text, record)?;
                    Response::Ok
                }
                Request::QueueStart { ids } => {
                    let mut ids: std::collections::VecDeque<u64> = ids.into();
                    let first = ids.pop_front().ok_or(t!("没有选中条目", "no items selected"))?;
                    let content = self.store.lock().unwrap().get(first)?.ok_or(t!("条目不存在", "item not found"))?;
                    self.set_clipboard(&content)?;
                    let total = ids.len() + 1;
                    *self.queue.lock().unwrap() = PasteQueue { ids, total };
                    self.queue_info()
                }
                Request::PasteNext => {
                    self.paste_next()?;
                    self.queue_info()
                }
                Request::QueueInfo => self.queue_info(),
                Request::QueueClear => {
                    *self.queue.lock().unwrap() = PasteQueue::default();
                    self.queue_info()
                }
                Request::SetPin { id, board } => {
                    self.store.lock().unwrap().set_pin(id, board)?;
                    Response::Ok
                }
                Request::PinLatest { board } => match self.store.lock().unwrap().pin_latest(board)? {
                    Some(_) => Response::Ok,
                    None => return Err(t!("剪贴板历史为空", "the clipboard history is empty").into()),
                },
                Request::Clear => {
                    let tombs = self.store.lock().unwrap().clear()?;
                    if let Some(s) = self.sync.get() {
                        s.broadcast_delete(tombs);
                    }
                    Response::Ok
                }
                Request::SyncStatus => Response::Sync(self.sync_info()),
                Request::SyncPair => {
                    let s = self.sync.get().ok_or(t!("同步未启用（config.toml 中 sync_enabled = false）", "sync is off (sync_enabled = false in config.toml)"))?;
                    let p = s.pair_start().map_err(|e| e.to_string())?;
                    Response::Pairing {
                        code: p.code,
                        addrs: p.addrs.iter().map(|a| a.to_string()).collect(),
                        expires_secs: p.expires_in.as_secs(),
                    }
                }
                Request::SyncJoin { code, addr } => {
                    let s = self.sync.get().ok_or(t!("同步未启用（config.toml 中 sync_enabled = false）", "sync is off (sync_enabled = false in config.toml)"))?;
                    let addr = match addr {
                        Some(a) => Some(a.parse().map_err(|_| tf!("地址无效：{a}（格式 IP:端口）", "invalid address: {a} (IP:port)"))?),
                        None => None,
                    };
                    let name = s.join(&code, addr).map_err(|e| e.to_string())?;
                    Response::Joined { name }
                }
                Request::SyncLeave => {
                    if let Some(s) = self.sync.get() {
                        s.leave().map_err(|e| e.to_string())?;
                    }
                    Response::Ok
                }
                Request::QingjianStatus => Response::Json(self.qingjian()?.status_json()),
                Request::QingjianPair { code } => {
                    self.qingjian()?.pair(&code)?;
                    Response::Ok
                }
                Request::QingjianBeginPairing => {
                    let q = self.qingjian()?;
                    let code = q.begin_pairing()?;
                    Response::Pairing { code, addrs: q.status().lan_address.into_iter().collect(), expires_secs: 120 }
                }
                Request::QingjianCancelPairing => {
                    self.qingjian()?.cancel_pairing();
                    Response::Ok
                }
                Request::QingjianUnpair { id } => {
                    self.qingjian()?.unpair(&id)?;
                    Response::Ok
                }
                Request::QingjianSync => {
                    self.qingjian()?.sync_now();
                    Response::Ok
                }
                Request::SetPaused(p) => {
                    let v = p.unwrap_or(!self.paused.load(Ordering::Relaxed));
                    self.paused.store(v, Ordering::Relaxed);
                    self.status()
                }
                Request::Status => self.status(),
                Request::Paste => {
                    // The popup has just closed: give the compositor a moment to
                    // focus the previous window again.
                    std::thread::sleep(std::time::Duration::from_millis(if cfg!(target_os = "macos") { 120 } else { 80 }));
                    crate::paste::send(&self.paste_shortcut.lock().unwrap().clone()).inspect_err(|e| eprintln!("copym: paste: {e}"))?;
                    Response::Ok
                }
                Request::ReloadConfig => {
                    let cfg = Config::load();
                    *self.filters.write().unwrap() = Filters::new(&cfg);
                    *self.paste_shortcut.lock().unwrap() = cfg.paste_shortcut.clone();
                    crate::init_language(&cfg.language);
                    Response::Ok
                }
                Request::SetIgnoredApps { apps } => {
                    let apps: Vec<String> = apps.iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
                    crate::config::save_ignore_apps(&apps)?;
                    self.filters.write().unwrap().set_apps(&apps);
                    Response::Ok
                }
                Request::CheckUpdate { now } => {
                    if now {
                        *self.update.lock().unwrap() = crate::update::check()?;
                    }
                    Response::Update(self.update.lock().unwrap().clone())
                }
                Request::ToggleGui { activation_token } => {
                    self.toggle_gui(activation_token)?;
                    Response::Ok
                }
                Request::Quit => {
                    if let Some(mut c) = self.gui.lock().unwrap().take() {
                        let _ = c.kill();
                    }
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        std::process::exit(0);
                    });
                    Response::Ok
                }
            })
        };
        r().unwrap_or_else(Response::Err)
    }

    fn sync_info(&self) -> crate::model::SyncInfo {
        match self.sync.get() {
            Some(s) => {
                let st = s.status();
                crate::model::SyncInfo {
                    enabled: true,
                    paired: st.paired,
                    device_name: st.device_name,
                    device_id: st.device_id,
                    port: st.port,
                    peers: st.peers.into_iter().map(|p| (p.name, p.addr.to_string())).collect(),
                    pairing_code: st.pairing_code,
                }
            }
            None => crate::model::SyncInfo {
                enabled: false,
                paired: false,
                device_name: String::new(),
                device_id: String::new(),
                port: 0,
                peers: Vec::new(),
                pairing_code: None,
            },
        }
    }

    fn copy_text(&self, text: String, record: bool) -> Result<(), String> {
        let content = Content::Text(text);
        // Record and broadcast here so Wayland (which ignores its own
        // selections) and other platforms behave the same.
        self.set_clipboard(&content)?;
        if record {
            let item = self.sync.get().and_then(|_| self.to_sync_item(&content, crate::model::now_secs()));
            self.store.lock().unwrap().insert(content, None)?;
            if let (Some(sync), Some(item)) = (self.sync.get(), item) {
                sync.broadcast_item(item);
            }
            self.qingjian_changed();
        }
        Ok(())
    }

    /// Write to the system clipboard and ask the monitor to ignore this echo.
    fn set_clipboard(&self, content: &Content) -> Result<(), String> {
        *self.skip.lock().unwrap() = Some((content.hash(), std::time::Instant::now()));
        self.writer.lock().unwrap().set(content)
    }

    /// Was this copy written by the daemon itself?
    fn skipped(&self, content: &Content) -> bool {
        let mut skip = self.skip.lock().unwrap();
        match *skip {
            Some((h, at)) if h == content.hash() && at.elapsed() < std::time::Duration::from_secs(10) => {
                *skip = None;
                true
            }
            _ => false,
        }
    }

    fn queue_info(&self) -> Response {
        let q = self.queue.lock().unwrap();
        Response::Queue { left: q.ids.len() as u32, total: q.total as u32, hotkey: self.paste_next_hotkey.clone() }
    }

    /// The paste-next hotkey: the next queued item onto the clipboard, then
    /// the paste keys once the hotkey's own modifiers are up.
    fn paste_next(&self) -> Result<(), String> {
        let id = self.queue.lock().unwrap().ids.pop_front().ok_or(t!("粘贴队列是空的", "the paste queue is empty"))?;
        let content = self.store.lock().unwrap().get(id)?.ok_or(t!("条目不存在", "item not found"))?;
        self.set_clipboard(&content)?;
        crate::paste::wait_modifiers_released(std::time::Duration::from_millis(1500));
        crate::paste::send(&self.paste_shortcut.lock().unwrap().clone())
    }

    fn to_sync_item(&self, content: &Content, created: i64) -> Option<copym_sync::SyncItem> {
        Some(match content {
            Content::Text(t) => copym_sync::SyncItem {
                hash: content.hash(),
                created,
                kind: copym_sync::ItemKind::Text,
                data: t.as_bytes().to_vec(),
                width: 0,
                height: 0,
            },
            Content::Image { png, width, height } => {
                if !self.sync_images || png.len() > self.sync_max_image {
                    return None;
                }
                copym_sync::SyncItem {
                    hash: content.hash(),
                    created,
                    kind: copym_sync::ItemKind::Image,
                    data: png.clone(),
                    width: *width,
                    height: *height,
                }
            }
        })
    }

    /// A new item here: offer it to Qingjian now.
    fn qingjian_changed(&self) {
        if let Some(q) = self.qingjian.get() {
            q.local_changed();
        }
    }

    fn qingjian(&self) -> Result<&copym_qingjian::Qingjian, String> {
        self.qingjian
            .get()
            .ok_or_else(|| t!("与青简互通未开启（设置 › 同步，或 config.toml 中 qingjian_sync = true，重启后生效）", "the Qingjian link is off (settings › sync, or qingjian_sync = true in config.toml; restart)").into())
    }

    fn queue_ocr(&self, id: u64) {
        if let Some(tx) = &self.ocr_tx {
            let _ = tx.send(id);
        }
    }

    fn status(&self) -> Response {
        Response::Status {
            paused: self.paused.load(Ordering::Relaxed),
            count: self.store.lock().unwrap().len(),
            backend: self.backend.to_string(),
            ocr: self.ocr_name.clone(),
        }
    }

    /// Open the popup, or close it if it is already open.
    fn toggle_gui(&self, token: Option<String>) -> Result<(), String> {
        crate::gui::trace("hotkey");
        #[cfg(windows)]
        unsafe {
            // We just received the hotkey, so we may hand foreground rights to the popup.
            windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY,
            );
        }
        if self.keep_popup_loaded {
            let line = format!("toggle\t{}\t{}\n", token.as_deref().unwrap_or("-"), previous_window().unwrap_or_else(|| "-".into()));
            for _ in 0..2 {
                self.start_popup_host()?;
                let mut gui = self.gui.lock().unwrap();
                let sent = gui.as_mut().and_then(|c| c.stdin.as_mut()).map(|w| {
                    use std::io::Write;
                    w.write_all(line.as_bytes()).and_then(|_| w.flush()).is_ok()
                });
                if sent == Some(true) {
                    return Ok(());
                }
                if let Some(mut c) = gui.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            return Err("popup host does not respond".into());
        }
        let mut gui = self.gui.lock().unwrap();
        if let Some(child) = gui.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
                let _ = child.wait();
                *gui = None;
                return Ok(());
            }
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        cmd.arg("gui").stdin(Stdio::null()).stdout(Stdio::null());
        match token {
            Some(t) => {
                cmd.env("XDG_ACTIVATION_TOKEN", t);
            }
            None => {
                cmd.env_remove("XDG_ACTIVATION_TOKEN");
            }
        }
        match previous_window() {
            Some(w) => cmd.env("COPYM_PREV_WINDOW", w),
            None => cmd.env_remove("COPYM_PREV_WINDOW"),
        };
        *gui = Some(cmd.spawn().map_err(|e| e.to_string())?);
        Ok(())
    }

    /// Start the long-lived popup process (no window until the first toggle).
    fn start_popup_host(&self) -> Result<(), String> {
        let mut gui = self.gui.lock().unwrap();
        if let Some(c) = gui.as_mut() {
            if matches!(c.try_wait(), Ok(None)) {
                return Ok(());
            }
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        cmd.arg("popup-host").stdin(Stdio::piped()).stdout(Stdio::null()).env_remove("XDG_ACTIVATION_TOKEN");
        *gui = Some(cmd.spawn().map_err(|e| e.to_string())?);
        Ok(())
    }
}

/// Set on a daemon started by [`crash_restart`]: wait for the old one to go.
const RESPAWN_ENV: &str = "COPYM_RESPAWNED";
/// No automatic restart when the last one was this recent (a crash loop).
const RESPAWN_MIN_GAP: i64 = 60;

fn log_time() -> String {
    crate::gui::abs_time(crate::model::now_secs(), crate::gui::local_offset())
}

/// Release builds abort on a panic, which takes the whole daemon down - and
/// with it the hotkey, so another clipboard manager's shortcut wins. Log
/// what happened (time, thread, place, backtrace) and start a new daemon.
fn install_crash_handler() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        eprintln!("copym: [{}] daemon crashed in thread '{thread}': {info}", log_time());
        eprintln!("{}", std::backtrace::Backtrace::force_capture());
        // with unwinding only that thread ends; the daemon lives on
        if cfg!(panic = "abort") {
            crash_restart();
        }
    }));
    #[cfg(debug_assertions)]
    if std::env::var_os("COPYM_CRASH_TEST").is_some() && std::env::var_os(RESPAWN_ENV).is_none() {
        std::thread::Builder::new()
            .name("crash-test".into())
            .spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(2));
                panic!("crash test");
            })
            .ok();
    }
}

fn crash_restart() {
    let stamp = config::log_path().with_file_name("last-crash-restart");
    let now = crate::model::now_secs();
    let last = std::fs::read_to_string(&stamp).ok().and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(0);
    if now - last < RESPAWN_MIN_GAP {
        eprintln!("copym: crashed again within {RESPAWN_MIN_GAP}s - not restarting");
        return;
    }
    let _ = std::fs::write(&stamp, now.to_string());
    match start_daemon(&[(RESPAWN_ENV, "1")]) {
        Ok(()) => eprintln!("copym: restarting the daemon"),
        Err(e) => eprintln!("copym: cannot restart the daemon: {e}"),
    }
}

pub fn run() -> Result<(), String> {
    install_crash_handler();
    if std::env::var_os(RESPAWN_ENV).is_some() {
        // the crashed daemon may still be on its way out
        for _ in 0..50 {
            if ipc::Client::connect().is_err() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    if ipc::Client::connect().is_ok() {
        eprintln!("copym: daemon already running");
        return Ok(());
    }
    // Follow a moved executable, but never point the login item at a test instance.
    if !config::is_secondary_instance() && let Err(e) = crate::autostart::refresh() {
        eprintln!("copym: autostart: {e}");
    }
    let cfg = Config::load();
    let store = Store::open(&config::data_dir().join("history.sqlite"), cfg.max_items)?;

    // Windows search finds apps through Start menu shortcuts.
    #[cfg(windows)]
    std::thread::spawn(|| {
        if let Err(e) = crate::autostart::ensure_start_menu_shortcut() {
            eprintln!("copym: Start menu shortcut: {e}");
        }
    });

    let (tx, rx) = mpsc::channel::<ClipEvent>();
    let opts = MonitorOptions {
        respect_password_hints: cfg.respect_password_hints,
        store_images: cfg.store_images,
        max_text_bytes: cfg.max_text_bytes,
        max_image_bytes: cfg.max_image_bytes,
        restore_empty_clipboard: cfg.restore_empty_clipboard,
        poll_interval_ms: cfg.poll_interval_ms,
    };
    // COPYM_NO_MONITOR: developer aid for running a second, sync-only instance.
    let monitor = if std::env::var_os("COPYM_NO_MONITOR").is_some() { clip::null_monitor(tx) } else { clip::start(tx, opts)? };
    eprintln!("copym: [{}] daemon {} started, backend = {}", log_time(), env!("CARGO_PKG_VERSION"), monitor.backend);

    let ocr = Ocr::detect(&cfg);
    match &ocr {
        Some(o) => eprintln!("copym: image OCR engine = {}", o.name()),
        None => eprintln!("copym: image OCR unavailable (install tesseract + language packs, or set ocr_engine)"),
    }
    let (ocr_tx, ocr_rx) = mpsc::channel::<u64>();
    let shared = Arc::new(Shared {
        store: Mutex::new(store),
        writer: Mutex::new(monitor.writer),
        paused: AtomicBool::new(false),
        gui: Mutex::new(None),
        keep_popup_loaded: cfg.keep_popup_loaded && !config::is_secondary_instance(),
        paste_shortcut: Mutex::new(cfg.paste_shortcut.clone()),
        backend: monitor.backend,
        ocr_tx: ocr.as_ref().map(|_| ocr_tx.clone()),
        ocr_name: ocr.as_ref().map(Ocr::name),
        filters: std::sync::RwLock::new(Filters::new(&cfg)),
        sync: OnceLock::new(),
        qingjian: OnceLock::new(),
        sync_images: cfg.sync_images,
        sync_max_image: cfg.sync_max_image_bytes,
        update: Mutex::new(None),
        skip: Mutex::new(None),
        queue: Mutex::new(PasteQueue::default()),
        paste_next_hotkey: cfg.paste_next_hotkey.trim().to_string(),
    });

    // Store upkeep (group views): short steps so requests never wait long for the lock.
    {
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("store".into())
            .spawn(move || loop {
                let more = shared.store.lock().unwrap().background_work(std::time::Duration::from_millis(15));
                std::thread::sleep(std::time::Duration::from_millis(if more { 5 } else { 1000 }));
            })
            .map_err(|e| e.to_string())?;
    }

    // Update check: a minute after start, then daily.
    if cfg.check_updates && !config::is_secondary_instance() {
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("update".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
                match crate::update::check() {
                    Ok(u) => {
                        if let Some(u) = &u {
                            eprintln!("copym: update available: {}", u.version);
                        }
                        *shared.update.lock().unwrap() = u;
                    }
                    Err(e) => eprintln!("copym: {e}"),
                }
                std::thread::sleep(std::time::Duration::from_secs(24 * 3600 - 60));
            })
            .map_err(|e| e.to_string())?;
    }

    // LAN sync.
    if cfg.sync_enabled {
        let static_peers = cfg
            .sync_peers
            .iter()
            .filter_map(|p| match p.parse() {
                Ok(a) => Some(a),
                Err(_) => {
                    eprintln!("copym: ignoring invalid sync_peers entry {p:?} (expected IP:port)");
                    None
                }
            })
            .collect();
        let sync_cfg = copym_sync::Config {
            identity_path: config::data_dir().join("sync-identity.bin"),
            device_name: cfg.device_name(),
            port: cfg.sync_port,
            static_peers,
            mdns: true,
        };
        let host = Arc::new(SyncHost { shared: shared.clone(), history_items: cfg.sync_history_items });
        match copym_sync::Engine::start(sync_cfg, host) {
            Ok(engine) => {
                let st = engine.status();
                eprintln!(
                    "copym: sync ready as {:?} on port {} ({})",
                    st.device_name,
                    st.port,
                    if st.paired { "paired" } else { "not paired - run `copym sync pair`" }
                );
                let _ = shared.sync.set(engine);
            }
            Err(e) => eprintln!("copym: sync unavailable: {e}"),
        }
    }

    // The Qingjian input method (on a phone, ...) passes its copies on.
    if cfg.qingjian_sync {
        let opts = copym_qingjian::Options {
            dir: config::data_dir().join("qingjian"),
            name: format!("copym · {}", cfg.device_name()),
            listen: std::net::SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, cfg.qingjian_port)),
            own_discovery: true,
            max_text_bytes: cfg.max_text_bytes,
            max_image_bytes: cfg.max_image_bytes,
            send: cfg.qingjian_send,
        };
        match copym_qingjian::Qingjian::start(opts, Arc::new(QingjianSink(Arc::downgrade(&shared)))) {
            Ok(q) => {
                eprintln!("copym: Qingjian link on port {}", q.port());
                let _ = shared.qingjian.set(q);
            }
            Err(e) => eprintln!("copym: Qingjian link unavailable: {e}"),
        }
    }

    // OCR worker: one low-priority thread, processes new images and backfills old ones.
    if let Some(ocr) = ocr {
        {
            // Results of an older pipeline: recognize everything again once.
            let mut store = shared.store.lock().unwrap();
            if store.info("ocr_rev").unwrap_or(1) < crate::ocr::REVISION {
                match store.reset_ocr() {
                    Ok(n) if n > 0 => eprintln!("copym: OCR improved - re-recognizing {n} images in the background"),
                    Ok(_) => {}
                    Err(e) => eprintln!("copym: store error: {e}"),
                }
                let _ = store.set_info("ocr_rev", crate::ocr::REVISION);
            }
        }
        for id in shared.store.lock().unwrap().pending_ocr() {
            let _ = ocr_tx.send(id);
        }
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("ocr".into())
            .spawn(move || {
                crate::ocr::lower_thread_priority();
                loop {
                    let id = match ocr_rx.recv_timeout(std::time::Duration::from_secs(60)) {
                        Ok(id) => id,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            ocr.trim();
                            continue;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    let job = {
                        let store = shared.store.lock().unwrap();
                        if !store.needs_ocr(id) {
                            continue;
                        }
                        match (store.get(id), store.hash_of(id)) {
                            (Ok(Some(Content::Image { png, .. })), Some(hash)) => Some((png, hash)),
                            _ => None,
                        }
                    };
                    let Some((png, hash)) = job else { continue };
                    // Recognize without holding the store lock.
                    let text = ocr.recognize(&png).unwrap_or_else(|e| {
                        eprintln!("copym: ocr failed: {e}");
                        String::new()
                    });
                    if let Err(e) = shared.store.lock().unwrap().set_ocr(hash, text) {
                        eprintln!("copym: store error: {e}");
                    }
                }
            })
            .map_err(|e| e.to_string())?;
    }

    // Recorder thread.
    {
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || {
                for ev in rx {
                    if shared.paused.load(Ordering::Relaxed) || shared.skipped(&ev.content) {
                        continue;
                    }
                    if let Some(why) = shared.filters.read().unwrap().reject(&ev.content, ev.source.as_deref()) {
                        if cfg!(debug_assertions) {
                            eprintln!("copym: skipped ({why})");
                        }
                        continue;
                    }
                    let is_image = matches!(ev.content, Content::Image { .. });
                    let item = shared.sync.get().and_then(|_| shared.to_sync_item(&ev.content, crate::model::now_secs()));
                    match shared.store.lock().unwrap().insert(ev.content, ev.source) {
                        Ok(id) => {
                            if is_image {
                                shared.queue_ocr(id);
                            }
                        }
                        Err(e) => eprintln!("copym: store error: {e}"),
                    }
                    if let (Some(sync), Some(item)) = (shared.sync.get(), item) {
                        sync.broadcast_item(item);
                    }
                    shared.qingjian_changed();
                }
            })
            .map_err(|e| e.to_string())?;
    }

    // Load the popup in the background so the first hotkey press is fast too.
    if shared.keep_popup_loaded {
        if let Err(e) = shared.start_popup_host() {
            eprintln!("copym: cannot start popup host: {e}");
        }
    }

    // IPC server.
    let listener = ipc::listen().map_err(|e| format!("cannot open IPC socket: {e}"))?;
    {
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("ipc".into())
            .spawn(move || {
                use interprocess::local_socket::traits::ListenerExt as _;
                for conn in listener.incoming().filter_map(Result::ok) {
                    let shared = shared.clone();
                    let _ = std::thread::Builder::new()
                        .name("ipc-conn".into())
                        .spawn(move || ipc::serve_connection(conn, |req| shared.handle(req)));
                }
            })
            .map_err(|e| e.to_string())?;
    }

    // Global hotkeys (must be created on the main thread on Windows/macOS):
    // the popup, plus one per pin group that has a shortcut.
    let primary = !config::is_secondary_instance();
    let mut keys: Vec<Hotkey> = Vec::new();
    {
        let s = shared.clone();
        keys.push(Hotkey {
            action: "toggle".into(),
            label: t!("打开 copym 剪贴板", "Open copym clipboard").into(),
            spec: cfg.hotkey.clone(),
            run: Box::new(move || {
                if let Err(e) = s.toggle_gui(None) {
                    eprintln!("copym: cannot open popup: {e}");
                }
            }),
        });
    }
    if !cfg.paste_next_hotkey.trim().is_empty() {
        let s = shared.clone();
        keys.push(Hotkey {
            action: "paste-next".into(),
            label: t!("粘贴队列中的下一条", "Paste the next queued item").into(),
            spec: cfg.paste_next_hotkey.trim().to_string(),
            run: Box::new(move || {
                let s = s.clone();
                // waits for the keys to be released: not on the hotkey thread
                std::thread::spawn(move || {
                    if let Err(e) = s.paste_next() {
                        eprintln!("copym: paste next: {e}");
                    }
                });
            }),
        });
    }
    let (groups, _) = crate::groups::load();
    for (_, g) in groups.boards().filter(|(_, g)| !g.hotkey.trim().is_empty()) {
        let (s, board) = (shared.clone(), g.board);
        keys.push(Hotkey {
            action: format!("pin-{board}"),
            label: tf!("把剪贴板放进「{}」", "Put the clipboard into “{}”", g.name),
            spec: g.hotkey.trim().to_string(),
            run: Box::new(move || {
                if let Err(e) = s.store.lock().unwrap().pin_latest(board) {
                    eprintln!("copym: pin: {e}");
                }
            }),
        });
    }
    let _hotkeys = if monitor.supports_hotkey && primary {
        register_hotkeys(keys)
    } else {
        // Wayland: use KDE's global shortcut service when available.
        #[cfg(target_os = "linux")]
        if primary {
            for k in keys {
                match crate::kde_hotkey::register(&k.action, &k.label, &k.spec, k.run) {
                    Ok(()) => eprintln!("copym: hotkey {} registered (KDE global shortcuts)", k.spec),
                    Err(e) if k.action == "toggle" => {
                        eprintln!("copym: no global hotkey ({e}); bind `copym show` to a shortcut in your desktop settings")
                    }
                    Err(e) => {
                        let cmd = if k.action == "paste-next" { "copym paste-next" } else { "copym pin-current" };
                        eprintln!("copym: hotkey {}: {e}; bind `{cmd}` to a shortcut in your desktop settings", k.spec)
                    }
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        drop(keys);
        None
    };

    (monitor.run)()
}

/// A global shortcut and what it does.
struct Hotkey {
    /// Stable name (KDE stores shortcuts per action).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    action: String,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    label: String,
    spec: String,
    run: Box<dyn Fn() + Send + Sync>,
}

fn register_hotkeys(keys: Vec<Hotkey>) -> Option<global_hotkey::GlobalHotKeyManager> {
    use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    let manager = match GlobalHotKeyManager::new() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("copym: hotkeys unavailable: {e}");
            return None;
        }
    };
    let mut actions: std::collections::HashMap<u32, Box<dyn Fn() + Send + Sync>> = std::collections::HashMap::new();
    for k in keys {
        let hotkey: HotKey = match k.spec.parse() {
            Ok(h) => h,
            Err(e) => {
                eprintln!("copym: invalid hotkey {:?}: {e}", k.spec);
                continue;
            }
        };
        if let Err(e) = manager.register(hotkey) {
            eprintln!("copym: cannot register hotkey {}: {e}", k.spec);
            continue;
        }
        eprintln!("copym: hotkey {} registered", k.spec);
        actions.insert(hotkey.id(), k.run);
    }
    GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
        if ev.state == HotKeyState::Pressed {
            if let Some(run) = actions.get(&ev.id) {
                run();
            }
        }
    }));
    Some(manager)
}

/// The window that was active before the popup opens, so the popup can hand
/// focus back to it (Windows: HWND, macOS: process id).
fn previous_window() -> Option<String> {
    #[cfg(windows)]
    {
        let h = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        return (!h.is_null()).then(|| (h as isize).to_string());
    }
    #[cfg(target_os = "macos")]
    {
        let ws = objc2_app_kit::NSWorkspace::sharedWorkspace();
        return ws.frontmostApplication().map(|a| a.processIdentifier().to_string());
    }
    #[allow(unreachable_code)]
    None
}

/// Start the daemon in the background if it is not running yet.
pub fn ensure_running() -> Result<(), String> {
    if ipc::Client::connect().is_ok() {
        return Ok(());
    }
    start_daemon(&[])?;
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(60));
        if ipc::Client::connect().is_ok() {
            return Ok(());
        }
    }
    Err(format!("daemon did not start, see {}", config::log_path().display()))
}

/// The `.app` bundle this program runs from, if any.
#[cfg(target_os = "macos")]
fn app_bundle() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(|p| p.to_path_buf())
}

/// Start `copym daemon` in the background.
///
/// On macOS it goes through Launch Services (`open`) when we run from the
/// app bundle: privacy permissions (Accessibility, for pasting) belong to the
/// app that started a process chain, so a daemon started from a terminal
/// would need Terminal to have the permission instead of copym.
fn start_daemon(env: &[(&str, &str)]) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if let Some(app) = app_bundle() {
        let mut cmd = Command::new("/usr/bin/open");
        // -n: a new instance even while one runs (the popup, `copym restart`)
        // -g: stay in the background
        cmd.arg("-n").arg("-g").arg("--stderr").arg(config::log_path());
        for (k, v) in std::env::vars().filter(|(k, _)| k.starts_with("COPYM_") && k != RESPAWN_ENV) {
            cmd.arg("--env").arg(format!("{k}={v}"));
        }
        for (k, v) in env {
            cmd.arg("--env").arg(format!("{k}={v}"));
        }
        cmd.arg(&app).arg("--args").arg("daemon").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let status = cmd.status().map_err(|e| e.to_string())?;
        if status.success() {
            return Ok(());
        }
        eprintln!("copym: open {} failed ({status}), starting directly", app.display());
    }
    spawn_detached_env("daemon", env)
}

/// Run `copym <arg>` in the background, detached from this process (it
/// outlives us: `restart` stops the daemon that the popup belongs to).
pub fn spawn_detached(arg: &str) -> Result<(), String> {
    spawn_detached_env(arg, &[])
}

fn spawn_detached_env(arg: &str, env: &[(&str, &str)]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(config::log_path())
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let mut cmd = Command::new(exe);
    cmd.arg(arg).stdin(Stdio::null()).stdout(Stdio::null()).stderr(log).env_remove(RESPAWN_ENV);
    for (k, v) in env {
        cmd.env(k, v);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn().map(drop).map_err(|e| e.to_string())
}

/// Bridges the sync engine to the local history. Received items only go into
/// history; the system clipboard is never touched.
struct SyncHost {
    shared: Arc<Shared>,
    history_items: usize,
}

impl copym_sync::Host for SyncHost {
    fn inventory(&self) -> Vec<(u64, i64)> {
        let s = &self.shared;
        s.store.lock().unwrap().sync_inventory(self.history_items, s.sync_images, s.sync_max_image as u64)
    }

    fn tombstones(&self) -> Vec<(u64, i64)> {
        self.shared.store.lock().unwrap().tombstones()
    }

    fn missing(&self, items: &[(u64, i64)]) -> Vec<u64> {
        self.shared.store.lock().unwrap().sync_missing(items)
    }

    fn fetch(&self, hash: u64) -> Option<copym_sync::SyncItem> {
        let (content, created) = self.shared.store.lock().unwrap().get_by_hash(hash).ok()??;
        self.shared.to_sync_item(&content, created)
    }

    fn receive(&self, item: copym_sync::SyncItem, from: &str) {
        let content = match item.kind {
            copym_sync::ItemKind::Text => match String::from_utf8(item.data) {
                Ok(t) => Content::Text(t),
                Err(_) => return,
            },
            copym_sync::ItemKind::Image => {
                if !self.shared.sync_images || crate::imgutil::png_size(&item.data) != Some((item.width, item.height)) {
                    return;
                }
                Content::Image { png: item.data, width: item.width, height: item.height }
            }
        };
        // Local rules still apply (ignore patterns, size limits, images off...).
        if self.shared.filters.read().unwrap().reject(&content, None).is_some() {
            return;
        }
        let is_image = matches!(content, Content::Image { .. });
        let stored = self.shared.store.lock().unwrap().insert_synced(content, Some(from.to_string()), item.created);
        match stored {
            Ok(Some(id)) => {
                if is_image {
                    self.shared.queue_ocr(id);
                }
                self.shared.qingjian_changed();
            }
            Ok(None) => {}
            Err(e) => eprintln!("copym: store error: {e}"),
        }
    }

    fn receive_delete(&self, deleted: &[(u64, i64)]) {
        if deleted.is_empty() {
            return;
        }
        if let Err(e) = self.shared.store.lock().unwrap().delete_synced(deleted) {
            eprintln!("copym: store error: {e}");
        }
    }

    fn notes(&self) -> Vec<(u64, String, i64)> {
        self.shared.store.lock().unwrap().sync_notes(self.history_items.max(1000))
    }

    fn note_of(&self, hash: u64) -> Option<(String, i64)> {
        self.shared.store.lock().unwrap().sync_note_of(hash)
    }

    fn receive_notes(&self, notes: &[(u64, String, i64)]) {
        if let Err(e) = self.shared.store.lock().unwrap().apply_notes(notes) {
            eprintln!("copym: store error: {e}");
        }
    }
}

/// Items from the Qingjian input method go into history like synced ones:
/// local rules apply, images get OCR, copym's own devices get them too.
struct QingjianSink(std::sync::Weak<Shared>);

impl copym_qingjian::Sink for QingjianSink {
    fn receive(&self, content: Content, at: i64) -> Result<Option<i64>, String> {
        let Some(shared) = self.0.upgrade() else { return Ok(None) };
        if shared.filters.read().unwrap().reject(&content, None).is_some() {
            return Ok(None);
        }
        let source = Some(t!("青简", "Qingjian").to_string());
        let got = copym_qingjian::store_received(&mut shared.store.lock().unwrap(), &content, at, source)?;
        if let Some((id, created)) = got.stored {
            if matches!(content, Content::Image { .. }) {
                shared.queue_ocr(id);
            }
            if let (Some(sync), Some(item)) = (shared.sync.get(), shared.to_sync_item(&content, created)) {
                sync.broadcast_item(item);
            }
        }
        Ok(got.created)
    }

    /// The same items copym's own sync offers (images within its limits).
    fn inventory(&self, limit: usize) -> Vec<(u64, i64)> {
        let Some(s) = self.0.upgrade() else { return Vec::new() };
        let items = s.store.lock().unwrap().sync_inventory(limit, s.sync_images, s.sync_max_image as u64);
        items
    }

    fn content(&self, hash: u64) -> Option<Content> {
        let s = self.0.upgrade()?;
        let found = s.store.lock().unwrap().get_by_hash(hash).ok().flatten();
        found.map(|(c, _)| c)
    }
}
