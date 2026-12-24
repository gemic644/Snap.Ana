<p align="center">
  <img src="assets/icon.png" width="128" alt="Snap Hutao Rust Icon"/>
</p>

<h1 align="center">Snap.Hutao.Rust · 胡桃工具箱 Rust 重写版</h1>

<p align="center">
  基于 <b>Rust</b> + <b>CPUI</b>（纯 CPU 即时模式渲染）重写的原神桌面工具箱<br/>
  保留祈愿记录统计、UIGF 互导、游戏启动器与实时便笺核心工作流；零 .NET / WebView2 / GPU 依赖
</p>

---

## 项目说明

本项目是对 [Snap.Hutao.Remastered](https://github.com/SnapHutaoRemasteringProject/Snap.Hutao.Remastered)（胡桃工具箱重制版，`Snap.Hutao.Remastered-Archive-main.zip` 对应存档版本）的 **Rust + CPUI** 原生重写，基于原项目的 **MIT License** 发布，保留原版权声明（见 [`LICENSE`](LICENSE) 与 [`LICENSE.upstream-mit`](LICENSE.upstream-mit)）。

### 为什么不是逐行翻译 22 万行 C#

原版基于 C# 12 / .NET / WinUI 3 / Windows App SDK，包含 2,800+ 个 C# 文件、EF Core、Windows Runtime 互操作、内存注入驱动、插件运行时与深度系统 API 绑定。直接逐行翻译到 Rust 既不可维护，也会把大量历史耦合（XAML 绑定、MSIX 打包、Win32 ABI）原样搬进新代码。

因此本次重写采用 **按因果职责重构（Domain-First）**：提炼原版真正有价值的核心领域规则与数据格式（祈愿记录模型、卡池归并规则、UIGF 规范、Unity 启动参数规则、米游社 DS 签名算法），用原生 Rust crate 重新实现，并显式剔除有账号封禁风险的内存注入功能。

---

## 功能一览

| 模块 | 功能 | 对应原版模块 |
| --- | --- | --- |
| **总览 (Home)** | 树脂恢复进度、当前垫抽与保底进度条、最近五星记录、一键启动游戏 | `MainViewModel` / `Home` |
| **祈愿记录 (Gacha)** | 5 类卡池在线抓取（手动链接 / 游戏 `webCaches` 提取）；懒加载增量与全量更新；随机限速与取消（取消保留已抓部分）；7 类卡池汇总（含千星奇域卡池）；出金柱状图与软保底条件概率预测；UP / 歪自动推断与**双击行手动纠正**并持久化；关键词与星级筛选；UIGF v4.0 / CSV 导出，UIGF v2/v3/v4 导入 | `GachaLogService`、`GachaStatisticsFactory`、`UIGF*Service` |
| **游戏启动 (Launch)** | 完整复刻 `GameProcessFactory` 的 Unity 参数：`-popupwindow`、`-window-mode exclusive`、`-screen-fullscreen`、`-screen-width/height`、`-monitor`、`-platform_type`；分辨率预设；附加参数引号解析（不经 shell，防注入）；官方启动器协议 `hyp://` 唤起 | `LaunchOptions`、`GameProcessFactory`、`KnownLaunchSchemes` |
| **实时便笺 (DailyNote)** | 米游社 DS v2 签名（国内 `X4` 与国际服 `OSX4` 盐值、参数解码后字典序排序）；UID 自动识别服务器区域与时区；树脂按 8 分钟/点本地实时倒计时、委托状态、洞天宝钱、派遣完成进度、周本减半与质变仪冷却；支持导入 `cookie.txt` 与定时自动刷新 | `DailyNoteService`、`GameRecordClient`、`DataSignAlgorithm` |
| **设置与档案 (Settings)** | 深/浅色主题与 6 种强调色实时切换；多 UID 档案隔离查看与按 UID 删除；Cookie 隐私控制（默认仅内存，不落盘） | `SettingPage`、`GachaArchive` |

## 界面预览

所有截图均由程序内置的 `--shots` 命令通过 CPUI `Offscreen` **真实渲染**生成，非设计稿：

| 深色主题 | 浅色主题 |
| --- | --- |
| ![总览（深色）](docs/screenshots-dark/01-home.png) | ![祈愿记录（浅色）](docs/screenshots-light/02-gacha-overview.png) |
| ![祈愿统计（深色）](docs/screenshots-dark/02-gacha-overview.png) | ![实时便笺（浅色）](docs/screenshots-light/04-daily-note.png) |

更多截图位于 [`docs/screenshots-dark/`](docs/screenshots-dark) 与 [`docs/screenshots-light/`](docs/screenshots-light)。

## 下载与运行

### 方式一：从 Releases 下载（Windows 10/11 x64）

前往本仓库的 [Releases](https://github.com/gemic644/Snap.Hutao.Rust/releases) 页面下载 `snap-hutao-windows-x64.zip`，解压后直接运行 `snap-hutao.exe`。无需安装 .NET 运行时、WebView2 或任何额外图形驱动（使用 Windows 系统自带组件 + 静态链接的 SQLite，若系统极精简缺少通用 C++ 运行库，安装微软 VC++ Redistributable 即可）。

### 方式二：从源码构建

前置要求：

- **Rust 1.89+**（推荐 `x86_64-pc-windows-msvc` 工具链）
- **Visual Studio 2022 / 2026（MSVC v143 或更新 + Windows SDK）**：用于链接 Rust 静态库与编译 bundled SQLite 的 C 源码（CPUI 本身纯 Rust 渲染，不需要 GPU SDK）

```bash
# 克隆仓库
git clone https://github.com/gemic644/Snap.Hutao.Rust.git
cd Snap.Hutao.Rust

# 构建 Release 可执行文件
# 若你的终端尚未加载 MSVC 环境（提示找不到 link.exe），请使用仓库自带脚本：
scripts/msvc-cargo.bat build --release
# 或在 "x64 Native Tools Command Prompt for VS" 中直接运行：
cargo build --release

# 运行
./target/release/snap-hutao.exe
```

#### 命令行参数

| 参数 | 作用 |
| --- | --- |
| （无参数） | 正常启动桌面应用，数据库保存在 `%LOCALAPPDATA%\SnapHutaoRust\gacha.sqlite` |
| `--demo` | 使用临时目录中的演示数据启动界面，**不读写**你的真实数据库（适合试用） |
| `--shots [输出目录] [--light]` | 使用 CPUI 离屏渲染器把各主页面渲染为 PNG 图片 |
| `--help` | 显示帮助信息 |

运行测试：

```bash
scripts/msvc-cargo.bat test
```

## 使用指南

### 导入 / 抓取祈愿记录

1. **导入 UIGF（最简单、最安全）**：在其他工具（如 originalwish / UIGF 导出工具）导出的 `.json` 文件中，点击祈愿页右上角 **“导入 UIGF”**。自动识别 v2.x（顶层 `list`）、v3.0（`region_time_zone`）与 v4.0（`hk4e` 数组），自动合并 `400` 到 `301` 卡池统计，按米哈游雪花 `id` 主键去重。
2. **在线抓取**：登录游戏并打开一次 **祈愿 → 历史记录** 页面，然后在软件中：
   - 展开“在线抓取祈愿记录”，点击 **“从游戏缓存提取”**（自动扫描 `YuanShen_Data` 或 `GenshinImpact_Data/webCaches` 中最新的版本目录并读取 `Cache/Cache_Data/data_2`）；或
   - 直接粘贴浏览器抓取的 `getGachaLog?...&authkey=...` 完整 URL。
3. **体验界面**：没有游戏环境时，点击 **“演示数据”** 即可生成带完整分布规律的模拟抽卡记录（存储在当前所选数据库中，可在设置页一键清空）。

> `authkey` 由米哈游服务器签发，默认有效期约 24 小时。若提示 `authkey 无效或已过期（-100/-101）`，回到游戏重新打开一次“历史记录”页面再提取即可。

### 实时便笺与 Cookie 获取

- UID：游戏内右下角或个人信息页查看 8~10 位数字 ID。
- Cookie：浏览器登录 [米游社](https://www.miyoushe.com/) 后按 F12 打开开发者工具 → Network → 刷新页面 → 任一 `api-takumi` 请求 → 复制请求头中的完整 `Cookie`（推荐包含 `account_id` / `cookie_token` 或新版 `account_mid_v2` / `cookie_token_v2`）。
- 默认 Cookie **只保留在内存中**，关闭程序即清除。勾选“在本机记住 Cookie”才会写入 `%LOCALAPPDATA%\SnapHutaoRust\cookie.local`。

## 与原版的关键差异（安全与边界）

原版包含大量 Windows 平台深度定制的功能（进程内存补丁、注入 DLL 解锁帧率 / 改 FOV / 去迷雾、BetterGenshinImpact 管道联动、插件系统、AI 工作区、成就全量扫描、圣遗物评分数据库等）。

**本 Rust 版有意不实现：**
- 任何读取 / 写入游戏进程内存或 DLL 注入的行为（规避反作弊检测与封号风险）；
- 自动验证码破解（遇到米游社 `1034` Geetest 风控时如实返回提示）。

**本 Rust 版当前未覆盖（后续路线图）：**
- 圣遗物评分与角色面板导出（依赖原版庞大的静态物品/武器/圣遗物元数据表与内鬼服抓包）；
- 深境螺旋 / 幻想真境剧诗记录页、祈愿抽卡出金实时监控悬浮窗（`Overlay`）；
- 自动签到插件生态与第三方插件 SDK。

详细模块对照见 [`docs/MIGRATION.md`](docs/MIGRATION.md)。

## 项目结构

```text
src/
├── main.rs               # 入口：桌面启动、--demo 演示模式、--shots 离屏截图
├── lib.rs
├── models.rs             # GachaType / Quality / GachaItem / UID 区域推断
├── error.rs              # 统一错误类型（区分 authkey 失效、API 业务码、网络、数据库）
├── config.rs             # 用户设置持久化（Cookie 默认不落盘）
├── demo.rs               # 可复现种子的演示数据生成
├── background.rs         # 后台线程池 + mpsc + CPUI Waker 异步桥接
├── gacha/
│   ├── client.rs         # 祈愿链接解析、webCaches 字节流扫描、分页限速抓取
│   └── stats.rs          # 7 卡池归并统计、软保底条件概率预测
├── uigf/
│   └── mod.rs            # UIGF v2/v3/v4 导入、v4.0 / CSV 导出、时区无损往返
├── launcher/
│   └── mod.rs            # Unity 参数构造、argv 直传启动、hyp:// 协议、常见路径探测
├── dailynote/
│   └── mod.rs            # DS v2 签名、米游社实时便笺客户端与解析、树脂倒计时模型
├── storage/
│   └── mod.rs            # rusqlite（bundled）+ WAL + 事务 UPSERT
└── ui/
    ├── mod.rs            # 主窗口骨架、侧边栏、主题、后台事件消费
    ├── page_home.rs      # 总览页
    ├── page_gacha.rs     # 祈愿页（统计卡片 + 画布柱状图 + 五星表 + 明细表）
    ├── page_launch.rs    # 游戏启动页
    ├── page_note.rs      # 实时便笺页
    ├── page_settings.rs  # 设置与档案页
    └── shots.rs          # 离屏 PNG 渲染器
tests/
├── core_tests.rs         # 核心逻辑单元/集成测试
├── ui_smoke.rs           # CPUI Offscreen 全页面像素级非空渲染测试
└── ui_interaction.rs     # cpui-test 真实鼠标点击/键盘输入交互测试
```

## 技术要点

- **纯 CPU 渲染**：UI 由 [CPUI 0.4](https://github.com/DEEIX-AI/cpui) 渲染（基于 winit + softbuffer 软件光栅化与 harfrust 字形整形），空闲时不重绘、只重绘脏区域。
- **不阻塞 UI 线程**：网络抓取、UIGF 导入导出与进程启动均在后台线程执行，通过 `mpsc` channel 把进度与结果送回 UI 线程，并用 `ui.waker()` 唤醒窗口重绘。Toast 只在主线程 UI 帧中触发。
- **数据一致性**：SQLite 开启 WAL，按 `id`（雪花 ID 单调递增）去重与排序，手动修改的 `is_up_override` 用 `COALESCE` 保护不被后续增量抓取覆盖；UIGF `time` 按服务器时区（美服 UTC-5、欧服 UTC+1、国服 UTC+8）转换，往返导出导入不丢时间戳。

## 许可证与致谢

- 本项目采用 [MIT License](LICENSE) 开源。
- 原项目 [Snap.Hutao.Remastered](https://github.com/SnapHutaoRemasteringProject/Snap.Hutao.Remastered) / DGP Studio 以 MIT 协议授权，本仓库保留了其原始版权声明（`LICENSE.upstream-mit`），图标来自原版 Assets。
- UI 框架：[CPUI](https://github.com/DEEIX-AI/cpui)（Apache-2.0）。
- 本项目为非官方社区作品，与米哈游（HoYoverse）无任何隶属或背书关系；原神游戏素材与相关数据权利归米哈游所有。
