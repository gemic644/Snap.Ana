//! 左下角头像弹出的账号弹出层（对齐原版 `UserView.xaml` 的账号 Flyout）。
//!
//! 左列：米游社 / HoYoLAB 登录方式、当前用户、旅行工具、刷新 Cookie；
//! 右列：当前账号的角色列表与已登录的用户列表（点击切换，右侧按钮复制 Cookie / 移除）。
//! 弹出层的开闭完全交给 CPUI `popover` 管理（点击触发器开关、点击外部或 Esc 关闭）。

use cpui::accesskit::Role;
use cpui::{Align, Color, IconName, IconSource, Response, Side, Ui, Widget};

use super::{assets, page_home, QrStage, SnapAnaApp};
use crate::accounts::{account_from_cookie, account_key, is_oversea, Account};
use crate::hoyolab::GameRole;

/// 原版 `LargeAppBarButtonWidth`（100）与右列宽度（280），随系统文本缩放放大以免文字被裁剪。
const LEFT_WIDTH: f32 = 100.0;
const RIGHT_WIDTH: f32 = 280.0;
const AVATAR_SIZE: f32 = 32.0;
/// CPUI 网页控件功能请求：HoYoLAB 第三方登录、手机验证码与旅行工具都依赖内嵌网页。
const WEBVIEW_ISSUE: &str = "https://github.com/DEEIX-AI/cpui/issues/675";

/// 登录方式弹出项的选择。
enum LoginChoice {
    QrCode,
    Manual,
    /// 依赖内嵌网页控件、尚未实现的登录方式。
    Pending(String),
}

/// 右列列表项上触发的操作，在弹出层内容声明完成后统一应用。
enum AccountAction {
    SwitchAccount(String),
    SwitchRole(String),
    CopyCookie(String, String),
    RemoveAccount(String, String),
}

/// 左列的一项：图标在上、文字在下（原版 `AppBarButton`），可带右侧箭头表示还有下一级。
struct Entry {
    width: f32,
    muted: Color,
    muted_fg: Color,
    label: String,
    icon: IconSource,
    chevron: bool,
}

impl Widget for Entry {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let Entry {
            width,
            muted,
            muted_fg,
            label,
            icon,
            chevron,
        } = self;
        ui.stack()
            .w(width)
            .rounded(6)
            .hover(|s| s.bg(muted))
            .children_with_response(|ui| {
                ui.column().w_fill().py(8).gap(4).center().children(|ui| {
                    match &icon {
                        IconSource::Bitmap(b) => {
                            ui.image(b).size(24, 24);
                        }
                        IconSource::Named(name) => {
                            ui.icon(*name).size(24);
                        }
                        _ => {
                            ui.icon(IconName::Globe).size(24);
                        }
                    }
                    ui.text(&label);
                });
                if chevron {
                    ui.row()
                        .self_center()
                        .justify_self_end()
                        .pr(8)
                        .children(|ui| {
                            ui.icon(IconName::ChevronRight)
                                .size(12)
                                .text_color(muted_fg);
                        });
                }
            })
            .1
    }
}

impl SnapAnaApp {
    /// 当前凭据对应的账号。凭据不在账号列表中时（例如旧版本写入的 Cookie）按凭据临时构造，
    /// 保证弹出层与登录状态一致。
    pub(super) fn active_account(&self) -> Option<Account> {
        let cookie = self.settings.cookie.trim();
        if cookie.is_empty() {
            return None;
        }
        let id = account_key(cookie);
        self.settings
            .accounts
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .or_else(|| Some(account_from_cookie(cookie, self.settings.uid_input.trim())))
    }

    /// 把当前凭据（Cookie 与选中 UID）同步到账号列表：已有账号更新，新账号追加。
    pub(super) fn remember_active_credential(&mut self) {
        let cookie = self.settings.cookie.trim().to_string();
        if cookie.is_empty() {
            return;
        }
        let id = account_key(&cookie);
        let uid = self.settings.uid_input.trim().to_string();
        match self.settings.accounts.iter_mut().find(|a| a.id == id) {
            Some(a) => {
                a.cookie = cookie;
                a.uid = uid;
            }
            None => self.settings.accounts.push(Account {
                id,
                name: String::new(),
                cookie,
                is_oversea: is_oversea(&uid, &[]),
                roles: Vec::new(),
                uid,
                avatar_url: String::new(),
            }),
        }
    }

    /// 补全当前账号的通行证昵称与绑定角色（登录成功、查询角色后调用；空值保留原值）。
    pub(super) fn set_active_account_details(&mut self, name: &str, roles: Vec<GameRole>) {
        let id = account_key(self.settings.cookie.trim());
        let name = name.trim();
        if let Some(a) = self.settings.accounts.iter_mut().find(|a| a.id == id) {
            if !name.is_empty() {
                a.name = name.to_string();
            }
            if !roles.is_empty() {
                a.is_oversea = is_oversea(&a.uid, &roles);
                // 绑定接口不返回角色头像：合并保留已缓存的头像 URL，避免重新登录后闪回文字占位
                let mut merged = roles;
                for r in merged.iter_mut() {
                    if r.avatar_url.trim().is_empty() {
                        if let Some(old) = a.roles.iter().find(|o| o.game_uid == r.game_uid) {
                            r.avatar_url = old.avatar_url.clone();
                        }
                    }
                }
                a.roles = merged;
            }
        }
    }

    /// 把玩家概览里的社区头像 / 当前角色名片头像写回账号列表，供侧栏与弹出层持久展示。
    pub(super) fn sync_active_account_avatar(&mut self, avatar_url: &str, game_avatar_url: &str) {
        let cookie = self.settings.cookie.trim();
        if cookie.is_empty() {
            return;
        }
        let id = account_key(cookie);
        let uid = self.settings.uid_input.trim().to_string();
        let avatar = avatar_url.trim();
        let game_avatar = game_avatar_url.trim();
        let mut changed = false;
        if let Some(a) = self.settings.accounts.iter_mut().find(|a| a.id == id) {
            if !avatar.is_empty() && a.avatar_url != avatar {
                a.avatar_url = avatar.to_string();
                changed = true;
            }
            if !game_avatar.is_empty() {
                if let Some(role) = a.roles.iter_mut().find(|r| r.game_uid == uid) {
                    if role.avatar_url != game_avatar {
                        role.avatar_url = game_avatar.to_string();
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.save_settings();
        }
    }

    /// 当前账号缺少社区头像时后台独立补拉一次（不依赖玩家概览接口；失败后本次登录内不重复请求）。
    pub(super) fn ensure_active_account_avatar(&mut self, ui: &mut Ui<'_>) {
        if self.offline_mode {
            return;
        }
        // 玩家概览已带社区头像时无需单独请求（仅带战绩头像时仍需为「用户」列表补拉米游社头像）
        let has_profile_avatar = self
            .player_profile
            .as_ref()
            .is_some_and(|p| !p.avatar_url.trim().is_empty());
        if has_profile_avatar {
            return;
        }
        let Some(a) = self.active_account() else {
            return;
        };
        if !a.avatar_url.trim().is_empty() {
            return;
        }
        if self.avatar_fetch_started.as_deref() == Some(a.id.as_str()) {
            return;
        }
        self.avatar_fetch_started = Some(a.id.clone());
        self.bridge
            .start_fetch_account_avatar(ui.waker(), a.id, a.cookie, a.is_oversea);
    }

    /// 账号下角色缺少名片头像时后台补拉一次（打开账号弹出层时按需触发）。
    fn ensure_active_role_avatars(&mut self, ui: &mut Ui<'_>) {
        if self.offline_mode {
            return;
        }
        let Some(a) = self.active_account() else {
            return;
        };
        let missing: Vec<(String, bool)> = a
            .roles
            .iter()
            .filter(|r| r.avatar_url.trim().is_empty())
            .map(|r| (r.game_uid.clone(), r.region.starts_with("os_")))
            .collect();
        if missing.is_empty() {
            return;
        }
        if self.role_avatars_fetch_started.as_deref() == Some(a.id.as_str()) {
            return;
        }
        self.role_avatars_fetch_started = Some(a.id.clone());
        self.bridge
            .start_fetch_role_avatars(ui.waker(), a.id, a.cookie, missing);
    }

    /// 登录流程即将覆盖当前凭据：先把当前凭据留在账号列表，返回它的账号 id。
    pub(super) fn stash_active_credential(&mut self) -> Option<String> {
        let id = self.active_account().map(|a| a.id);
        self.remember_active_credential();
        id
    }

    /// 登录流程写入了新的活动 Cookie：同步到账号列表。与 `previous_id` 不是同一账号时，作废旧请求、
    /// 清空旧账号的界面数据；`keep_uid` 为假时连同旧 UID 与角色列表一并清除，由登录收尾重新确定。
    /// 返回账号是否发生了变化。
    pub(super) fn adopt_active_credential(
        &mut self,
        previous_id: Option<String>,
        keep_uid: bool,
    ) -> bool {
        if previous_id == self.active_account().map(|a| a.id) {
            // 同一账号重新登录：凭据已被替换，基于旧凭据发起的 Cookie 刷新不再适用
            self.cookie_refreshing = None;
            self.remember_active_credential();
            return false;
        }
        if !keep_uid {
            self.settings.uid_input.clear();
            self.manual_uid_input.clear();
            self.login_uid_options.clear();
        }
        self.invalidate_account_data();
        self.reset_account_view();
        self.remember_active_credential();
        true
    }

    /// 移除当前账号。返回 `true` 表示已退出全部账号，`false` 表示仍有其它账号并已切换过去。
    pub(super) fn remove_active_account(&mut self) -> bool {
        match self.active_account().map(|a| a.id) {
            Some(id) => self.remove_account(&id),
            None => {
                self.logout();
                true
            }
        }
    }

    /// 退出登录：清空全部凭据与账号列表。
    pub(super) fn logout(&mut self) {
        self.invalidate_account_data();
        self.cancel_login_flows();
        self.settings.cookie.clear();
        self.settings.remember_cookie = false;
        self.settings.accounts.clear();
        self.manual_cookie_input.clear();
        self.manual_uid_input.clear();
        self.settings.uid_input.clear();
        self.login_uid_options.clear();
        self.qr_account_name.clear();
        self.manual_hint = "已清除 Cookie 与绑定 UID，可重新登录。".into();
        self.qr_status_text = "凭据已清除，可重新扫码登录。".into();
        self.reset_account_view();
        self.save_settings();
    }

    fn switch_account(&mut self, id: &str) -> bool {
        let Some(a) = self.settings.accounts.iter().find(|a| a.id == id).cloned() else {
            return false;
        };
        if self.settings.cookie.trim() == a.cookie.trim()
            && self.settings.uid_input.trim() == a.uid.trim()
        {
            return false;
        }
        self.activate_account(a);
        true
    }

    fn switch_role(&mut self, uid: &str) -> bool {
        if self.settings.uid_input.trim() == uid {
            return false;
        }
        self.invalidate_account_data();
        self.settings.uid_input = uid.to_string();
        self.manual_uid_input = uid.to_string();
        self.manual_hint.clear();
        self.remember_active_credential();
        self.reset_account_view();
        self.save_settings();
        true
    }

    /// 从账号列表移除账号。返回 `true` 表示已退出全部账号。
    fn remove_account(&mut self, id: &str) -> bool {
        let active = self.active_account().map(|a| a.id);
        self.settings.accounts.retain(|a| a.id != id);
        if active.as_deref() != Some(id) {
            self.save_settings();
            return false;
        }
        // 优先切到已确定 UID 的账号，避免切换后因缺少 UID 被当成未登录
        let next = self
            .settings
            .accounts
            .iter()
            .find(|a| !a.uid.trim().is_empty())
            .or_else(|| self.settings.accounts.first())
            .cloned();
        match next {
            Some(next) => {
                self.activate_account(next);
                false
            }
            None => {
                self.logout();
                true
            }
        }
    }

    fn activate_account(&mut self, a: Account) {
        self.invalidate_account_data();
        self.cancel_login_flows();
        self.settings.cookie = a.cookie.clone();
        self.settings.uid_input = a.uid.clone();
        self.manual_cookie_input = a.cookie;
        self.manual_uid_input = a.uid;
        self.login_manual_dirty = false;
        self.login_uid_options = a.roles;
        self.reset_account_view();
        self.save_settings();
    }

    /// 取消进行中的扫码与手动登录（切换 / 移除账号时，早于切换的登录结果不应再改动凭据）。
    fn cancel_login_flows(&mut self) {
        self.stop_qr_session();
        self.login_attempt_id = self.login_attempt_id.wrapping_add(1);
        self.cookie_login_loading = false;
        self.qr_stage = QrStage::Idle;
        self.qr_status_text.clear();
        self.manual_hint.clear();
    }

    /// 使切换前发出的账号数据请求全部失效，并复位加载状态：旧批次的结果返回后会被丢弃，
    /// 不复位的话它们被丢弃后界面会一直转圈。进行中的 Cookie 刷新同样作废。
    pub(super) fn invalidate_account_data(&mut self) {
        self.account_epoch = self.bridge.bump_account_epoch();
        self.cookie_refreshing = None;
        self.roles_fetch_started = None;
        self.avatar_fetch_started = None;
        self.role_avatars_fetch_started = None;
        self.note_loading = false;
        self.game_record_loading = false;
        self.home_calendar_loading = false;
        self.home_ledger_loading = false;
        self.home_profile_loading = false;
        self.char_loading = false;
        self.sign_in_loading = false;
    }

    /// 清空上一个账号的界面数据，避免切换后短暂显示旧账号内容。
    fn reset_account_view(&mut self) {
        self.note = None;
        self.player_profile = None;
        self.sign_in_status = None;
        self.abyss_report = None;
        self.combat_report = None;
        self.hard_challenge_report = None;
        self.ledger_report = None;
        self.act_calendar = None;
        self.calendar_items.clear();
        self.char_list.clear();
        self.char_details.clear();
        self.selected_char_index = 0;
        self.home_auto_loaded_for = None;
        self.home_auto_error = None;
        self.reload_abyss_cache();
    }

    /// 左下角头像的账号弹出层：原版在触发器右侧、底边对齐展开。
    pub(super) fn render_account_popover(&mut self, ui: &mut Ui<'_>, trigger: &Response) {
        let scale = ui.theme().text_scale.max(1.0);
        let (left_w, right_w) = (LEFT_WIDTH * scale, RIGHT_WIDTH * scale);

        ui.popover(trigger)
            .side(Side::Right)
            .align(Align::End)
            .children(|ui| {
                ui.row()
                    .w(left_w + right_w + 1.0)
                    .items_stretch()
                    .children(|ui| {
                        self.render_account_actions(ui, left_w);
                        ui.vertical_separator();
                        self.render_account_lists(ui, right_w);
                    });
            });
    }

    /// 左列：登录方式、当前用户、旅行工具、刷新 Cookie。
    fn render_account_actions(&mut self, ui: &mut Ui<'_>, width: f32) {
        let theme = ui.theme();
        let (muted, muted_fg) = (theme.muted, theme.muted_foreground);
        ui.column().w(width).py(2).gap(2).children(|ui| {
            // 米游社：扫码登录 / 手机验证码 / 手动输入
            let miyoushe = Self::entry(
                ui,
                width,
                muted,
                muted_fg,
                "米游社",
                assets::icon_source("thirdparty:miyoushe"),
                true,
            );
            let mut choice = None;
            ui.popover(&miyoushe).side(Side::Right).children(|ui| {
                if ui.menu_item("扫码登录").icon(IconName::Camera).clicked() {
                    choice = Some(LoginChoice::QrCode);
                }
                if ui
                    .menu_item("手机验证码")
                    .icon(IconName::Smartphone)
                    .clicked()
                {
                    choice = Some(LoginChoice::Pending("手机验证码登录".into()));
                }
                if ui.menu_item("手动输入").icon(IconName::Plus).clicked() {
                    choice = Some(LoginChoice::Manual);
                }
            });
            if let Some(choice) = choice {
                ui.close_popover();
                self.apply_login_choice(ui, choice);
            }

            // HoYoLAB：第三方登录 / 账密登录 / 手动输入
            let hoyolab = Self::entry(
                ui,
                width,
                muted,
                muted_fg,
                "HoYoLAB",
                assets::icon_source("thirdparty:hoyolab"),
                true,
            );
            let mut choice = None;
            ui.popover(&hoyolab).side(Side::Right).children(|ui| {
                for (label, key) in [
                    ("Google", "thirdparty:google"),
                    ("Apple", "thirdparty:apple"),
                    ("Facebook", "thirdparty:facebook"),
                    ("Twitter", "thirdparty:twitter"),
                ] {
                    if ui.menu_item(label).icon(assets::icon_source(key)).clicked() {
                        choice = Some(LoginChoice::Pending(format!("HoYoLAB {label} 登录")));
                    }
                }
                if ui.menu_item("账密登录").icon(IconName::User).clicked() {
                    choice = Some(LoginChoice::Pending("HoYoLAB 账密登录".into()));
                }
                if ui.menu_item("手动输入").icon(IconName::Plus).clicked() {
                    choice = Some(LoginChoice::Manual);
                }
            });
            if let Some(choice) = choice {
                ui.close_popover();
                self.apply_login_choice(ui, choice);
            }

            ui.separator();
            ui.text("当前用户")
                .font_semibold()
                .text_align(Align::Center)
                .w_fill();
            if Self::entry(
                ui,
                width,
                muted,
                muted_fg,
                "旅行工具",
                IconSource::Named(IconName::Share),
                false,
            )
            .clicked()
            {
                Self::toast_webview_pending(ui, "旅行工具");
            }
            if Self::entry(
                ui,
                width,
                muted,
                muted_fg,
                "刷新 Cookie",
                IconSource::Named(IconName::Refresh),
                false,
            )
            .clicked()
            {
                self.refresh_active_cookie(ui);
            }
        });
    }

    /// 左列的一项，在无障碍树中作为按钮暴露；放置后返回其响应，供子菜单或点击判断使用。
    fn entry(
        ui: &mut Ui<'_>,
        width: f32,
        muted: Color,
        muted_fg: Color,
        label: &str,
        icon: IconSource,
        chevron: bool,
    ) -> Response {
        ui.add(Entry {
            width,
            muted,
            muted_fg,
            label: label.to_string(),
            icon,
            chevron,
        })
        .aria_role(Role::Button)
        .aria_label(label)
        .response()
    }

    fn apply_login_choice(&mut self, ui: &mut Ui<'_>, choice: LoginChoice) {
        match choice {
            LoginChoice::QrCode => {
                self.login_request_tab = Some(0);
                ui.open_dialog("hoyolab-login");
            }
            LoginChoice::Manual => {
                self.login_request_tab = Some(1);
                ui.open_dialog("hoyolab-login");
            }
            LoginChoice::Pending(what) => Self::toast_webview_pending(ui, &what),
        }
    }

    /// 依赖内嵌网页控件的功能：保留入口，点击说明现状并指向已提交的功能请求。
    fn toast_webview_pending(ui: &mut Ui<'_>, what: &str) {
        ui.toast(format_args!("{what}暂未实现"))
            .description(format!(
                "需要内嵌网页控件，已向 CPUI 提交功能请求：{WEBVIEW_ISSUE}"
            ))
            .warning();
    }

    fn refresh_active_cookie(&mut self, ui: &mut Ui<'_>) {
        let Some(a) = self.active_account() else {
            ui.toast("请先登录米游社账号").warning();
            return;
        };
        if self.offline_mode {
            ui.toast("离线模式下无法刷新 Cookie").warning();
            return;
        }
        if self.cookie_refreshing.is_some() {
            ui.toast("正在刷新 Cookie…").primary();
            return;
        }
        self.cookie_refreshing = Some(a.id.clone());
        self.bridge
            .start_refresh_cookie(ui.waker(), a.id, a.cookie, a.is_oversea);
        ui.toast("正在刷新 Cookie…").primary();
    }

    /// 右列：角色与用户列表；未登录时显示「请先登录」。
    fn render_account_lists(&mut self, ui: &mut Ui<'_>, width: f32) {
        let theme = ui.theme();
        let (accent, muted) = (theme.accent, theme.muted);
        let active = self.active_account();
        let mut users = self.settings.accounts.clone();
        if let Some(a) = &active {
            if !users.iter().any(|u| u.id == a.id) {
                users.push(a.clone());
            }
        }
        let mut actions: Vec<AccountAction> = Vec::new();
        // 角色列表为空（本次运行尚未登录过该账号）时后台补查一次；
        // 已发起过补查的账号不重复发起，失败后由用户重新登录获取
        if let Some(a) = &active {
            if a.roles.is_empty()
                && !self.offline_mode
                && self.roles_fetch_started.as_deref() != Some(a.id.as_str())
            {
                self.roles_fetch_started = Some(a.id.clone());
                self.bridge.start_fetch_roles(
                    ui.waker(),
                    a.id.clone(),
                    a.cookie.clone(),
                    a.is_oversea,
                );
            }
        }
        self.ensure_active_account_avatar(ui);
        self.ensure_active_role_avatars(ui);
        let active_avatar = active
            .as_ref()
            .map(|a| a.avatar_url.clone())
            .unwrap_or_default();
        ui.column().w(width).p(8).gap(6).children(|ui| {
            if active.is_none() {
                ui.column().w_fill().h(120.0).center().children(|ui| {
                    ui.text("请先登录")
                        .text_size(theme.font_size_heading)
                        .muted();
                });
                return;
            }
            ui.text("角色").font_semibold().w_fill();
            let roles = active
                .as_ref()
                .map(|a| a.roles.as_slice())
                .unwrap_or_default();
            if roles.is_empty() {
                ui.text("暂无角色数据，重新登录可获取账号绑定的游戏角色")
                    .text_sm()
                    .muted()
                    .w_fill();
            }
            let uid = self.settings.uid_input.trim();
            for role in roles {
                if Self::role_row(
                    ui,
                    role,
                    role.game_uid == uid,
                    accent,
                    muted,
                    &active_avatar,
                )
                .clicked()
                {
                    actions.push(AccountAction::SwitchRole(role.game_uid.clone()));
                }
            }
            ui.text("用户").font_semibold().w_fill();
            let active_id = active.as_ref().map(|a| a.id.as_str());
            for account in &users {
                let selected = active_id == Some(account.id.as_str());
                let response = Self::user_row(ui, account, selected, accent, muted, &mut actions);
                if response.clicked() {
                    actions.push(AccountAction::SwitchAccount(account.id.clone()));
                }
            }
        });
        for action in actions {
            self.apply_account_action(ui, action);
        }
    }

    /// 选中项左侧的蓝色竖条（原版 ListView 选择指示器）；未选中时占位保持对齐。
    fn selection_bar(ui: &mut Ui<'_>, selected: bool, accent: Color) {
        ui.column()
            .w(3)
            .h(20)
            .rounded(2)
            .bg(if selected { accent } else { accent.alpha(0.0) })
            .children(|_| {});
    }

    fn role_row(
        ui: &mut Ui<'_>,
        role: &GameRole,
        selected: bool,
        accent: Color,
        muted: Color,
        fallback_avatar_url: &str,
    ) -> Response {
        let nickname = role.nickname.trim();
        let region = if role.region_name.trim().is_empty() {
            page_home::server_display_name(&role.game_uid)
        } else {
            role.region_name.trim()
        };
        ui.row()
            .w_fill()
            .items_center()
            .gap(10)
            .px(8)
            .py(8)
            .rounded(6)
            .bg(if selected { muted } else { muted.alpha(0.0) })
            .hover(|s| if selected { s } else { s.bg(muted) })
            .children_with_response(|ui| {
                Self::selection_bar(ui, selected, accent);
                // 原版角色头像底色 #FFDAB79B；优先角色名片头像，其次账号社区头像，均无时显示昵称缩写
                let role_avatar = if role.avatar_url.trim().is_empty() {
                    fallback_avatar_url
                } else {
                    role.avatar_url.as_str()
                };
                Self::round_avatar(
                    ui,
                    if nickname.is_empty() { "?" } else { nickname },
                    role_avatar,
                    AVATAR_SIZE,
                    Some(Color::hex(0xdab79b)),
                );
                ui.column().w_fill().min_w(0).gap(2).children(|ui| {
                    ui.text(nickname).w_fill().truncate();
                    ui.text(format!("{region} | Lv.{}", role.level))
                        .text_sm()
                        .muted()
                        .w_fill()
                        .truncate();
                });
            })
            .1
    }

    fn user_row(
        ui: &mut Ui<'_>,
        account: &Account,
        selected: bool,
        accent: Color,
        muted: Color,
        actions: &mut Vec<AccountAction>,
    ) -> Response {
        let name = account.display_name();
        ui.row()
            .w_fill()
            .items_center()
            .gap(10)
            .px(8)
            .py(8)
            .rounded(6)
            .bg(if selected { muted } else { muted.alpha(0.0) })
            .hover(|s| if selected { s } else { s.bg(muted) })
            .children_with_response(|ui| {
                Self::selection_bar(ui, selected, accent);
                Self::round_avatar(ui, &name, &account.avatar_url, AVATAR_SIZE, None);
                ui.text(&name).w_fill().truncate();
                if account.is_oversea {
                    ui.text("HoYoLAB").text_sm().muted();
                }
                if ui
                    .button("")
                    .ghost()
                    .small()
                    .icon(IconName::Copy)
                    .icon_only()
                    .aria_label(format_args!("复制 {name} 的 Cookie"))
                    .tooltip("复制 Cookie")
                    .clicked()
                {
                    actions.push(AccountAction::CopyCookie(
                        name.clone(),
                        account.cookie.clone(),
                    ));
                }
                if ui
                    .button("")
                    .ghost()
                    .small()
                    .icon(IconName::Trash)
                    .icon_only()
                    .aria_label(format_args!("移除用户 {name}"))
                    .tooltip("移除用户")
                    .clicked()
                {
                    actions.push(AccountAction::RemoveAccount(
                        account.id.clone(),
                        name.clone(),
                    ));
                }
            })
            .1
    }

    /// 圆形头像：有已缓存的网络头像则显示图片，否则回退到昵称缩写（可指定底色）。
    fn round_avatar(ui: &mut Ui<'_>, label: &str, url: &str, size: f32, bg: Option<Color>) {
        let bmp = if url.trim().starts_with("http") {
            crate::ui::load_icon_cached(ui, url.trim())
        } else {
            None
        };
        if let Some(bmp) = bmp {
            ui.avatar(label).size(size).image(&bmp);
        } else if let Some(bg) = bg {
            ui.avatar(label).size(size).bg(bg);
        } else {
            ui.avatar(label).size(size);
        }
    }

    fn apply_account_action(&mut self, ui: &mut Ui<'_>, action: AccountAction) {
        match action {
            AccountAction::SwitchAccount(id) => {
                if self.switch_account(&id) {
                    ui.toast("已切换账号").success();
                }
            }
            AccountAction::SwitchRole(uid) => {
                if self.switch_role(&uid) {
                    ui.toast("已切换角色").success();
                }
            }
            AccountAction::CopyCookie(name, cookie) => {
                ui.copy_text(cookie);
                ui.toast(format_args!("用户 [{name}] 的 Cookie 复制成功"))
                    .success();
            }
            AccountAction::RemoveAccount(id, name) => {
                self.remove_account(&id);
                ui.toast(format_args!("用户 [{name}] 成功移除")).success();
            }
        }
    }
}
