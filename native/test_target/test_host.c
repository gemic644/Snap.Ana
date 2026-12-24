#include <windows.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    if (argc > 1 && strcmp(argv[1], "--sleeper") == 0) {
        // Sleeper child process: stays alive 15s so parent can inject it
        Sleep(15000);
        return 0;
    }

    // Host: spawn self --sleeper with CREATE_SUSPENDED, inject DLL, resume, inspect shared memory!
    const char *dll = argv[1];
    char self_path[MAX_PATH];
    GetModuleFileNameA(NULL, self_path, MAX_PATH);
    char cmd[MAX_PATH + 64];
    snprintf(cmd, sizeof(cmd), "\"%s\" --sleeper", self_path);

    // Create 1024-byte named shared memory matching UnlockerIsland
    HANDLE hMap = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 1024, "4F3E8543-40F7-4808-82DC-21E48A6037A7");
    unsigned char *pMem = (unsigned char *)MapViewOfFile(hMap, FILE_MAP_ALL_ACCESS, 0, 0, 1024);
    memset(pMem, 0, 1024);
    // Initialize defaults (offset 24 = EnableSetFov, 28 = FOV 55.0, 40 = EnableSetFps, 44 = TargetFps 144)
    *(int *)(pMem + 24) = 1;
    *(float *)(pMem + 28) = 55.0f;
    *(int *)(pMem + 40) = 1;
    *(int *)(pMem + 44) = 144;

    STARTUPINFOA si = {0}; si.cb = sizeof(si);
    PROCESS_INFORMATION pi = {0};
    if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, CREATE_SUSPENDED, NULL, NULL, &si, &pi)) {
        printf("CreateProcess failed err=%lu\n", GetLastError());
        return 1;
    }

    // Write DLL path and create remote thread LoadLibraryW
    int wlen = MultiByteToWideChar(CP_UTF8, 0, dll, -1, NULL, 0);
    wchar_t *wdll = (wchar_t *)malloc(wlen * sizeof(wchar_t));
    MultiByteToWideChar(CP_UTF8, 0, dll, -1, wdll, wlen);

    LPVOID remote = VirtualAllocEx(pi.hProcess, NULL, wlen * 2, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    SIZE_T written = 0;
    WriteProcessMemory(pi.hProcess, remote, wdll, wlen * 2, &written);
    HMODULE k32 = GetModuleHandleW(L"kernel32.dll");
    LPTHREAD_START_ROUTINE load_lib = (LPTHREAD_START_ROUTINE)GetProcAddress(k32, "LoadLibraryW");
    HANDLE hThread = CreateRemoteThread(pi.hProcess, NULL, 0, load_lib, remote, 0, NULL);
    if (!hThread) { printf("CreateRemoteThread failed err=%lu\n", GetLastError()); TerminateProcess(pi.hProcess, 1); return 1; }
    WaitForSingleObject(hThread, 15000);
    DWORD exit_code = 0;
    GetExitCodeThread(hThread, &exit_code);
    printf("Remote thread finished, LoadLibraryW HMODULE = 0x%lx\n", exit_code);

    // Resume main thread (mock resumes immediately; real UnlockerIsland initializes via its own thread)
    ResumeThread(pi.hThread);
    Sleep(1200);

    DWORD size = *(DWORD *)(pMem + 0);
    DWORD state = *(DWORD *)(pMem + 4);
    DWORD uid = *(DWORD *)(pMem + 12);
    float fov = *(float *)(pMem + 28);
    int fps = *(int *)(pMem + 44);
    printf("Shared memory readback: Size=%lu State=%lu Uid=%lu FOV=%.1f FPS=%d\n", size, state, uid, fov, fps);

    CloseHandle(hThread);
    TerminateProcess(pi.hProcess, 0);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return 0;
}
