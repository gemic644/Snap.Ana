# 从 Snap.Hutao.Remastered（C# / WinUI 3）到 Snap.Hutao.Rust（Rust / CPUI）

本文记录重写时的因果机制与关键映射，解释**为什么这么做**以及哪些细节必须与原项目保持一致才能兼容用户的真实数据。

## 1. 架构与运行机制对比

| 维度 | 原版（C#） | 本重写版（Rust） | 因果机制 |
| --- | --- | --- | --- |
| UI 模型 | MVVM：`INotifyPropertyChanged` + `x:Bind` / `Binding` + 源生成器 | 即时模式：`impl App for SnapAnaApp { fn ui(&mut self, ui: &mut Ui) }` | CPUI 每帧用当前 `self` 状态重新描述控件树，控件结果就地返回（如 `if ui.button("X").clicked()`），因此不需要 `ObservableProperty`、属性通知派发器或命令绑定器；同一字段即 UI 数据源，不存在“界面状态与模型状态不同步”这一整类 bug |
| UI 绘制 | WinUI 3 / DirectComposition / GPU | CPUI 0.4 软件光栅化（CPU） | 无需创建 GPU 设备与交换链，内存占用小、启动快；CPUI 内部做脏矩形局部重绘与字体整形缓存 |
| 多线程 | `Task` + `ITaskContext.SwitchToMainThreadAsync()` | `std::thread` + `mpsc::Sender<TaskEvent>` + `cpui::Waker` | Rust 中 `&mut self` 不可跨线程共享给 `Ui`；后台线程只发送不可变消息事件并通过 `Waker` 唤醒事件循环，所有 `ui.toast(...)`、控件写入和 `&mut self` 修改都在主线程完成，既零锁竞争又避免跨线程 UI 调用 |
| 持久化 | EF Core（`Migrations/` + `CompiledModel`）+ SQLite | `rusqlite`（bundled SQLite）+ `WAL` + 原生 SQL | 原版 EF 编译模型和 30+ 个 Migration 文件绑定 C# 类型；Rust 版采用固定 Schema 的 UPSERT，启动零迁移开销，可直接跨版本读取 |
| 依赖运行时 | .NET 9、Windows App SDK、WebView2、MSIX 证书签名 | 单个原生 `.exe`（静态链接 CRT 与 SQLite） | 去掉 .NET 托管运行时与 WinRT 激活链路，消除 `Package.appxmanifest` 开发者证书信任问题 |

## 2. 核心领域规则的精确复刻

### 2.1 卡池归并（QueryType）

原文件：`Web/Hoyolab/Hk4e/Event/GachaInfo/GachaConfigTypeExtension.cs`、`Service/GachaLog/Factory/TypedWishSummaryBuilderContext.cs`

- `SpecialActivityAvatar (400)` 合并到 `ActivityAvatar (301)`。这就是为什么 UIGF 文件里 `gacha_type` 可能是 `"400"`，但 `uigf_gacha_type` 是 `"301"`，且统计时角色活动池要把两者一起算入当前垫抽——两个同期角色池共享大小保底与抽数计数。
- 千星奇域活动卡池 `20011 / 20012 / 20021 / 20022` 合并到 `UgcAvatarEvent (2000)` 汇总。
- 抓取的卡池列表为 `[100, 200, 301, 302, 500]`（`NewBie, Standard, ActivityAvatar, ActivityWeapon, ActivityCity`），分页大小 `size = 20`（千星奇域部分接口 `size = 5` 在本版常规抓取中未启用）。
- 保底阈值：角色 / 集录 / 常驻 / 新手 `90` 抽五星保底、`10` 抽四星保底；武器池 `80` 抽五星保底、`10` 抽四星保底。

### 2.2 星级与物品类别判定

原版用 ID 位数区分角色（8 位 `10xxxxxx`）与武器（5 位 `1xxxx`），并用 `rank_type` / 元数据表查品质。Rust 版优先使用 API / UIGF 返回的 `item_type`（"角色"/"武器"）与 `rank_type`（`5`/`4`/`3`），在字段缺失时再回退到 ID 位数判断。相比原版依赖静态元数据包映射，这带来两个直接收益：

1. 新角色刚上线、元数据包还没更新时，API 返回的 `rank_type` 依然准确，不会出现“未收录物品星级未知”的断层；
2. 不需要打包几十 MB 的静态 JSON 元数据，程序保持轻量。

### 2.3 UIGF 字段与时间语义（极易出错处）

对照原版 `Hk4eItem.cs` 与 `AbstractUIGF40ExportService.cs`：

1. **枚举序列化**：原版 `NumberStringEnumConverter` 的 `writeAs = NumberString`，即写出 `"gacha_type": "301"`（带引号的数字字符串）而不是 `301`。本版导出与此完全一致；导入时同时兼容数字 `301` 和字符串 `"301"`。
2. **`timezone` 字段含义**：UIGF 规范中 `timezone` 是**服务器时区的 UTC 偏移小时**（美服 `-5`、欧服 `1`、其他 `8`），不是 Windows 时区 ID 也不是分钟。原版 `InferRegionTimeZone(uid)` 通过 UID 倒数第 9 位（`'6' → -5`，`'7' → 1`，其余 `8`）推导。
3. **`time` 字段转换**：数据库内存放 UTC 时刻（`time_unix` + `tz_offset`），导出时用 `utc + timezone 小时` 格式化为 `"yyyy-MM-dd HH:mm:ss"`；导入时把字符串按 `timezone` 偏移解析回固定偏移时间。这样同一账号跨地区导出再导入，Unix 时间戳分秒不差。
4. **版本差异**：
   - v2.2~v2.4：顶层 `list`，`info.uid` 为字符串或数字，可能没有 `uigf_gacha_type`；
   - v3.0：顶层 `list`，`info.region_time_zone` 提供偏移；
   - v4.0：顶层 `hk4e: [{ uid, timezone, list }]`，支持多 UID 合一文件。

### 2.4 祈愿抓取缓存提取与增量

原版 `GachaLogQueryWebCacheProvider` 与 `GachaLogFetchContext` 做了两件关键的事，本版完整复刻：

1. **先复制再读取**：游戏运行时会锁定 Chromium 缓存文件 `data_2`，直接 `File::open` 常报 `Access Denied` / 共享冲突。因此先复制到临时目录再扫描字节流。
2. **倒序查找 URL 标记**：在缓存字节中从后往前搜索 `https://webstatic.mihoyo.com/hk4e/event/e20190909gacha`（国服）或 `https://gs.hoyoverse.com/genshin/event/e20190909gacha`（国际服），截取到 `\0` 为止的 UTF-8 字符串，并验证包含 `authkey=`。倒序保证拿到的是用户**最近一次**打开祈愿页生成的 `authkey`。
3. **限速与懒更新**：分页请求 `end_id` 传上一页最后一条记录的 `id`；懒更新模式遇到 `item.id <= db_newest_id` 立即停止翻页；每页之间随机休眠 800~1400 ms 模拟正常浏览，降低触发米哈游接口风控的概率。

### 2.5 实时便笺 DS v2 签名

原版 `DataSignAlgorithm.cs` + `DataSignOptions.cs` + `GameRecordClient`：

- 请求头 `DS = "{t},{r},{md5_hex}"`，其中 `t` 为秒级 Unix 时间戳，`r` 为 6 位随机字母数字；
- 待哈希串：`salt={salt}&t={t}&r={r}&b={body}&q={sorted_query}`（GET 便笺时 `body` 为空字符串）；
- `q` 的计算：对 URL query 先 **Percent-Decode**，再按参数名升序排序，用 `&` 拼接；
- 盐值与版本头：国服 `SaltType.X4 = xV8v4Qu54lUKrEYFZkJhB8cuOh9Asafs`、`x-rpc-app_version: 2.119.0`、`x-rpc-tool_verison: v5.0.1-ys`（注意原版请求头就是这个拼写 `verison`）、`Referer: https://webstatic.mihoyo.com`；国际服 `SaltType.OSX4 = h4c1d6ywfq5bsbnbhm1bzq7bxzzv6srt`、`app_version 4.20.0`、无 Referer 头。

### 2.6 游戏启动命令行与进程安全

对照 `Service/Game/Launching/GameProcessFactory.cs`：

```
-popupwindow                                  （is_borderless 为真时追加）
-window-mode exclusive                        （is_exclusive 为真时追加）
-screen-fullscreen 1|0                        （无条件追加）
-screen-width W                               （width_enabled 为真时追加）
-screen-height H                              （height_enabled 为真时追加）
-monitor N                                    （monitor_enabled 为真时追加，1 起始）
-platform_type PT                             （platform_type_enabled 为真时追加）
```

Rust 版通过 `std::process::Command::new(exe).args(&args)` 传递 argv 数组，不经过 `cmd.exe /c`，因此用户输入的额外参数或路径中包含 `&`、`|`、`>` 等字符不会被解释为 shell 控制符。

**刻意移除的能力**：原版 `LaunchOptions` 中 `TargetFps`、`TargetFov`、`DisableFog`、`RemoveOpenTeamProgress` 等开关底层依赖向游戏内存写入补丁字节（`Service/Game/Launching/Handler/` 下的内存写入处理器）。在反作弊系统（HoYoKProtect / mhyprot）下，第三方进程写内存是高风险封号行为，因此本重写版坚决不实现，只在 `docs/` 与 UI 中说明原因。

## 3. 测试策略

`tests/` 下分三层验证，全部在 CI（Windows）上无 GPU 运行：

1. `core_tests.rs`（10 项）：覆盖 URL 解析（含百分号编码 `authkey`）、webCache 字节扫描与目录优先级、DS v2 MD5 精确公式、UID 区域/时区映射、Unity 参数逐项比对、UIGF v2/v3/v4 混排导入与往返时区一致性、SQLite 去重与 UP 覆盖持久化、便笺 API JSON 解析、软保底条件概率单调性。
2. `ui_smoke.rs`（1 项）：用 CPUI `Offscreen` 在内存中把 5 个主页面及祈愿页全部 3 个 Tab 真实绘制为 1280×800 像素缓冲，断言非背景像素数量足够（防止“编译通过但界面空白”）。
3. `ui_interaction.rs`（6 项）：使用官方 `cpui-test` 通过辅助功能树定位控件，注入真实鼠标点击与键盘输入：侧边栏 5 页导航、点击“演示数据”按钮写入 SQLite、Tab 切换、搜索框输入、主题切换、启动页分辨率预设点击、双击五星表格行写回 SQLite。
