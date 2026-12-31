<p align="center">
  <img src="assets/icon.png" width="128" alt="Snap.Ana Icon"/>
</p>

<h1 align="center">Snap.Ana · 安娜丝塔夏工具箱</h1>

<p align="center">
  以「安娜丝塔夏」为主题的《原神》桌面工具箱 · Rust + CPUI 原生构建 · 单文件免运行库
</p>

<p align="center">
  <a href="https://github.com/gemic644/Snap.Ana/releases/latest"><img src="https://img.shields.io/github/v/release/gemic644/Snap.Ana" alt="Release"/></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-blue" alt="Platform"/>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="License"/></a>
</p>

Snap.Ana 是一款基于 Rust 与 CPUI（纯 CPU 即时模式渲染）编写的非官方《原神》桌面工具，无需 .NET 或 WebView2 运行时，集成了祈愿统计、战绩查询、日常签到、图鉴百科、游戏启动与画面解锁等功能。

> **风险警告**：注入解锁功能会 Hook 游戏进程，可能违反米哈游用户协议并导致**账号封禁**。相关功能默认关闭，仅供学习研究，请自行评估并承担风险。

## 功能特性

- **祈愿记录**：自动提取或粘贴链接抓取记录，多卡池合并统计、垫抽与软保底预测，支持 UIGF v2/v3/v4 导入及 UIGF v4.0 / CSV 导出。
- **战绩与角色**：深境螺旋、幻想真境剧诗、幽境危战与旅行者的札记；角色展柜面板与圣遗物自动评分，附角色/武器/怪物等离线图鉴百科。
- **日常与签到**：实时便笺（树脂、委托、洞天宝钱、派遣等）自动刷新，米游社每日签到（支持每天自动签到）、游戏公告与前瞻兑换码。
- **账号管理**：米游社 App 扫码登录免复制 Cookie，支持多账号与多角色切换、Cookie 刷新及本机记住登录。
- **成就管理**：多档案管理与 UIAF v1.1 导入导出，兼容 Yae 命名管道协议捕获成就。
- **游戏启动**：分辨率与 Unity 启动参数配置、多套启动预设、本地游戏时长统计、版本检查/修复/预下载入口，以及联动启动 BetterGI。
- **游戏解锁（UnlockerIsland）**：解锁帧率、自定义 FOV、去雾等 30+ 项画面与交互开关，支持挂起启动注入与运行中附加注入。
- **原生插件**：进程内 DLL 插件运行时，提供声明式命令与设置项，附带 Rust / C SDK 与示例插件。
- **桌面体验与维护**：深色/浅色主题与多种强调色，应用内自动更新（minisign 签名校验），内置反馈中心可一键提交脱敏后的 GitHub Issue。

## 界面预览

| 主页（浅色） | 主页（深色） |
| --- | --- |
| ![主页（浅色）](docs/screenshots-light/01-home.png) | ![主页（深色）](docs/screenshots-dark/01-home.png) |
| **角色面板与圣遗物评分** | **游戏注入解锁** |
| ![角色面板](docs/screenshots-light/04-characters.png) | ![注入解锁](docs/screenshots-light/13-unlocker.png) |
| **深境螺旋战绩** | **图鉴百科** |
| ![深境螺旋](docs/screenshots-light/03-endgame.png) | ![图鉴百科](docs/screenshots-light/07-wiki.png) |

更多浅色与深色页面截图见 [`docs/screenshots-light/`](docs/screenshots-light) 和 [`docs/screenshots-dark/`](docs/screenshots-dark)。

## 下载与安装

系统要求：**Windows 10 / 11 x64**。普通功能无需管理员权限。

### 安装版（推荐）

前往 [Releases](https://github.com/gemic644/Snap.Ana/releases/latest) 下载 `snap-ana_<版本>_x64-setup.exe` 安装：

- 默认安装到 `%LOCALAPPDATA%\Snap.Ana`，无需管理员权限，支持应用内一键检查与自动更新。
- 安装包已附带解锁器 `UnlockerIsland.dll` 与卸载程序。

### 便携版

下载 `snap-ana-windows-x64.zip` 解压后运行 `snap-ana.exe`。解锁器 DLL 已内嵌于主程序，单 exe 也可运行；便携版在应用内更新时会转为标准安装版。

应用数据（数据库、日志、插件与配置）保存在 `%LOCALAPPDATA%\SnapAna\`。

## 使用指南

### 登录米游社

点击左下角头像打开账号面板，选择「米游社 ›」即可扫码登录（或手动粘贴 Cookie）。勾选「在本机记住登录」后，下次启动会自动恢复账号。

### 游戏注入解锁（帧率 / FOV / 去雾）

1. 右键以**管理员身份**运行本工具（或点击启动页上的「以管理员身份重启本工具」）。
2. 在「启动游戏」页确认游戏主程序路径（`YuanShen.exe` 或 `GenshinImpact.exe`）。
3. 切换到「注入选项」标签，开启右上角「注入」开关并调整参数。
4. 点击「启动游戏」挂起注入并启动；也可使用「注入已运行的游戏」或开启「游戏启动时自动注入」。

修复、更新与预下载均调用官方启动器完成，本工具不下载或改写游戏文件。

### 祈愿与成就数据

- **祈愿记录**：在「祈愿记录」页点击更新即可自动提取链接抓取；支持与其他工具通过 UIGF 文件互导。
- **成就**：可直接导入其他 Yae 工具生成的 UIAF 文件；若使用支持 Yae 协议的抓包模块，也可通过内置命名管道直接接收数据。

### 插件

在「插件管理」页点击「安装插件」选择插件所在文件夹即可安装，通过「启用」开关加载或停用。开发自己的插件请参阅 [插件开发指南](docs/PLUGIN_DEVELOPMENT.md)，示例见 [`examples/plugins/hello`](examples/plugins/hello)。

### 反馈问题

遇到异常请前往侧边栏「反馈中心」：可先检索常见问题、导出诊断报告，或点击「一键提交 Issue」自动附带已脱敏的环境信息与运行日志。

## 已知限制

- 手机号验证码登录、HoYoLAB 第三方登录与「旅行工具」依赖内嵌网页控件，当前版本暂不可用（入口保留，扫码登录与手动 Cookie 不受影响）。
- 不支持账号密码自动登录与自动过验证码。
- 成就捕获依赖外部 Yae 抓包模块，本工具不打包该模块；未安装时可正常使用 UIAF 导入导出。
- 不支持国服与国际服游戏文件互转。

## 从源码构建

环境要求：**Rust 1.89+（x86_64-pc-windows-msvc）**、**Visual Studio 2022+（含 MSVC C++ 工具链与 Windows SDK）**；打包安装包还需 **Python 3**。

```bat
git clone https://github.com/gemic644/Snap.Ana.git
cd Snap.Ana

rem 编译原生解锁器 DLL
scripts\build-native.bat

rem 运行测试
scripts\msvc-cargo.bat test

rem 构建 Release 主程序（解锁器 DLL 会自动内嵌）
scripts\msvc-cargo.bat build --release --bin snap-ana
```

如需构建 NSIS 安装包，安装 `cargo-packager` 0.11.8 并设置签名私钥环境变量后执行（打包前会自动触发上面的 DLL 与主程序编译）：

```bat
cargo install cargo-packager --version 0.11.8 --locked
set CARGO_PACKAGER_SIGN_PRIVATE_KEY=<私钥或私钥文件路径>
cargo packager --release --formats nsis --out-dir dist/packager --binaries-dir target/release
```

### 运行参数

| 参数 | 说明 |
| --- | --- |
| 无参数 | 正常启动应用 |
| `--demo` | 使用独立的临时演示数据库启动，预置各页面演示数据，不影响真实数据 |
| `--shots [目录] [--dark]` | 离屏渲染导出全部页面的 PNG 截图（加 `--dark` 导出深色主题） |

## 相关文档

- [插件开发指南](docs/PLUGIN_DEVELOPMENT.md)：插件 ABI、Rust / C SDK 与宿主 API 参考
- [架构与上游对照说明](docs/MIGRATION.md)：从 Snap.Hutao.Remastered（C# / WinUI 3）重写的架构设计与领域规则映射

CI 会在每次提交与 PR 时执行 `rustfmt` 检查、Windows MSVC 全量测试和 Rust 1.89 MSRV 检查。

## 许可证与致谢

本项目基于 [MIT License](LICENSE) 发布。

- 参考与上游项目：[Snap.Hutao.Remastered](https://github.com/SnapHutaoRemasteringProject/Snap.Hutao.Remastered)（MIT，见 `LICENSE.upstream-mit`）
- 解锁器与 Hook 库：`UnlockerIsland`（MIT，`native/unlocker-island/LICENSE.txt`）、[MinHook](https://github.com/TsudaKageyu/minhook)（BSD 2-Clause）
- 图鉴元数据：[theBowja/genshin-db](https://github.com/theBowja/genshin-db)（MIT）
- UI 框架：[CPUI](https://github.com/DEEIX-AI/cpui)（Apache-2.0）

本项目为非官方社区作品，与米哈游（HoYoverse）无隶属或背书关系。使用游戏客户端修改功能存在封号风险，请谨慎使用。
