//! Snap.Ana — 胡桃工具箱的 Rust + CPUI 完整重写。
//!
//! 覆盖 Snap.Hutao.Remastered 的核心游戏工具箱能力，包括：
//! 祈愿记录与 UIGF、深渊 / 幻想真境剧诗 / 幽境危战 / 札记、角色面板与圣遗物评分、
//! 成就（UIAF）与背包（UIIF）、每日签到、图鉴与养成计算、公告与扫码登录，
//! 以及 UnlockerIsland 注入解锁（解锁帧率、FOV、去雾等）。

pub mod account;
pub mod accounts;
pub mod announcement;
pub mod background;
pub mod community;
pub mod config;
pub mod cultivation;
pub mod dailynote;
pub mod demo;
pub mod error;
pub mod feedback;
pub mod gacha;
pub mod game_record;
pub mod hoyolab;
pub mod injector;
pub mod interchange;
pub mod launcher;
pub mod logger;
pub mod metadata;
pub mod models;
pub mod plugins;
pub mod qrcode_login;
pub mod reliquary_score;
pub mod signin;
pub mod storage;
pub mod ui;
pub mod uigf;
pub mod updater;
pub mod yae;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_NAME: &str = "Snap.Ana · 安娜丝塔夏工具箱";
pub const EXPORT_APP: &str = "Snap.Ana";
