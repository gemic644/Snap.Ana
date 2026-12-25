//! 基于 `cargo-packager` + `cargo-packager-updater` 的自动更新模块。
//!
//! - 打包由 `cargo-packager` 生成 NSIS 安装包并使用 minisign 密钥签名（`.sig`）；
//! - 客户端通过 `cargo-packager-updater` 请求更新清单 JSON（支持 GitHub Releases 固定地址），
//!   比较语义化版本后，下载安装包并使用内置公钥验签，通过后以被动模式运行 NSIS 安装并自动重启。
//!
//! 注意：`cargo-packager-updater` 的安装器启动后会直接结束当前进程（`std::process::exit(0)`）
//! 以便安装器替换正在运行的可执行文件，因此只能在后台线程调用安装，不能在 UI 线程调用。

use std::time::Duration;

use cargo_packager_updater::{
    semver::Version, Config, UpdateFormat, UpdaterBuilder, WindowsUpdateInstallMode,
};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

/// minisign 公钥（base64 编码的 minisign public key box），与 GitHub Secrets 中的私钥配对。
/// 私钥绝不写入代码仓库，只存放在 GitHub Secrets（`CARGO_PACKAGER_SIGN_PRIVATE_KEY`）。
pub const UPDATER_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEJFOTZDQzg0QTFBRkZBRDkKUldUWitxK2hoTXlXdm5qOUhqY05nWHAxR0hxcUdEUXAyWFhaUEJZZVlUOXhldC9iQkZyOU15TW0K";

/// 默认更新清单端点：GitHub Releases `latest` 固定地址下的 `latest.json`。
/// 每次发布 Release 时工作流会生成并上传与当前版本对应的 `latest.json` 与 NSIS 安装包。
pub const DEFAULT_UPDATE_ENDPOINT: &str =
    "https://github.com/gemic644/Snap.Ana/releases/latest/download/latest.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvailableUpdate {
    pub current_version: String,
    pub version: String,
    pub notes: Option<String>,
    pub download_url: String,
}

/// 构造打包更新器实例（统一配置入口与超时）。
pub fn build_updater(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
) -> AppResult<cargo_packager_updater::Updater> {
    let ver = Version::parse(current_version.trim_start_matches('v')).map_err(|e| {
        AppError::InvalidInput(format!("当前版本号解析失败 '{current_version}': {e}"))
    })?;
    let endpoint_url = endpoint
        .parse()
        .map_err(|e| AppError::InvalidInput(format!("更新地址无效 '{endpoint}': {e}")))?;
    let config = Config {
        endpoints: vec![endpoint_url],
        pubkey: pubkey.to_string(),
        windows: Some(cargo_packager_updater::WindowsConfig {
            install_mode: Some(WindowsUpdateInstallMode::Passive),
            installer_args: None,
        }),
    };
    UpdaterBuilder::new(ver, config)
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| AppError::InvalidInput(format!("初始化更新器失败：{e}")))
}

/// 同步检查更新（应在后台线程调用）。
pub fn check_for_update(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
) -> AppResult<Option<AvailableUpdate>> {
    let updater = build_updater(endpoint, pubkey, current_version)?;
    match updater.check() {
        Ok(Some(u)) => {
            if u.format.to_string() != UpdateFormat::Nsis.to_string() {
                return Err(AppError::InvalidInput(format!(
                    "远端发布包格式为 {}，当前客户端仅支持 nsis 安装包更新",
                    u.format
                )));
            }
            Ok(Some(AvailableUpdate {
                current_version: u.current_version,
                version: u.version,
                notes: u.body,
                download_url: u.download_url.to_string(),
            }))
        }
        Ok(None) => Ok(None),
        Err(cargo_packager_updater::Error::ReleaseNotFound) => {
            // 远端 latest.json 尚未上传（例如旧版本发布早于自动更新功能上线）视为没有可用更新
            Ok(None)
        }
        Err(e) => Err(AppError::Network(format!("检查更新失败：{e}"))),
    }
}

/// 下载、验签并安装更新。
///
/// `on_progress(downloaded, total)` 回调用于向 UI 报告下载进度。
/// **重要**：验签成功进入安装后，安装器启动会调用 `std::process::exit(0)` 退出当前进程。
/// 内部实现：检查更新并下载通过 minisign 签名验证的字节流。
fn fetch_and_verify_internal(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
    expected_version: &str,
    on_progress: impl Fn(u64, Option<u64>) + 'static,
) -> AppResult<Vec<u8>> {
    let updater = build_updater(endpoint, pubkey, current_version)?;
    let update = updater
        .check()
        .map_err(|e| AppError::Network(format!("安装前再次检查更新失败：{e}")))?
        .ok_or_else(|| AppError::InvalidInput("未找到可安装的更新版本".into()))?;

    if !expected_version.is_empty()
        && update.version.trim_start_matches('v') != expected_version.trim_start_matches('v')
    {
        return Err(AppError::InvalidInput(format!(
            "目标版本已变化（当前远端为 {}），请重新点击检查更新",
            update.version
        )));
    }

    // download_extended 内部已调用 minisign_verify 用公钥验证安装包签名，验证失败返回 Err 拒绝安装
    let downloaded = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let dl_clone = std::sync::Arc::clone(&downloaded);
    update
        .download_extended(
            move |chunk, total| {
                let sum = dl_clone.fetch_add(chunk as u64, std::sync::atomic::Ordering::Relaxed)
                    + chunk as u64;
                on_progress(sum, total);
            },
            || {},
        )
        .map_err(|e| AppError::InvalidInput(format!("更新包下载或签名校验失败（已阻止安装）：{e}")))
}

pub fn download_and_install_update(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
    expected_version: &str,
    on_progress: impl Fn(u64, Option<u64>) + Send + 'static,
) -> AppResult<()> {
    // 单次 check 获取 Update 对象后直接下载、验签并安装，避免二次请求不一致。
    let updater = build_updater(endpoint, pubkey, current_version)?;
    let update = updater
        .check()
        .map_err(|e| AppError::Network(format!("安装前再次检查更新失败：{e}")))?
        .ok_or_else(|| AppError::InvalidInput("未找到可安装的更新版本".into()))?;

    if !expected_version.is_empty()
        && update.version.trim_start_matches('v') != expected_version.trim_start_matches('v')
    {
        return Err(AppError::InvalidInput(format!(
            "目标版本已变化，请重新检查更新"
        )));
    }

    let downloaded = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let dl_clone = std::sync::Arc::clone(&downloaded);
    let bytes = update
        .download_extended(
            move |chunk, total| {
                let sum = dl_clone.fetch_add(chunk as u64, std::sync::atomic::Ordering::Relaxed)
                    + chunk as u64;
                on_progress(sum, total);
            },
            || {},
        )
        .map_err(|e| {
            AppError::InvalidInput(format!("更新包下载或签名校验失败（已阻止安装）：{e}"))
        })?;

    // 安装器启动后内部会 std::process::exit(0) 结束当前进程
    update
        .install(bytes)
        .map_err(|e| AppError::InvalidInput(format!("启动安装程序失败：{e}")))
}

/// 仅下载并用 minisign 公钥校验签名（不执行安装、不退出进程），返回校验通过的安装包字节。
pub fn download_verified_update_bytes(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
    expected_version: &str,
    on_progress: impl Fn(u64, Option<u64>) + 'static,
) -> AppResult<Vec<u8>> {
    fetch_and_verify_internal(
        endpoint,
        pubkey,
        current_version,
        expected_version,
        on_progress,
    )
}
