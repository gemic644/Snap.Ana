//! 服务页：米游社每日签到、官方公告（无需 Cookie 即可查询）、直播兑换码。

use cpui::{Color, IconName, TableColumn, Ui};

use super::{scroll_gutter, HutaoApp};

impl HutaoApp {
    pub fn render_services(&mut self, ui: &mut Ui<'_>) {
        ui.column().w_fill().h_fill().p(20).gap(14).children(|ui| {
            ui.tabs(
                &mut self.services_tab,
                &[(0usize, "每日签到"), (1, "官方公告"), (2, "直播兑换码")],
            );

            match self.services_tab {
                0 => self.render_signin_tab(ui),
                1 => self.render_announcements_tab(ui),
                _ => self.render_codes_tab(ui),
            }
        });
    }

    fn render_signin_tab(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            let loading = self.sign_in_loading;
            if ui
                .button("查询签到状态")
                .primary()
                .icon(IconName::Refresh)
                .disabled(loading)
                .clicked()
            {
                if !self.offline_blocked(ui) {
                    match self.build_hoyolab_account() {
                        Ok(acc) => self.bridge.start_query_sign_in(ui.waker(), acc, false),
                        Err(e) => {
                            ui.toast("请先完善账号信息").description(e).warning();
                        }
                    }
                }
            }
            if ui
                .button("立即签到")
                .primary()
                .icon(IconName::Check)
                .disabled(loading)
                .clicked()
            {
                if !self.offline_blocked(ui) {
                    match self.build_hoyolab_account() {
                        Ok(acc) => self.bridge.start_perform_sign_in(ui.waker(), acc),
                        Err(e) => {
                            ui.toast("请先完善账号信息").description(e).warning();
                        }
                    }
                }
            }
            if ui
                .button("载入演示签到数据")
                .outline()
                .disabled(loading)
                .clicked()
            {
                self.bridge.start_load_demo_sign_in(ui.waker());
            }
            if loading {
                super::assets::loading_spinner(ui, 18.0);
            }
        });

        scroll_gutter(ui).fill().children(|ui| {
            if let Some(st) = self.sign_in_status.clone() {
                ui.card().w_fill().children(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.heading(format_args!(
                                "{} 月签到记录（UID：{}）",
                                st.month.trim_end_matches('月'),
                                st.uid
                            ));
                            if st.today_is_sign {
                                ui.badge("今日已签到").success();
                            } else {
                                ui.badge("今日未签到").warning();
                            }
                        });
                    if st.is_demo {
                        ui.text("当前展示的是演示签到数据")
                            .text_sm()
                            .text_color(Color::hex(0xd97706));
                    }
                    ui.row().w_fill().gap(30).mt(6).children(|ui| {
                        ui.text(format_args!("本月累计签到：{} 天", st.total_sign_day))
                            .font_bold()
                            .text_size(20.0);
                        ui.text(format_args!("剩余补签次数：{}", st.resign_available))
                            .text_sm()
                            .muted();
                    });
                    if !st.message.is_empty() {
                        ui.text(&st.message).text_sm().muted();
                    }
                });

                ui.heading("本月奖励一览");
                ui.grid(170.0).w_fill().gap(10).children(|ui| {
                    for a in &st.awards {
                        let border_c = if a.received {
                            Color::hex(0x16a34a).alpha(0.5)
                        } else {
                            ui.theme().border
                        };
                        let bg = if a.received {
                            Color::hex(0x16a34a).alpha(0.08)
                        } else {
                            ui.theme().surface
                        };
                        ui.column()
                            .p(12)
                            .gap(6)
                            .rounded(10)
                            .bg(bg)
                            .border(1, border_c)
                            .children(|ui| {
                                ui.row().w_fill().justify_between().children(|ui| {
                                    ui.text(format_args!("第 {} 天", a.day))
                                        .text_sm()
                                        .font_medium();
                                    if a.received {
                                        ui.badge("已领").success();
                                    }
                                });
                                ui.text(&a.name).font_bold();
                                ui.text(format_args!("数量 × {}", a.count))
                                    .text_sm()
                                    .muted();
                            });
                    }
                });
            } else {
                ui.empty("尚未查询签到状态")
                    .icon(IconName::CalendarCheck)
                    .description(
                        "点击上方“查询签到状态”拉取本月真实记录，或点击“载入演示签到数据”预览界面",
                    );
            }
        });
    }

    fn render_announcements_tab(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            if ui
                .button("刷新最新官方公告")
                .primary()
                .icon(IconName::Refresh)
                .disabled(self.ann_loading)
                .clicked()
            {
                if !self.offline_blocked(ui) {
                    self.bridge
                        .start_fetch_announcements(ui.waker(), "cn_gf01".into(), false);
                }
            }
            if ui.button("载入演示公告").outline().clicked() {
                self.bridge.start_load_demo_announcements(ui.waker());
            }
            if self.ann_loading {
                super::assets::loading_spinner(ui, 18.0);
            }
            ui.text("官方公告由米哈游公开接口提供，无需 Cookie 即可实时查看版本更新与活动说明。")
                .text_sm()
                .muted();
        });

        let mut fetch_id: Option<i64> = None;
        ui.row()
            .w_fill()
            .h_fill()
            .gap(12)
            .mt(10)
            .items_stretch()
            .children(|ui| {
                ui.column()
                    .w(cpui::Sizing::Grow(0.95))
                    .min_w(0)
                    .h_fill()
                    .children(|ui| {
                        let columns = [
                            TableColumn::new("公告标题").w_fill(),
                            TableColumn::new("类型").w(90),
                            TableColumn::new("开始时间").w(130),
                        ];
                        let resp = ui
                            .table(&columns, self.announcements.len())
                            .h_fill()
                            .selected(&mut self.selected_ann_index)
                            .show(|row, i| {
                                let a = &self.announcements[i];
                                row.text(&a.title).truncate();
                                row.text(&a.type_label).muted();
                                row.text(&a.start_time).muted();
                            });
                        if resp.changed() || resp.activated().is_some() {
                            if let Some(idx) = self.selected_ann_index {
                                if let Some(item) = self.announcements.get(idx) {
                                    fetch_id = Some(item.id);
                                }
                            }
                        }
                        let _ = resp;
                    });

                ui.column()
                    .w(cpui::Sizing::Grow(1.05))
                    .min_w(0)
                    .h_fill()
                    .children(|ui| {
                        ui.card().w_fill().h_fill().children(|ui| {
                            if self.selected_ann_id != 0 {
                                ui.heading(
                                    self.announcements
                                        .iter()
                                        .find(|a| a.id == self.selected_ann_id)
                                        .map(|a| a.title.as_str())
                                        .unwrap_or("公告详情"),
                                );
                                ui.separator();
                                scroll_gutter(ui).fill().children(|ui| {
                                    if self.selected_ann_content.is_empty() {
                                        ui.text("正文加载中或暂无正文...").muted();
                                    } else {
                                        ui.text(&self.selected_ann_content).selectable().w_fill();
                                    }
                                });
                            } else {
                                ui.empty("请选择左侧公告查看详情");
                            }
                        });
                    });
            });

        if let Some(id) = fetch_id {
            if id != self.selected_ann_id || self.selected_ann_content.is_empty() {
                self.selected_ann_id = id;
                self.selected_ann_content.clear();
                if !self.offline_blocked(ui) {
                    self.bridge
                        .start_fetch_ann_content(ui.waker(), id, "cn_gf01".into(), false);
                }
            }
        }
    }

    fn render_codes_tab(&mut self, ui: &mut Ui<'_>) {
        ui.card().w_fill().children(|ui| {
            ui.heading("前瞻直播与社区兑换码");
            ui.text("米游社公开直播接口会定期放出原石兑换码（版本前瞻期间集中发布，平时接口返回活动已结束属于正常现象）。").text_sm().muted();
            ui.row().w_fill().gap(10).mt(8).children(|ui| {
                if ui.button("拉取当前直播兑换码").primary().icon(IconName::Download).clicked() {
                    if !self.offline_blocked(ui) {
                        self.bridge.start_fetch_livestream_codes(ui.waker());
                    }
                }
                if ui.button("填入测试兑换码演示").outline().clicked() {
                    self.livestream_codes = vec!["TESTCODE2026".into(), "GENSHINGIFT".into()];
                }
            });

            if self.livestream_codes.is_empty() {
                ui.text("当前暂无可用直播兑换码。你也可以在下方输入兑换码查看兑换说明。").text_sm().muted().mt(12);
            } else {
                ui.column().w_fill().gap(6).mt(10).children(|ui| {
                    for code in self.livestream_codes.clone() {
                        ui.row().w_fill().justify_between().items_center().p(8).rounded(6).bg_muted().children(|ui| {
                            ui.text(&code).mono().font_bold();
                            if ui.button("复制").outline().small().icon(IconName::Copy).clicked() {
                                ui.copy_text(code.clone());
                                ui.toast(format_args!("已复制 {code}")).success();
                            }
                        });
                    }
                });
            }
        });
    }
}
