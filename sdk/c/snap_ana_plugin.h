/*
 * Snap.Ana 原生插件 C ABI（abi_version = 1）
 *
 * 插件运行在 Snap.Ana 主程序进程内（不是游戏进程），拥有当前用户的本机权限。
 * 编译目标必须与主程序架构一致（Windows x64 DLL）。
 *
 * 生命周期与线程契约：
 * 1. 宿主加载 DLL 后，若导出 snap_ana_plugin_init，则在首次启用前调用一次。
 * 2. 每次启用调用 snap_ana_plugin_start(config_json)；每次停用调用 snap_ana_plugin_stop()。
 *    插件必须在 stop 中停止并 join 自己创建的后台线程，且支持随后再次 start。
 * 3. 一旦加载，DLL 在宿主进程退出前不会卸载（不会 FreeLibrary），以保护插件后台线程与回调。
 * 4. 同一模块的 init/start/stop/configure/invoke 由宿主串行调用；插件后台线程调 host->call 必须线程安全。
 * 5. info 返回的字符串必须是静态或常驻有效的内存，宿主只读取不释放。
 * 6. invoke 返回非 NULL 的堆分配字符串，宿主复制后立即通过 snap_ana_plugin_free 交还插件释放；
 *    若不导出 snap_ana_plugin_free，宿主不会释放（泄漏由插件自行承担）。
 */

#ifndef SNAP_ANA_PLUGIN_H
#define SNAP_ANA_PLUGIN_H

#include <stdint.h>

#if defined(_WIN32)
#define SNAP_ANA_EXPORT __declspec(dllexport)
#define SNAP_ANA_CALL __cdecl
#else
#define SNAP_ANA_EXPORT __attribute__((visibility("default")))
#define SNAP_ANA_CALL
#endif

#ifdef __cplusplus
extern "C" {
#endif

#define SNAP_ANA_PLUGIN_API_VERSION 1u

typedef struct SnapAnaHostApi {
    uint32_t abi_version;
    void *host_context;
    /* request_json 为 {"method":"...","params":{...}}。
     * 返回值非 NULL 时，调用方复制完字符串必须调用本表 free_string 释放。
     * 成功响应形如 {"ok":true,...}，失败响应形如 {"ok":false,"error":"..."}。 */
    char *(*call)(void *host_context, const char *request_json);
    void (*free_string)(char *ptr);
} SnapAnaHostApi;

/* 以下导出中，snap_ana_plugin_start 与 snap_ana_plugin_invoke 至少导出一个。其余均可选。 */
SNAP_ANA_EXPORT const char *SNAP_ANA_CALL snap_ana_plugin_info(void);
SNAP_ANA_EXPORT int SNAP_ANA_CALL snap_ana_plugin_init(const SnapAnaHostApi *host, const char *context_json);
SNAP_ANA_EXPORT int SNAP_ANA_CALL snap_ana_plugin_start(const char *config_json);
SNAP_ANA_EXPORT int SNAP_ANA_CALL snap_ana_plugin_stop(void);
SNAP_ANA_EXPORT int SNAP_ANA_CALL snap_ana_plugin_configure(const char *config_json);
SNAP_ANA_EXPORT char *SNAP_ANA_CALL snap_ana_plugin_invoke(const char *request_json);
SNAP_ANA_EXPORT void SNAP_ANA_CALL snap_ana_plugin_free(char *ptr);

#ifdef __cplusplus
}
#endif

#endif /* SNAP_ANA_PLUGIN_H */
