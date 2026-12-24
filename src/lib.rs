//! Snap.Hutao.Rust — 胡桃工具箱的 Rust + CPUI 原生重写。
//!
//! 保留原项目（Snap Hutao Remastered）的核心工作流：
//! 祈愿记录抓取与统计、UIGF 导入导出、Unity 启动参数配置、实时便笺（DS v2 签名）。
//! 原项目的内存写入（解锁帧率、改 FOV）等高风险行为在 Rust 版中有意不实现。

pub mod background;
pub mod config;
pub mod dailynote;
pub mod demo;
pub mod error;
pub mod gacha;
pub mod launcher;
pub mod models;
pub mod storage;
pub mod ui;
pub mod uigf;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_NAME: &str = "Snap Hutao · 胡桃工具箱 (Rust)";
pub const EXPORT_APP: &str = "Snap Hutao Rust";
