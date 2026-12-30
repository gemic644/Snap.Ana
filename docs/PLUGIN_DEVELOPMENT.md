# Snap.Ana 原生插件开发指南

Snap.Ana 提供一套**原生动态库插件（Native Plugin）**机制：插件以 `.dll` 形式运行在 **Snap.Ana 主程序进程内**，通过稳定的 C ABI 函数表与 UTF-8 JSON 报文与宿主交互。

> 重要边界
> - 插件代码运行在 **Snap.Ana 进程**，不会被注入到原神游戏进程。要修改游戏内部画面/帧率/交互（如 FOV、解锁帧率），请使用「启动游戏 → 注入选项」的 UnlockerIsland，而不是本插件目录。
> - 插件拥有当前运行用户的完整本机权限（原生代码无进程沙箱）。宿主通过 `permissions` 管理标准宿主接口的访问与界面透明展示，但这不能阻止恶意代码直接调用系统 API。只安装可信来源的插件。
> - 当前不支持在插件内直接渲染任意 WinUI / XAML 控件树。插件界面通过**声明式命令按钮、声明式设置表单、状态栏文本、Toast 通知和最近日志/输出**呈现。

---

## 1. 插件能提供什么能力

| 能力 | 实现方式 | 宿主入口 |
| --- | --- | --- |
| 启动时自动运行 / 后台常驻任务 | 导出 `start` / `stop` 生命周期函数 | 应用启动时自动恢复已启用插件；用户切换启用开关即启停 |
| 一次性初始化 | 导出 `init`（接收宿主 API 函数表与上下文 JSON） | 模块首次加载后调用一次 |
| 工具按钮 / 动作 | `contributes.commands` 声明命令 | 插件卡片「详情与命令」自动生成按钮，点击后台调用 `invoke` |
| 插件设置面板 | `contributes.settings` 声明字段 | 自动生成开关、下拉框、文本/数字输入框，保存到独立 `config.json` 并调用 `configure` |
| 查询应用上下文 | 宿主接口 `app.get_context` | 获取插件配置、数据目录、离线模式、游戏运行状态、当前 UID 等 |
| 私有键值存储 | 宿主接口 `storage.get` / `storage.set` | 持久化到插件数据目录 `kv.json`，无需自己处理文件并发锁 |
| 用户反馈与可观测性 | `ui.toast`、`status.set`、`log.write` | 右下角通知、卡片状态行、应用日志与卡片「最近日志」 |
| 打开外部链接 | 宿主接口 `shell.open_url` | 系统默认浏览器打开 `http/https` 链接（需 `open_url` 权限） |
| 自定义调用 / 调试 | 导出 `invoke` + 页面「开发调试」输入框 | 直接发送任意合法 JSON 请求并查看完整响应 |

### 启停语义

- **启用**：写入 `<插件目录>/.states.json`，随后在后台加载 DLL（若未加载）、调用 `init`（首次）、调用 `start`。
- **停用**：写入 `.states.json` 为 `false`，随后在后台调用 `stop`。不会卸载 DLL，也不会阻塞 UI。
- **重启**：插件卡片提供「重启插件 / 重试启动」按钮，严格先完成 `stop` 再执行 `start`。
- **配置持久化**：存放在 `<数据目录>/plugin-data/<安全ID>-<哈希>/config.json`；`kv.json` 也位于同一目录（Windows 默认 `<数据目录>` 为 `%LOCALAPPDATA%\SnapAna`）。
- **进程退出**：应用退出时对所有正在运行的插件尽力调用一次 `stop`（整体最多等待 2 秒）。

---

## 2. 快速开始（Rust SDK，推荐）

仓库内置 Rust SDK：`sdk/rust`（crate 名 `snap-ana-plugin-sdk`），以及完整可编译示例：`examples/plugins/hello`。

### 2.1 用 SDK 写一个插件

新建一个 `cdylib` crate：

```toml
# Cargo.toml
[lib]
crate-type = ["cdylib"]

[dependencies]
serde_json = "1"
snap-ana-plugin-sdk = { path = "path/to/Snap.Ana/sdk/rust" }
```

```rust
// src/lib.rs
use serde_json::{json, Value};
use snap_ana_plugin_sdk::{HostClient, Plugin};

#[derive(Default)]
struct MyPlugin;

impl Plugin for MyPlugin {
    fn start(&mut self, config: &Value, host: HostClient) -> Result<(), String> {
        host.set_status("插件已开始运行")?;
        Ok(())
    }

    fn stop(&mut self, host: HostClient) -> Result<(), String> {
        host.set_status("插件已停止")?;
        Ok(())
    }

    fn invoke(&mut self, req: &Value, _host: HostClient) -> Result<Value, String> {
        match req.get("command").and_then(Value::as_str) {
            Some("say-hello") => {
                let name = req["config"]["who"].as_str().unwrap_or("旅行者");
                Ok(json!({ "message": format!("你好，{name}！") }))
            }
            _ => Err("未知命令".into()),
        }
    }
}

snap_ana_plugin_sdk::export_plugin!(MyPlugin);
```

> 提示：SDK 中 `start` / `stop` / `configure` / `invoke` 的 `host` 参数类型是 `HostClient`（实现了 `Copy`），例如 `fn start(&mut self, config: &Value, host: HostClient)`。`HostClient` 按值传递，因此可以直接把它 `move` 进自己创建的后台线程里使用。如需插件后台线程共享，可在 `init(&mut self, host: HostClient, context: Value)` 中保存一份克隆。

SDK 宏会自动生成全部 C ABI 导出、JSON 序列化/反序列化、返回值内存释放配对、`catch_unwind` panic 隔离（Rust panic 不会跨越 C ABI 导致宿主崩溃，且锁中毒后可继续调用）。插件结构体需实现 `Default`。

### 2.2 编译并安装

1. 在 Windows MSVC 环境构建（必须与 Snap.Ana 同为 x64）：

   ```powershell
   cargo build --release
   ```

2. 新建插件文件夹（例如 `MyPlugin/`），放入：
   - 编译出的 DLL，重命名或在 `manifest.json` 中通过 `entry` 指定（例如 `my_plugin.dll`）。
   - `manifest.json`（见下一节）。

3. 打开 Snap.Ana「插件管理」：
   - 点击「安装插件」选择该文件夹，或直接复制文件夹到 `%LOCALAPPDATA%\SnapAna\plugins\`。
   - 若插件默认/状态为启用，刷新或下次启动应用即自动运行；也可以手动打开「启用 <插件名>」开关。

仓库示例一键打包（PowerShell）：

```powershell
powershell -ExecutionPolicy Bypass -File examples\plugins\hello\build.ps1
```

随后安装生成的 `examples\plugins\hello\dist\hello-plugin` 文件夹即可。

---

## 3. 纯 C / C++ 开发

头文件位于 `sdk/c/snap_ana_plugin.h`，只依赖 `<stdint.h>`，C99 / C++11 及以上均可编译。

最小可用示例：

```c
#include "snap_ana_plugin.h"
#include <stdlib.h>
#include <string.h>

static SnapAnaHostApi g_host;
static int g_has_host = 0;

static char *dup_str(const char *s) {
    size_t n = strlen(s) + 1;
    char *p = (char *)malloc(n);
    if (p) memcpy(p, s, n);
    return p;
}

__declspec(dllexport) int __cdecl snap_ana_plugin_init(const SnapAnaHostApi *host, const char *ctx_json) {
    if (!host || host->abi_version != SNAP_ANA_PLUGIN_API_VERSION) return -1;
    g_host = *host;
    g_has_host = 1;
    return 0;
}

__declspec(dllexport) int __cdecl snap_ana_plugin_start(const char *config_json) {
    if (g_has_host) {
        // 调完必须 free_string 释放宿主返回的缓冲区
        char *resp = g_host.call(g_host.host_context,
            "{\"method\":\"status.set\",\"params\":{\"message\":\"C 插件运行中\"}}");
        if (resp) g_host.free_string(resp);
    }
    return 0;
}

__declspec(dllexport) int __cdecl snap_ana_plugin_stop(void) {
    /* 停止并 join 所有插件后台线程；必须可重入/幂等 */
    return 0;
}

__declspec(dllexport) char *__cdecl snap_ana_plugin_invoke(const char *req) {
    return dup_str("{\"message\":\"hello from C\"}");
}

__declspec(dllexport) void __cdecl snap_ana_plugin_free(char *ptr) {
    free(ptr);
}
```

MSVC 编译示例（x64 开发者命令提示符）：

```bat
cl /nologo /O2 /MT /LD /I sdk\c my_plugin.c /link /OUT:my_plugin.dll
```

---

## 4. 插件包目录与 `manifest.json`

### 4.1 支持的目录形态

1. **文件夹插件（推荐）**：`plugins/<文件夹>/manifest.json` + 入口 DLL。
2. **TOML 清单插件**：`manifest.json` 不存在或无法解析时，尝试读取 `plugin.toml`（仅支持扁平 `key = value` 字段；`permissions` 可写 JSON 风格字符串数组如 `["toast"]`）。完整的 `contributes` 推荐使用 JSON。
3. **单文件插件**：直接把 `.dll` 放进 `plugins/` 根目录，或放进没有有效清单的子目录。此时 ID 取文件名（不含扩展名），并从 `snap_ana_plugin_info()` 返回值补全名称、版本、描述以及 `contributes`。

### 4.2 `manifest.json` 字段

| 字段 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |
| `id` | string | 是（无清单时自动生成） | 插件唯一 ID。不同插件目录若声明相同 `id`，只有第一份会被运行。启停状态按 `id` 记录。 |
| `name` | string | 否 | 显示名称，缺省为 `id`。 |
| `version` | string | 否 | 版本字符串（**字符串格式**，如 `"1.0.0"`，不要写对象）。 |
| `author` | string | 否 | 作者名。 |
| `description` | string | 否 | 简介。 |
| `entry` | string | 否 | 入口 DLL 相对路径（可含子目录，如 `"bin/tool.dll"`）。拒绝绝对路径和 `..`；留空时尝试 `<id>.dll`。 |
| `permissions` | string[] | 否 | 申请的宿主接口权限，缺省为 `["context","storage","toast","status","log"]`；显式写 `[]` 表示不开放任何宿主接口。 |
| `contributes.commands` | object[] | 否 | 命令按钮列表：`{ id, title, description }`。 |
| `contributes.settings` | object[] | 否 | 声明式设置字段列表，见第 6 节。 |

### 4.3 命令与 `info()` 元数据合并规则

- `manifest.json` 中的非空 `contributes.commands` / `contributes.settings` 优先；若为空，则用 `snap_ana_plugin_info()` 返回 JSON 中的 `contributes`（也兼容顶层 `commands` / `settings` 数组）补齐。
- 单文件/无清单插件的名称与版本优先取 `info()`；有清单插件的名称与版本以清单为准。
- `permissions` **只由 `manifest.json` 决定**，插件运行时返回的 `info()` 不能自行提权。

---

## 5. C ABI 完整规范

头文件：`sdk/c/snap_ana_plugin.h`。约定：

- 导出宏：`SNAP_ANA_EXPORT`（Windows 为 `__declspec(dllexport)`），调用约定 `SNAP_ANA_CALL`（Windows 为 `__cdecl`）。
- 所有 JSON 字符串均为 **UTF-8、以 NUL 结尾**。
- **模块常驻**：DLL 一旦加载，宿主在进程退出前不会调用 `FreeLibrary`（以保护插件内部线程、定时器、回调指针）。停用通过 `stop` 通知插件停止工作，再次启用对同一模块再次调用 `start`。
- **调用串行**：同一模块的 `info/init/start/stop/configure/invoke` 由宿主加锁串行执行，不会并发进入同一插件实例。不同插件之间可并行运行。若插件自行派生后台线程访问内部数据，需自行加锁。

| 导出函数签名 | 是否必须 | 调用时机与返回值约定 |
| --- | --- | --- |
| `int snap_ana_plugin_init(const SnapAnaHostApi* host, const char* context_json)` | 可选 | 模块加载后首次启动前调用一次。`context_json` 含 `api_version`、`plugin_id`、`plugin_dir`、`data_dir`、`app_version`、`config`。返回 `0` 表示成功，非 0 终止本次启动。`host` 结构体及 `host_context` 常驻有效，插件可复制或保存指针，**不得释放**。 |
| `int snap_ana_plugin_start(const char* config_json)` | **与 invoke 至少二选一** | 每次启用时调用。`config_json` 为当前合并后的配置对象。返回 `0` 成功；非 0 表示启动失败（宿主随后会尝试 `stop` 清理）。支持多次 `start`/`stop` 循环。 |
| `int snap_ana_plugin_stop(void)` | 可选（有后台线程强烈建议导出） | 停用时及应用退出时调用。**必须幂等**（多次调用安全）并停止、`join` 自己创建的后台线程后尽快返回。 |
| `int snap_ana_plugin_configure(const char* config_json)` | 可选 | 插件运行期间设置被修改并保存后调用，用于实时生效；未导出时新配置会在下次 `start` 或下次命令 `config` 字段中提供。 |
| `char* snap_ana_plugin_invoke(const char* request_json)` | **与 start 至少二选一** | 用户点击命令按钮或发送调试 JSON 时调用。返回的内存必须是**非 NULL 的堆分配缓冲区**（C 用 `malloc` 系分配，Rust SDK 用 `CString::into_raw`）。返回 `NULL` 会被宿主视为错误。 |
| `void snap_ana_plugin_free(char* ptr)` | 强烈建议（用 `invoke` 时） | 宿主复制完 `invoke` 返回值后调用它释放。若不导出，宿主保守不释放（会内存泄漏）。SDK 宏已自动导出。 |
| `const char* snap_ana_plugin_info(void)` | 可选 | 返回**静态或常驻有效**的 UTF-8 JSON（宿主只读取、不释放，也**不要**为它申请临时堆内存后忘记管理）。 |

### `invoke` 请求格式

点击声明式命令按钮时，宿主发送：

```json
{
  "type": "command",
  "command": "say-hello",
  "args": {},
  "config": { "greeting": "你好" },
  "plugin_id": "example.hello"
}
```

在页面「开发调试」框输入时，内容原样作为 `request_json` 传给 `invoke`（调试框要求输入本身是合法 JSON）。

### `invoke` 返回值展示规则

- 若返回非 JSON 文本：完整文本展示在「最近输出」，并作为命令 Toast 描述。
- 若返回 JSON：
  - `{"ok":false,"error":"原因"}`（或 `message`）视为业务失败：显示错误原因并提示警告 Toast。
  - `message` 字段用于命令完成 Toast 文案。
  - `status` 字符串（可选）会更新插件状态栏。
  - `toast` 字符串（可选）可指定 Toast 风格：`info` / `success` / `warning` / `error`。
  - 若对象仅含 `ok`/`message`/`toast`/`status`/`error` 等摘要字段，「最近输出」显示干净的 `message`；若还包含其他自定义字段，「最近输出」显示**完整格式化 JSON**，方便开发调试。

---

## 6. 声明式设置（`contributes.settings`）

每个字段对象支持：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `key` | string | 写入 `config` 对象的键名。 |
| `label` | string | 界面标签，缺省用 `key`。 |
| `type` | string | `string`（默认）/ `boolean` / `number` / `select`。 |
| `default` | 任意 JSON | 初始默认值；未提供时按类型取 `""`、`false`、`0` 或 `select` 第一项。 |
| `options` | string[] | `select` 类型的候选项列表（显示文本与值相同）。 |
| `description` | string | 字段下方的辅助说明。 |

交互规则：

- `boolean`（开关）和 `select`（下拉）变更后立即保存并调用 `configure`。
- `string` 和 `number`（文本输入框）在按 **Enter** 或**输入框失焦**时保存；数字字段会校验并写成 JSON 数字（无效数字弹出警告且不覆盖原配置）。
- 配置与设置元数据合并时，未出现在表单 schema 中的自定义键也会保留在 `config` 中传给插件。

---

## 7. 宿主回调接口（`SnapAnaHostApi`）

### 7.1 函数表结构与内存规则

```c
typedef struct SnapAnaHostApi {
    uint32_t abi_version;               // 当前为 1
    void *host_context;                 // 下次调用必须原样传回，不得修改/释放
    char *(*call)(void *host_context, const char *request_json);
    void (*free_string)(char *ptr);
} SnapAnaHostApi;
```

- 调用格式：`call` 接受 `{"method":"方法名","params":{...}}`（若省略 `params` 对象，则直接使用整个请求对象作为参数）。
- 返回值：宿主分配的 JSON C 字符串，**调用方读取完必须调用 `free_string` 释放一次**。宿主保证不会在 `call` 执行期间同步回调插件导出函数（不会重入死锁）。
- 线程安全：`call` 与 `free_string` 可从插件的任何线程并发调用。但建议避免在 `stop` 持有内部锁时让后台线程调用可能取同一把锁的宿主方法，以免 `stop` 等待线程退出时形成逻辑等待。
- 错误响应统一为 `{"ok":false,"error":"..."}`，成功响应为 `{"ok":true,...}`。

### 7.2 方法一览

| `method` | 所需权限 | `params` | 成功响应附加字段 / 效果 |
| --- | --- | --- | --- |
| `app.get_context` | `context` | `{}` | `app_version`、`plugin_id`、`plugin_dir`、`data_dir`、`offline_mode`、`game_running`、`uid`、`game_exe_path`、`config`（当前最新配置）、`permissions` |
| `storage.get` | `storage` | `{"key":"名字"}` | `value`：存储的任意 JSON 值；不存在时 `null` |
| `storage.set` | `storage` | `{"key":"名字","value":任意JSON}` | 立即持久化到插件私有 `kv.json` |
| `ui.toast` | `toast` | `{"title":"标题","description":"正文","kind":"success"}` | 向 UI 队列投递右下角通知（线程安全，跨线程自动切回 UI 帧处理） |
| `status.set` | `status` | `{"message":"当前状态"}` | 更新插件卡片状态说明；`start` 内调用过的自定义状态会保留而不会被通用“运行中”覆盖 |
| `log.write` | `log` | `{"level":"info/warn/error","message":"..."}` | 写入应用日志（自动脱敏 Cookie 等敏感字段）并追加到插件卡片「最近日志」（最多保留 30 条） |
| `shell.open_url` | `open_url` | `{"url":"https://..."}` | 调用系统默认浏览器打开（仅允许 `http://` 或 `https://`） |

Rust SDK 的 `HostClient` 提供同名便捷方法：`context()`、`config()`、`storage_get`、`storage_set`、`toast`、`set_status`、`log`、`open_url`。

---

## 8. 开发调试与常见问题排查

在「插件管理 → 详情与命令」展开卡片即可看到：

- **入口库路径、权限、状态与错误原因**。
- **最近输出**：命令或调试 `invoke` 的完整返回。
- **插件最近日志**：最近 30 条 `log.write` 日志；同时也会进入应用日志（反馈中心可查看/导出，`logs/` 目录下按天滚动）。
- **开发调试 · invoke 原始 JSON 请求**：直接输入 JSON 点击「发送 invoke」测试接口，无需反复改 UI 配置。
- **打开插件数据目录**：查看 `config.json` 与 `kv.json` 是否按预期写入。

常见问题：

1. **提示“加载插件动态库失败 / 架构不匹配 / 非托管 .NET 程序集”**
   - 确认插件是原生 x64 DLL（不是 C# 普通 `.NET Framework/.NET` 程序集；C# NativeAOT 或纯 C++ 编译的原生 DLL 才可以，且需导出本指南的 `snap_ana_plugin_*` 符号）。
   - 若插件依赖其他私有 DLL，把私有依赖放在**入口 DLL 同一目录**（宿主 Windows 加载使用 `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`）。
2. **点启用后提示未导出 `start` 或 `invoke`**
   - `start` 和 `invoke` 至少要导出一个；检查符号名拼写是否完全匹配、是否加了 `extern "C"`（C++ 文件未加 `extern "C"` 会发生名称修饰导致 `GetProcAddress` 找不到）。
3. **`start` 返回非 0 但没有详细原因**
   - 在插件 `start` 返回前调用 `log.write` 记录具体错误；SDK 用户直接 `Err("具体原因")` 即可，SDK 会自动写入 `log` 并向宿主返回非 0。
4. **停用后插件的后台逻辑仍在跑**
   - 检查 `stop` 是否真正停止并 `join` 了所有后台线程。DLL 常驻不卸载意味着插件后台线程若不退出，会继续在进程内执行代码。
5. **为什么上游胡桃原版插件（manifest schemaVersion 2）不能直接用**
   - 上游插件使用 `HutaoPluginCreate` + WinRT `IInspectable` 接口、`runtime.entry` 路径、`version` 对象/`author` 数组以及 `IXamlMetadataProvider` 渲染 XAML。
   - Snap.Ana 是 Rust + CPUI 应用，没有 WinRT/XAML 运行时，因此定义了自己的 JSON/C ABI（`snap_ana_plugin_*` + `contributes` 声明式扩展点）。已有上游插件需要将其业务逻辑用本 SDK 重新封装入口，UI 改用命令和设置声明表达。

---

## 9. 测试参考

- `sdk/rust` + `tests/plugin_sdk.rs`：SDK 宏导出、HostClient 内存配对释放、panic 隔离与锁恢复。
- `native/test_target/mock_plugin.c`：跨平台 C 测试插件（覆盖生命周期、宿主回调、KV、配置热更新）。
- `tests/plugin_runtime_e2e.rs`：真实编译/加载动态库验证完整生命周期与单文件插件。
- `tests/plugin_ui_e2e.rs`：通过 cpui-test 真实鼠标点击「启用」开关与命令按钮验证界面到运行时的全链路。
