// No console window on Windows (CLI commands re-attach to the parent console).
#![cfg_attr(windows, windows_subsystem = "windows")]

#[macro_use]
extern crate copym_core;

use copym_core::{imgutil, model, store};

mod agent;
mod autostart;
mod clip;
mod config;
mod daemon;
mod filter;
mod groups;
mod gui;
mod icons;
mod ipc;
#[cfg(target_os = "linux")]
mod kde_hotkey;
mod mcp;
mod ocr;
mod paste;
#[cfg(target_os = "linux")]
mod system_theme;
#[cfg(target_os = "linux")]
mod ppocr;
mod query;
mod update;

use model::{Filter, Kind, QueryFilter, Request, Response};

const HELP: &str = "copym - fast, modern clipboard manager

USAGE:
    copym [COMMAND]

COMMANDS:
    show            Toggle the clipboard popup (default; starts the daemon if needed)
    daemon          Run the background daemon in the foreground
    list [N] [--json]      Print the latest N items (default 20)
    get ID [--json | --raw | --ocr | --save-image PATH]
    mcp             Serve MCP tools over stdio (requires the daemon)
    select ID       Put item ID back on the clipboard
    copy [TEXT]     Copy TEXT (or standard input) to the clipboard and the history
    delete ID       Delete item ID (also on synced devices)
    pin ID [GROUP]  Pin / unpin item ID (GROUP: pin group key, name or number)
    pin-current [GROUP]  Put the current clipboard into a pin group (bind it to a shortcut)
    search [-r] Q [--json] Search text and text inside images (-r: regular expression)
    list/search filters: --type all|text|image --since 1h|7d|ISO --until ISO
                         --source APP --group NAME --pinned --limit N --before-id ID
    JSON, filters, get and MCP require agent_access in Settings > Privacy.
    queue ID...     Paste these items one by one: the first is on the clipboard now
    paste-next      Paste the next queued item (bind it to a shortcut on Wayland)
    queue           Show the paste queue;  queue clear: empty it
    pause | resume  Stop / restart recording
    clear           Remove all non-pinned items
    status          Show daemon status
    quit            Stop copym (daemon and popup)
    sync            Show LAN sync status and connected devices
    sync pair       Show a one-time code to add another device (valid 3 min)
    sync join CODE[@IP:PORT]  Join the devices of CODE (address optional)
    sync leave      Stop syncing and forget the group key
    qingjian        Show the link with the Qingjian keyboard (qingjian_sync = true)
    qingjian code   Show a code to enter in Qingjian (copym is listed under nearby devices)
    qingjian pair CODE@IP:PORT  Pair with the Qingjian device showing CODE
    qingjian unpair ID  Forget a paired Qingjian device
    groups          Open the group manager (groups.toml)
    ocr FILE.png    Recognize the text in an image (shows the engine used)
    ocr models      Download high-accuracy Tesseract models (Linux; Tesseract engine)
    ocr redo        Recognize all stored images again
    autostart on|off  Start the daemon at login
    update          Check for a newer release
    restart         Restart the daemon (after changing settings)
    config          Print the config file path
    help            Show this help
";

/// Process start, for `COPYM_TRACE` timings.
pub static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn main() {
    START.get_or_init(std::time::Instant::now);
    // Older macOS versions pass "-psn_…" when an .app is opened from Finder.
    let args: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("-psn_")).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("show");
    // MCP can negotiate and enumerate tools without touching configuration,
    // starting the GUI or attaching a console over its inherited stdio pipes.
    if cmd != "mcp" {
        init_language(&config::Config::load().language);
    }

    #[cfg(windows)]
    if !matches!(cmd, "daemon" | "gui" | "groups" | "show" | "mcp") {
        unsafe {
            windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
        }
    }

    let result = match cmd {
        "daemon" => daemon::run(),
        "gui" => gui::run(args.get(1).map(String::as_str).unwrap_or("")),
        "popup-host" => gui::host(),
        "groups" => gui::run("groups"),
        "ocr" => ocr_cmd(&args[1..]),
        "show" | "toggle" => show(),
        "list" | "search" => list(&args[1..], cmd == "search"),
        "get" => get(&args[1..]),
        "mcp" => mcp::run(),
        "delete" | "rm" => match args.get(1).and_then(|n| n.parse().ok()) {
            Some(id) => simple(Request::Delete { id }),
            None => Err("usage: copym delete ID".into()),
        },
        "pin" | "unpin" => match (args.get(1).and_then(|n| n.parse().ok()), args.get(2)) {
            (Some(id), None) => simple(Request::TogglePin { id }),
            (Some(id), Some(g)) => find_board(Some(g)).and_then(|board| simple(Request::SetPin { id, board })),
            (None, _) => Err("usage: copym pin ID [GROUP]".into()),
        },
        "pin-current" => find_board(args.get(1)).and_then(|board| simple(Request::PinLatest { board })),
        "select" => match args.get(1).and_then(|n| n.parse().ok()) {
            Some(id) => simple(Request::Activate { id }),
            None => Err("usage: copym select ID".into()),
        },
        "copy" => {
            let text = if args.len() > 1 {
                args[1..].join(" ")
            } else {
                let mut s = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| e.to_string()).map(|_| s).unwrap_or_default()
            };
            if text.is_empty() {
                Err("usage: copym copy TEXT  (or: echo TEXT | copym copy)".into())
            } else {
                simple(Request::CopyText { text, record: true })
            }
        }
        "paste-next" => simple(Request::PasteNext),
        "queue" => match args.get(1).map(String::as_str) {
            None => simple(Request::QueueInfo),
            Some("clear") => simple(Request::QueueClear),
            Some(_) => match args[1..].iter().map(|a| a.parse::<u64>()).collect::<Result<Vec<_>, _>>() {
                Ok(ids) => simple(Request::QueueStart { ids }),
                Err(_) => Err("usage: copym queue [ID... | clear]".into()),
            },
        },
        "pause" => simple(Request::SetPaused(Some(true))),
        "resume" => simple(Request::SetPaused(Some(false))),
        "clear" => simple(Request::Clear),
        "status" => simple(Request::Status),
        "quit" | "stop" => simple(Request::Quit),
        "sync" => sync_cmd(&args[1..]),
        "qingjian" => qingjian_cmd(&args[1..]),
        "autostart" => match args.get(1).map(String::as_str) {
            Some("on") => autostart::set(true).map(|p| println!("autostart enabled: {p}")),
            Some("off") => autostart::set(false).map(|p| println!("autostart disabled: {p}")),
            _ => Err("usage: copym autostart on|off".into()),
        },
        "restart" => restart(),
        "update" => match update::check() {
            Ok(Some(u)) => {
                println!("copym {} is available (this is {}): {}", u.version, env!("CARGO_PKG_VERSION"), u.url);
                Ok(())
            }
            Ok(None) => {
                println!("copym {} is up to date", env!("CARGO_PKG_VERSION"));
                Ok(())
            }
            Err(e) => Err(e),
        },
        "config" => {
            config::Config::load(); // writes the default file if missing
            println!("{}", config::config_path().display());
            Ok(())
        }
        "help" | "-h" | "--help" => {
            print!("{HELP}");
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("copym {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(format!("unknown command {other:?}\n\n{HELP}")),
    };
    if let Err(e) = result {
        eprintln!("copym: {e}");
        std::process::exit(1);
    }
}

fn ocr_cmd(args: &[String]) -> Result<(), String> {
    let cfg = config::Config::load();
    match args.first().map(String::as_str) {
        Some("models") => {
            let langs = args.get(1).cloned().unwrap_or_else(|| cfg.ocr_languages.clone());
            println!("{}", tf!("下载 Tesseract 高精度模型（tessdata_best）：{langs}", "downloading the accurate Tesseract models (tessdata_best): {langs}"));
            let dir = ocr::download_models(&langs)?;
            println!(
                "{}",
                tf!(
                    "完成：{}\n重启守护进程后生效（copym restart），然后运行 copym ocr redo 重新识别已有图片。",
                    "done: {}\nrestart copym (copym restart), then run copym ocr redo to recognize stored images again.",
                    dir.display()
                )
            );
            Ok(())
        }
        Some("redo") => match client()?.request(&Request::RedoOcr).map_err(|e| e.to_string())? {
            Response::Counts(c) => {
                println!("{}", tf!("正在后台重新识别 {} 张图片", "recognizing {} images again in the background", c.first().copied().flatten().unwrap_or(0)));
                Ok(())
            }
            Response::Err(e) => Err(e),
            _ => Err("unexpected response".into()),
        },
        Some(path) => {
            let o = ocr::Ocr::detect(&cfg).ok_or(t!("没有可用的 OCR 引擎（ocr_enabled / ocr_engine 配置）", "no OCR engine available (see ocr_enabled / ocr_engine)"))?;
            let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let t = std::time::Instant::now();
            let text = o.recognize(&bytes)?;
            eprintln!("[{} · {:.1}s]", o.name(), t.elapsed().as_secs_f32());
            println!("{text}");
            Ok(())
        }
        None => Err(t!("用法：copym ocr FILE.png | copym ocr models [chi_sim+eng] | copym ocr redo", "usage: copym ocr FILE.png | copym ocr models [chi_sim+eng] | copym ocr redo").into()),
    }
}

fn client() -> Result<ipc::Client, String> {
    ipc::Client::connect().map_err(|e| format!("daemon not running ({e}); start it with `copym daemon`"))
}

/// Stop the running daemon (and popup), wait until it is gone, start a new one.
fn restart() -> Result<(), String> {
    if let Ok(mut c) = ipc::Client::connect() {
        let _ = c.request(&Request::Quit);
        let gone = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            ipc::Client::connect().is_err()
        });
        if !gone {
            return Err(t!("旧的 copym 没有退出", "the running copym did not quit").into());
        }
    }
    daemon::ensure_running()
}

/// UI language for this process: the `language` setting, or the system's.
pub fn init_language(setting: &str) {
    use copym_core::i18n::{set_lang, Lang};
    set_lang(Lang::resolve(setting, sys_locale::get_locale().as_deref()));
}

fn show() -> Result<(), String> {
    daemon::ensure_running()?;
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
    match client()?.request(&Request::ToggleGui { activation_token: token }).map_err(|e| e.to_string())? {
        Response::Err(e) => Err(e),
        _ => Ok(()),
    }
}

fn simple(req: Request) -> Result<(), String> {
    match client()?.request(&req).map_err(|e| e.to_string())? {
        Response::Err(e) => Err(e),
        Response::Status { paused, count, backend, ocr } => {
            println!(
                "recording: {}\nitems:     {count}\nbackend:   {backend}\nocr:       {}",
                if paused { "paused" } else { "on" },
                ocr.as_deref().unwrap_or("unavailable")
            );
            Ok(())
        }
        Response::Queue { left, total, hotkey } => {
            if total == 0 {
                println!("the paste queue is empty");
            } else {
                let key = if hotkey.is_empty() { "copym paste-next".to_string() } else { format!("{hotkey} or copym paste-next") };
                println!("paste queue: {}/{total} done, {left} left ({key} pastes the next)", total - left);
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Pin group number from a key / name / number (`None` = the first pin group).
fn find_board(arg: Option<&String>) -> Result<u32, String> {
    let (g, _) = groups::load();
    match arg {
        None => Ok(g.first_board()),
        Some(a) => g.find_board(a).map(|d| d.board).ok_or_else(|| {
            let known: Vec<String> = g.boards().map(|(_, d)| format!("{} ({})", d.name, if d.key.is_empty() { d.board.to_string() } else { d.key.clone() })).collect();
            tf!("没有这个固定分组：{a}（现有：{}）", "no such pin group: {a} (there are: {})", known.join(", "))
        }),
    }
}

fn list(args: &[String], search: bool) -> Result<(), String> {
    let mut f = QueryFilter { limit: if search { 50 } else { 20 }, ..Default::default() };
    let now = model::now_secs();
    let mut json = false;
    let mut enhanced = false;
    let mut words = Vec::new();
    let mut args = args.iter().map(String::as_str);
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("missing value for {flag}"));
        match flag {
            "-r" | "--regex" if search => {
                f.regex = true;
                continue;
            }
            "--" => {
                words.extend(args);
                break;
            }
            "--json" => json = true,
            "--pinned" => f.pinned_only = true,
            "--type" => f.kind = query::kind(value()?)?,
            "--since" => f.since = Some(query::time(value()?, now)?),
            "--until" => f.until = Some(query::time(value()?, now)?),
            "--source" => f.source = Some(value()?.into()),
            "--group" => f.group = Some(value()?.into()),
            "--limit" => f.limit = value()?.parse().map_err(|_| "invalid --limit")?,
            "--before-id" => f.before_id = Some(value()?.parse().map_err(|_| "invalid --before-id")?),
            other if other.starts_with("--") => return Err(format!("unknown flag {other}")),
            arg => {
                words.push(arg);
                continue;
            }
        }
        enhanced = true;
    }
    if search {
        f.query = words.join(" ");
    } else if let [n] = words.as_slice() {
        f.limit = n.parse().map_err(|_| "invalid list size")?;
    } else if !words.is_empty() {
        return Err("usage: copym list [N] [--json] [filters]".into());
    }
    if !enhanced {
        return print_items(Request::List { query: f.query, filter: Filter::All, regex: f.regex, limit: f.limit });
    }
    let out = query::send(Request::QueryItems { filter: f, include_full_text: false })?;
    if json {
        println!("{}", out.data);
    } else {
        for it in out.data["items"].as_array().ok_or("invalid list")? {
            let image = it["kind"] == "image";
            let size = image.then(|| (it["width"].as_u64().unwrap_or(0), it["height"].as_u64().unwrap_or(0)));
            print_row(it["id"].as_u64().ok_or("invalid id")?, it["pinned"] == true, size,
                it[if image { "ocr" } else { "preview" }].as_str().unwrap_or(""));
        }
    }
    Ok(())
}

fn get(args: &[String]) -> Result<(), String> {
    const USAGE: &str = "usage: copym get ID [--json | --raw | --ocr | --save-image PATH]";
    let (id, flags) = args.split_first().ok_or(USAGE)?;
    let id = id.parse().map_err(|_| USAGE)?;
    let mode = match flags {
        [] => "",
        [s] if matches!(s.as_str(), "--raw" | "--ocr" | "--json") => s.as_str(),
        [s, _] if s == "--save-image" => s.as_str(),
        _ => return Err(USAGE.into()),
    };
    let req = if mode == "--ocr" {
        Request::GetOcr { id, access: model::OcrAccess::Agent }
    } else {
        Request::AgentGet { id, offset_chars: 0, max_chars: u64::MAX, include_image: mode == "--save-image" }
    };
    let out = query::send(req)?;
    match mode {
        "--json" => println!("{}", out.data),
        "--raw" => print!("{}", out.data["text"].as_str().ok_or("not a text item")?),
        "--ocr" => print!("{}", out.data["ocr"].as_str().ok_or("no OCR available for this item")?),
        "--save-image" => {
            use std::io::Write;
            let png = out.png.ok_or_else(|| out.data["image_omitted"].as_str().unwrap_or("not an image item"))?;
            std::fs::File::create_new(&flags[1]).and_then(|mut file| file.write_all(&png)).map_err(|e| e.to_string())?;
        }
        _ => println!("{}", out.data["text"].as_str().or_else(|| out.data["ocr"].as_str()).unwrap_or("[image]")),
    }
    Ok(())
}

fn print_row(id: u64, pinned: bool, image: Option<(u64, u64)>, text: &str) {
    let pin = if pinned { "*" } else { " " };
    if let Some((w, h)) = image {
        let text = text.chars().take(80).collect::<String>().replace('\n', " ");
        println!("{pin}{id:>6}  [image {w}x{h}] {text}");
    } else {
        let line = text.chars().take(100).collect::<String>().replace(['\n', '\r', '\t'], " ");
        println!("{pin}{id:>6}  {line}");
    }
}

fn print_items(req: Request) -> Result<(), String> {
    let items = match client()?.request(&req).map_err(|e| e.to_string())? {
        Response::Items(items) => items,
        Response::Err(e) => return Err(e),
        _ => return Err("unexpected response".into()),
    };
    for it in items {
        match it.kind {
            Kind::Text => print_row(it.id, it.pinned, None, &it.preview),
            Kind::Image => print_row(it.id, it.pinned, Some((it.width.into(), it.height.into())), it.ocr.as_deref().unwrap_or("")),
        }
    }
    Ok(())
}

fn qingjian_cmd(args: &[String]) -> Result<(), String> {
    let req = match args.first().map(String::as_str) {
        None | Some("status") => Request::QingjianStatus,
        Some("code") => Request::QingjianBeginPairing,
        Some("pair") => Request::QingjianPair { code: args.get(1).ok_or("usage: copym qingjian pair CODE@IP:PORT")?.clone() },
        Some("unpair") => Request::QingjianUnpair { id: args.get(1).ok_or("usage: copym qingjian unpair ID")?.clone() },
        Some("sync") => Request::QingjianSync,
        Some(other) => return Err(format!("unknown qingjian command {other:?} (status | code | pair | unpair | sync)")),
    };
    let wait = matches!(req, Request::QingjianPair { .. } | Request::QingjianBeginPairing);
    let mut c = client()?;
    match c.request(&req).map_err(|e| e.to_string())? {
        Response::Err(e) => return Err(e),
        Response::Json(j) => {
            let s: copym_qingjian::Status = serde_json::from_str(&j).map_err(|e| e.to_string())?;
            println!("{}", tf!("青简：端口 {}，收到 {} 条，发出 {} 条", "Qingjian: port {}, {} received, {} sent", s.port, s.received, s.sent));
            if s.peers.is_empty() {
                println!("{}", t!("尚未配对 - 运行 `copym qingjian code`", "not paired - run `copym qingjian code`"));
            }
            for p in &s.peers {
                println!("  {} [{}] {} {}", p.name, p.status, p.address.as_deref().unwrap_or("-"), p.id);
            }
            for n in &s.nearby {
                println!("  {} {} ({})", t!("附近：", "nearby:"), n.name, n.address);
            }
            return Ok(());
        }
        Response::Pairing { code, addrs, .. } => {
            println!("{}", tf!("在青简 › 剪贴板 › 局域网同步 › 附近的设备里点 copym，输入：\n\n    {code}\n", "in Qingjian › Clipboard › LAN sync, tap copym under nearby devices and enter:\n\n    {code}\n"));
            if let Some(a) = addrs.first() {
                println!("{}", tf!("找不到时点「手动输入地址」，填 {a}", "if it is not listed, enter the address {a}"));
            }
        }
        _ => {}
    }
    if !wait {
        return Ok(());
    }
    // follow the pairing until it ends
    for _ in 0..240 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let Response::Json(j) = c.request(&Request::QingjianStatus).map_err(|e| e.to_string())? else { break };
        let s: copym_qingjian::Status = serde_json::from_str(&j).map_err(|e| e.to_string())?;
        match s.pairing.as_str() {
            "paired" => {
                println!("{}", tf!("已与 {} 配对", "paired with {}", s.paired_name.unwrap_or_default()));
                return Ok(());
            }
            "failed" => return Err(t!("配对失败：配对码不对或已过期", "pairing failed: wrong or expired code").into()),
            "idle" => return Err(t!("配对已取消", "pairing cancelled").into()),
            _ => {}
        }
    }
    Err(t!("配对超时", "pairing timed out").into())
}

fn sync_cmd(args: &[String]) -> Result<(), String> {
    let req = match args.first().map(String::as_str) {
        None | Some("status") => Request::SyncStatus,
        Some("pair") => Request::SyncPair,
        Some("join") => {
            let arg = args.get(1).ok_or("usage: copym sync join CODE[@IP:PORT]")?;
            let (code, addr) = match arg.split_once('@') {
                Some((c, a)) => (c.to_string(), Some(a.to_string())),
                None => (arg.clone(), None),
            };
            println!("{}", t!("正在查找并连接正在配对的设备…", "looking for the pairing device…"));
            Request::SyncJoin { code, addr }
        }
        Some("leave") => Request::SyncLeave,
        Some(other) => return Err(format!("unknown sync command {other:?} (status | pair | join | leave)")),
    };
    match client()?.request(&req).map_err(|e| e.to_string())? {
        Response::Err(e) => Err(e),
        Response::Sync(s) => {
            if !s.enabled {
                println!("{}", t!("同步：已关闭（config.toml 中 sync_enabled = false）", "sync: off (sync_enabled = false in config.toml)"));
                return Ok(());
            }
            println!("{}", tf!("本机：    {}  (端口 {}, id {})", "device:  {}  (port {}, id {})", s.device_name, s.port, &s.device_id[..8.min(s.device_id.len())]));
            let state = if s.paired { t!("已加入同步组", "in a sync group") } else { t!("未配对 - 运行 `copym sync pair` 添加设备", "not paired - run `copym sync pair` to add a device") };
            println!("{}", tf!("状态：    {state}", "state:   {state}"));
            if let Some(c) = s.pairing_code {
                println!("{}", tf!("配对中：  {c}", "pairing: {c}"));
            }
            if s.peers.is_empty() {
                println!("{}", t!("已连接：  无", "peers:   none"));
            } else {
                println!("{}", t!("已连接：", "peers:"));
                for (name, addr) in s.peers {
                    println!("  - {name}  ({addr})");
                }
            }
            Ok(())
        }
        Response::Pairing { code, addrs, expires_secs } => {
            println!("{}", tf!("在另一台设备上运行：\n\n    copym sync join {code}\n", "on the other device run:\n\n    copym sync join {code}\n"));
            if let Some(a) = addrs.first() {
                println!("{}", tf!("如果找不到设备（局域网屏蔽了 mDNS），改用：\n\n    copym sync join {code}@{a}\n", "if it is not found (mDNS blocked), use:\n\n    copym sync join {code}@{a}\n"));
            }
            println!("{}", tf!("配对码 {} 分钟内有效，只能尝试一次。", "the code is valid for {} minutes, one attempt.", expires_secs / 60));
            Ok(())
        }
        Response::Joined { name } => {
            println!("{}", tf!("已与 {name} 配对，开始同步。", "paired with {name}, syncing."));
            Ok(())
        }
        _ => {
            println!("{}", t!("已退出同步组。", "left the sync group."));
            Ok(())
        }
    }
}
