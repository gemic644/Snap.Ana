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
