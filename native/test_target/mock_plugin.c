// Test plugin implementing the Snap.Ana native C ABI:
// - snap_ana_plugin_info() -> *const c_char
// - snap_ana_plugin_invoke(const c_char*) -> *mut c_char (heap-allocated via malloc)
// - snap_ana_plugin_free(char*) -> release memory allocated by invoke
#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#define PLUGIN_EXPORT __declspec(dllexport)
#else
#define PLUGIN_EXPORT __attribute__((visibility("default")))
#endif

static char *dup_str(const char *s) {
    size_t n = strlen(s) + 1;
    char *p = (char *)malloc(n);
    if (p) {
        memcpy(p, s, n);
    }
    return p;
}

PLUGIN_EXPORT const char *snap_ana_plugin_info(void) {
    return "{\"id\":\"mock-plugin\",\"name\":\"测试插件\",\"version\":\"1.2.3\"}";
}

PLUGIN_EXPORT char *snap_ana_plugin_invoke(const char *req) {
    if (!req) {
        return NULL;
    }
    if (strcmp(req, "{\"cmd\":\"ping\"}") == 0) {
        return dup_str("{\"pong\":true}");
    }
    if (strcmp(req, "{\"cmd\":\"null\"}") == 0) {
        return NULL;
    }
    return dup_str("{\"echo\":1}");
}

PLUGIN_EXPORT void snap_ana_plugin_free(char *ptr) {
    free(ptr);
}
