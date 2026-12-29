//! The Qingjian input method in the sync panel: paired devices, a pairing
//! code for Qingjian to enter, and Qingjian devices found on the LAN.

use super::*;
use copym_qingjian::{NearbyInfo, Status};

#[derive(Default)]
pub(super) struct QingjianView {
    pub status: Option<Status>,
    /// Why there is no status (the link is off, ...).
    pub error: Option<String>,
    /// The code we show, and the address to enter by hand.
    pub code: Option<(String, Option<String>)>,
    /// A nearby device being paired with, and the code typed for it.
    pub join: Option<(NearbyInfo, String)>,
}

impl App {
    pub(super) fn refresh_qingjian(&mut self) {
        match self.req(&Request::QingjianStatus) {
            Some(Response::Json(j)) => match serde_json::from_str::<Status>(&j) {
                Ok(s) => {
                    if s.pairing != "showing" {
                        self.qingjian.code = None;
                    }
                    self.qingjian.status = Some(s);
                    self.qingjian.error = None;
                }
                Err(e) => self.qingjian.error = Some(e.to_string()),
            },
            Some(Response::Err(e)) => {
                self.qingjian.status = None;
                self.qingjian.error = Some(e);
            }
            _ => self.qingjian.error = self.error.take(),
        }
    }

    pub(super) fn qingjian_section(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        ui.add_space(12.0);
        ui.label(RichText::new(t!("青简输入法", "Qingjian keyboard")).size(14.0).strong().color(pal.text));
        let Some(st) = self.qingjian.status.clone() else {
            let msg = self.qingjian.error.clone().unwrap_or_else(|| t!("无法获取状态", "cannot get the status").into());
            ui.label(RichText::new(msg).size(12.0).color(pal.dim));
            return;
        };
        let about = if st.send {
            t!(
                "和青简（手机或电脑上）互通剪贴板：手机上复制的进这里的历史，这里复制的也出现在青简里。两边删除互不影响",
                "shares the clipboard with Qingjian (on a phone or computer): copies on the phone land in this history and copies here show up in Qingjian. Deleting on one side does not delete on the other"
            )
        } else {
            t!(
                "接收青简（手机或电脑上）读到的剪贴板：手机上复制的内容会进入这里的历史。只接收，两边删除互不影响",
                "receives what Qingjian (on a phone or computer) reads from the clipboard: copies on the phone land in this history. Receive only; deleting on either side does not delete on the other"
            )
        };
        ui.label(RichText::new(about).size(11.5).color(pal.faint));
        ui.add_space(6.0);

        if !st.peers.is_empty() {
            section(ui, pal, |ui| {
                for p in &st.peers {
                    let (color, label) = match p.status.as_str() {
                        "connected" => (pal.ok, t!("已连接", "connected")),
                        "connecting" => (pal.dim, t!("正在连接…", "connecting…")),
                        _ => (pal.danger, t!("连不上", "unreachable")),
                    };
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, color);
                        ui.label(RichText::new(&p.name).size(13.0).color(pal.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(RichText::new(t!("解除", "unpair")).color(pal.danger)).clicked() {
                                self.req(&Request::QingjianUnpair { id: p.id.clone() });
                                self.refresh_qingjian();
                            }
                            if ui.small_button(t!("立即同步", "sync now")).clicked() {
                                self.req(&Request::QingjianSync);
                            }
                        });
                    });
                    let mut info = label.to_string();
                    if let Some(a) = &p.address {
                        info.push_str(&format!(" · {a}"));
                    }
                    if let Some(at) = p.last_seen {
                        info.push_str(&tf!(" · 上次同步 {}", " · last sync {}", short_time(at, self.tz)));
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        ui.label(RichText::new(info).size(11.5).color(pal.faint));
                    });
                }
                if st.received + st.sent > 0 {
                    ui.label(RichText::new(tf!("本次运行收到 {} 条，发出 {} 条", "since copym started: {} received, {} sent", st.received, st.sent)).size(11.5).color(pal.faint));
                }
            });
            ui.add_space(8.0);
        }

        // Qingjian enters our code: from its "nearby devices", or by address.
        if let Some((code, addr)) = self.qingjian.code.clone() {
            ui.label(RichText::new(t!("在青简 › 剪贴板 › 局域网同步里，从「附近的设备」点 copym，输入：", "in Qingjian › Clipboard › LAN sync, tap copym under \"Nearby devices\" and enter:")).size(12.5).color(pal.dim));
            ui.label(RichText::new(&code).monospace().size(30.0).strong().color(pal.accent));
            if let Some(a) = addr {
                ui.label(RichText::new(tf!("找不到 copym 时点「手动输入地址」，填 {a}", "if copym is not listed, tap \"Enter address\" and enter {a}")).size(11.5).color(pal.faint));
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(t!("2 分钟内有效，输错一次就作废", "valid for 2 minutes, one attempt")).size(11.5).color(pal.faint));
                if ui.small_button(t!("取消", "cancel")).clicked() {
                    self.req(&Request::QingjianCancelPairing);
                    self.qingjian.code = None;
                }
            });
        } else if ui.button(t!("生成配对码（在青简里输入）", "show a pairing code (to enter in Qingjian)")).clicked() {
            match self.req(&Request::QingjianBeginPairing) {
                Some(Response::Pairing { code, addrs, .. }) => {
                    self.qingjian.code = Some((code, addrs.into_iter().next()));
                    self.refresh_qingjian();
                }
                Some(Response::Err(e)) => self.qingjian.error = Some(e),
                _ => {}
            }
        }

        // Or we enter the code a nearby Qingjian shows.
        if !st.nearby.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(t!("附近的青简设备", "Qingjian devices nearby")).size(12.5).color(pal.dim));
            for n in &st.nearby {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&n.name).size(13.0).color(pal.text));
                    ui.label(RichText::new(format!("{} · {}", n.model, n.address)).size(11.5).color(pal.faint));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(t!("配对", "pair")).clicked() {
                            self.qingjian.join = Some((n.clone(), String::new()));
                        }
                    });
                });
            }
        }
        let mut pair = None;
        if let Some((n, code)) = &mut self.qingjian.join {
            ui.add_space(4.0);
            ui.label(RichText::new(tf!("在 {} 的青简里点「显示配对码」，把 6 位数字填在这里：", "tap \"Show pairing code\" in Qingjian on {} and enter the 6 digits:", n.name)).size(12.0).color(pal.dim));
            ui.horizontal(|ui| {
                ui.add(vim_edit(egui::TextEdit::singleline(code).hint_text("123456").desired_width(120.0).margin(Margin::symmetric(8, 5))));
                let ok = code.chars().filter(char::is_ascii_digit).count() == 6;
                if ui.add_enabled(ok, egui::Button::new(t!("配对", "pair"))).clicked() {
                    pair = Some(format!("{}@{}", code.trim(), n.address));
                }
            });
        }
        if let Some(code) = pair {
            self.qingjian.join = None;
            if let Some(Response::Err(e)) = self.req(&Request::QingjianPair { code }) {
                self.qingjian.error = Some(e);
            }
            self.refresh_qingjian();
        }
        match st.pairing.as_str() {
            "pairing" => {
                ui.label(RichText::new(t!("正在配对…", "pairing…")).size(12.0).color(pal.dim));
            }
            "failed" => {
                ui.label(RichText::new(t!("配对失败：配对码不对或已过期（输错一次就要重新生成）", "pairing failed: wrong or expired code (a wrong code needs a new one)")).size(12.0).color(pal.danger));
            }
            "paired" => {
                if let Some(name) = &st.paired_name {
                    ui.label(RichText::new(tf!("已与 {name} 配对", "paired with {name}")).size(12.0).color(pal.ok));
                }
            }
            _ => {}
        }
    }
}
