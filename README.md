<p align="center">
  <img src="assets/icon.png" width="128" alt="Snap.Ana Icon"/>
</p>

<h1 align="center">Snap.Ana · 安娜丝塔夏工具箱</h1>

<p align="center">以原神角色「安娜丝塔夏」（Anastasya，霜冕昭苏）命名与形象打造的 Rust + CPUI 原神桌面工具箱</p>

<p align="center">
  基于 <b>Rust</b> + <b>CPUI</b>（纯 CPU 即时模式渲染）的原神桌面工具箱<br/>
  包含祈愿统计、深渊/剧诗/危战、角色圣遗物评分、UIAF、签到公告、扫码登录、图鉴百科，以及 <b>UnlockerIsland DLL 注入解锁（帧率 / FOV / 去雾等）</b>
</p>

---

## 项目说明

Snap.Ana 以《原神》角色「安娜丝塔夏」（Anastasya，称号「霜冕昭苏」）为主题，应用图标采用安娜丝塔夏主题头像（`assets/icon.png` / `assets/icon.ico`）。内核采用 **Rust + CPUI** 原生桌面实现，基于 **MIT License** 发布（见 [`LICENSE`](LICENSE)）。

> **安全与合规警告**：注入解锁器会 Hook 游戏客户端进程内函数，可能违反米哈游用户协议并被反作弊系统检测导致**账号封禁**。本工具仅供学习研究使用，请自行评估并承担风险。注入功能默认关闭，使用前请确保工具以**管理员权限**运行。

---

## 功能总览

| 模块 | 功能详情 | 数据来源 / 机制 |
| --- | --- | --- |
| **总览 (Home)** | 树脂进度、各卡池当前垫抽、最近五星、快速启动 | 本地 SQLite + 便笺缓存 |
| **账号与扫码登录** | 左下角头像弹出**账号弹出层**（多账号切换、角色切换、复制 / 移除、刷新 Cookie）；米游社 App **扫码登录免输 Cookie**（真实二维码生成、状态轮询、stoken→cookie_token 自动换取）、自动获取绑定角色与 UID、玩家概览卡片（昵称、冒险等阶、成就数、深渊进度等） | 米哈游 HoYoPlay Passport 接口 + GameRecord `index` |
| **实时便笺** | 原粹树脂按 8 分钟/点本地倒计时、每日委托与额外奖励、洞天宝钱、探索派遣、周本减半与质变仪；支持定时自动刷新 | 米游社 `dailyNote`（DS v2 签名） |
| **每日签到 / 公告 / 兑换码** | 米游社签到状态与奖励查询、一键签到（识别已签到与 Geetest 风控提示）；游戏官方公告列表与正文阅读（HTML 转纯文本）；前瞻直播码获取 | LunaSol 签到接口（LK2 盐 Gen1 DS）+ 官方公告 API（免 Cookie） |
| **深渊 / 剧诗 / 危战** | 深境螺旋（当期/上期楼层星级、上下半角色阵容、战斗胜率、出场榜）、幻想真境剧诗（轮次与奖章）、幽境危战、旅行者的札记（原石/摩拉收入与来源构成）、活动日历、HOMA 社区角色出场率/使用率/持有率统计 | 米游社 GameRecord 接口 + HOMA 公开社区统计 |
| **角色面板与评分** | 拉取米游社角色展柜与详情（命座、武器、面板属性、圣遗物主副词条）；5 部位圣遗物自动评分（ACE/S/A/B/C/D 评级）；内置 6 种权重预设与手动录入圣遗物评分器；武器图鉴查询；角色头像与武器图标网络加载并本地缓存 | 米游社 `character/list`、`character/detail` + `ReliquaryScoreCalculator` 精确公式 |
| **成就 (UIAF)** | 多档案管理、导入/导出 UIAF v1.1、完成度统计、关键词与状态筛选；内置 **Yae 命名管道服务端**（`\\.\pipe\YaeAchievementPipe`），可按 Yae 协议从游戏内 Yae 客户端捕获 Protobuf 包并自动推断字段还原 UIAF | `UIAF` 格式 + `Yae` 管道协议与 Protobuf 解析算法 |
| **图鉴百科** | 128 名角色、259 把武器、65 套圣遗物、937 种材料、**353 种怪物（含元素抗性、基础生命/攻击）**、1621 条成就元数据——全部离线内嵌，无需联网即可查询 | MIT 开源项目 `theBowja/genshin-db` 精简打包内嵌 |
| **祈愿记录 (UIGF)** | 在线抓取（URL / 游戏 `webCaches` 自动提取，懒更新/全量/限速/取消）、7 卡池合并统计（含千星奇域）、软保底概率预测、双击行修改 UP/歪 并落库；UIGF v2/v3/v4 导入、UIGF v4.0 / CSV 导出（时区无损往返） | 米哈游 `getGachaLog` API + SQLite |
| **游戏启动** | 完整 Unity 参数（全屏/无边框/独占全屏/分辨率/显示器/`-platform_type`）、分辨率预设、**多配置启动预设存档切换**、**本地游戏时长统计**、**游戏目录只读属性一键清理**、**版本卡（本地 / 最新版本、刷新版本、修复游戏、更新游戏、预下载）**、唤起官方启动器、**自动化任务**（游戏启动后拉起 BetterGI，可手动指定路径或走 `bettergi://` 协议） | Unity 启动参数 + 本地 SQLite + 启动器 `getGameBranches` 接口 |
| **游戏注入解锁 (Unlocker)** | **解锁帧率**（含切后台自动降帧省电）、**自定义视野 FOV**、**去雾**、抗透视、潜水去马赛克、除草、快速进队、隐藏任务横幅、禁用镜头移动、隐藏伤害数字、强制触屏 UI、手柄键鼠热切换、合成台重定向、冒险之证重定向（快速凯瑟琳）、弱地图检查、游戏时钟加速、对话快速跳过、显示派蒙/旧版派蒙菜单、自定义合成台热键、调试控制台等 **30+ 开关** | `UnlockerIsland.dll`（MinHook Hook + 特征码自动扫偏移）+ 命名共享内存 `4F3E8543-40F7-4808-82DC-21E48A6037A7` 每 500ms 下发配置 |
| **原生插件** | 本地插件自动加载运行、启停/重启持久化与生命周期回调（`init`/`start`/`stop`/`configure`）、声明式命令按钮与设置表单、宿主 API（Toast/状态/日志/私有 KV 存储/上下文/打开链接）、`invoke` 调试台；附 Rust SDK 与示例插件 | C ABI + JSON 协议（`sdk/rust`、`sdk/c`、`docs/PLUGIN_DEVELOPMENT.md`） |
| **设置与档案** | 深/浅色主题与 6 种强调色实时切换、多 UID 祈愿档案隔离与删除、Cookie 隐私清理、**应用自动更新（cargo-packager + minisign）** | 本地 SQLite + GitHub Releases `latest.json` |
| **反馈中心** | 常见问题检索与全页面功能导航、客户端信息（OS/CPU/内存/权限/系统代理/区服）与运行日志预览、环境诊断报告导出、**一键提交 GitHub Issue**（预填正文并附全部脱敏日志） | 本地滚动日志（`logs/`）+ GitHub Issues 预填 URL |

## 界面预览

主窗口采用 205px 彩色图标侧边栏 + 44px 自绘标题栏；主页包含欢迎横幅、卡池/活动倒计时、7 张信息卡片与底部三组公告标签。以下截图全部由程序内置 `--shots` 命令用 CPUI `Offscreen` 真实渲染生成：

| 主页（浅色主题） | 深色主题主页 |
| --- | --- |
| ![主页（浅色）](docs/screenshots-light/01-home.png) | ![主页（深色）](docs/screenshots-dark/01-home.png) |
| **角色面板与圣遗物评分** | **游戏注入解锁器** |
| ![角色面板](docs/screenshots-light/04-characters.png) | ![注入解锁](docs/screenshots-light/13-unlocker.png) |
| **深渊战绩** | **图鉴百科** |
| ![深渊](docs/screenshots-light/03-endgame.png) | ![图鉴](docs/screenshots-light/07-wiki.png) |

更多页面的浅色与深色截图分别位于 [`docs/screenshots-light/`](docs/screenshots-light) 与 [`docs/screenshots-dark/`](docs/screenshots-dark)。

### 侧边栏入口说明

侧边栏按以下顺序与文案排列：

- 顶部：`主页`（即启动默认页 `AnnouncementPage` 仪表盘）、`反馈中心`、`插件管理`
- `工具`：`启动游戏`、`祈愿记录`、`成就管理`、`实时便笺`、`我的角色`
- `周期`：`深境螺旋`、`幻想真境剧诗`、`幽境危战`（点击进入对应周期页签）
- `数据`：`角色资料`、`武器资料`、`怪物资料`
- 底部：用户卡片（头像、昵称、`天空岛 | Lv.`；点击左下角头像弹出**账号弹出层**：左列 `米游社 ›` / `HoYoLAB ›` 登录方式、`当前用户` 下的 `旅行工具` 与 `刷新 Cookie`，右列 `角色` / `用户` 列表，可切换账号与角色、复制 / 移除账号）与左下角 `设置`

侧边栏图标与卡片图标（冰蓝月亮、金徽章、原石、旅行者札记 Logo 等）已内嵌在 `assets/` 中，账号弹出层的登录方式图标（米游社、HoYoLAB、Google、Apple、Facebook、Twitter）同样内嵌。日常签到/兑换码功能入口位于主页的签到卡片与「前瞻直播兑换码」按钮；注入解锁设置位于「启动游戏」页的「注入选项」标签内（游戏选项 / 自定义启动 / 注入选项 三标签并列），开启「注入」后点击「启动游戏」即会挂起启动并注入解锁器。

## 下载与安装

### 方式一：NSIS 安装包（推荐，支持自动更新）— Windows 10/11 x64

前往 [Releases](https://github.com/gemic644/Snap.Ana/releases) 下载最新版本的 **`snap-ana_<版本>_x64-setup.exe`** 并运行安装：

- 安装包由 [**cargo-packager**](https://github.com/crabnebula-dev/cargo-packager) 构建，默认安装到 `%LOCALAPPDATA%\Snap.Ana`（**无需管理员权限**），创建桌面与开始菜单快捷方式及卸载程序，并附带 `native/UnlockerIsland.dll`。
- 安装后可在应用内「设置 → 应用更新」一键检查更新、下载并用 minisign 签名验证后自动安装重启；默认启动时会自动检查新版本并提示（可在设置中关闭）。
- 更新清单与安装包全部托管在本仓库的 GitHub Releases（`https://github.com/gemic644/Snap.Ana/releases/latest/download/latest.json`），无需额外更新服务器。

> **首次从旧版（≤ v0.4.1）升级提示**：v0.4.1 及更早版本还没有内置更新器，需要手动下载一次 v0.5.0 的 NSIS 安装包完成标准安装；从 v0.5.0 起即可全程自动更新。

### 方式二：便携压缩包

前往 [Releases](https://github.com/gemic644/Snap.Ana/releases) 下载 `snap-ana-windows-x64.zip`，解压后运行 `snap-ana.exe`。

- 解锁器 DLL **已经内嵌在 exe 里**，首次使用注入功能时会自动释放到数据目录，单 exe 也可运行；压缩包同时附带 `native/UnlockerIsland.dll` 方便直接查看与替换。
- 便携版同样支持应用内检查更新（会自动安装到标准安装位置 `%LOCALAPPDATA%\Snap.Ana` 并重启，后续成为自动更新安装版）。
- 运行普通功能无需管理员权限；使用**注入解锁**时请右键以管理员身份运行（或点击页面上的“以管理员身份重启本工具”）。

### 方式三：从源码构建与打包

前置要求：**Rust 1.89+ (x86_64-pc-windows-msvc)**、**Visual Studio 2022 或更新（含 MSVC C++ 工具链与 Windows SDK）**、**Python 3**（生成更新清单）。

```bash
git clone https://github.com/gemic644/Snap.Ana.git
cd Snap.Ana

# 1. 编译原生解锁器 DLL（同时编译测试用子进程与桩 DLL 到 target/native-build）
scripts\build-native.bat

# 2. 运行测试（含真实远程进程注入测试与自动更新签名测试）
scripts\msvc-cargo.bat test

# 3A. 仅构建 Release 主程序（解锁器 DLL 会自动内嵌）
scripts\msvc-cargo.bat build --release --bin snap-ana

# 3B. 使用 cargo-packager 构建 NSIS 安装包（含签名与资源打包）
cargo install cargo-packager --version 0.11.8 --locked
# 私钥来自 `cargo packager signer generate`（或 minisign），密码为生成时设置的密码（本仓库 CI 使用空密码）
set CARGO_PACKAGER_SIGN_PRIVATE_KEY=<base64 私钥字符串或私钥文件路径>
set CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD=
cargo packager --release --formats nsis --out-dir dist/packager --binaries-dir target/release
# 产物：dist/packager/snap-ana_<版本>_x64-setup.exe 与同名 .sig 签名文件

# 3C. 生成自动更新清单 latest.json
python scripts/generate_update_manifest.py --version <版本> --repo gemic644/Snap.Ana --tag v<版本> --dir dist/packager --out dist/packager/latest.json
```

打包配置位于 `Cargo.toml` 的 `[package.metadata.packager]` 与 `[package.metadata.packager.nsis]`：产品名 `Snap.Ana`、NSIS `currentUser` 安装模式（默认 `%LOCALAPPDATA%\Snap.Ana`）、图标 `assets/icon.ico`、内置资源 `native/UnlockerIsland.dll` 到安装目录 `native/`、`before-packaging-command` 自动构建原生 DLL 与 Release 主程序。`build.rs` 通过 Windows SDK `rc.exe` 把 `assets/icon.ico` 嵌入 PE 资源。

#### 自动更新机制（`cargo-packager-updater` + minisign）

- 客户端使用 crates.io 的 **`cargo-packager-updater`** 0.2.3，内置 minisign 公钥（`src/updater/mod.rs` 的 `UPDATER_PUBKEY`），请求 `https://github.com/gemic644/Snap.Ana/releases/latest/download/latest.json`。
- `latest.json` 由 GitHub Actions 发布工作流在每次打 `v*.*.*` 标签时生成并上传。
- 每次发布的更新说明由工作流调用 `git-cliff` 按 Conventional Commits 自动生成（配置见 `cliff.toml`，`feat` → 新功能、`fix` → 问题修复、`chore(release)` 版本提交会跳过），同一份内容写入 GitHub Release 正文与 `latest.json` 的 `notes`（客户端弹窗展示时去掉 Markdown 标题标记）。格式：

  ```json
  {
    "version": "0.5.0",
    "notes": "更新说明",
    "pub_date": "2026-12-25T12:00:00Z",
    "platforms": {
      "windows-x86_64": {
        "signature": "<snap-ana_0.5.0_x64-setup.exe.sig 文件内容>",
        "url": "https://github.com/gemic644/Snap.Ana/releases/download/v0.5.0/snap-ana_0.5.0_x64-setup.exe",
        "format": "nsis"
      }
    }
  }
  ```

- 检查到远端版本更高后，应用下载 NSIS 安装包并用内置公钥验证 minisign 签名；**验签不通过会拒绝安装**。验签通过后以 NSIS 被动模式（`/P /R`，显示进度条、无需交互）覆盖安装并自动重启新版本。
- 私钥保存在 Config Workers 配置中心（工作区 `Snap.Ana`，Key `CARGO_PACKAGER_SIGN_PRIVATE_KEY`）与本地仓库外目录，**绝不提交到仓库**；发布工作流通过 `gemic644/config-workers` Action 使用 GitHub Actions Secret `CONFIG_API_KEY` 读取私钥。公钥内嵌在程序中用于验签。
- 应用内入口：**设置 → 应用更新**，显示当前版本、启动自动检查开关、立即检查更新、新版本日志、下载进度条与「下载并安装」按钮。

#### 运行参数

| 参数 | 作用 |
| --- | --- |
| （无参数） | 正常启动应用（数据库位于 `%LOCALAPPDATA%\SnapAna\gacha.sqlite`） |
| `--demo` | 使用独立临时演示库启动应用，预置全部页面演示数据，**不影响真实数据** |
| `--shots [目录] [--dark]` | 用 CPUI 离屏渲染导出全部 16 个页面的 PNG 截图（默认浅色，`--dark` 渲染深色） |

## 使用说明

### 解锁帧率 / 修改 FOV / 去雾（游戏注入）

1. 确保工具以**管理员身份**运行（页面右上角会显示“管理员权限已就绪”）。
2. 在「游戏启动」页配置正确的游戏主程序路径（`YuanShen.exe` 国服或 `GenshinImpact.exe` 国际服）。
3. 打开「启动游戏」页的 **「注入选项」** 标签，先开启右上角「注入」开关，再调整目标帧率、FOV、去雾等参数（所有改动实时保存，注入后修改也会每 500ms 推送给游戏内 DLL）。
4. 直接点击右上角 **「启动游戏」**（或「注入选项」底部的「挂起启动并注入」）：开启「注入」时程序会先挂起创建游戏进程、注入 DLL，通过特征码扫描在游戏内自动定位 `SetFov` / `SetFps` 等函数并挂钩，随后恢复游戏主线程。
   - 若游戏已在运行，也可点 **「注入已运行的游戏」** 尝试附加注入（部分函数在游戏已初始化后挂钩可能受限，以挂起注入最稳定）。
   - 若希望从官方启动器、桌面快捷方式等外部途径启动游戏时也能自动完成注入，可在「注入方式与运行状态」中开启 **「游戏启动时自动注入」**：保持本工具以管理员身份在后台运行，监控线程会自动发现新启动的游戏进程并附加注入解锁器（默认 2 秒预热）；手动点击「停止配置同步」后，本次游戏进程不会重复自动注入，重启游戏或重新开启该开关即可恢复。
   - 千星奇域场景下 DLL 内置了防干扰保护（除白名单房间外会自动恢复 60 帧并禁用大部分修改）。

修复、更新、预下载由官方启动器执行，本工具不下载或改写游戏文件。

### 原生插件开发与使用（插件管理）

1. 插件是以 `.dll` 形式运行在 Snap.Ana 主程序进程内的原生扩展（与注入到游戏进程的 UnlockerIsland 不同，不直接修改游戏内存）。
2. 「插件管理」支持「安装插件」（复制整个插件文件夹到数据目录 `plugins/`）、「刷新」、「打开插件目录」；「启用」开关会持久化到 `.states.json`，并在启用或应用启动时**在后台自动加载运行**，停用则调用 `stop` 停止插件业务。
3. 插件可声明 `contributes.commands`（自动生成命令按钮）和 `contributes.settings`（自动生成开关/下拉/输入框，保存到独立 `config.json` 并触发 `configure`），并在运行中通过宿主 API 弹 Toast、更新状态、写日志、读写插件私有 `kv.json`、读取非敏感应用上下文。
4. 开发者可直接使用 Rust SDK `sdk/rust`（实现 `Plugin` trait + `export_plugin!` 宏，自带 JSON 编解码与 panic 隔离），或使用纯 C 头文件 `sdk/c/snap_ana_plugin.h`。完整文档见 `docs/PLUGIN_DEVELOPMENT.md`，可编译示例见 `examples/plugins/hello`（运行 `build.ps1` 生成可直接安装的文件夹）。

### 账号弹出层与米游社扫码登录

点击左下角用户头像弹出**账号弹出层**（对齐原版 `UserView`）：

- 左列：`米游社 ›`（扫码登录 / 手机验证码 / 手动输入）、`HoYoLAB ›`（Google / Apple / Facebook / Twitter / 账密登录 / 手动输入）、`当前用户` 下的 `旅行工具` 与 `刷新 Cookie`。手机验证码、HoYoLAB 登录与旅行工具依赖内嵌网页控件，CPUI 0.4.3 暂不提供，入口已保留，点击只提示未实现（见「功能实现范围说明」）。
- 右列：`角色`（当前账号绑定的游戏角色，点击切换）与 `用户`（已登录的通行证账号，点击切换；右侧按钮复制 Cookie / 移除）。
- 登录入口打开「米游社登录」对话框：`扫码登录`（未登录时自动出码）用手机**米游社 App 扫码并确认**，程序自动把 stoken 兑换为 `cookie_token`（带 Gen2 DS 签名）、填入 Cookie 并在后台获取绑定角色的 UID 与玩家概览，全程无需手动复制字符串；`手动输入` 粘贴 Cookie（UID 留空会自动带出绑定角色，支持多角色下拉切换）。过期二维码自动停止轮询，点击二维码或「刷新二维码」即可重新生成。
- `刷新 Cookie` 用账号 Cookie 中的 stoken 换取新的 `cookie_token`（账号 Cookie 必须含 stoken，即通过扫码登录取得）。
- 勾选「在本机记住登录」后当前 Cookie 写入 `%LOCALAPPDATA%\SnapAna\cookie.local`、账号列表随设置保存，供下次启动自动恢复；默认仅保留在内存。切换或移除账号后，切换前发出的数据请求结果全部作废。

### 数据导入导出格式兼容性

- **UIGF**：导入 v2.2~v4.0，导出 v4.0（兼容其他抽卡分析工具）。
- **UIAF**：导入/导出 v1.1，状态字段写为数字（`1` 未完成、`2` 已完成待领、`3` 已领取），读取兼容字符串枚举名。

### 反馈中心与一键提交 Issue

侧边栏「反馈中心」提供与当前 Snap.Ana 功能对齐的常见问题检索、功能指南跳转、客户端环境诊断与运行日志查看，并支持一键向 `gemic644/Snap.Ana` 提交 GitHub Issue：

- **日志记录**：应用运行期间的启动信息、后台网络/注入/登录/导入导出等错误与 panic 会写入 `%LOCALAPPDATA%\SnapAna\logs\snap-ana-YYYY-MM-DD.log`（按天滚动，单文件约 5MB 轮转，最多保留最近 5 个文件；`--demo` 与 `--shots` 仅写内存不落盘）。
- **自动脱敏**：日志写入、报告生成与 Issue 提交前统一脱敏 `cookie_token`、`stoken`、`authkey`、`login_auth_ticket`、`password` 及当前会话 Cookie 原文，防止凭据泄露到公开 Issue。
- **一键提交的完整链路**：点击「一键提交 Issue」后，程序会：
  1. 在系统默认浏览器打开 `https://github.com/gemic644/Snap.Ana/issues/new` 并预填标题、标签与正文（含客户端信息、环境诊断摘要与运行日志）；
  2. 为规避 GitHub / 反向代理对超长 URL 的拒绝（414）与截断，预填 URL 总长度限制在约 7.2KB 内（优先保留最新日志）；若日志超出预填预算，**完整报告（含全部日志）会自动复制到系统剪贴板**，在网页正文 `Ctrl+V` 粘贴即可补齐；
  3. 同时在数据目录 `feedback/` 下生成独立的 `.md` 完整报告与 `.log` 全量日志文件，可直接拖入 GitHub 网页附件区上传（不受正文长度限制）。
- **离线保护**：离线模式或自动打开浏览器失败时，不会静默丢弃内容，完整报告仍会复制到剪贴板并保存到本地文件。

## 功能实现范围说明

| 功能 | 实现程度 | 说明 |
| --- | --- | --- |
| 解锁帧率 / FOV / 去雾等注入解锁 | **完整实现** | 共享内存 ABI、解锁器 DLL 逻辑、挂起注入与 500ms 参数同步；解锁器源码来自 MIT 开源实现并内置特征码自动扫描偏移。注入仍受游戏反作弊与版本更新影响，风险自负。 |
| 祈愿记录、UIGF、实时便笺、签到、公告、扫码登录、角色面板、圣遗物评分 | **完整实现** | 均走米哈游官方接口与公开交换格式；评分公式采用 `ReliquaryScoreCalculator.cs` 的精确公式。 |
| 深渊 / 剧诗 / 危战 / 札记 | **完整实现** | 米游社 GameRecord 接口（Gen2 签名），解析相关层数/轮次/收入数据；若米哈游风控返回 `1034` 需先在浏览器登录米游社过验证码。 |
| 图鉴百科 | **完整实现（本地内嵌）** | 角色/武器/圣遗物/材料/怪物抗性数据内嵌自 `theBowja/genshin-db`（MIT），无需额外下载元数据包；版本更新可在源码更新 JSON 后重编译。 |
| 成就抓取（Yae） | **管道协议兼容，依赖客户端组件** | 已完整实现 `Yae` 命名管道服务端（`YaeAchievementPipe`）与 Protobuf 字段推断。但要让游戏主动向该管道推送数据，仍需游戏进程内运行 `Yae` 抓包模块（`Snap.ContentDelivery` 私有分发仓库目前匿名访问返回 401/404，故未在包内打包闭源 `Yae.dll`）。不使用抓包时，可直接导入第三方 Yae 工具生成的 `UIAF` 文件，功能完全一致。 |
| 插件系统 | **原生 DLL 运行时完整接通 + Rust SDK** | 启用插件在应用启动与开关打开时自动加载运行；支持 `init`/`start`/`stop`/`configure` 生命周期、命令按钮、声明式设置与宿主回调接口（私有 KV、通知、状态、日志、上下文）。模块常驻不卸载，停用通过 `stop` 回收插件后台线程。上游依赖 WinRT/XAML 的插件不能直接加载，需按本 SDK 适配。 |
| 账号密码登录与 Geetest 自动过码 | **未实现（安全考虑）** | 密码登录与自动验证码需要过米哈游风控加密与 Geetest 挑战；本版提供**扫码登录**与系统浏览器登录指引替代，更安全稳定。 |
| 手机验证码登录、HoYoLAB 第三方 / 账密登录、旅行工具 | **待实现（入口已保留）** | 均依赖内嵌网页控件（WebView）：登录需在应用内打开网页并通过 JS 桥接回传 token，旅行工具依赖站点脚本与登录态；CPUI 0.4.3 不提供网页控件，已向 CPUI 提交功能请求 [DEEIX-AI/cpui#675](https://github.com/DEEIX-AI/cpui/issues/675)。账号弹出层保留这些入口，点击会提示未实现并指向该请求。 |
| 游戏包服务器转换（国服↔国际服文件转包） | **未实现** | 涉及数 GB 的 Sophon 资源块差异下载与替换官方启动器 SDK，操作失误易损坏游戏本体，不建议现阶段提供。 |

## 项目结构

```text
src/
├── main.rs                 # 入口（GUI 子系统无黑框 / --demo 演示 / --shots 截图）
├── updater/mod.rs          # cargo-packager-updater 自动更新（检查、进度下载、minisign 验签、安装）
├── background.rs           # 后台任务桥接（含更新检查/下载进度事件）
├── lib.rs                  # 模块声明
├── logger.rs               # 轻量运行日志（内存环形缓冲 + 按天滚动文件 + Cookie/authkey/token 自动脱敏 + panic 捕获）
├── feedback.rs             # 反馈中心核心：客户端信息采集、诊断报告、Issue 预填 URL 长度预算与附件生成
├── hoyolab.rs              # 米游社统一签名 HTTP 客户端（DS v1/v2、LK2/X4/OSX4 盐、错误码提示）
├── injector/mod.rs         # Win32 远程线程 DLL 注入 + 320 字节 IslandEnvironment 共享内存 ABI + 配置实时下发
├── account/                # 玩家概览、角色列表与详情（圣遗物/面板属性）
├── accounts.rs             # 多通行证账号模型与身份识别（aid → mid → Cookie 摘要）
├── game_record/            # 深渊、幻想真境剧诗、幽境危战、札记、活动日历
├── signin/                 # 每日签到状态与领取
├── announcement/           # 游戏公告拉取与 HTML 转文本、直播兑换码
├── qrcode_login/           # 通行证二维码生成（纯 Rust PNG 编码）、轮询与 stoken 换取 cookie_token（扫码与「刷新 Cookie」共用）
├── metadata/               # 内嵌离线元数据（角色/武器/圣遗物/材料/怪物抗性/成就 + 升级成长曲线）
├── reliquary_score/        # 圣遗物评分算法、权重预设与词条评级
├── interchange/            # UIAF v1.1 导入导出与成就档案管理
├── yae/                    # Yae 命名管道服务端 + 手写零依赖 Protobuf 解析器 + 成就字段自动推断
├── plugins/                # 插件清单/目录扫描 + runtime.rs 运行时（自动启停、配置、后台命令、宿主回调）
├── community/              # HOMA 公开社区深渊角色使用率统计
├── gacha/  uigf/  dailynote/  launcher/  storage/  config/  demo/  background/
└── ui/                     # 13 个 CPUI 页面 + 账号弹出层 + 网络图标缓存加载 + 离屏截图器
build.rs                    # 调用 Windows SDK rc.exe 将 assets/icon.ico 嵌入 PE 资源
cliff.toml                  # git-cliff 配置：按 Conventional Commits 生成 Release 更新说明
scripts/
├── build-native.bat        # 编译 UnlockerIsland.dll 与测试夹具
├── msvc-cargo.bat          # MSVC 环境下调用 cargo
└── generate_update_manifest.py # 生成 cargo-packager-updater 兼容的 latest.json
native/
├── unlocker-island/        # MIT 开源 UnlockerIsland 解锁器 C++ 源码（含 MinHook 特征码扫描 Hooks）
├── minhook/                # MinHook 源码（BSD 2-Clause 许可，见 native/minhook/LICENSE.txt）
├── prebuilt/               # 编译好的 UnlockerIsland.dll（Release 构建产物也内嵌进 exe）
├── metadata-bundle/        # 内嵌元数据 JSON（由 theBowja/genshin-db 精简生成）
└── test_target/            # 用于端到端注入测试的目标程序与测试桩 DLL 源码
sdk/
├── rust/                   # snap-ana-plugin-sdk：Plugin trait、HostClient 封装、export_plugin! 宏
└── c/snap_ana_plugin.h     # 纯 C/C++ 开发头文件与 ABI 内存契约说明
examples/plugins/hello/     # 完整示例插件（后台节拍线程 + 命令 + 设置 + 宿主回调）
docs/PLUGIN_DEVELOPMENT.md  # 插件开发完整指南与接口参考
```

## 测试与验证

GitHub Actions CI（`.github/workflows/ci.yml`）在每次 Push 到 `main` 与每次 PR 时并行执行三项检查：

1. **Format Check (`rustfmt`)**：`cargo fmt --all -- --check` 格式门禁。
2. **Build & Test (Windows MSVC)**：先执行 `scripts\build-native.bat` 编译解锁器 DLL 与原生测试桩，再运行 `cargo test --all-targets --locked` 全量测试；固定 Python 3 以保证发布清单脚本契约测试可运行。
3. **MSRV Check (Rust 1.89)**：在 `Cargo.toml` 声明的最低支持版本 `1.89` 上执行 `cargo check --all-targets --locked`，防止依赖升级或新语法悄悄抬高构建门槛。

Release 工作流（`.github/workflows/release.yml`）在打包 NSIS 安装器前同样执行全量 `--locked` 测试。

测试用例按真实场景组织，全部离线可重复执行（网络测试使用 `127.0.0.1` 本地模拟服务器，不访问外网、不需要真实 Cookie）：

- **核心逻辑与跨工具互导（`tests/core_tests.rs`、`tests/business_scenarios.rs`、`tests/system_and_tools_tests.rs`）**：DS 签名复算、国服/美服/欧服多账号 SQLite 跨时区往返、懒更新翻页在已知边界停止、UIGF v2/v3/v4 与 CSV 互导、UIAF 三种导入模式（贪婪/懒惰/覆盖）与事务原子性回滚、武器与角色 90 级面板白值（如护摩之杖暴伤 `66.2%`、胡桃生命 `15552`）、圣遗物推荐评分与特殊能量角色规则、Cookie 隐私落盘保护（子进程隔离环境变量测试）。
- **米游社真实接口 DTO 与 API 契约（`tests/business_scenarios.rs`、`tests/hoyolab_api_contract.rs`）**：按官方 C# DTO 字段结构构造深渊、幻想真境剧诗、幽境危战、角色列表/详情/玩家档案、活动日历响应验证解析；本地 HTTP 服务验证请求头 `DS` 独立验签、国服/海外盐差异、签到 Cookie 过滤（不发送 `login_ticket`/`stoken`）、签到幂等与 Geetest 风控提示、公告 HTML 清洗、HOMA 主备域名切换。
- **协议与原生二进制端到端（`tests/protocol_and_api_e2e.rs`、`tests/injector_e2e.rs`、`tests/updater_e2e.rs`）**：Yae 命名管道真实客户端连接完成 `0xFA/0xFB/0xFD/0xFE/0x04/0x03/0xFF` 协议握手与抓包、取消唤醒与断连清理、损坏/截断 Protobuf 字节安全处理；真实编译并 `LoadLibraryW` 加载插件桩 DLL 调用 `info`/`invoke`/`free` ABI 并验证内存安全与多线程并发；`generate_update_manifest.py` 生成结果与客户端更新器验签全链路契约；真实远程线程注入子进程；minisign 签名安装包验签拒绝篡改。
- **原生插件运行时与 SDK（`tests/plugin_sdk.rs`、`tests/plugin_runtime_e2e.rs`、`tests/plugin_ui_e2e.rs`）**：验证 Rust SDK 导出宏、内存释放与 panic 隔离；真实编译/加载 C 与 Rust SDK 插件动态库完成 `init`/`start`/`stop`/`configure` 生命周期、宿主回调与 KV 持久化、单文件插件和后台自动启动；并通过 `cpui-test` 点击启用开关和命令按钮验证 UI 到 DLL 运行的完整链路。
- **UI 交互与完整工作流（`tests/ui_interaction.rs`、`tests/ui_workflows.rs`、`tests/ui_smoke.rs`、`tests/login_dialog.rs`、`tests/account_popover.rs`）**：13 个页面在「空库/演示数据 × 深浅主题」下离屏渲染；账号弹出层的多账号切换、角色切换、复制 / 移除、刷新 Cookie 与切换后旧请求结果作废；`cpui-test` 真实鼠标键盘与文件对话框模拟驱动完整工作流：祈愿导出 → 二次确认清空 → UIGF 导入恢复、设置页按 UID 查看/删除档案、成就存档空名校验/导入模式/导出/删除、启动预设保存/应用/删除与剪贴板复制、真实子进程启动与反馈诊断报告导出。

## 许可证与致谢

- 主程序与原生桥接代码：[MIT License](LICENSE)。
- 项目 [Snap.Hutao.Remastered](https://github.com/SnapHutaoRemasteringProject/Snap.Hutao.Remastered)（DGP Studio，`Snap.Hutao.Remastered-Archive-main.zip` 对应版本）：本工具基于 MIT License 发布，版权声明保留于 `LICENSE` 与 `LICENSE.upstream-mit`。
- 解锁器 DLL 源码：`UnlockerIsland`（MIT，`native/unlocker-island/LICENSE.txt`）；Hook 库 [MinHook](https://github.com/TsudaKageyu/minhook)：BSD 2-Clause（`native/minhook/LICENSE.txt`）。
- 图鉴元数据：基于 [theBowja/genshin-db](https://github.com/theBowja/genshin-db)（MIT）精简整理。
- UI 框架：[CPUI](https://github.com/DEEIX-AI/cpui)（Apache-2.0）。

本项目为非官方社区作品，与米哈游（HoYoverse）无隶属或背书关系。游戏内客户端修改存在封号风险，请谨慎使用。
