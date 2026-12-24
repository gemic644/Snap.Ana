//! 账号中心：扫码登录（米游社 App 扫一扫免输 Cookie）、Cookie 凭据管理、玩家概览。

use std::time::Duration;

use cpui::{Color, IconName, Ui};

use super::HutaoApp;
use crate::qrcode_login::QrStatus;

impl HutaoApp {
    pub fn render_account(&mut self, ui: &mut Ui<'_>) {
        let mut do_create_qr = false;
        let mut do_start_poll = false;
        let mut do_fetch_profile = false;
        let mut do_demo_profile = false;
        let mut do_load_demo_roles = false;

        // 二维码定时轮询（用 qr_poll_in_flight 防 CPUI 同帧多次 ui() 重入）
        if self.qr_session.is_some() {
            let status_terminal = self.qr_status_text.starts_with("登录成功")
                || self.qr_status_text.starts_with("二维码已过期")
                || self.qr_status_text.starts_with("已取消");
            if !status_terminal {
                ui.request_repaint_after(Duration::from_millis(1500));
                if self.qr_last_poll.elapsed() >= Duration::from_millis(1800)
                    && !self.qr_poll_in_flight
                    && !self.qr_loading
                {
                    do_start_poll = true;
                }
            }
        }

        ui.scroll().fill().p(20).gap(14).children(|ui| {
            ui.row().w_fill().gap(14).items_start().children(|ui| {
                // 左列：凭据 + 扫码登录
                ui.column().w(cpui::Sizing::Grow(0.85)).min_w(0).gap(14).children(|ui| {
                    ui.card().w_fill().children(|ui| {
                        ui.heading("手动填写账号凭据");
                        ui.text("UID（游戏内角色 ID，8~10 位数字）").text_sm().muted().mt(4);
                        if ui.text_input(&mut self.settings.uid_input).placeholder("例如 123456789").w_fill().mono().changed() {
                            self.save_settings();
                        }

                        ui.row().w_fill().justify_between().items_center().mt(6).children(|ui| {
                            ui.text("米游社完整 Cookie").text_sm().muted();
                            ui.text("默认仅保留在内存").text_sm().muted();
                        });
                        if ui.text_input(&mut self.settings.cookie)
                            .placeholder("cookie_token_v2=...; account_mid_v2=...; account_id_v2=...")
                            .password()
                            .revealable()
                            .w_fill()
                            .changed()
                        {
                            self.save_settings();
                        }
                        if ui.switch(&mut self.settings.remember_cookie, "在本机保存 Cookie（写入 AppData 本地文件）").changed() {
                            self.save_settings();
                        }
                        ui.row().w_fill().gap(8).children(|ui| {
                            if ui.button("清除 Cookie").outline().danger().small().clicked() {
                                self.settings.cookie.clear();
                                self.settings.remember_cookie = false;
                                self.save_settings();
                                ui.toast("已清除 Cookie").success();
                            }
                            if ui.button("打开通行证登录页获取 Cookie").link().small().icon(IconName::ExternalLink).clicked() {
                                let _ = crate::launcher::open_url("https://user.mihoyo.com/");
                            }
                        });
                    });

                    // 扫码登录卡片
                    let border_c = ui.theme().border;
                    ui.card().w_fill().children(|ui| {
                        ui.row().w_fill().justify_between().items_center().children(|ui| {
                            ui.heading("扫码登录（推荐）");
                            ui.badge("免输 Cookie").success();
                        });
                        ui.text("使用米游社 App 扫描下方二维码，确认后即可自动换取并填入 Cookie。").text_sm().muted();

                        let bmp = self.qr_bitmap.clone().or_else(|| {
                            self.qr_session.as_ref().and_then(|s| cpui::Bitmap::from_png(&s.png_bytes).ok())
                        });

                        ui.row().w_fill().gap(16).mt(8).items_start().children(|ui| {
                            let b = ui.theme().border;
                            let _ = b;
                            ui.column().p(8).rounded(8).border(1, border_c).w(220).h(220).center().children(|ui| {
                                if let Some(bmp) = &bmp {
                                    ui.image(bmp).size(200, 200).alt("登录二维码");
                                } else if self.qr_loading {
                                    ui.spinner();
                                } else {
                                    ui.text("点击下方按钮\n生成二维码").muted().text_sm();
                                }
                            });

                            ui.column().w_fill().gap(8).children(|ui| {
                                if ui.button(if self.qr_loading { "正在生成..." } else { "获取扫码登录二维码" })
                                    .primary()
                                    .icon(IconName::Smartphone)
                                    .icon_only().tooltip("执行操作")
                                    .disabled(self.qr_loading)
                                    .clicked()
                                {
                                    do_create_qr = true;
                                }
                                if !self.qr_status_text.is_empty() {
                                    ui.text(&self.qr_status_text).text_sm().font_medium().line_clamp(5);
                                }
                                if let Some(s) = &self.qr_session {
                                    ui.text(format!("Ticket: {}...", &s.ticket[..s.ticket.len().min(10)])).text_sm().mono().muted();
                                }
                                ui.text("扫码登录票据约 2 分钟内有效，过期请重新点击生成。").text_sm().muted();
                            });
                        });
                    });
                });

                // 右列：玩家概览
                ui.column().w(cpui::Sizing::Grow(1.15)).min_w(0).gap(14).children(|ui| {
                    ui.card().w_fill().children(|ui| {
                        ui.row().w_fill().justify_between().items_center().children(|ui| {
                            ui.heading("玩家信息概览");
                            ui.row().gap(8).children(|ui| {
                                if ui.button("查询概览").primary().small().icon(IconName::Refresh).clicked() {
                                    do_fetch_profile = true;
                                }
                                if ui.button("演示数据").outline().small().clicked() {
                                    do_demo_profile = true;
                                }
                            });
                        });

                        if let Some(p) = self.player_profile.clone() {
                            ui.grid(150.0).w_fill().gap(10).mt(8).children(|ui| {
                                stat_tile(ui, "冒险等阶", &format!("{}", p.level));
                                stat_tile(ui, "世界等级", &format!("{}", p.world_level));
                                stat_tile(ui, "拥有角色", &format!("{} 名", p.avatar_count));
                                stat_tile(ui, "成就数", &format!("{}", p.achievement_count));
                                stat_tile(ui, "深渊进度", &p.abyss_floor);
                                stat_tile(ui, "活跃天数", &format!("{} 天", p.active_days));
                            });
                            ui.row().w_fill().justify_between().mt(8).children(|ui| {
                                ui.text(format_args!("旅行者：{}", p.nickname)).font_bold().text_size(16.0);
                                ui.text(format_args!("UID：{}", p.uid)).text_sm().muted();
                            });
                            ui.separator();
                            ui.text("各地区探索度").font_semibold().text_sm().mt(4);
                            for (name, pct) in &p.regions {
                                let frac = pct.clamp(0.0, 1.0);
                                ui.row().w_fill().gap(10).items_center().children(|ui| {
                                    ui.text(name).text_sm().w(90);
                                    ui.progress(frac).w_fill();
                                    ui.text(format!("{:.1}%", frac * 100.0)).text_sm().muted().w(60);
                                });
                            }
                        } else {
                            ui.empty("尚未加载玩家档案")
                                .icon(IconName::User)
                                .description("点击右上角“查询概览”（需要填写 Cookie）或“演示数据”预览效果");
                        }
                    });

                    // 账号安全说明
                    ui.card().w_fill().children(|ui| {
                        ui.heading("凭据与账号安全");
                        ui.text("· 扫码登录凭证走米哈游官方 HoYoPlay Passport 接口（createQRLogin / queryQRLoginStatus），Rust 客户端不经过任何中转服务器。").text_sm().muted();
                        ui.text("· 若米游社返回 1034 风控验证码，可打开通行证网页登录一次后再重试。").text_sm().muted();
                        if ui.button("填充一组本地测试示例（仅演示）").link().small().clicked() {
                            do_load_demo_roles = true;
                        }
                    });
                });
            });
        });

        if do_create_qr {
            self.qr_loading = true;
            self.qr_bitmap = None;
            self.qr_session = None;
            self.qr_status_text = "正在向米哈游通行证服务器请求二维码...".into();
            self.bridge.start_create_qr(ui.waker(), false);
        }

        if do_start_poll {
            if let Some(session) = self.qr_session.clone() {
                self.qr_poll_in_flight = true;
                self.qr_last_poll = std::time::Instant::now();
                self.bridge.start_poll_qr(ui.waker(), session);
            }
        }

        if do_fetch_profile {
            match self.build_hoyolab_account() {
                Ok(acc) => {
                    self.injection_status_text = "正在查询玩家概览...".into();
                    self.bridge.start_fetch_player_index(ui.waker(), acc);
                    ui.toast("正在查询玩家概览...").primary();
                }
                Err(e) => {
                    ui.toast("请先完善 UID 与 Cookie").description(e).warning();
                }
            }
        }
        if do_demo_profile {
            self.bridge.start_fetch_demo_player_index(ui.waker());
        }
        if do_load_demo_roles {
            self.settings.uid_input = "123456789".into();
            self.save_settings();
            ui.toast("已填入演示 UID（查询真实概览仍需有效 Cookie）")
                .success();
        }

        let _ = QrStatus::Init;
    }
}

fn stat_tile(ui: &mut Ui<'_>, label: &str, val: &str) {
    let muted_bg = ui.theme().muted;
    let accent = ui.theme().accent;
    ui.column()
        .p(10)
        .gap(4)
        .rounded(8)
        .bg(muted_bg)
        .children(|ui| {
            ui.text(label).text_sm().muted();
            ui.text(val).font_bold().text_size(18.0).text_color(accent);
        });
}

#[allow(dead_code)]
trait IconFallbackExt {
    fn icon_fallback(self) -> Self;
}

#[allow(dead_code)]
impl<'u, 'a, W: cpui::Widget> IconFallbackExt for cpui::Element<'u, 'a, W> {
    fn icon_fallback(self) -> Self {
        self
    }
}

#[allow(dead_code)]
fn _unused_color() -> Color {
    Color::hex(0xffffff)
}
