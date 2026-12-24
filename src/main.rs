use std::sync::Arc;

use snap_hutao::config::AppSettings;
use snap_hutao::storage::Database;
use snap_hutao::ui::{self, HutaoApp};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("");

    match mode {
        "--demo" => {
            // 演示模式：使用独立临时目录存储演示数据，不触碰用户真实祈愿库
            let tmp = std::env::temp_dir().join(format!("snap-hutao-demo-{}", std::process::id()));
            std::fs::create_dir_all(&tmp).expect("create temp demo dir");
            let db = Arc::new(Database::open(&tmp.join("demo.sqlite")).expect("open demo db"));
            let items = snap_hutao::demo::sample_gacha_items("123456789");
            db.upsert_items(&items).expect("seed demo items");
            let note = snap_hutao::demo::sample_daily_note("123456789");
            let _ = snap_hutao::config::save_daily_note_cache(&db, &note);
            let mut settings = AppSettings::default();
            settings.uid_input = "123456789".to_string();
            settings.launch.game_exe_path =
                "C:\\Games\\Genshin Impact\\Genshin Impact Game\\YuanShen.exe".to_string();
            // 使用 HutaoApp::load_all_demo_data 预置全模块演示数据（直接在临时数据库中写入）
            {
                let tmp_settings = settings.clone();
                let mut app = HutaoApp::new(Arc::clone(&db), tmp_settings);
                app.load_all_demo_data();
            }
            let app_page = ui::run_desktop(db, settings);
            if let Err(e) = app_page {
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
            let dark = !args.iter().any(|a| a == "--light");
            std::env::set_var(
                "SNAP_HUTAO_DATA_DIR",
                std::env::temp_dir().join(format!("hutao-shots-{}", std::process::id())),
            );
            let db = Arc::new(
                Database::open(&snap_hutao::storage::default_db_path()).expect("open shots db"),
            );
            let items = snap_hutao::demo::sample_gacha_items("123456789");
            db.upsert_items(&items).expect("seed shots items");
            let note = snap_hutao::demo::sample_daily_note("123456789");
            let _ = snap_hutao::config::save_daily_note_cache(&db, &note);

            let mut settings = AppSettings::default();
            settings.uid_input = "123456789".to_string();
            settings.appearance_dark = dark;
            settings.launch.game_exe_path =
                "D:\\Games\\Genshin Impact\\Genshin Impact Game\\YuanShen.exe".to_string();
            let mut app = HutaoApp::new(db, settings);
            app.page = ui::Page::Home;
            app.load_all_demo_data();
            // 生成扫码登录二维码图用于展示账号页效果（离线本地编码，不发网络请求）
            app.qr_status_text = "使用米游社 App 扫一扫即可免输 Cookie 登录（演示界面）".into();

            match ui::shots::render_screenshots(&mut app, &out_dir, dark) {
                Ok(paths) => {
                    for p in paths {
                        println!("已渲染截图: {}", p.display());
                    }
                }
                Err(e) => {
                    eprintln!("离屏渲染失败: {e}");
                    std::process::exit(1);
                }
            }
        }
        "--help" | "-h" => {
            println!(
                "胡桃工具箱 Rust 版 (Snap Hutao Rust)\n\n\
                 用法:\n  \
                 snap-hutao               正常启动桌面应用（数据保存在系统本地 AppData）\n  \
                 snap-hutao --demo        使用临时演示数据启动桌面应用（不影响真实数据）\n  \
                 snap-hutao --shots [目录] 离屏渲染各主页面为 PNG 图片（默认 docs/screenshots）\n"
            );
        }
        _ => {
            let db = match Database::open_default() {
                Ok(db) => Arc::new(db),
                Err(e) => {
                    eprintln!("打开本地数据库失败: {e}");
                    std::process::exit(1);
                }
            };
            let settings = AppSettings::load(&db);
            if let Err(e) = ui::run_desktop(db, settings) {
                eprintln!("启动桌面界面失败: {e}");
                std::process::exit(1);
            }
        }
    }
}
