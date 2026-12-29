use super::super::shots::item;
use super::*;
use egui_kittest::Harness;

fn buffer(body: &str) -> DetailView {
    let mut d = DetailView { focused: true, ..Default::default() };
    d.prepare(body);
    d
}

fn type_keys(d: &mut DetailView, body: &str, keys: &str) -> Option<Cmd> {
    keys.chars().find_map(|key| d.command(body, Cmd::Char(key)))
}

fn selected<'a>(d: &DetailView, body: &'a str) -> &'a str {
    &body[d.range(body, Scope::Selection).expect("active selection")]
}

#[test]
fn finds_ignoring_ascii_case() {
    assert_eq!(find_all("Hello hello HELLO", "hello"), vec![0, 6, 12]);
    assert_eq!(find_all("验证码 482913 验证码", "验证码"), vec![0, 17]);
    assert!(find_all("abc", "").is_empty());
}

#[test]
fn chunk_starts_at_a_line() {
    let body = "aaa\nbbb\nccc";
    let d = buffer(body);
    assert_eq!(d.starts, [0, 4, 8]);
    assert_eq!(d.position(body, 9), Pos { line: 2, col: 1 });
    assert_eq!(d.position(body, 2), Pos { line: 0, col: 2 });

    // Reposition beyond the first chunk: align to a line when possible,
    // or to the next UTF-8 character in one exceptionally long line.
    let lines = "中文\n".repeat(CHUNK / 7 + 2);
    let mut d = buffer(&lines);
    d.place_window(&lines, lines.len() - 1);
    assert!(d.window > 0 && lines[..d.window].ends_with('\n'));
    assert!(lines.len() - d.window <= CHUNK);
    let long = "一二三四".repeat(CHUNK / 12 + 2);
    let mut d = buffer(&long);
    d.place_window(&long, long.len());
    assert_eq!(d.window, long.ceil_char_boundary(long.len() - CHUNK / 2));
}

#[test]
fn cursor_moves_with_counts_and_matches() {
    let body: String = (1..=100).map(|n| format!("line {n}\n")).collect();
    let mut d = buffer(&body);
    assert_eq!(d.total, 100);
    type_keys(&mut d, &body, "5j");
    assert_eq!(d.pos.line, 5);
    type_keys(&mut d, &body, "50k");
    assert_eq!(d.pos.line, 0);
    d.find = "line 42".into();
    d.prepare(&body);
    assert_eq!(d.pos.line, 41);
    assert_eq!(d.match_count(), 1);
    type_keys(&mut d, &body, "n");
    assert_eq!(d.pos.line, 41);
}

#[test]
fn line_selection_counts_pages_find_and_reversal() {
    let body: String = (1..=100).map(|n| format!("第 {n} 行\r\n")).collect();
    let mut d = buffer(&body);
    assert_eq!(d.total, 100);
    type_keys(&mut d, &body, "3GV5j");
    assert_eq!(d.line_span(), Some(2..8));
    type_keys(&mut d, &body, "6k");
    assert_eq!(selected(&d, &body), "第 2 行\r\n第 3 行");
    for (key, line) in [("d", 11), ("u", 1), ("f", 21), ("b", 1)] {
        type_keys(&mut d, &body, key);
        assert_eq!(d.pos.line, line);
    }
    type_keys(&mut d, &body, "G");
    assert_eq!(d.pos.line, 99);
    type_keys(&mut d, &body, "50gg");
    assert_eq!(d.pos.line, 49);
    type_keys(&mut d, &body, "gg");
    assert_eq!(d.pos.line, 0);
    d.find = "2 行".into();
    d.prepare(&body);
    assert_eq!(d.pos, Pos { line: 1, col: 2 });
    type_keys(&mut d, &body, "n");
    assert_eq!(d.line_span(), Some(2..12));
    type_keys(&mut d, &body, "N");
    assert_eq!(d.line_span(), Some(1..3));
    assert_eq!(type_keys(&mut d, &body, "y"), Some(Cmd::Copy(Scope::Selection, false)));
    d.command(&body, Cmd::Esc);
    assert!(d.focused && d.selection.is_none());
    d.command(&body, Cmd::Esc);
    assert!(!d.focused);
}

#[test]
fn unicode_words_columns_and_inclusive_visual_ranges() {
    let body = "  中文go42，!  ABC🙂\n短\nabcd甲";
    let mut d = buffer(body);
    type_keys(&mut d, body, "^v");
    assert_eq!(selected(&d, body), "中");
    for (keys, want) in [
        ("l", "中文"),
        ("h", "中"),
        ("ww", "中文g"),
        ("e", "中文go"),
        ("w", "中文go4"),
        ("e", "中文go42"),
        ("w", "中文go42，"),
        ("e", "中文go42，!"),
        ("w", "中文go42，!  A"),
        ("2b", "中文go4"),
        ("$", "中文go42，!  ABC🙂"),
        ("0", "  中"),
    ] {
        type_keys(&mut d, body, keys);
        assert_eq!(selected(&d, body), want, "{keys}");
    }
    type_keys(&mut d, body, "4lj");
    assert_eq!(selected(&d, body), "中文go42，!  ABC🙂\n短");
    type_keys(&mut d, body, "j");
    assert_eq!(d.pos, Pos { line: 2, col: 4 });
    assert!(selected(&d, body).ends_with("短\nabcd甲"));
    type_keys(&mut d, body, "0b");
    assert_eq!(d.pos, Pos { line: 1, col: 0 });
    d.command(body, Cmd::Left);
    assert!(d.focused);
    d.command(body, Cmd::Esc);
    d.command(body, Cmd::Left);
    assert!(!d.focused);
}

#[test]
fn mouse_boundaries_and_shift_click_use_the_same_selection() {
    let body = "中🙂英\nAB\n";
    let mut d = buffer(body);
    for (from, to) in [(3, 11), (11, 3)] {
        d.drag(body, from, to);
        assert_eq!(selected(&d, body), "🙂英\n");
    }
    d.drag(body, 0, body.len());
    assert_eq!(selected(&d, body), body);
    d.click(body, 3, false);
    d.click(body, 11, true);
    assert_eq!(selected(&d, body), "🙂英\nA");
    d.command(body, Cmd::Left);
    assert_eq!(selected(&d, body), "🙂英\nA"); // h stops at column zero
    type_keys(&mut d, body, "k");
    assert_eq!(selected(&d, body), "中🙂");
}

#[test]
fn copy_line_whole_buffer_and_long_utf8_chunks() {
    let body = format!("标题\n{}末尾\n", "词".repeat(CHUNK));
    let mut d = buffer(&body);
    assert_eq!(type_keys(&mut d, &body, "yy"), Some(Cmd::Copy(Scope::Line, false)));
    assert_eq!(&body[d.range(&body, Scope::Line).unwrap()], "标题");
    assert_eq!(type_keys(&mut d, &body, "Y"), Some(Cmd::Copy(Scope::All, false)));
    type_keys(&mut d, &body, "G$vhh");
    assert_eq!(selected(&d, &body), "词末尾");
    let byte = d.byte(&body, d.pos);
    d.place_window(&body, byte);
    assert!(body.is_char_boundary(d.window));
    assert!((d.window..d.window + CHUNK).contains(&byte));
    d.command(&body, Cmd::SelectAll);
    assert_eq!(selected(&d, &body), body);
    assert_eq!(d.command(&body, Cmd::Paste), Some(Cmd::Copy(Scope::Selection, true)));
    d.command(&body, Cmd::Esc);
    assert_eq!(type_keys(&mut d, &body, "p"), Some(Cmd::Copy(Scope::All, true)));
}

#[test]
fn blank_lines_and_empty_images_are_safe() {
    for body in ["", "\n", "\r\n", "\n中\n\n", "a\n\nb"] {
        let mut d = buffer(body);
        for c in "v$ewb0^jkhllGggVdubb".chars() {
            d.command(body, Cmd::Char(c));
            let _ = selected(&d, body);
        }
    }
}

type Copies = Arc<Mutex<Vec<String>>>;

fn full_ocr() -> String {
    format!("第一行\n{}\n末尾 42", "中文 abc 123。\n".repeat(500))
}

/// Exercise the real input and layout path with a local request stub. Never
/// access the user's clipboard or send a paste shortcut from a test.
fn harness() -> (Harness<'static, App>, Copies) {
    let mut app = App::initial(Config::default(), Arc::default(), Arc::default());
    app.search_mode = false;
    app.dirty = false;
    app.ocr_available = true;
    app.items = vec![
        item(1, Kind::Image, "", 1, false),
        item(2, Kind::Text, "普通文本", 2, false),
        item(3, Kind::Image, "", 3, false),
        item(4, Kind::Text, "下一条", 4, false),
        item(5, Kind::Image, "", 5, false),
    ];
    app.items[0].ocr = Some(full_ocr().chars().take(4000).collect());
    app.items[1].hash = Content::text_hash("普通文本abcdef\n第二行\n");
    app.items[2].ocr = Some(String::new());
    app.layout_list();
    let copies = Copies::default();
    let log = copies.clone();
    let png = include_bytes!("../../../tests/ocr-zh.png");
    let mut top = None;
    let mut pending = true;
    app.test_request = Some(Box::new(move |r| match r {
        Request::Thumb { .. } => Response::Thumb(None),
        Request::Get { id: 2 | 4 } => Response::Content(Some(Content::Text("普通文本abcdef\n第二行\n".into()))),
        Request::Get { .. } => Response::Content(Some(Content::Image { png: png.to_vec(), width: 640, height: 174 })),
        Request::GetOcr { id, access: OcrAccess::Popup } => Response::Ocr(match id {
            3 => Some(String::new()),
            5 if std::mem::take(&mut pending) => None,
            _ => Some(full_ocr()),
        }),
        Request::CopyText { text, record } => {
            assert!(*record);
            let mut copied = log.lock().unwrap();
            copied.push(text.clone());
            let mut m = item(100 + copied.len() as u64, Kind::Text, "copy", 0, false);
            m.hash = Content::Text(text.clone()).hash();
            top = Some(m);
            Response::Ok
        }
        Request::ListGroup { before: None, limit: 1, .. } => Response::Page { items: top.clone().into_iter().collect(), next: None },
        Request::ListGroup { before: Some(20), .. } => Response::Page { items: vec![item(6, Kind::Text, "跳过", 6, false)], next: Some(21) },
        Request::ListGroup { before: Some(21), .. } => Response::Page { items: vec![item(7, Kind::Image, "", 7, false)], next: None },
        Request::GroupCounts { .. } => Response::GroupCounts { counts: vec![], more: false },
        _ => panic!("unexpected request {r:?}"),
    }));
    let mut fonts_ready = false;
    let mut h = Harness::builder().with_size(Vec2::new(760.0, 480.0)).with_accessibility_check(false).build_ui_state(
        move |ui, app: &mut App| {
            if !fonts_ready {
                setup_ctx(ui.ctx(), &app.cfg);
                fonts_ready = true;
            } else {
                app.draw(ui);
            }
        },
        app,
    );
    h.run_steps(4);
    (h, copies)
}

fn typed(h: &mut Harness<'static, App>, keys: &str) {
    h.event(egui::Event::Text(keys.into()));
    h.run_steps(2);
}

#[test]
fn image_and_item_navigation_through_empty_ocr_and_lazy_pages() {
    let (mut h, _) = harness();
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert!(h.state().dview.focused && h.state().zoom.is_none());
    assert_eq!(h.state().dview.total, 503);
    typed(&mut h, "V5j");
    typed(&mut h, "]");
    assert_eq!(h.state().selected, 2);
    assert!(h.state().dview.focused && h.state().dview.selection.is_none());
    typed(&mut h, "J");
    assert_eq!(h.state().selected, 3);
    assert_eq!(h.state().dview.target, DetailTarget::Text);
    typed(&mut h, "K");
    assert_eq!(h.state().dview.target, DetailTarget::ImageOcr);
    h.key_press_modifiers(Modifiers::CTRL, Key::PageDown);
    h.run_steps(2);
    assert_eq!(h.state().selected, 4);
    assert!(h.state().dview.focused);
    h.state_mut().next = Some(20);
    typed(&mut h, "]");
    h.run_steps(2);
    assert_eq!(h.state().selected, 6);
    assert_eq!(h.state().dview.id, 7);
    assert!(h.state().dview.focused);
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    h.run_steps(2);
    assert_eq!(h.state().selected, 4);
    typed(&mut h, "[");
    typed(&mut h, "q");
    typed(&mut h, "t");
    assert!(h.state().notice.is_some() && !h.state().dview.focused);
    typed(&mut h, "l");
    assert!(h.state().zoom.is_some());
    h.key_press(Key::PageUp);
    h.run_steps(2);
    assert_eq!(h.state().selected, 0);
    assert!(h.state().zoom.is_some());
    typed(&mut h, "t");
    assert!(h.state().zoom.is_none() && h.state().dview.focused);
    typed(&mut h, "z");
    typed(&mut h, "]");
    assert_eq!(h.state().selected, 2);
    assert!(h.state().zoom.is_some());
}

#[test]
fn copy_from_list_zoom_detail_selection_and_paste() {
    let (mut h, copies) = harness();
    typed(&mut h, "T");
    assert_eq!(h.state().selected, 1);
    assert!(!h.state().dview.focused && h.state().zoom.is_none());
    typed(&mut h, "z");
    typed(&mut h, "T");
    assert!(h.state().zoom.is_some());
    typed(&mut h, "t");
    typed(&mut h, "yy");
    typed(&mut h, "Y");
    h.key_press_modifiers(Modifiers::CTRL, Key::A);
    h.run_steps(2);
    typed(&mut h, "y");
    typed(&mut h, "0vl");
    h.event(egui::Event::Copy);
    h.run_steps(2);
    assert!(h.state().dview.focused && h.state().dview.selection.is_none());
    assert_eq!(*copies.lock().unwrap(), [full_ocr(), full_ocr(), "第一行".into(), full_ocr(), full_ocr(), "末尾".into()]);
    typed(&mut h, "J");
    typed(&mut h, "Vj");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(h.state().after.lock().unwrap().paste);
    assert_eq!(copies.lock().unwrap().last().unwrap(), "普通文本abcdef\n第二行");
}

#[test]
#[ignore = "renders PNGs; run with COPYM_SHOTS=dir"]
fn ocr_shots() {
    let Some(dir) = std::env::var_os("COPYM_SHOTS") else { return };
    let (mut h, _) = harness();
    if std::env::var_os("COPYM_SHOTS_SMALL").is_some() {
        copym_core::i18n::set_lang(copym_core::i18n::Lang::En);
        h.set_size(Vec2::new(560.0, 340.0)).run_steps(4);
    }
    for (name, keys) in [("preview", ""), ("focus", "l"), ("selection", "V5j"), ("visual", "v7l"), ("empty", "]"), ("help", "?")] {
        if !keys.is_empty() {
            typed(&mut h, keys);
        }
        if name == "help" {
            h.state_mut().help_scroll = 420.0;
        }
        h.run_steps(3);
        let image = h.render().expect("render");
        image.save(std::path::Path::new(&dir).join(format!("ocr-{name}.png"))).unwrap();
    }
}

#[test]
fn drag_in_preview_then_copy_and_search_past_the_preview() {
    let (mut h, copies) = harness();
    let (from, to) = h
        .output()
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("第一行\n") => {
                let at = |c: usize| t.pos + t.galley.pos_from_cursor(egui::text::CCursor::new(c)).center().to_vec2();
                Some((at(0) + Vec2::new(1.0, 0.0), at(2)))
            }
            _ => None,
        })
        .expect("OCR preview");
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.hover_at(to);
    h.step();
    h.drop_at(to);
    h.run_steps(3);
    assert!(h.state().dview.focused);
    assert_eq!(selected(&h.state().dview, &full_ocr()), "第一");
    h.event(egui::Event::Copy);
    h.run_steps(2);
    assert_eq!(copies.lock().unwrap().as_slice(), ["第一"]);
    typed(&mut h, "V/");
    typed(&mut h, "末尾");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().dview.pos.line, 502);
    assert_eq!(h.state().dview.line_span(), Some(0..503));
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().dview.focused && h.state().dview.selection.is_none());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!h.state().dview.focused);
}

#[test]
fn image_menu_keeps_login_theme_and_ocr_actions_distinct() {
    let (mut h, _) = harness();
    let rows = h.state().panel_rows();
    let action = |key: &str| {
        let mut matches = rows.iter().filter_map(|r| match r {
            PanelRow::Act(a, _, _, k) if k == key => Some(a),
            _ => None,
        });
        let act = matches.next().expect("missing shortcut");
        assert!(matches.next().is_none(), "duplicate shortcut {key}");
        act
    };
    assert!(matches!(action("t"), Act::ViewOcr));
    assert!(matches!(action("T"), Act::CopyOcr));
    assert!(matches!(action("A"), Act::Theme));
    assert!(matches!(action("a"), Act::Autostart));
    h.key_press(Key::Space);
    h.run_steps(2);
    typed(&mut h, "a");
    assert!(h.state().settings.is_some());
}

#[test]
fn image_actions_and_page_shortcuts() {
    let (mut h, copies) = harness();
    h.key_press(Key::Space);
    h.run_steps(2);
    typed(&mut h, "T");
    assert_eq!(copies.lock().unwrap().len(), 1);
    typed(&mut h, " ");
    typed(&mut h, "t");
    let d = &h.state().dview;
    assert!(d.focused && d.target == DetailTarget::ImageOcr);
    let page = d.page() as usize;
    h.key_press(Key::Space);
    h.run_steps(2);
    assert_eq!(h.state().dview.pos.line, page);
    typed(&mut h, "b");
    assert_eq!(h.state().dview.pos.line, 0);
    h.key_press_modifiers(Modifiers::CTRL, Key::D);
    h.run_steps(2);
    assert_eq!(h.state().dview.pos.line, page / 2);
    h.key_press_modifiers(Modifiers::CTRL, Key::U);
    h.run_steps(2);
    typed(&mut h, "5");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(h.state().dview.pos.line, 5);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::C);
    h.run_steps(2);
    assert_eq!(copies.lock().unwrap().len(), 2);
}

#[test]
fn pending_ocr_updates_without_losing_focus() {
    let (mut h, _) = harness();
    typed(&mut h, "l");
    typed(&mut h, "]");
    typed(&mut h, "]");
    assert_eq!(h.state().dview.id, 5);
    assert!(h.state().items[4].ocr.is_none());
    h.state_mut().dview.ocr_polled = Some(Instant::now() - Duration::from_secs(2));
    h.run_steps(2);
    assert!(h.state().dview.focused);
    assert_eq!(h.state().dview.total, 503);
    typed(&mut h, "G");
    assert_eq!(h.state().dview.pos.line, 502);
}

#[test]
fn moving_a_text_to_the_top_keeps_the_active_buffer() {
    let (mut h, copies) = harness();
    typed(&mut h, "j");
    typed(&mut h, "l");
    typed(&mut h, "jY");
    assert_eq!(h.state().selected, 0);
    assert_eq!(h.state().items.len(), 5);
    assert_eq!(h.state().dview.id, 101);
    assert_eq!(h.state().dview.pos.line, 1);
    typed(&mut h, "yy");
    assert_eq!(copies.lock().unwrap().as_slice(), ["普通文本abcdef\n第二行\n", "第二行"]);
    assert_eq!(h.state().selected, 1);
    assert!(h.state().dview.focused);
}
