//! Vim-style keyboard control of the popup.
//!
//! NORMAL (the list has the keyboard): counts and operators like Vim —
//! `5j`, `gg`, `G`, `12G`, `dd`, `yy`, `gt`, `{` `}` … ; `/` or `i` searches
//! (INSERT), `:` opens the command line (COMMAND), `?` shows every key.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Normal,
    Insert,
    Command,
    /// The detail pane has the keyboard (scroll, find).
    Detail,
    /// Items are marked (`v`, `V`): keys act on all of them.
    Visual,
}

/// A key pressed in NORMAL mode.
enum NKey {
    Char(char),
    Down(isize),
    Up(isize),
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
    Top,
    Bottom,
    Enter { shift: bool },
    Esc,
    Group(isize),
    /// ⌘S on macOS: pin / unpin at once.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Pin,
}

impl App {
    pub(super) fn mode(&self) -> Mode {
        if self.cmdline.is_some() {
            Mode::Command
        } else if self.dview.focused {
            Mode::Detail
        } else if self.search_mode {
            Mode::Insert
        } else if !self.marks.is_empty() {
            Mode::Visual
        } else {
            Mode::Normal
        }
    }

    pub(super) fn handle_keys(&mut self, ctx: &egui::Context) -> Option<Action> {
        if self.sync_open || self.editor.is_some() || self.settings.is_some() || self.note_edit.is_some() || self.edit.is_some() || self.merge.is_some() || self.fill.is_some() {
            return None; // dialogs own the keyboard
        }
        if self.help {
            const LINE: f32 = 20.0;
            let mut scroll = self.help_scroll;
            let close = ctx.input_mut(|i| {
                let mut close = false;
                for e in &i.events {
                    if let egui::Event::Text(t) = e {
                        match t.as_str() {
                            "q" | "?" => close = true,
                            "j" => scroll += LINE,
                            "k" => scroll -= LINE,
                            "g" => scroll = 0.0,
                            "G" => scroll = f32::MAX / 2.0, // clamped by the scroll area
                            _ => {}
                        }
                    }
                }
                i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    scroll += LINE;
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    scroll -= LINE;
                }
                if i.consume_key(Modifiers::CTRL, Key::D) || i.consume_key(Modifiers::NONE, Key::PageDown) || i.consume_key(Modifiers::NONE, Key::Space) {
                    scroll += LINE * 10.0;
                }
                if i.consume_key(Modifiers::CTRL, Key::U) || i.consume_key(Modifiers::NONE, Key::PageUp) {
                    scroll -= LINE * 10.0;
                }
                close || i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::NONE, Key::Enter)
            });
            self.help_scroll = scroll.max(0.0);
            if close {
                self.help = false;
                self.help_scroll = 0.0;
            }
            return None;
        }
        if self.zoom.is_some() {
            self.zoom_keys(ctx);
            return None;
        }
        if self.actions.is_some() {
            return self.panel_keys(ctx);
        }

        // ---- shortcuts in every mode
        let (mut open_actions, mut quit, mut open_settings, mut regex) = (false, false, false, false);
        let mut group = None;
        let mut quick = None;
        ctx.input_mut(|i| {
            #[cfg(target_os = "macos")]
            {
                open_actions = i.consume_key(Modifiers::MAC_CMD, Key::K);
            }
            #[cfg(not(target_os = "macos"))]
            {
                open_actions = i.consume_key(Modifiers::ALT, Key::K);
            }
            quit = i.consume_key(Modifiers::COMMAND, Key::Q);
            open_settings = i.consume_key(Modifiers::COMMAND, Key::Comma);
            regex = i.consume_key(Modifiers::ALT, Key::R) || i.consume_key(Modifiers::MAC_CMD, Key::R);
            let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            for (n, k) in digits.iter().enumerate() {
                if i.consume_key(Modifiers::COMMAND, *k) {
                    group = Some(n);
                }
                if i.consume_key(Modifiers::ALT, *k) {
                    quick = Some(n);
                }
            }
            if quick.is_some() || open_actions {
                // ⌥1 also types "¡" on macOS - keep it out of the text fields
                i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
            }
        });
        if quit {
            self.quit(ctx);
            return None;
        }
        if open_settings {
            self.open_settings();
        }
        if open_actions {
            self.actions = Some(0);
            return None;
        }
        if regex {
            self.regex = !self.regex;
            self.dirty = true;
        }
        if let Some(g) = group {
            self.set_group(g);
        }
        if let Some(n) = quick {
            return Some(Action::Activate(n, self.cfg.paste_on_enter));
        }
        match self.mode() {
            Mode::Command => self.command_keys(ctx),
            Mode::Insert => self.insert_keys(ctx),
            Mode::Normal | Mode::Visual => self.normal_keys(ctx),
            Mode::Detail => {
                self.detail_keys(ctx);
                None
            }
        }
    }

    // ------------------------------------------------------------- NORMAL --

    fn normal_keys(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut keys = Vec::new();
        ctx.input_mut(|i| {
            let mut key = |m: Modifiers, k: Key, v: NKey| {
                if i.consume_key(m, k) {
                    keys.push(v);
                }
            };
            key(Modifiers::NONE, Key::ArrowDown, NKey::Down(1));
            key(Modifiers::NONE, Key::ArrowUp, NKey::Up(1));
            key(Modifiers::CTRL, Key::J, NKey::Down(1));
            key(Modifiers::CTRL, Key::N, NKey::Down(1));
            key(Modifiers::CTRL, Key::E, NKey::Down(1));
            key(Modifiers::CTRL, Key::K, NKey::Up(1));
            key(Modifiers::CTRL, Key::P, NKey::Up(1));
            key(Modifiers::CTRL, Key::Y, NKey::Up(1));
            key(Modifiers::CTRL, Key::D, NKey::HalfDown);
            key(Modifiers::CTRL, Key::U, NKey::HalfUp);
            key(Modifiers::CTRL, Key::F, NKey::PageDown);
            key(Modifiers::CTRL, Key::B, NKey::PageUp);
            key(Modifiers::NONE, Key::PageDown, NKey::PageDown);
            key(Modifiers::NONE, Key::PageUp, NKey::PageUp);
            key(Modifiers::NONE, Key::Home, NKey::Top);
            key(Modifiers::NONE, Key::End, NKey::Bottom);
            key(Modifiers::SHIFT, Key::Enter, NKey::Enter { shift: true });
            key(Modifiers::NONE, Key::Enter, NKey::Enter { shift: false });
            key(Modifiers::SHIFT, Key::Tab, NKey::Group(-1));
            key(Modifiers::NONE, Key::Tab, NKey::Group(1));
            key(Modifiers::NONE, Key::Escape, NKey::Esc);
            key(Modifiers::NONE, Key::ArrowRight, NKey::Char('l'));
            #[cfg(target_os = "macos")]
            {
                // the macOS habits stay: ⌘S pin, ⌘D delete
                key(Modifiers::MAC_CMD, Key::S, NKey::Pin);
                key(Modifiers::MAC_CMD, Key::D, NKey::Char('x'));
                key(Modifiers::MAC_CMD, Key::F, NKey::Char('/'));
            }
            for e in &i.events {
                if let egui::Event::Text(t) = e {
                    keys.extend(t.chars().map(NKey::Char));
                }
            }
            if i.consume_key(Modifiers::NONE, Key::Space) && !keys.iter().any(|k| matches!(k, NKey::Char(' '))) {
                keys.push(NKey::Char(' '));
            }
            // nothing is typed into the search box in NORMAL mode
            i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
        });
        let mut action = None;
        for k in keys {
            let a = match self.marked_key(ctx, &k) {
                Some(a) => a,
                None => self.normal_key(ctx, k),
            };
            if a.is_some() {
                action = a;
            }
            self.update_visual();
        }
        action
    }

    /// `v` / `V`, and the keys that act on every marked item. `None` = not
    /// handled here (motions work as usual).
    fn marked_key(&mut self, ctx: &egui::Context, key: &NKey) -> Option<Option<Action>> {
        if !self.pending.is_empty() {
            return None; // finish `gg`, `12j` …
        }
        match key {
            NKey::Char('v') => self.toggle_mark(),
            NKey::Char('V') => self.toggle_visual(),
            _ if self.marks.is_empty() => return None,
            NKey::Esc => self.clear_marks(),
            NKey::Char('y' | 'Y') => self.merge_marked(ctx, false),
            NKey::Char('p') | NKey::Enter { shift: false } => self.merge_marked(ctx, self.cfg.paste_on_enter || matches!(key, NKey::Char('p'))),
            NKey::Enter { shift: true } => self.merge_marked(ctx, !self.cfg.paste_on_enter),
            NKey::Char('J') => self.open_merge(),
            NKey::Char('P') => self.queue_marked(ctx),
            NKey::Char('m') | NKey::Pin => self.pin_marked(),
            NKey::Char('d' | 'x' | 'X' | 'D') => self.delete_marked(),
            _ => return None,
        }
        Some(None)
    }

    fn normal_key(&mut self, ctx: &egui::Context, key: NKey) -> Option<Action> {
        let page = ((self.view_height / ROW_H).floor() as isize).max(1);
        let last = self.items.len().saturating_sub(1);
        let paste = self.cfg.paste_on_enter;
        let NKey::Char(c) = key else {
            let count = self.take_count();
            match key {
                NKey::Down(n) => self.move_selection(n * count),
                NKey::Up(n) => self.move_selection(-n * count),
                NKey::HalfDown => self.move_selection(page / 2 * count),
                NKey::HalfUp => self.move_selection(-page / 2 * count),
                NKey::PageDown => self.move_selection(page * count),
                NKey::PageUp => self.move_selection(-page * count),
                NKey::Top => self.goto(0),
                NKey::Bottom => self.goto(last),
                NKey::Enter { shift } => return Some(Action::Activate(self.selected, paste != shift)),
                NKey::Group(d) => self.cycle_group(d * count),
                NKey::Pin => return Some(Action::Pin(self.selected)),
                NKey::Esc => {
                    if !self.pending.is_empty() {
                        self.pending.clear();
                    } else if !self.query.is_empty() {
                        self.query.clear();
                        self.dirty = true;
                    } else {
                        self.close(ctx);
                    }
                }
                NKey::Char(_) => {}
            }
            return None;
        };
        // counts: "12" then a motion; "0" alone is a motion
        let digits_end = self.pending.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(self.pending.len());
        let has_op = digits_end < self.pending.len();
        if c.is_ascii_digit() && !has_op && !(c == '0' && self.pending.is_empty()) {
            self.pending.push(c);
            return None;
        }
        let count_text = self.pending[..digits_end].to_string();
        let op = self.pending[digits_end..].to_string();
        let has_count = !count_text.is_empty();
        let n: usize = count_text.parse().unwrap_or(1).max(1);
        self.pending.clear();
        let sel = self.selected;
        match (op.as_str(), c) {
            ("g", 'g') => self.goto(if has_count { n - 1 } else { 0 }),
            ("g", 't') => {
                if has_count {
                    self.set_group(n - 1);
                } else {
                    self.cycle_group(1);
                }
            }
            ("g", 'T') => self.cycle_group(-(n as isize)),
            ("d", 'd') => return Some(Action::Delete(sel)),
            ("y", 'y') => return Some(Action::Activate(sel, false)),
            ("Z", 'Z') | ("Z", 'Q') => self.close(ctx),
            // m{key}: put into that pin group (like setting a Vim mark); the
            // built-in one is on 0 (m0); mm without a group on m toggles the first one
            ("m", _) => match self.groups.by_key(c, true).map(|(_, g)| g.board) {
                Some(b) => return Some(Action::PinTo(sel, b)),
                None if c == '0' || c == 'm' => return Some(Action::Pin(sel)),
                None => self.notify(tf!("没有按键为 {c} 的固定分组", "no pin group on key {c}")),
            },
            // '{key} / `{key}: jump to that group
            ("'", _) | ("`", _) => match self.groups.by_key(c, false).map(|(i, _)| i) {
                Some(i) => self.set_group(i),
                None => self.notify(tf!("没有按键为 {c} 的分组", "no group on key {c}")),
            },
            ("", _) => match c {
                'j' => self.move_selection(n as isize),
                'k' => self.move_selection(-(n as isize)),
                'n' => self.move_selection(n as isize),
                'N' => self.move_selection(-(n as isize)),
                'G' => self.goto(if has_count { n - 1 } else { last }),
                '0' | '^' => self.goto(0),
                '$' => self.goto(last),
                'H' => self.goto(self.visible().0),
                'L' => self.goto(self.visible().1),
                'M' => {
                    let (a, b) = self.visible();
                    self.goto((a + b) / 2);
                }
                '}' => {
                    let next = self.section_starts().into_iter().find(|&s| s > sel).unwrap_or(last);
                    self.goto(next);
                }
                '{' => {
                    let prev = self.section_starts().into_iter().rev().find(|&s| s < sel).unwrap_or(0);
                    self.goto(prev);
                }
                'g' | 'd' | 'y' | 'Z' | 'm' | '\'' | '`' => self.pending = format!("{count_text}{c}"),
                '/' => {
                    self.query.clear();
                    self.dirty = true;
                    self.search_mode = true;
                }
                'i' | 'a' | 'I' | 'A' => self.search_mode = true,
                ':' => self.cmdline = Some(String::new()),
                '?' => self.help = true,
                'p' | 'P' => return Some(Action::Activate(sel, true)),
                'Y' => return Some(Action::Activate(sel, false)),
                'x' | 'X' | 'D' => return Some(Action::Delete(sel)),
                'o' | 'O' => self.open_selected(ctx),
                'l' => self.focus_detail(ctx),
                'z' => { self.open_zoom(ctx); }
                't' => self.focus_ocr(ctx),
                'T' => self.copy_ocr(ctx),
                'e' => self.edit_note(),
                'E' => self.edit_text(),
                ' ' => self.actions = Some(0),
                'q' => self.close(ctx),
                _ => {}
            },
            _ => {} // unknown combination: dropped, like Vim
        }
        None
    }

    /// The count typed before a non-character key (1 when none).
    fn take_count(&mut self) -> isize {
        let n = self.pending.parse::<isize>().unwrap_or(1).max(1);
        self.pending.clear();
        n
    }

    fn goto(&mut self, i: usize) {
        if !self.items.is_empty() {
            self.selected = i.min(self.items.len() - 1);
            self.scroll_to_selected = true;
        }
    }

    fn cycle_group(&mut self, d: isize) {
        if !self.groups.list.is_empty() {
            let n = self.groups.list.len() as isize;
            self.set_group(((self.group as isize + d).rem_euclid(n)) as usize);
        }
    }

    /// First and last item fully in view.
    fn visible(&self) -> (usize, usize) {
        let top = self.scroll_offset;
        let bottom = top + self.view_height;
        let first = self.item_y.iter().position(|&y| y >= top).unwrap_or(0);
        let last = self.item_y.iter().rposition(|&y| y + ROW_H <= bottom).unwrap_or(first).max(first);
        (first, last)
    }

    /// Items that start a section (pinned, today, …).
    fn section_starts(&self) -> Vec<usize> {
        let mut starts = Vec::new();
        let mut after_section = false;
        for (_, line) in &self.lines {
            match line {
                Line::Section(_) => after_section = true,
                Line::Item(i) => {
                    if after_section {
                        starts.push(*i);
                    }
                    after_section = false;
                }
            }
        }
        starts
    }

    /// `o`: open the selected link or path.
    fn open_selected(&mut self, ctx: &egui::Context) {
        let Some(id) = self.items.get(self.selected).map(|m| m.id) else { return };
        if let Detail::Text { kind, body, .. } = self.detail(ctx, id) {
            let target = body.trim().to_string();
            match kind {
                TextKind::Url => open_external(&target),
                TextKind::Path => {
                    let _ = self.run_act(ctx, Act::OpenPath(target));
                }
                _ => self.notify(t!("不是链接或路径", "Not a link or a path")),
            }
        }
    }

    // ------------------------------------------------------------- INSERT --

    fn insert_keys(&mut self, ctx: &egui::Context) -> Option<Action> {
        let paste = self.cfg.paste_on_enter;
        let mut action = None;
        let (mut nav, mut group, mut esc, mut clear, mut word) = (0isize, 0isize, false, false, false);
        let page = ((self.view_height / ROW_H).floor() as isize).max(1);
        ctx.input_mut(|i| {
            for (m, k, d) in [
                (Modifiers::NONE, Key::ArrowDown, 1isize),
                (Modifiers::CTRL, Key::J, 1),
                (Modifiers::CTRL, Key::N, 1),
                (Modifiers::NONE, Key::ArrowUp, -1),
                (Modifiers::CTRL, Key::K, -1),
                (Modifiers::CTRL, Key::P, -1),
                (Modifiers::NONE, Key::PageDown, page),
                (Modifiers::NONE, Key::PageUp, -page),
                (Modifiers::CTRL, Key::D, page / 2),
            ] {
                if i.consume_key(m, k) {
                    nav = d;
                }
            }
            if i.consume_key(Modifiers::SHIFT, Key::Enter) {
                action = Some(Action::Activate(self.selected, !paste));
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                action = Some(Action::Activate(self.selected, paste));
            }
            if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                group = -1;
            }
            if i.consume_key(Modifiers::NONE, Key::Tab) {
                group = 1;
            }
            clear = i.consume_key(Modifiers::CTRL, Key::U);
            word = i.consume_key(Modifiers::CTRL, Key::W);
            esc = i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::CTRL, Key::OpenBracket);
        });
        if nav != 0 {
            self.move_selection(nav);
        }
        if group != 0 {
            self.cycle_group(group);
        }
        if clear && !self.query.is_empty() {
            self.query.clear();
            self.dirty = true;
        }
        if word {
            let kept = self.query.trim_end().trim_end_matches(|c: char| !c.is_whitespace()).to_string();
            self.query = kept;
            self.dirty = true;
        }
        if esc {
            // like Vim: leave INSERT, keep the text; the list takes the keyboard
            if self.cfg.popup_focus == "search" && self.query.is_empty() {
                self.close(ctx);
            } else {
                self.search_mode = false;
                ctx.memory_mut(|m| m.surrender_focus(egui::Id::unique("search")));
            }
        }
        action
    }

    // ------------------------------------------------------------ COMMAND --

    fn command_keys(&mut self, ctx: &egui::Context) -> Option<Action> {
        let (enter, esc) = ctx.input_mut(|i| {
            (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::CTRL, Key::OpenBracket))
        });
        let empty_backspace = self.cmdline.as_deref() == Some("") && ctx.input(|i| i.key_pressed(Key::Backspace));
        if esc || empty_backspace {
            self.cmdline = None;
            return None;
        }
        if enter {
            let cmd = self.cmdline.take().unwrap_or_default();
            return self.execute(ctx, cmd.trim());
        }
        None
    }

    /// Run an ex command (`:q`, `:set bg=dark`, `:12` …).
    pub(super) fn execute(&mut self, ctx: &egui::Context, cmd: &str) -> Option<Action> {
        let cmd = cmd.trim_start_matches(':').trim();
        let (name, arg) = cmd.split_once(char::is_whitespace).map_or((cmd, ""), |(a, b)| (a, b.trim()));
        let sel = self.selected;
        match name {
            "" => {}
            "q" | "quit" | "x" | "wq" | "close" | "clo" => self.close(ctx),
            "q!" | "qa" | "qa!" | "qall" | "quit!" | "qall!" => self.pending_quit = true,
            "restart" | "reload" => self.pending_restart = true,
            "set" | "se" => self.set_option(arg),
            "colo" | "colorscheme" | "theme" => self.set_option(&format!("bg={arg}")),
            "lang" | "language" => self.set_option(&format!("lang={arg}")),
            "settings" | "options" | "opt" | "options!" => {
                self.open_settings();
            }
            "sync" => {
                let _ = self.run_act(ctx, Act::Sync);
            }
            "groups" | "group" | "g" if arg.is_empty() => {
                let _ = self.run_act(ctx, Act::Groups);
            }
            "group" | "g" | "b" | "buffer" => {
                let by_number = arg.parse::<usize>().ok().map(|n| n.saturating_sub(1));
                let by_name = self.groups.list.iter().position(|g| g.name.eq_ignore_ascii_case(arg));
                match by_number.or(by_name) {
                    Some(i) if i < self.groups.list.len() => self.set_group(i),
                    _ => self.notify(tf!("没有这个分组：{arg}", "No such group: {arg}")),
                }
            }
            "bn" | "bnext" => self.cycle_group(1),
            "bp" | "bprev" | "bN" => self.cycle_group(-1),
            "pause" | "resume" => {
                let want = name == "pause";
                if self.paused != want {
                    let _ = self.run_act(ctx, Act::Pause);
                }
            }
            "help" | "h" => self.help = true,
            "update" | "checkupdate" => {
                let _ = self.run_act(ctx, Act::CheckUpdate);
            }
            "regex" => {
                self.regex = true;
                self.dirty = true;
            }
            "noregex" => {
                self.regex = false;
                self.dirty = true;
            }
            "y" | "yank" => return Some(Action::Activate(sel, false)),
            "p" | "put" | "paste" => return Some(Action::Activate(sel, true)),
            "d" | "delete" => return Some(Action::Delete(sel)),
            // :pin [group key / name / number]  (:unpin)
            "pin" | "mark" | "ma" if arg.is_empty() => return Some(Action::Pin(sel)),
            "pin" | "mark" => match self.groups.find_board(arg).map(|g| g.board) {
                Some(b) => return Some(Action::PinTo(sel, b)),
                None => self.notify(tf!("没有这个固定分组：{arg}", "no such pin group: {arg}")),
            },
            "unpin" => return Some(Action::PinTo(sel, 0)),
            // :note        edit the note;  :note text  set it;  :nonote  remove it
            "note" | "no" if arg.is_empty() => self.edit_note(),
            "note" | "no" => {
                if let Some(id) = self.items.get(sel).map(|m| m.id) {
                    self.save_note(id, arg);
                }
            }
            "edit" | "e" => self.edit_text(),
            "queue" if arg == "clear" => {
                self.req(&Request::QueueClear);
                self.queue = None;
                self.notify(t!("已清空粘贴队列", "paste queue cleared"));
            }
            "queue" => match self.req(&Request::QueueInfo) {
                Some(Response::Queue { left, total, .. }) if left > 0 => self.notify(tf!("粘贴队列：已粘贴 {}/{total}，剩 {left} 条", "paste queue: {}/{total} done, {left} left", total - left)),
                _ => self.notify(t!("粘贴队列是空的（用 v/V 标记条目后按 P）", "the paste queue is empty (mark items with v/V, then P)")),
            },
            "nonote" => {
                if let Some(id) = self.items.get(sel).map(|m| m.id) {
                    self.save_note(id, "");
                }
            }
            "noh" | "nohlsearch" => {
                self.query.clear();
                self.dirty = true;
            }
            _ => match cmd.parse::<usize>() {
                Ok(n) => self.goto(n.saturating_sub(1)),
                Err(_) => self.notify(tf!("E492: 不是命令：{cmd}", "E492: Not an editor command: {cmd}")),
            },
        }
        None
    }

    /// `:set bg=dark`, `:set lang=en`, `:set regex` …
    fn set_option(&mut self, arg: &str) {
        let (key, value) = arg.split_once('=').map_or((arg.trim(), ""), |(k, v)| (k.trim(), v.trim()));
        match key {
            "bg" | "background" | "theme" => match value {
                "dark" | "light" | "system" => self.save_theme(value),
                _ => self.notify(t!("用法：:set bg=dark|light|system", "Usage: :set bg=dark|light|system")),
            },
            "lang" | "language" => match value {
                "zh" | "en" | "auto" => {
                    match crate::config::save_values(&[("language", value.into())]) {
                        Ok(()) => {
                            self.cfg.language = value.into();
                            crate::init_language(value);
                            self.groups.localize();
                            self.dirty = true;
                        }
                        Err(e) => self.notify(e),
                    }
                }
                _ => self.notify(t!("用法：:set lang=zh|en|auto", "Usage: :set lang=zh|en|auto")),
            },
            "regex" | "re" => {
                self.regex = true;
                self.dirty = true;
            }
            "noregex" | "nore" => {
                self.regex = false;
                self.dirty = true;
            }
            "" => {
                self.open_settings();
            }
            _ => self.notify(tf!("E518: 未知的选项：{key}", "E518: Unknown option: {key}")),
        }
    }

    pub(super) fn save_theme(&mut self, theme: &str) {
        match crate::config::save_values(&[("theme", theme.into())]) {
            Ok(()) => self.cfg.theme = theme.into(),
            Err(e) => self.notify(e),
        }
    }

    pub(super) fn open_settings(&mut self) -> &mut Settings {
        self.settings.insert(Settings::new(&self.cfg, crate::autostart::is_enabled()))
    }

    // --------------------------------------------------------------- help --

    pub(super) fn help_overlay(&mut self, ctx: &egui::Context, pal: &Palette) {
        let rows: Vec<(&str, &str)> = vec![
            ("j k  ↓ ↑", t!("下移 / 上移（可加计数：5j）", "down / up (with a count: 5j)")),
            ("gg G  12G", t!("第一条 / 最后一条 / 第 12 条", "first / last / item 12")),
            ("^d ^u  ^f ^b", t!("半页 / 整页", "half page / page")),
            ("H M L  { }", t!("可见区上中下 / 上一节下一节", "view top/middle/bottom / sections")),
            ("⏎  p", t!("粘贴到之前的窗口", "paste into the previous window")),
            ("yy  ⇧⏎", t!("只复制到剪贴板", "copy only")),
            ("dd  x", t!("删除", "delete")),
            ("m{x}  m0", t!("放进按键为 x 的固定分组（再按取消）/ 默认固定分组", "put into the pin group on key x (again: unpin) / the default one")),
            ("'{x}", t!("跳到按键为 x 的分组", "go to the group on key x")),
            ("o", t!("打开链接或路径", "open link or path")),
            ("e", t!("编辑备注（搜索时也会搜备注）", "edit the note (search finds notes too)")),
            ("E", t!("编辑内容（保存后留在原位；⇧⏎ 保存并复制）", "edit the text (keeps its place; ⇧⏎ saves and copies)")),
            ("v  V", t!("标记当前条目 / 按范围标记（也可 Ctrl/⌘+点击、⇧+点击）", "mark the item / mark a range (or Ctrl/⌘-click, ⇧-click)")),
            (t!("（已标记）y ⏎ J", "(marked) y ⏎ J"), t!("合并后复制 / 合并后粘贴 / 选分隔符合并", "merge and copy / merge and paste / merge with a separator")),
            (t!("（已标记）P", "(marked) P"), t!("逐条粘贴：先粘贴第一条，之后每按一次粘贴队列快捷键（默认 Alt+Shift+V）粘贴下一条", "paste one by one: the first now, then the paste-queue hotkey (Alt+Shift+V) pastes the next")),
            (t!("（已标记）m d Esc", "(marked) m d Esc"), t!("固定 / 删除 / 取消标记", "pin / delete / unmark")),
            ("{{date}}", t!("固定条目里的占位符：粘贴时填入（{{time}} {{clipboard}} {{input:名字}} …）", "placeholders in pinned items, filled in when pasted ({{time}} {{clipboard}} {{input:name}} …)")),
            ("l  →", t!("进入详情，图片优先显示文字，无文字则放大", "enter detail, showing image text if available or zooming otherwise")),
            ("t  T", t!("图片或放大时：查看 / 复制全部图中文字", "image or zoom: view / copy all image text")),
            ("z", t!("列表或详情放大图片（也可点图片）", "zoom from list or detail (or click the image)")),
            ("+ -  0  1  hjkl", t!("放大时：滚轮缩放，0 适应，1 原始大小，拖动或 hjkl 移动，q/Esc 关闭", "zoom: wheel to scale, 0 fit, 1 actual size, drag or hjkl to pan, q/Esc close")),
            ("[ ]   Alt+↑↓", t!("详情或放大时：上 / 下一张图片（也可 Ctrl+PgUp/PgDn，放大时可直接 PgUp/PgDn）", "detail or zoom: previous / next image (also Ctrl+PgUp/PgDn, or plain PgUp/PgDn in zoom)")),
            ("J  K", t!("详情或放大时：下一条 / 上一条，含文本和图片", "detail or zoom: next / previous item, including text")),
            ("5j  k  ↑↓  d  u", t!("详情：按行移动，d/u 或 Ctrl+D/U 翻半页", "detail: move by line, d/u or Ctrl+D/U for half pages")),
            ("Space  f  b", t!("向下 / 向上翻页（b 在行首或行选时翻页），也可 Ctrl+F/B 或 PgDn/PgUp", "page down / up (b at line start or in line selection), also Ctrl+F/B or PgDn/PgUp")),
            ("gg  G  12G  /  n N", t!("首行 / 末行 / 指定行，查找 / 下一个 / 上一个", "first / last / numbered line, find / next / previous")),
            ("v  V  Ctrl/⌘+A", t!("选字符 / 选整行 / 全选，也可拖选或 Shift+点击", "select characters / whole lines / all, or drag or Shift-click")),
            ("h l  0 ^ $  w b e", t!("左右、行首 / 首个非空字符 / 行尾、下一词 / 上一词 / 词尾。字符选择时 b 始终退词，← → 逐字移动", "left/right, start/first nonblank/end, next/previous word/end. In v, b always moves by word and ← → by character")),
            ("y  Ctrl/⌘+C  yy  Y", t!("复制选区 / 当前行 (yy) / 全文 (Y)，写入历史并留在详情", "copy selection, current line (yy) or all (Y) to history and stay in detail")),
            ("p  ⏎", t!("详情：复制选区或全文到历史并粘贴，关闭弹窗", "detail: record and paste selection or all, then close")),
            ("Esc  q  ←", t!("Esc 先取消选择，再返回列表。q、非选择时 ← 或行首 h 也可返回", "Esc clears selection then returns to the list. Also q, or ← or h at line start outside selection")),
            ("/  i", t!("搜索（Esc 回到列表，保留关键词）", "search (Esc back to the list, keeps it)")),
            ("^u ^w", t!("搜索时清空 / 删除一个词", "while searching: clear / delete word")),
            ("gt gT  Tab", t!("下一个 / 上一个分组", "next / previous group")),
            ("Space", t!("操作菜单（字母直接执行）", "action menu (letters run actions)")),
            ("Space a", t!("打开登录时自动启动设置，Ctrl+S 或 ZZ 保存", "open start at login settings, Ctrl+S or ZZ to save")),
            ("Space t  T  A", t!("选中图片时：查看文字 / 复制文字 / 切换外观。其他条目用 Space t 切换外观", "on images: view text / copy text / change theme. Otherwise Space t changes the theme")),
            ("Esc  q  ZZ", t!("关闭（Esc 先清除计数和搜索）", "close (Esc clears count and search first)")),
            ("?", t!("这份帮助", "this help")),
        ];
        let commands: Vec<(&str, &str)> = vec![
            (":q", t!("关闭弹窗", "close the popup")),
            (":q!  :qa", t!("退出 copym", "quit copym")),
            (":restart", t!("重启 copym（改了设置或快捷键后）", "restart copym (after changing settings or hotkeys)")),
            (":12", t!("跳到第 12 条", "go to item 12")),
            (":y  :p  :d", t!("复制 / 粘贴 / 删除当前条目", "yank / paste / delete the item")),
            (":pin [x]", t!("固定到分组 x（按键、名字或编号；省略为默认）", "pin to group x (key, name or number; default when omitted)")),
            (":unpin", t!("取消固定", "unpin")),
            (":edit", t!("编辑内容", "edit the text")),
            (":queue  :queue clear", t!("粘贴队列状态 / 清空", "paste queue status / clear it")),
            (t!(":note [文字]", ":note [text]"), t!("编辑备注 / 直接设为这段文字（:nonote 删除）", "edit the note / set it (:nonote removes it)")),
            (":g 2  :g 名字", t!("切换到第 2 个 / 指定名字的分组", "go to group 2 / by name")),
            (":bn  :bp", t!("下一个 / 上一个分组", "next / previous group")),
            (":groups", t!("管理分组", "manage groups")),
            (":noh", t!("清除搜索", "clear the search")),
            (":regex  :noregex", t!("正则搜索开 / 关", "regex search on / off")),
            (":set bg=dark|light|system", t!("主题（也可 :colo dark）", "theme (or :colo dark)")),
            (":set lang=zh|en|auto", t!("界面语言（也可 :lang en）", "language (or :lang en)")),
            (":set  :settings", t!("打开设置", "open the settings")),
            (":sync", t!("局域网同步", "LAN sync")),
            (":pause  :resume", t!("暂停 / 恢复记录", "pause / resume recording")),
            (":update", t!("检查更新", "check for updates")),
            (":help", t!("这份帮助", "this help")),
        ];
        egui::Modal::new(egui::Id::unique("help")).frame(dialog_frame(pal).inner_margin(Margin::same(14))).show(ctx, |ui| {
            let (w, h) = dialog_room(ctx, 600.0);
            ui.set_width(w);
            ui.label(RichText::new(t!("-- 键盘 --", "-- KEYS --")).size(12.5).strong().color(pal.accent));
            ui.add_space(4.0);
            let out = egui::ScrollArea::vertical().max_height(h - 70.0).vertical_scroll_offset(self.help_scroll).show(ui, |ui| {
                let table = |ui: &mut egui::Ui, id: &str, rows: Vec<(&str, &str)>| {
                    egui::Grid::new(id).num_columns(2).min_col_width(150.0).max_col_width((w - 210.0).max(130.0)).spacing([16.0, 2.0]).show(ui, |ui| {
                        for (k, d) in rows {
                            ui.label(RichText::new(k).size(11.5).color(pal.accent));
                            ui.add(egui::Label::new(RichText::new(d).size(11.5).color(pal.text)).wrap());
                            ui.end_row();
                        }
                    });
                };
                table(ui, "help-keys", rows);
                ui.add_space(10.0);
                ui.label(RichText::new(t!("-- 命令 --", "-- COMMANDS --")).size(12.5).strong().color(pal.accent));
                ui.add_space(4.0);
                table(ui, "help-commands", commands);
            });
            // keep what the wheel / scrollbar did, clamped to the content
            self.help_scroll = out.state.clamped_offset().y;
            ui.add_space(6.0);
            ui.label(RichText::new(t!("j/k 滚动  g/G 顶部/底部  按 Esc / q / ? 关闭", "j/k scroll  g/G top/bottom  Esc / q / ? to close")).size(11.5).color(pal.faint));
        });
    }
}
