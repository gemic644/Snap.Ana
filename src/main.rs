#![windows_subsystem = "windows"]

use md5::Digest;
use std::sync::Arc;

use snap_ana::config::AppSettings;
use snap_ana::storage::Database;
use snap_ana::ui::{self, SnapAnaApp};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("");
    if mode == "--shots" || mode == "--demo" {
        // 截图与演示模式不写入真实用户日志目录，仅记录到内存供反馈中心预览/导出
        snap_ana::logger::init_with_dir(None);
    } else {
        snap_ana::logger::init();
    }

    match mode {
        "--demo" => {
            // 演示模式：使用独立临时目录存储演示数据，不触碰用户真实祈愿库
            let tmp = std::env::temp_dir().join(format!("snap-hutao-demo-{}", std::process::id()));
            std::fs::create_dir_all(&tmp).expect("create temp demo dir");
            let db = Arc::new(Database::open(&tmp.join("demo.sqlite")).expect("open demo db"));
            let items = snap_ana::demo::sample_gacha_items("123456789");
            db.upsert_items(&items).expect("seed demo items");
            let note = snap_ana::demo::sample_daily_note("123456789");
            let _ = snap_ana::config::save_daily_note_cache(&db, &note);
            let mut settings = AppSettings::default();
            settings.uid_input = "123456789".to_string();
            settings.launch.game_exe_path =
                "C:\\Games\\Genshin Impact\\Genshin Impact Game\\YuanShen.exe".to_string();
            // 使用 SnapAnaApp::load_all_demo_data 预置全模块演示数据（直接在临时数据库中写入）
            {
                let tmp_settings = settings.clone();
                let mut app = SnapAnaApp::new(Arc::clone(&db), tmp_settings);
                app.load_all_demo_data();
                // 截图前预热卡池头像/武器图标磁盘缓存，确保截图里显示真实角色立绘头像
                prefetch_pool_icons();
            }
            let app_page = ui::run_desktop(db, settings, false, false);
            if let Err(e) = app_page {
                snap_ana::logger::log_error(&format!("启动演示界面失败: {e}"));
                eprintln!("启动界面失败: {e}");
                std::process::exit(1);
            }
            let _ = std::fs::remove_dir_all(&tmp);
        }
        "--shots" => {
            let out_dir = args
                .get(2)
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from("docs/screenshots"));
            let dark = args.iter().any(|a| a == "--dark");
            std::env::set_var(
                "SNAP_HUTAO_DATA_DIR",
                std::env::temp_dir().join(format!("hutao-shots-{}", std::process::id())),
            );
            let db = Arc::new(
                Database::open(&snap_ana::storage::default_db_path()).expect("open shots db"),
            );
            let items = snap_ana::demo::sample_gacha_items("123456789");
            db.upsert_items(&items).expect("seed shots items");
            let note = snap_ana::demo::sample_daily_note("123456789");
            let _ = snap_ana::config::save_daily_note_cache(&db, &note);

            let mut settings = AppSettings::default();
            settings.uid_input = "123456789".to_string();
            settings.appearance_dark = dark;
            settings.launch.game_exe_path =
                "D:\\Games\\Genshin Impact\\Genshin Impact Game\\YuanShen.exe".to_string();
            let mut app = SnapAnaApp::new(db, settings);
            app.page = ui::Page::Home;
            app.offline_mode = true;
            app.load_all_demo_data();
            // 截图前预热卡池头像/武器图标磁盘缓存，确保截图里显示真实角色立绘头像
            prefetch_pool_icons();
            // 生成扫码登录二维码图用于展示账号页效果（离线本地编码，不发网络请求）
            app.qr_status_text = "使用米游社 App 扫一扫即可免输 Cookie 登录（演示界面）".into();

            match ui::shots::render_screenshots(&mut app, &out_dir, dark) {
                Ok(paths) => {
                    for p in paths {
                        println!("已渲染截图: {}", p.display());
                    }
                }
                Err(e) => {
                    snap_ana::logger::log_error(&format!("离屏渲染失败: {e}"));
                    eprintln!("离屏渲染失败: {e}");
                    std::process::exit(1);
                }
            }
        }
        "--help" | "-h" => {
            // GUI 子系统下若从终端（PowerShell/cmd）传入 --help，附加父控制台后再输出文字
            #[cfg(windows)]
            unsafe {
                extern "system" {
                    fn AttachConsole(dw_process_id: u32) -> i32;
                    fn GetFileType(h_file: *mut std::ffi::c_void) -> u32;
                    fn GetStdHandle(n_std_handle: i32) -> *mut std::ffi::c_void;
                }
                const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
                if AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
                    let stdout_h = GetStdHandle(-11); // STD_OUTPUT_HANDLE
                    if stdout_h as isize != -1 && GetFileType(stdout_h) != 0 {
                        use std::io::Write;
                        let mut out = std::io::stdout();
                        let _ = writeln!(out, "Snap.Ana · 安娜丝塔夏工具箱 (Rust + CPUI)");
                        let _ = writeln!(out, "\n用法:\n  snap-ana                 正常启动桌面应用（数据保存在 %LOCALAPPDATA%\\SnapAna）\n  snap-ana --launch-game   启动后自动按当前配置启动游戏（开启注入时自动注入）\n  snap-ana --demo          使用临时演示数据启动桌面应用（不影响真实数据）\n  snap-ana --shots [目录]  离屏渲染各主页面为 PNG 图片（默认 docs/screenshots）");
                    }
                }
            }
            #[cfg(not(windows))]
            {
                println!("Snap.Ana · 安娜丝塔夏工具箱");
            }
        }
        _ => {
            let db = match Database::open_default() {
                Ok(db) => Arc::new(db),
                Err(e) => {
                    snap_ana::logger::log_error(&format!("打开本地数据库失败: {e}"));
                    eprintln!("打开本地数据库失败: {e}");
                    std::process::exit(1);
                }
            };
            let settings = AppSettings::load(&db);
            let auto_launch_game = args.iter().any(|a| a == "--launch-game");
            if let Err(e) = ui::run_desktop(db, settings, auto_launch_game, true) {
                snap_ana::logger::log_error(&format!("启动桌面界面失败: {e}"));
                eprintln!("启动桌面界面失败: {e}");
                std::process::exit(1);
            }
        }
    }
}

fn prefetch_pool_icons() {
    let store = snap_ana::metadata::MetadataStore::get();
    let char_names = ["芙宁娜", "胡桃", "莱欧斯利", "砂糖", "那维莱特"];
    let w_names = [
        "静水流涌之辉",
        "护摩之杖",
        "祭礼剑",
        "匣里灭辰",
        "西风长枪",
        "流浪乐章",
    ];
    let mut urls = Vec::new();
    for n in char_names {
        if let Some(a) = store.avatar_by_name(n) {
            urls.push(format!("https://enka.network/ui/{}.png", a.icon_file));
        }
    }
    for n in w_names {
        if let Some(w) = store.weapon_by_name(n) {
            urls.push(w.icon_url_enka());
        }
    }
    // 日历卡片当天可刷材料图标 + 活动奖励原石/摩拉图标
    use chrono::Datelike;
    let today_ids: &[u32] = match chrono::Local::now().weekday() {
        chrono::Weekday::Mon | chrono::Weekday::Thu => ui::MON_THU_MATERIALS,
        chrono::Weekday::Tue | chrono::Weekday::Fri => ui::TUE_FRI_MATERIALS,
        chrono::Weekday::Wed | chrono::Weekday::Sat => ui::WED_SAT_MATERIALS,
        chrono::Weekday::Sun => &[],
    };
    for id in today_ids {
        urls.push(format!("https://enka.network/ui/UI_ItemIcon_{id}.png"));
    }
    urls.push("https://enka.network/ui/UI_ItemIcon_201.png".to_string());
    urls.push("https://enka.network/ui/UI_ItemIcon_202.png".to_string());
    if let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
    {
        let dir = snap_ana::storage::default_data_dir().join("icon_cache");
        let _ = std::fs::create_dir_all(&dir);
        for u in urls {
            let key_h = format!("{:x}", md5::Md5::digest(u.as_bytes()));
            let p = dir.join(format!("{key_h}.png"));
            if !p.exists() {
                if let Ok(r) = client.get(&u).send() {
                    if r.status().is_success() {
                        if let Ok(b) = r.bytes() {
                            let _ = std::fs::write(&p, &b);
                        }
                    }
                }
            }
        }
    }
}
