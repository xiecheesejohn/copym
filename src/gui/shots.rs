//! Offscreen renders of the popup for checking layouts, themes and languages
//! without opening a window:
//!
//!     COPYM_SHOTS=/tmp/shots cargo test shots -- --ignored --test-threads=1
//!
//! writes one PNG per state (needs a GPU or a software Vulkan driver).

use super::*;
use copym_core::i18n::{set_lang, Lang};
use egui_kittest::Harness;

pub(super) fn item(id: u64, kind: Kind, preview: &str, mins_ago: i64, pinned: bool) -> ItemMeta {
    ItemMeta {
        id,
        kind,
        preview: preview.into(),
        chars: preview.chars().count() as u32,
        lines: preview.lines().count().max(1) as u32,
        bytes: preview.len() as u64,
        width: if kind == Kind::Image { 640 } else { 0 },
        height: if kind == Kind::Image { 174 } else { 0 },
        created: now_secs() - mins_ago * 60,
        pinned,
        source: Some("Safari".into()),
        hash: id,
        ocr: None,
        board: pinned as u32,
        note: None,
    }
}

fn app(theme: &str, lang: Lang) -> App {
    set_lang(lang);
    let cfg = Config { theme: theme.into(), language: if lang == Lang::En { "en" } else { "zh" }.into(), ..Config::default() };
    let mut app = App::new(cfg, Arc::default(), Arc::default());
    app.error = None;
    app.dirty = false;
    app.items = vec![
        item(1, Kind::Text, "您的验证码是 482913，5 分钟内有效。", 1, false),
        item(2, Kind::Text, "https://github.com/xiecheesejohn/copym/releases/latest", 5, true),
        item(3, Kind::Text, "fn main() {\n    println!(\"hello\");\n}", 30, false),
        item(4, Kind::Text, "Mixed English 与中文 gjpqy 混排 descenders and a long line that gets cut", 90, false),
        item(5, Kind::Text, "~/Documents/copym/README.md", 60 * 26, false),
    ];
    app.items[2].note = Some(t!("部署脚本模板", "deploy script template").into());
    app.layout_list();
    app.selected = 0;
    app.detail = Some((1, Detail::Text { original: None, kind: TextKind::Plain, body: "您的验证码是 482913，5 分钟内有效。".into() }));
    app
}

fn shoot(name: &str, app: App, size: Vec2, prepare: impl FnOnce(&mut App)) {
    shoot_click(name, app, size, prepare, None)
}

fn harness(app: App, size: Vec2) -> Harness<'static, App> {
    let mut fonts_ready = false;
    let mut harness = Harness::builder().with_size(size).with_pixels_per_point(2.0).with_accessibility_check(false).build_ui_state(
        move |ui, app: &mut App| {
            // fonts apply from the next frame: draw nothing until then
            if !fonts_ready {
                setup_ctx(ui.ctx(), &app.cfg);
                fonts_ready = true;
                return;
            }
            app.draw(ui)
        },
        app,
    );
    harness.run_steps(6);
    harness
}

fn click_at(h: &mut Harness<'_, App>, pos: Pos2) {
    h.hover_at(pos);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    h.run_steps(4);
}

/// Like [`shoot`], clicking at `click` (points) once the UI is up.
fn shoot_click(name: &str, mut app: App, size: Vec2, prepare: impl FnOnce(&mut App), click: Option<Pos2>) {
    let Some(dir) = std::env::var_os("COPYM_SHOTS") else { return };
    prepare(&mut app);
    let mut harness = harness(app, size);
    if let Some(pos) = click {
        click_at(&mut harness, pos);
    }
    let image = harness.render().expect("render");
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    image.save(&path).expect("save");
    eprintln!("wrote {}", path.display());
}

const WINDOW: Vec2 = Vec2::new(760.0, 480.0);

/// Menu labels are painted manually. Check their actual screen and scroll
/// clipping, since a row can exist in panel_rows() and still be invisible.
fn visible_label(h: &Harness<'_, App>, label: &str) -> Rect {
    h.output().shapes.iter().find_map(|s| {
        let egui::Shape::Text(t) = &s.shape else { return None };
        let bounds = t.visual_bounding_rect();
        (t.galley.text() == label && s.clip_rect.contains_rect(bounds) && h.ctx.content_rect().contains_rect(bounds)).then_some(bounds)
    }).unwrap_or_else(|| panic!("label not visible: {label}"))
}

#[test]
fn menu_settings_visible_and_keyboard_reveals_scrolled_rows() {
    for size in [WINDOW, Vec2::new(560.0, 340.0)] {
        let mut h = harness(app("dark", Lang::Zh), size);
        let menu = visible_label(&h, t!("菜单", "menu"));
        click_at(&mut h, menu.center());
        let settings = visible_label(&h, t!("设置…", "settings…"));
        assert!(settings.bottom() < size.y - FOOTER_H);
        assert!(matches!(h.state().panel_acts().first(), Some(Act::Paste)));
        h.event(egui::Event::Text("Gk".into()));
        h.run_steps(3);
        visible_label(&h, t!("退出 copym", "quit copym"));
        assert_eq!(visible_label(&h, t!("设置…", "settings…")), settings);
        h.event(egui::Event::Text("jj".into()));
        h.run_steps(3);
        visible_label(&h, t!("粘贴到当前窗口", "paste to the active window"));
        click_at(&mut h, settings.center());
        assert!(h.state().settings.is_some());
        h.event(egui::Event::Text("q".into()));
        h.run_steps(3);
        h.event(egui::Event::Text("v ".into()));
        h.run_steps(4);
        assert!(!h.state().marks.is_empty());
        visible_label(&h, t!("设置…", "settings…"));
        h.event(egui::Event::Text(",".into()));
        h.run_steps(3);
        assert!(h.state().settings.is_some());
    }
}

#[test]
fn menu_shortcut_from_an_input_gives_the_settings_prompt_focus() {
    for command in [false, true] {
        let mut a = app("dark", Lang::Zh);
        a.search_mode = !command;
        a.cmdline = command.then(String::new);
        let mut h = harness(a, WINDOW);
        let shortcut = if cfg!(target_os = "macos") { Modifiers::MAC_CMD } else { Modifiers::ALT };
        h.key_press_modifiers(shortcut, Key::K);
        h.run_steps(4);
        visible_label(&h, t!("设置…", "settings…"));
        h.event(egui::Event::Text(",".into()));
        h.run_steps(4);
        h.event(egui::Event::Text(":".into()));
        h.run_steps(2);
        h.event(egui::Event::Text("w".into()));
        h.run_steps(2);
        let prompt = h.ctx.read_response(egui::Id::unique("settings-command")).expect("the dialog receives :w");
        assert!(prompt.has_focus());
        assert_eq!(h.state().query, "");
        assert_eq!(h.state().cmdline.as_deref().unwrap_or(""), "");
    }
}

#[test]
fn text_cursor_covers_a_cell_in_both_themes() {
    for (theme, dark) in [("dark", true), ("light", false)] {
        let mut a = app(theme, Lang::Zh);
        a.search_mode = true;
        let mut h = harness(a, WINDOW);
        let style = h.ctx.style_of(h.ctx.theme());
        assert_eq!(style.visuals.text_cursor.stroke, Stroke::NONE);
        assert!(!style.visuals.text_cursor.blink);
        let block = |h: &Harness<'_, App>| {
            let caret = h.output().platform_output.ime.unwrap().cursor_rect;
            h.output().shapes.iter().find_map(|s| {
                let egui::Shape::Rect(r) = &s.shape else { return None };
                (r.fill == Palette::new(dark).accent.gamma_multiply(0.45)
                    && (r.rect.left() - caret.center().x).abs() < 1.0 && s.clip_rect.contains_rect(r.rect)).then_some(r.rect)
            }).expect("focused field paints a visible, translucent block")
        };
        let empty = block(&h);
        assert!(empty.width() >= 6.0 && empty.height() > empty.width());
        h.event(egui::Event::Text("a中".into()));
        h.run_steps(3);
        let end = block(&h);
        h.key_press(Key::ArrowLeft);
        h.run_steps(2);
        let wide = block(&h);
        assert!(wide.width() > empty.width() * 1.5);
        assert!((wide.right() - end.left()).abs() < 1.0);
    }
}

#[test]
#[ignore = "renders PNGs; run with COPYM_SHOTS=dir"]
fn shots() {
    for (theme, t) in [("dark", "dark"), ("light", "light")] {
        for (lang, l) in [(Lang::Zh, "zh"), (Lang::En, "en")] {
            shoot(&format!("main-{t}-{l}"), app(theme, lang), WINDOW, |_| {});
            shoot(&format!("actions-{t}-{l}"), app(theme, lang), WINDOW, |a| a.actions = Some(0));
            shoot(&format!("insert-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                a.search_mode = true;
                a.query = "验证码".into();
                a.selected = 2;
            });
            shoot(&format!("command-{t}-{l}"), app(theme, lang), WINDOW, |a| a.cmdline = Some("set bg=light".into()));
            shoot(&format!("help-{t}-{l}"), app(theme, lang), WINDOW, |a| a.help = true);
            shoot(&format!("help-commands-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                a.help = true;
                a.help_scroll = 1000.0;
            });
            let power = Pos2::new(WINDOW.x - 10.0 - 13.0, WINDOW.y - FOOTER_H / 2.0);
            shoot_click(&format!("power-{t}-{l}"), app(theme, lang), WINDOW, |_| {}, Some(power));
            // the group list (top right), with the default marker and counts
            let groups = Pos2::new(WINDOW.x - 12.0 - 40.0, SEARCH_H / 2.0);
            shoot_click(&format!("groups-{t}-{l}"), app(theme, lang), WINDOW, |a| a.counts = vec![Some(5), Some(4), Some(1), Some(1), Some(1)], Some(groups));
            // several pin groups: sections per group, 'key markers, which-key after m
            let boards = |a: &mut App| {
                use crate::groups::GroupDef;
                a.groups.list.push(GroupDef { name: t!("常用回复", "Replies").into(), pinned: true, board: 2, key: "r".into(), ..Default::default() });
                a.groups.list.push(GroupDef { name: t!("服务器", "Servers").into(), pinned: true, board: 3, key: "s".into(), ..Default::default() });
                a.items[0].pinned = true;
                a.items[0].board = 2;
                a.items[2].pinned = true;
                a.items[2].board = 3;
                // the "pinned" group lists them by pin group
                a.items.retain(|m| m.pinned);
                a.items.sort_by_key(|m| m.board);
                a.group = a.groups.list.iter().position(|g| g.pinned).unwrap_or(0);
                a.layout_list();
                a.pending = "m".into();
            };
            shoot(&format!("boards-{t}-{l}"), app(theme, lang), WINDOW, boards);
            shoot(&format!("boards-menu-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                boards(a);
                a.pending.clear();
                a.selected = 0;
                a.actions = Some(0);
            });
            // marked items (v / V) and what can be done with them
            shoot(&format!("visual-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                a.selected = 1;
                a.toggle_mark();
                a.selected = 3;
                a.toggle_visual();
                a.selected = 4;
                a.update_visual();
            });
            shoot(&format!("visual-menu-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                a.selected = 1;
                a.toggle_mark();
                a.selected = 2;
                a.toggle_mark();
                a.actions = Some(0);
            });
            shoot(&format!("merge-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                a.merge = Some(super::multi::Merge::new(vec!["alice@example.com".into(), "bob@example.com".into(), "carol@example.com".into()]));
            });
            shoot(&format!("fill-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                let text = t!("{{input:称呼}}您好，\n\n您的订单 {{input:订单号=#1024}} 已于 {{date}} 发货。\n\n—— {{input:署名=客服小王}}", "Hi {{input:name}},\n\nyour order {{input:order=#1024}} shipped on {{date}}.\n\n— {{input:signature=Support}}");
                a.fill = Some(super::snippet::Fill::new(text.into(), true));
            });
            // an item with a note, and the note dialog
            shoot(&format!("note-{t}-{l}"), app(theme, lang), WINDOW, |a| a.selected = 2);
            shoot(&format!("note-edit-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                a.selected = 2;
                a.edit_note();
            });
            // editing the text of an item
            shoot(&format!("edit-text-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                a.selected = 0;
                let mut ed = super::edit::TextEditor::new(a.items[0].id, "ssh deploy@10.0.0.7 -p 2222\ncd /srv/app && git pull\nsudo systemctl restart app\n".into());
                ed.text.push_str("journalctl -u app -f\n");
                a.edit = Some(ed);
            });
            // the detail pane with the keyboard, finding inside a long text
            shoot(&format!("detail-find-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                let body: String = (1..=80).map(|n| format!("{n:>3}  line of a long log, request id {n:04} copym ok\n")).collect();
                a.detail = Some((1, Detail::Text { original: None, kind: TextKind::Plain, body }));
                a.dview.id = 1;
                a.dview.focused = true;
                a.dview.find = "0042".into();
            });
            shoot(&format!("detail-lines-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                let body: String = (1..=80).map(|n| format!("{n:>3}  line of a long log, request id {n:04} copym ok\n")).collect();
                a.detail = Some((1, Detail::Text { original: None, kind: TextKind::Code, body }));
                a.dview.id = 1;
                a.dview.focused = true;
                a.dview.pos.line = 3;
            });
            for section in 0..6 {
                shoot(&format!("settings{section}-{t}-{l}"), app(theme, lang), WINDOW, |a| {
                    let mut st = Settings::new(&a.cfg, false);
                    st.section = section;
                    a.settings = Some(st);
                });
            }
        }
    }
    set_lang(Lang::Zh);
}

#[test]
#[ignore = "renders PNGs; run with COPYM_SHOTS=dir"]
fn zoom_shots() {
    let Some(dir) = std::env::var_os("COPYM_SHOTS") else { return };
    for (name, scale) in [("zoom-fit", None), ("zoom-4x", Some(4.0))] {
        let mut fonts_ready = false;
        let mut harness = Harness::builder().with_size(WINDOW).with_pixels_per_point(2.0).with_accessibility_check(false).build_ui_state(
            move |ui, app: &mut App| {
                if !fonts_ready {
                    setup_ctx(ui.ctx(), &app.cfg);
                    app.zoom_test(ui.ctx(), 320, 200, scale);
                    fonts_ready = true;
                    return;
                }
                app.draw(ui)
            },
            app("dark", Lang::Zh),
        );
        for _ in 0..6 {
            harness.step();
        }
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        harness.render().expect("render").save(&path).expect("save");
        eprintln!("wrote {}", path.display());
    }
}

#[test]
#[ignore]
fn qingjian_shots() {
    use copym_qingjian::{NearbyInfo, PeerInfo, Status};
    for (name, lang, paired) in [("qingjian-zh", Lang::Zh, true), ("qingjian-en", Lang::En, false)] {
        shoot(name, app("dark", lang), Vec2::new(760.0, 900.0), |app| {
            app.sync_open = true;
            app.sync_polled = Some(Instant::now() + Duration::from_secs(3600));
            app.sync = Some(SyncInfo {
                enabled: true,
                paired: false,
                device_name: "fedora-laptop".into(),
                device_id: "x".into(),
                port: 47800,
                peers: Vec::new(),
                pairing_code: None,
            });
            let peers = if paired {
                vec![PeerInfo { id: "a".into(), name: "青简 · Pixel 8".into(), address: Some("192.168.50.20:53319".into()), status: "connected".into(), last_seen: Some(now_secs() - 120) }]
            } else {
                Vec::new()
            };
            app.qingjian.status = Some(Status {
                port: 53329,
                lan: true,
                id: "me".into(),
                pairing: if paired { "idle" } else { "showing" }.into(),
                received: if paired { 42 } else { 0 },
                lan_address: Some("192.168.50.12:53329".into()),
                peers,
                nearby: vec![NearbyInfo { id: "b".into(), name: "青简 · MacBook".into(), model: "MacBook".into(), address: "192.168.50.31:53319".into() }],
                ..Default::default()
            });
            if !paired {
                app.qingjian.code = Some(("713600".into(), Some("192.168.50.12:53329".into())));
            }
        });
    }
}
