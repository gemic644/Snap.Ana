//! 内嵌原版导航与卡片图标（来自 Snap.Hutao.Remastered 仓库 `Resource/Navigation` 与 `Resource/Icon`，MIT 许可）。

use std::collections::HashMap;
use std::sync::OnceLock;

use cpui::{Bitmap, IconSource, Ui};

fn decode_png(bytes: &[u8]) -> Option<Bitmap> {
    Bitmap::from_png(bytes).ok()
}

struct Assets {
    map: HashMap<&'static str, Option<Bitmap>>,
}

fn assets() -> &'static Assets {
    static A: OnceLock<Assets> = OnceLock::new();
    A.get_or_init(|| {
        let mut map = HashMap::new();
        let pairs: &[(&str, &[u8])] = &[
            (
                "nav:home",
                include_bytes!("../../assets/nav/Announcement.png"),
            ),
            (
                "nav:passport",
                include_bytes!("../../assets/nav/Passport.png"),
            ),
            (
                "nav:feedback",
                include_bytes!("../../assets/nav/Feedback.png"),
            ),
            ("nav:plugin", include_bytes!("../../assets/nav/Plugin.png")),
            (
                "nav:launch",
                include_bytes!("../../assets/nav/LaunchGame.png"),
            ),
            ("nav:gacha", include_bytes!("../../assets/nav/GachaLog.png")),
            (
                "nav:achievement",
                include_bytes!("../../assets/nav/Achievement.png"),
            ),
            (
                "nav:dailynote",
                include_bytes!("../../assets/nav/DailyNote.png"),
            ),
            (
                "nav:avatar",
                include_bytes!("../../assets/nav/AvatarProperty.png"),
            ),
            (
                "nav:backpack",
                include_bytes!("../../assets/nav/Backpack.png"),
            ),
            (
                "nav:cultivation",
                include_bytes!("../../assets/nav/Cultivation.png"),
            ),
            (
                "nav:abyss",
                include_bytes!("../../assets/nav/SpiralAbyss.png"),
            ),
            (
                "nav:role_combat",
                include_bytes!("../../assets/nav/RoleCombat.png"),
            ),
            (
                "nav:hard_challenge",
                include_bytes!("../../assets/nav/HardChallenge.png"),
            ),
            (
                "nav:wiki_avatar",
                include_bytes!("../../assets/nav/WikiAvatar.png"),
            ),
            (
                "nav:wiki_weapon",
                include_bytes!("../../assets/nav/WikiWeapon.png"),
            ),
            (
                "nav:wiki_monster",
                include_bytes!("../../assets/nav/WikiMonster.png"),
            ),
            (
                "nav:checkin",
                include_bytes!("../../assets/nav/CheckIn.png"),
            ),
            (
                "nav:database",
                include_bytes!("../../assets/nav/Database.png"),
            ),
            (
                "nav:documentation",
                include_bytes!("../../assets/nav/Documentation.png"),
            ),
            (
                "nav:primogem",
                include_bytes!("../../assets/nav/primogem.png"),
            ),
            (
                "nav:item210",
                include_bytes!("../../assets/nav/item_210.png"),
            ),
            (
                "nav:item211",
                include_bytes!("../../assets/nav/item_211.png"),
            ),
            (
                "nav:item231",
                include_bytes!("../../assets/nav/item_231.png"),
            ),
            (
                "nav:item106",
                include_bytes!("../../assets/nav/item_106.png"),
            ),
            (
                "nav:diary_logo",
                include_bytes!("../../assets/nav/diary_logo.png"),
            ),
            (
                "nav:abyss_star",
                include_bytes!("../../assets/nav/abyss_star.png"),
            ),
            (
                "q:5",
                include_bytes!("../../assets/nav/UI_QUALITY_ORANGE.png"),
            ),
            (
                "q:4",
                include_bytes!("../../assets/nav/UI_QUALITY_PURPLE.png"),
            ),
            (
                "q:3",
                include_bytes!("../../assets/nav/UI_QUALITY_BLUE.png"),
            ),
            (
                "q:2",
                include_bytes!("../../assets/nav/UI_QUALITY_GREEN.png"),
            ),
            (
                "q:1",
                include_bytes!("../../assets/nav/UI_QUALITY_WHITE.png"),
            ),
            (
                "brand:anastasya",
                include_bytes!("../../assets/brand/hutao_avatar.png"),
            ),
            ("brand:logo", include_bytes!("../../assets/icon.png")),
            // 原神游戏图标：与原版 `IconGame` 同源（米哈游启动器 CDN 的启动页游戏图标）
            (
                "game:icon",
                include_bytes!("../../assets/brand/game_icon.png"),
            ),
            // 账号弹出层的登录方式图标（原版 `Resource/ThirdParty`，MIT 许可）
            (
                "thirdparty:miyoushe",
                include_bytes!("../../assets/thirdparty/miyoushe128.png"),
            ),
            (
                "thirdparty:hoyolab",
                include_bytes!("../../assets/thirdparty/hoyolab128.png"),
            ),
            (
                "thirdparty:google",
                include_bytes!("../../assets/thirdparty/Google.png"),
            ),
            (
                "thirdparty:apple",
                include_bytes!("../../assets/thirdparty/Apple.png"),
            ),
            (
                "thirdparty:facebook",
                include_bytes!("../../assets/thirdparty/Facebook.png"),
            ),
            (
                "thirdparty:twitter",
                include_bytes!("../../assets/thirdparty/Twitter.png"),
            ),
        ];
        for &(key, bytes) in pairs {
            map.insert(key, decode_png(bytes));
        }
        Assets { map }
    })
}

pub fn bitmap(key: &str) -> Option<Bitmap> {
    assets().map.get(key).cloned().flatten()
}

pub fn icon_source(key: &str) -> IconSource {
    match bitmap(key) {
        Some(b) => IconSource::Bitmap(b),
        None => IconSource::Named(cpui::IconName::Star),
    }
}

/// 在容器中放置一个带内嵌 PNG 图片的固定尺寸方块（例如 24×24 导航图标）。
pub fn nav_img(ui: &mut Ui<'_>, key: &str, size: f32) {
    if let Some(b) = bitmap(key) {
        ui.image(&b).size(size, size);
    } else {
        ui.icon(cpui::IconName::Circle).size(size);
    }
}

/// 在 32×32 圆底容器中绘制用户头像：
/// 优先米游社社区头像 `avatar_url`；其未返回或尚未下载完成时先用战绩头像 `fallback_avatar_url`；
/// 若都不存在，离线演示模式（`demo_fallback`）使用内嵌角色头像，登录态兜底为品牌圆底，未登录为默认用户图标。
pub fn user_avatar(
    ui: &mut Ui<'_>,
    avatar_url: &str,
    fallback_avatar_url: &str,
    fallback_brand: bool,
    demo_fallback: bool,
) {
    let primary = if avatar_url.starts_with("http") {
        crate::ui::load_icon_cached(ui, avatar_url)
    } else {
        None
    };
    let fallback = if primary.is_none() && fallback_avatar_url.starts_with("http") {
        crate::ui::load_icon_cached(ui, fallback_avatar_url)
    } else {
        None
    };

    if primary.is_none() && fallback.is_none() && demo_fallback {
        if let Some(bmp) = bitmap("brand:anastasya") {
            ui.container(
                cpui::Style::column()
                    .w(32)
                    .h(32)
                    .center()
                    .rounded(16)
                    .overflow_hidden()
                    .bg(cpui::Color::hex(0xdab79b)),
            )
            .children(|ui| {
                ui.image(&bmp).size(32, 32);
            });
            return;
        }
    }

    if let Some(bmp) = primary.or(fallback) {
        ui.container(
            cpui::Style::column()
                .w(32)
                .h(32)
                .center()
                .rounded(16)
                .overflow_hidden()
                .bg(ui.theme().muted),
        )
        .children(|ui| {
            ui.image(&bmp).size(32, 32);
        });
        return;
    }

    let avatar_bg = if fallback_brand {
        cpui::Color::hex(0xdab79b)
    } else {
        ui.theme().muted
    };
    ui.column()
        .w(32)
        .h(32)
        .center()
        .rounded(16)
        .bg(avatar_bg)
        .children(|ui| {
            if fallback_brand {
                if let Some(b) = bitmap("brand:logo") {
                    ui.image(&b).size(28, 28);
                }
            } else {
                let fg = ui.theme().muted_foreground;
                ui.icon(cpui::IconName::User).size(18).text_color(fg);
            }
        });
}

/// 低负载加载指示器：替代 `ui.spinner()`。
/// CPUI 原生 `spinner` 每帧设置 `repaint = true`，强制窗口以显示器刷新率全量重绘；
/// 在软件渲染的桌面窗口上，后台加载期间会挤占大量 CPU 并拖慢弹窗动画。
/// 这里改为每 120ms 一次的定时重绘，且在登录弹窗打开期间静止，让弹窗完全流畅。
pub fn loading_spinner(ui: &mut Ui<'_>, size: f32) {
    let theme = ui.theme();
    let color = theme.muted_foreground;
    let modal_open = ui.is_dialog_open("hoyolab-login");
    let step = if modal_open {
        0usize
    } else {
        let elapsed_ms = ui.elapsed().as_millis();
        (elapsed_ms / 120) as usize % 12
    };
    ui.canvas(size, size).pointer_events_none().paint(move |p| {
        let c = size / 2.0;
        for i in 0..12 {
            let angle = i as f32 / 12.0 * std::f32::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            let at = |r: f32| (c + r * cos, c + r * sin);
            let age = (step + 12 - i) % 12;
            let alpha = 1.0 - age as f32 / 12.0 * 0.8;
            p.line(
                at(size * 0.24),
                at(size * 0.46),
                size * 0.1,
                color.alpha(alpha),
            );
        }
    });
    if !modal_open {
        ui.request_repaint_after(std::time::Duration::from_millis(120));
    }
}

/// 放置带品质色圆角边框的物品/角色图标（复刻原版 `ItemIcon` 控件效果）。
pub fn quality_icon(ui: &mut Ui<'_>, inner: IconSource, quality: u32, box_size: f32) {
    let bg = match quality {
        5 => cpui::Color::hex(0xd6a256),
        4 => cpui::Color::hex(0x9b82c4),
        3 => cpui::Color::hex(0x5b94cc),
        _ => cpui::Color::hex(0xc8c8c8),
    };
    ui.column()
        .w(box_size)
        .h(box_size)
        .center()
        .rounded(5)
        .bg(bg)
        .children(|ui| match inner {
            IconSource::Bitmap(bmp) => {
                ui.image(&bmp).size(box_size - 3.0, box_size - 3.0);
            }
            _ => {
                ui.icon(cpui::IconName::Star).size(box_size * 0.55);
            }
        });
}

/// 从网络 URL 获取已缓存图片，并放入固定大小容器中（找不到时显示占位底色）。
pub fn remote_image(ui: &mut Ui<'_>, url: &str, w: f32, h: f32, fallback_color: u32) {
    if !url.is_empty() {
        if let Some(bmp) = crate::ui::load_icon_cached(ui, url) {
            ui.image(&bmp).size(w, h);
            return;
        }
    }
    ui.column()
        .w(w)
        .h(h)
        .center()
        .rounded(5)
        .bg(cpui::Color::hex(fallback_color))
        .children(|ui| {
            ui.icon(cpui::IconName::Image)
                .size((w.min(h) * 0.4).max(12.0))
                .text_color(cpui::Color::hex(0x999999));
        });
}

/// 圣遗物 / 材料小图标 URL。
pub fn material_icon_url(id: u32) -> String {
    format!("https://enka.network/ui/UI_ItemIcon_{}.png", id)
}
