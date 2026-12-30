/* Snap.Ana 原生插件测试桩：覆盖旧版 info/invoke/free 与新生命周期、宿主回调 ABI。 */
#include "../../sdk/c/snap_ana_plugin.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static SnapAnaHostApi g_host_api;
static int g_has_host = 0;
static int g_init_count = 0;
static int g_start_count = 0;
static int g_stop_count = 0;
static int g_config_count = 0;
static int g_running = 0;
static char g_config[4096] = "{}";

static char *dup_str(const char *s) {
    size_t n = strlen(s) + 1;
    char *p = (char *)malloc(n);
    if (p) {
        memcpy(p, s, n);
    }
    return p;
}

static void copy_bounded(char *dst, size_t cap, const char *src) {
    size_t n = strlen(src);
    if (n >= cap) n = cap - 1;
    memcpy(dst, src, n);
    dst[n] = '\0';
}

static char *call_host_json(const char *method, const char *params_json) {
    char *ret_copy = NULL;
    if (!g_has_host) {
        return dup_str("{\"ok\":false,\"error\":\"host not initialized\"}");
    }
    size_t cap = strlen(method) + strlen(params_json) + 64;
    char *req = (char *)malloc(cap);
    if (!req) {
        return dup_str("{\"ok\":false,\"error\":\"oom\"}");
    }
    snprintf(req, cap, "{\"method\":\"%s\",\"params\":%s}", method, params_json);
    char *ret = g_host_api.call(g_host_api.host_context, req);
    free(req);
    if (!ret) {
        return dup_str("{\"ok\":false,\"error\":\"host returned NULL\"}");
    }
    ret_copy = dup_str(ret);
    g_host_api.free_string(ret);
    return ret_copy;
}

static void call_host_discard(const char *method, const char *params_json) {
    char *p = call_host_json(method, params_json);
    free(p);
}

SNAP_ANA_EXPORT const char *SNAP_ANA_CALL snap_ana_plugin_info(void) {
    return "{\"id\":\"mock-plugin\",\"name\":\"测试插件\",\"version\":\"1.2.3\",\"contributes\":{\"commands\":[{\"id\":\"stats\",\"title\":\"统计\"},{\"id\":\"host-info\",\"title\":\"宿主上下文\"}],\"settings\":[{\"key\":\"greeting\",\"label\":\"问候语\",\"type\":\"string\",\"default\":\"hello\"}]}}";
}

SNAP_ANA_EXPORT int SNAP_ANA_CALL snap_ana_plugin_init(const SnapAnaHostApi *host, const char *context_json) {
    if (!host || host->abi_version != SNAP_ANA_PLUGIN_API_VERSION) {
        return -1;
    }
    g_host_api = *host;
    g_has_host = 1;
    g_init_count++;
    if (context_json) {
        (void)context_json;
    }
    call_host_discard("status.set", "{\"message\":\"mock 初始化完成\"}");
    return 0;
}

SNAP_ANA_EXPORT int SNAP_ANA_CALL snap_ana_plugin_start(const char *config_json) {
    g_start_count++;
    g_running = 1;
    copy_bounded(g_config, sizeof(g_config), (config_json && config_json[0]) ? config_json : "{}");
    call_host_discard("storage.set", "{\"key\":\"last_start\",\"value\":1}");
    call_host_discard("status.set", "{\"message\":\"mock 后台运行中\"}");
    return 0;
}

SNAP_ANA_EXPORT int SNAP_ANA_CALL snap_ana_plugin_stop(void) {
    g_stop_count++;
    g_running = 0;
    call_host_discard("status.set", "{\"message\":\"mock 已停止\"}");
    return 0;
}

SNAP_ANA_EXPORT int SNAP_ANA_CALL snap_ana_plugin_configure(const char *config_json) {
    g_config_count++;
    copy_bounded(g_config, sizeof(g_config), (config_json && config_json[0]) ? config_json : "{}");
    return 0;
}

SNAP_ANA_EXPORT char *SNAP_ANA_CALL snap_ana_plugin_invoke(const char *req) {
    if (!req) {
        return NULL;
    }
    if (strcmp(req, "{\"cmd\":\"ping\"}") == 0) {
        return dup_str("{\"pong\":true}");
    }
    if (strcmp(req, "{\"cmd\":\"null\"}") == 0) {
        return NULL;
    }
    if (strstr(req, "\"command\":\"ping\"") != NULL) {
        return dup_str("{\"ok\":true,\"message\":\"pong from native plugin\"}");
    }
    if (strstr(req, "\"command\":\"stats\"") != NULL) {
        char buf[6144];
        snprintf(
            buf,
            sizeof(buf),
            "{\"ok\":true,\"message\":\"stats\",\"init\":%d,\"start\":%d,\"stop\":%d,\"configure\":%d,\"running\":%d,\"config\":%s}",
            g_init_count,
            g_start_count,
            g_stop_count,
            g_config_count,
            g_running,
            g_config);
        return dup_str(buf);
    }
    if (strstr(req, "\"command\":\"host-info\"") != NULL) {
        return call_host_json("app.get_context", "{}");
    }
    if (strstr(req, "\"command\":\"toast\"") != NULL) {
        char *r = call_host_json("ui.toast", "{\"title\":\"来自 C 插件\",\"description\":\"宿主 Toast 链路正常\",\"kind\":\"success\"}");
        free(r);
        return dup_str("{\"ok\":true,\"message\":\"toast sent from C plugin\"}");
    }
    return dup_str("{\"echo\":1}");
}

SNAP_ANA_EXPORT void SNAP_ANA_CALL snap_ana_plugin_free(char *ptr) {
    free(ptr);
}
