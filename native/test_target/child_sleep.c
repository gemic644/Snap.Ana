// Tiny child process that sleeps so we can attach-inject a test DLL into it.
#include <windows.h>
int main(void) {
    Sleep(15000);
    return 0;
}
