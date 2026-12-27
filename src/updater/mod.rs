//! 基于 `cargo-packager` + `cargo-packager-updater` 的自动更新模块。
//!
//! - 打包由 `cargo-packager` 生成 NSIS 安装包并使用 minisign 密钥签名（`.sig`）；
//! - 客户端通过 `cargo-packager-updater` 请求更新清单 JSON（GitHub Releases 固定地址），
//!   比较语义化版本后，下载安装包并使用内置公钥验签，通过后以被动模式运行 NSIS 安装并自动重启。
//!
//! 注意：`cargo-packager-updater` 的安装器启动后会直接结束当前进程（`std::process::exit(0)`）
//! 以便安装器替换正在运行的可执行文件，因此只能在后台线程调用安装，不能在 UI 线程调用。

use std::time::Duration;

use cargo_packager_updater::{
    semver::Version, Config, Update, UpdateFormat, UpdaterBuilder, WindowsUpdateInstallMode,
};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

/// minisign 公钥（base64 编码的 minisign public key box），与 Config Workers 中工作区 `Snap.Ana` 的
/// `CARGO_PACKAGER_SIGN_PRIVATE_KEY` 私钥配对。
/// 私钥绝不写入代码仓库，只存放在 Config Workers 配置中心。
pub const UPDATER_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEJFOTZDQzg0QTFBRkZBRDkKUldUWitxK2hoTXlXdm5qOUhqY05nWHAxR0hxcUdEUXAyWFhaUEJZZVlUOXhldC9iQkZyOU15TW0K";

/// 默认更新清单端点：GitHub Releases `latest` 固定地址下的 `latest.json`。
/// 每次发布 Release 时工作流会生成并上传与当前版本对应的 `latest.json` 与 NSIS 安装包。
pub const DEFAULT_UPDATE_ENDPOINT: &str =
    "https://github.com/gemic644/Snap.Ana/releases/latest/download/latest.json";

/// 检查更新（拉取几 KB 的 JSON）使用的超时。
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
/// 下载安装包（约 7 MB，慢速网络可能需要数十秒）使用的超时。
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvailableUpdate {
    pub current_version: String,
    pub version: String,
    pub notes: Option<String>,
    pub download_url: String,
}

/// 将错误及其 `source()` 链展开成可读文本，避免只显示表层信息（例如仅 "request or response body error"）。
fn err_chain(err: &dyn std::error::Error) -> String {
    let mut out = err.to_string();
    let mut source = err.source();
    while let Some(src) = source {
        let msg = src.to_string();
        if !out.contains(&msg) {
            out.push_str(": ");
            out.push_str(&msg);
        }
        source = src.source();
    }
    out
}

/// 构造更新器实例（统一配置入口与超时）。
fn build_updater(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
    timeout: Duration,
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
        .timeout(timeout)
        .build()
        .map_err(|e| AppError::InvalidInput(format!("初始化更新器失败：{e}")))
}

/// 同步检查更新（应在后台线程调用）。返回 `Ok(None)` 表示当前已是最新版本。
pub fn check_for_update(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
) -> AppResult<Option<AvailableUpdate>> {
    let updater = build_updater(endpoint, pubkey, current_version, CHECK_TIMEOUT)?;
    // 对瞬时网络抖动（如 GitHub 握手 EOF）做一次重试
    let mut last_err = None;
    for attempt in 0..2 {
        match updater.check() {
            Ok(Some(u)) => {
                if u.format.to_string() != UpdateFormat::Nsis.to_string() {
                    return Err(AppError::InvalidInput(format!(
                        "远端发布包格式为 {}，当前客户端仅支持 nsis 安装包更新",
                        u.format
                    )));
                }
                return Ok(Some(AvailableUpdate {
                    current_version: u.current_version,
                    version: u.version,
                    notes: u.body,
                    download_url: u.download_url.to_string(),
                }));
            }
            Ok(None) => return Ok(None),
            Err(cargo_packager_updater::Error::ReleaseNotFound) => {
                // 远端 latest.json 不存在或无可用发布（如 404）时视为没有更新
                return Ok(None);
            }
            Err(e) => {
                last_err = Some(e);
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(600));
                }
            }
        }
    }
    Err(AppError::Network(err_chain(
        &last_err.expect("retry loop records last error"),
    )))
}

/// 检查目标版本并下载通过 minisign 公钥验签的安装包字节流。
fn check_and_download_verified(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
    expected_version: &str,
    on_progress: impl Fn(u64, Option<u64>) + 'static,
) -> AppResult<(Update, Vec<u8>)> {
    // 下载阶段使用较长超时（300s），避免慢速网络下 7MB 安装包被 20s 超时误杀
    let updater = build_updater(endpoint, pubkey, current_version, DOWNLOAD_TIMEOUT)?;
    let mut update_opt = None;
    let mut check_err = None;
    for attempt in 0..2 {
        match updater.check() {
            Ok(u) => {
                update_opt = u;
                break;
            }
            Err(cargo_packager_updater::Error::ReleaseNotFound) => {
                update_opt = None;
                break;
            }
            Err(e) => {
                check_err = Some(e);
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(600));
                }
            }
        }
    }
    let update = match update_opt {
        Some(u) => u,
        None => {
            if let Some(e) = check_err {
                return Err(AppError::Network(format!(
                    "再次检查更新失败：{}",
                    err_chain(&e)
                )));
            }
            return Err(AppError::InvalidInput("未找到可安装的更新版本".into()));
        }
    };

    if !expected_version.is_empty()
        && update.version.trim_start_matches('v') != expected_version.trim_start_matches('v')
    {
        return Err(AppError::InvalidInput(format!(
            "目标版本已变化（当前远端为 {}），请重新点击检查更新",
            update.version
        )));
    }

    // download_extended 内部已调用 minisign_verify 用公钥验证安装包签名，验证失败返回 Err 拒绝安装。
    // 对慢速/不稳定网络中途断开做一次重试（每次重置进度计数）。
    let progress: std::sync::Arc<dyn Fn(u64, Option<u64>)> = std::sync::Arc::new(on_progress);
    let mut last_dl_err = None;
    for attempt in 0..2 {
        let downloaded = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let dl_clone = std::sync::Arc::clone(&downloaded);
        let cb = std::sync::Arc::clone(&progress);
        match update.download_extended(
            move |chunk, total| {
                let sum = dl_clone.fetch_add(chunk as u64, std::sync::atomic::Ordering::Relaxed)
                    + chunk as u64;
                cb(sum, total);
            },
            || {},
        ) {
            Ok(bytes) => return Ok((update, bytes)),
            Err(e) => {
                last_dl_err = Some(e);
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(600));
                }
            }
        }
    }
    Err(AppError::InvalidInput(format!(
        "更新包下载或签名校验失败（已阻止安装）：{}",
        err_chain(&last_dl_err.expect("download loop records last error"))
    )))
}

/// 下载、验签并安装更新；`on_progress(downloaded, total)` 报告下载进度。
///
/// **重要**：验签成功后 `install` 启动 NSIS 安装器并调用 `std::process::exit(0)` 退出当前进程，
/// 安装器以被动模式 (`/P /R`) 覆盖安装并自动重新启动新版本。
pub fn download_and_install_update(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
    expected_version: &str,
    on_progress: impl Fn(u64, Option<u64>) + 'static,
) -> AppResult<()> {
    let (update, bytes) = check_and_download_verified(
        endpoint,
        pubkey,
        current_version,
        expected_version,
        on_progress,
    )?;
    update
        .install(bytes)
        .map_err(|e| AppError::InvalidInput(format!("启动安装程序失败：{}", err_chain(&e))))
}

/// 仅下载并用 minisign 公钥校验签名（不执行安装、不退出进程），返回校验通过的安装包字节。
pub fn download_verified_update_bytes(
    endpoint: &str,
    pubkey: &str,
    current_version: &str,
    expected_version: &str,
    on_progress: impl Fn(u64, Option<u64>) + 'static,
) -> AppResult<Vec<u8>> {
    Ok(check_and_download_verified(
        endpoint,
        pubkey,
        current_version,
        expected_version,
        on_progress,
    )?
    .1)
}
