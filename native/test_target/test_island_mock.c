#include <windows.h>

typedef struct {
    DWORD Size;
    DWORD State;
    DWORD LastError;
    DWORD Uid;
    int IsOversea;
    int ProvideOffsets;
    int EnableSetFov;
    float FieldOfView;
    int DisablePlayerPerspective;
    int DisableFog;
    int EnableSetFps;
    int TargetFps;
} TestIslandHeader;

typedef struct {
    float fov_seen;
    int fps_seen;
    int alive_ticks;
} MockOut;

__declspec(dllexport) volatile LONG g_mock_loaded = 0;

static DWORD WINAPI worker(LPVOID unused) {
    (void)unused;
    HANDLE h = OpenFileMappingW(FILE_MAP_ALL_ACCESS, FALSE, L"4F3E8543-40F7-4808-82DC-21E48A6037A7");
    if (!h) return 1;
    TestIslandHeader *env = (TestIslandHeader *)MapViewOfFile(h, FILE_MAP_ALL_ACCESS, 0, 0, 1024);
    if (!env) { CloseHandle(h); return 2; }

    HANDLE out_h = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 256, L"SnapHutaoTestMockOut");
    MockOut *out = NULL;
    if (out_h) {
        out = (MockOut *)MapViewOfFile(out_h, FILE_MAP_ALL_ACCESS, 0, 0, 256);
    }

    env->Size = 320;
    env->State = 2;
    env->Uid = 80001234;
    for (int i = 0; i < 200; ++i) {
        if (out) {
            out->fov_seen = env->FieldOfView;
            out->fps_seen = env->TargetFps;
            out->alive_ticks = i + 1;
        }
        Sleep(50);
    }
    return 0;
}

BOOL APIENTRY DllMain(HMODULE mod, DWORD reason, LPVOID reserved) {
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH) {
        DisableThreadLibraryCalls(mod);
        InterlockedExchange(&g_mock_loaded, 1);
        HANDLE t = CreateThread(NULL, 0, worker, NULL, 0, NULL);
        if (t) CloseHandle(t);
    }
    return TRUE;
}
