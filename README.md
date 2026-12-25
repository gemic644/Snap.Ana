<p align="center">
  <img src="assets/icon.png" width="128" alt="Snap.Ana Icon"/>
</p>

<h1 align="center">Snap.Ana · 安娜斯塔夏工具箱</h1>

<p align="center">以原神角色「安娜丝塔夏」（Anastasya，霜冕昭苏）命名与形象打造的 Rust + CPUI 原神桌面工具箱</p>

<p align="center">
  基于 <b>Rust</b> + <b>CPUI</b>（纯 CPU 即时模式渲染）重写的原神桌面工具箱<br/>
  包含祈愿统计、深渊/剧诗/危战、角色圣遗物评分、UIAF/UIIF、签到公告、扫码登录、图鉴养成，以及 <b>UnlockerIsland DLL 注入解锁（帧率 / FOV / 去雾等）</b>
</p>

---

## 项目说明

**产品命名与图标**：自 v0.4.0 起，产品正式更名为 **Snap.Ana**，以《原神》角色「安娜丝塔夏」（Anastasya，称号「霜冕昭苏」）为主题，应用图标采用安娜丝塔夏主题头像（`assets/icon.png` / `assets/icon.ico`）。本地 Git 仓库目录与 GitHub 仓库均已同步更名为 `Snap.Ana`。内核采用 **Rust + CPUI** 原生桌面实现，基于 **MIT License** 发布（见 [`LICENSE`](LICENSE) 与 [`LICENSE.upstream-mit`](LICENSE.upstream-mit)）。

v0.2.0 起补齐了游戏内解锁器注入功能：解锁器 DLL 本体采用 MIT 开源许可的 **`UnlockerIsland`**（源码 vendored 于 `native/unlocker-island/`），配合自编译的 **MinHook**（`native/minhook/`）在构建时一起编译成 `UnlockerIsland.dll`。主程序通过 Win32 API 完成挂起启动、远程线程注入、共享内存实时参数同步（机制与 `GameIslandInterop` 一致）。

> **安全与合规警告**：注入解锁器会 Hook 游戏客户端进程内函数，可能违反米哈游用户协议并被反作弊系统检测导致**账号封禁**。本工具仅供学习研究使用，请自行评估并承担风险。注入功能默认关闭，使用前请确保工具以**管理员权限**运行。

---

## 功能总览

| 模块 | 功能详情 | 数据来源 / 机制 |
| --- | --- | --- |
| **总览 (Home)** | 树脂进度、各卡池当前垫抽、最近五星、快速启动 | 本地 SQLite + 便笺缓存 |
| **账号与扫码登录** | 米游社 App **扫码登录免输 Cookie**（真实二维码生成、状态轮询、stoken→cookie_token 自动换取）、自动获取绑定角色与 UID、玩家概览卡片（昵称、冒险等阶、成就数、深渊进度等） | 米哈游 HoYoPlay Passport 接口 + GameRecord `index` |
| **实时便笺** | 原粹树脂按 8 分钟/点本地倒计时、每日委托与额外奖励、洞天宝钱、探索派遣、周本减半与质变仪；支持定时自动刷新 | 米游社 `dailyNote`（DS v2 签名） |
| **每日签到 / 公告 / 兑换码** | 米游社签到状态与奖励查询、一键签到（识别已签到与 Geetest 风控提示）；游戏官方公告列表与正文阅读（HTML 转纯文本）；前瞻直播码获取 | LunaSol 签到接口（LK2 盐 Gen1 DS）+ 官方公告 API（免 Cookie） |
| **深渊 / 剧诗 / 危战** | 深境螺旋（当期/上期楼层星级、上下半角色阵容、战斗胜率、出场榜）、幻想真境剧诗（轮次与奖章）、幽境危战、旅行者的札记（原石/摩拉收入与来源构成）、活动日历、HOMA 社区角色出场率/使用率/持有率统计 | 米游社 GameRecord 接口 + HOMA 公开社区统计 |
| **角色面板与评分** | 拉取米游社角色展柜与详情（命座、武器、面板属性、圣遗物主副词条）；5 部位圣遗物自动评分（ACE/S/A/B/C/D 评级）；内置 6 种权重预设与手动录入圣遗物评分器；武器图鉴查询；角色头像与武器图标网络加载并本地缓存 | 米游社 `character/list`、`character/detail` + 原版 `ReliquaryScoreCalculator` 精确公式 |
| **背包 (UIIF)** | 导入/导出 UIIF v1.0 格式，材料库存写入 SQLite，与养成计算器联动扣减缺口 | 原版 `UIIF` 交换格式 + SQLite |
| **成就 (UIAF)** | 多档案管理、导入/导出 UIAF v1.1、完成度统计、关键词与状态筛选；内置 **Yae 命名管道服务端**（`\\.\pipe\YaeAchievementPipe`），可按原版协议从游戏内 Yae 客户端捕获 Protobuf 包并自动推断字段还原 UIAF | 原版 `UIAF` 格式 + 原版 `Yae` 管道协议与 Protobuf 解析算法 |
| **图鉴百科** | 128 名角色、259 把武器、65 套圣遗物、937 种材料、**353 种怪物（含元素抗性、基础生命/攻击）**、1621 条成就元数据——全部离线内嵌，无需联网即可查询 | MIT 开源项目 `theBowja/genshin-db` 精简打包内嵌 |
| **养成计算** | 角色等级（含突破材料、经验书与摩拉）、天赋等级（含天赋书、周本材料、智识之冕）、武器突破计算；自动扣减背包库存得出缺口；养成计划保存到 SQLite | 官方等级经验表 + 内嵌突破材料表 |
| **祈愿记录 (UIGF)** | 在线抓取（URL / 游戏 `webCaches` 自动提取，懒更新/全量/限速/取消）、7 卡池合并统计（含千星奇域）、软保底概率预测、双击行修改 UP/歪 并落库；UIGF v2/v3/v4 导入、UIGF v4.0 / CSV 导出（时区无损往返） | 米哈游 `getGachaLog` API + SQLite |
| **游戏启动** | 完整 Unity 参数（全屏/无边框/独占全屏/分辨率/显示器/`-platform_type`）、分辨率预设、**多配置启动预设存档切换**、**本地游戏时长统计**、**游戏目录只读属性一键清理**、官方启动器 `hyp://` 唤起 | `GameProcessFactory` 参数对齐 + 本地 SQLite |
| **游戏注入解锁 (Unlocker)** | **解锁帧率**（含切后台自动降帧省电）、**自定义视野 FOV**、**去雾**、抗透视、潜水去马赛克、除草、快速进队、隐藏任务横幅、禁用镜头移动、隐藏伤害数字、强制触屏 UI、手柄键鼠热切换、合成台重定向、冒险之证重定向（快速凯瑟琳）、弱地图检查、游戏时钟加速、对话快速跳过、显示派蒙/旧版派蒙菜单、自定义合成台热键、调试控制台等 **30+ 开关** | `UnlockerIsland.dll`（MinHook Hook + 特征码自动扫偏移）+ 命名共享内存 `4F3E8543-40F7-4808-82DC-21E48A6037A7` 每 500ms 下发配置 |
| **原生插件** | 扫描本地插件目录（`manifest.json` / `plugin.toml` + `.dll`）、启用/停用持久化、按原生 C ABI 加载动态库并调用 `info` / `invoke` | Rust 原生动态库插件 ABI |
| **设置与档案** | 深/浅色主题与 6 种强调色实时切换、多 UID 祈愿档案隔离与删除、Cookie 隐私清理、**应用自动更新（cargo-packager + minisign）** | 本地 SQLite + GitHub Releases `latest.json` |

## 界面预览（按原版页面布局复刻）

主窗口外壳与「主页」严格参照原版 `MainView.xaml`（205px 彩色图标侧边栏 + 44px 自绘标题栏）与 `AnnouncementPage.xaml`（欢迎横幅 + 卡池/活动倒计时 + 原版 7 张 `HomeCard` + 底部三组公告标签）复刻。以下截图全部由程序内置 `--shots` 命令用 CPUI `Offscreen` 真实渲染生成：

| 复刻主页（浅色主题，原版默认） | 深色主题主页 |
| --- | --- |
| ![复刻主页（浅色）](docs/screenshots-light/01-home.png) | ![主页（深色）](docs/screenshots-dark/01-home.png) |
| **角色面板与圣遗物评分** | **游戏注入解锁器** |
| ![角色面板](docs/screenshots-light/04-characters.png) | ![注入解锁](docs/screenshots-light/13-unlocker.png) |
| **深渊战绩** | **图鉴百科** |
| ![深渊](docs/screenshots-light/03-endgame.png) | ![图鉴](docs/screenshots-light/07-wiki.png) |

更多页面的浅色与深色截图分别位于 [`docs/screenshots-light/`](docs/screenshots-light) 与 [`docs/screenshots-dark/`](docs/screenshots-dark)。

### 侧边栏与原版入口对应说明

侧边栏完全按原版顺序与文案排列：

- 顶部：`主页`（即启动默认页 `AnnouncementPage` 仪表盘）、`反馈中心`、`插件管理`
- `工具`：`启动游戏`、`祈愿记录`、`成就管理`、`实时便笺`、`我的角色`、`背包物品`、`养成计划`
- `周期`：`深境螺旋`、`幻想真境剧诗`、`幽境危战`（点击进入对应周期页签）
- `数据`：`角色资料`、`武器资料`、`怪物资料`（对应原版 `WikiAvatarPage` / `WikiWeaponPage` / `WikiMonsterPage`）
- 底部：用户卡片（头像、昵称、`天空岛 | Lv.`；点击左下角头像弹出「米游社登录」：扫码登录 / Cookie 凭据 / 玩家概览）与左下角 `设置`

侧边栏图标与卡片图标（冰蓝月亮、金徽章、原石、旅行者札记 Logo 等）直接取自原版 MIT 许可仓库 `Resource/Navigation` 与 `Resource/Icon`。日常签到/兑换码功能入口位于主页的签到卡片与「前瞻直播兑换码」按钮；游戏注入解锁页可从「启动游戏」页内「解锁帧率 / 改 FOV / 去雾 注入参数」入口进入。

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
- `latest.json` 由 GitHub Actions 发布工作流在每次打 `v*.*.*` 标签时生成并上传，格式：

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
- 私钥只保存在 GitHub Actions Secret（`CARGO_PACKAGER_SIGN_PRIVATE_KEY`）与本地仓库外目录，**绝不提交到仓库**；公钥内嵌在程序中用于验签。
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
3. 在「游戏注入解锁」页调整目标帧率、FOV、去雾等参数（所有改动实时保存，注入后修改也会每 500ms 推送给游戏内 DLL）。
4. 点击顶部 **「挂起启动并注入游戏」**（推荐，相当于原版默认启动方式）：程序先挂起创建游戏进程，注入 DLL，通过特征码扫描在游戏内自动定位 `SetFov` / `SetFps` 等函数并挂钩，随后恢复游戏主线程。
   - 若游戏已在运行，也可点 **「注入已运行的游戏」** 尝试附加注入（部分函数在游戏已初始化后挂钩可能受限，以挂起注入最稳定）。
   - 千星奇域场景下 DLL 内置了防干扰保护（除白名单房间外会自动恢复 60 帧并禁用大部分修改），与原版行为一致。

### 米游社扫码登录

点击左下角用户头像弹出「米游社登录」（未登录时自动弹出二维码）→ 用手机**米游社 App 扫码并确认**，程序会自动把 stoken 兑换为 `cookie_token`（带 Gen2 DS 签名）、填入 Cookie 并在后台获取绑定角色的 UID 与玩家概览，全程无需手动复制字符串。过期二维码自动停止轮询，点击二维码或「刷新二维码」即可重新生成；也可切换到「手动填写 Cookie」粘贴凭据（UID 留空会自动带出绑定角色，支持多角色下拉切换）。勾选「在本机记住登录」后凭据写入 `%LOCALAPPDATA%\SnapAna\cookie.local` 供下次启动自动恢复，默认仅保留在内存。

### 数据导入导出格式兼容性

- **UIGF**：导入 v2.2~v4.0，导出 v4.0（兼容非原版抽卡分析工具）。
- **UIAF**：导入/导出 v1.1，状态字段按原版写为数字（`1` 未完成、`2` 已完成待领、`3` 已领取），读取兼容字符串枚举名。
- **UIIF**：导入/导出 v1.0，材料数量直接写入库存表并驱动养成缺口计算。

## 与原版完全等价 vs 存在边界的地方（如实说明）

| 功能 | 复刻程度 | 说明 |
| --- | --- | --- |
| 解锁帧率 / FOV / 去雾等注入解锁 | **机制等价** | 同一套共享内存 ABI、同一套解锁器 DLL 逻辑、同样的挂起注入与 500ms 参数同步；解锁器源码来自 MIT 开源实现并内置特征码自动扫描偏移。注入仍受游戏反作弊与版本更新影响，风险自负。 |
| 祈愿记录、UIGF、实时便笺、签到、公告、扫码登录、角色面板、圣遗物评分 | **完整实现** | 均走米哈游官方接口与公开交换格式；评分公式逐行对齐原版 `ReliquaryScoreCalculator.cs`。 |
| 深渊 / 剧诗 / 危战 / 札记 | **完整实现** | 米游社 GameRecord 接口（Gen2 签名），解析相关层数/轮次/收入数据；若米哈游风控返回 `1034` 需先在浏览器登录米游社过验证码。 |
| 图鉴百科与养成计算 | **完整实现（本地内嵌）** | 角色/武器/圣遗物/材料/怪物抗性数据内嵌自 `theBowja/genshin-db`（MIT），无需下载原版私有 `Snap.Metadata` 包；版本更新可在源码更新 JSON 后重编译。 |
| 成就与背包抓取（Yae） | **管道协议兼容，依赖客户端组件** | 已完整实现 `Yae` 命名管道服务端（`YaeAchievementPipe`）与原版 Protobuf 字段推断/背包解析。但要让游戏主动向该管道推送数据，仍需游戏进程内运行原版的 `Yae` 抓包模块（原版的 `Snap.ContentDelivery` 私有分发仓库目前匿名访问返回 401/404，故我们未在包内打包闭源 `Yae.dll`）。不使用抓包时，可直接导入第三方 Yae 工具生成的 `UIAF`/`UIIF` 文件，功能完全一致。 |
| 插件系统 | **原生 Rust 插件 + 目录管理** | 上游原版插件依赖 .NET 与 WinUI 3 XAML 控件树，无法在纯 Rust 进程中直接加载执行；本版提供原生 Rust 动态库插件 ABI（`info`/`invoke`）与启用管理。 |
| 账号密码登录与 Geetest 自动过码 | **未实现（安全考虑）** | 密码登录与自动验证码需要过米哈游风控加密与 Geetest 挑战，原版也是回退到 WebView2 浏览器让用户人工过验证码；本版提供**扫码登录**与系统浏览器登录指引替代，更安全稳定。 |
| 游戏包服务器转换（国服↔国际服文件转包） | **未实现** | 涉及数 GB 的 Sophon 资源块差异下载与替换官方启动器 SDK，操作失误易损坏游戏本体，不建议在重写初期提供。 |

## 项目结构

```text
src/
├── main.rs                 # 入口（GUI 子系统无黑框 / --demo 演示 / --shots 截图）
├── updater/mod.rs          # cargo-packager-updater 自动更新（检查、进度下载、minisign 验签、安装）
├── background.rs           # 后台任务桥接（含更新检查/下载进度事件）
├── lib.rs                  # 模块声明
├── hoyolab.rs              # 米游社统一签名 HTTP 客户端（DS v1/v2、LK2/X4/OSX4 盐、错误码提示）
├── injector/mod.rs         # Win32 远程线程 DLL 注入 + 320 字节 IslandEnvironment 共享内存 ABI + 配置实时下发
├── account/                # 玩家概览、角色列表与详情（圣遗物/面板属性）
├── game_record/            # 深渊、幻想真境剧诗、幽境危战、札记、活动日历
├── signin/                 # 每日签到状态与领取
├── announcement/           # 游戏公告拉取与 HTML 转文本、直播兑换码
├── qrcode_login/           # 通行证二维码生成（纯 Rust PNG 编码）、轮询与 stoken 换取 cookie_token
├── metadata/               # 内嵌离线元数据（角色/武器/圣遗物/材料/怪物抗性/成就 + 升级成长曲线）
├── reliquary_score/        # 原版圣遗物评分算法、权重预设与词条评级
├── cultivation/            # 等级/天赋/武器材料计算、库存扣减与计划存档
├── interchange/            # UIAF v1.1 与 UIIF v1.0 导入导出与档案管理
├── yae/                    # Yae 命名管道服务端 + 手写零依赖 Protobuf 解析器 + 成就字段自动推断
├── plugins/                # 原生动态库插件扫描、启停状态、LoadLibrary/GetProcAddress 加载与调用
├── community/              # HOMA 公开社区深渊角色使用率统计
├── gacha/  uigf/  dailynote/  launcher/  storage/  config/  demo/  background/
└── ui/                     # 15 个 CPUI 页面 + 网络图标缓存加载 + 离屏截图器
build.rs                    # 调用 Windows SDK rc.exe 将 assets/icon.ico 嵌入 PE 资源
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
```

## 测试与验证

仓库包含 33+ 项自动化测试（全部纳入 GitHub Actions Windows CI）：

- 核心逻辑：DS 签名、UIGF 时区无损往返、SQLite 去重与覆盖保护、米游社各接口解析、圣遗物评分系数（精确比对原版公式）、UIAF 合并保护与状态字符串兼容、UIIF 库存往返、元数据加载与成长曲线精确值（如胡桃 90 级满突破生命值 `15552`、攻击 `106`、暴伤 `38.4%`）。
- 图鉴与养成：突破材料区间覆盖、天赋皇冠统计、计划存取。
- Yae 协议：手写 Protobuf 编解码、打乱字段号后的成就字段自动推断、背包物品（武器精炼、圣遗物主副词条与 packed repeated 编码）解析。
- **自动更新端到端测试 (`tests/updater_e2e.rs`)**：启动本地 HTTP 服务模拟 GitHub Releases，真实 minisign 密钥签名安装包 → 验证检测更高版本、下载与签名校验通过；篡改一个字节的安装包必须验签失败并拒绝安装。
- **真实远程注入端到端测试 (`tests/injector_e2e.rs`)**：挂起启动真实子进程 `child_sleep.exe` → `VirtualAllocEx` + `WriteProcessMemory` + `CreateRemoteThread(LoadLibraryW)` 注入真实编译的测试 DLL → 验证 DLL 在目标进程内回写 `Started` 与 UID，以及宿主修改 FOV/帧率后**在目标进程内部**被注入线程实时读取生效。
- UI 测试：15 个页面在「空库/有数据 × 深/浅色」下的 CPUI 离屏像素渲染测试，以及 `cpui-test` 真实鼠标点击侧边栏 15 项导航、开关切换、Tab 切换与双击表格行的交互测试。

## 许可证与致谢

- 主程序与原生桥接代码：[MIT License](LICENSE)。
- 上游原项目 [Snap.Hutao.Remastered](https://github.com/SnapHutaoRemasteringProject/Snap.Hutao.Remastered)（胡桃工具箱重制版，DGP Studio，`Snap.Hutao.Remastered-Archive-main.zip` 对应版本）：本工具内核由其以 Rust + CPUI 原生桌面重写而来，基于 MIT License 发布，原版权声明保留于 `LICENSE` 与 `LICENSE.upstream-mit`。
- 解锁器 DLL 源码：基于上游 `Snap.Hutao.Remastered.UnlockerIsland` 实现（MIT，`native/unlocker-island/LICENSE.txt`）；Hook 库 [MinHook](https://github.com/TsudaKageyu/minhook)：BSD 2-Clause（`native/minhook/LICENSE.txt`）。
- 图鉴元数据：基于 [theBowja/genshin-db](https://github.com/theBowja/genshin-db)（MIT）精简整理。
- UI 框架：[CPUI](https://github.com/DEEIX-AI/cpui)（Apache-2.0）。

本项目为非官方社区作品，与米哈游（HoYoverse）无隶属或背书关系。游戏内客户端修改存在封号风险，请谨慎使用。
