// MSVC SEH boundary for the pause widget walk. Only handle memory faults.
#ifdef _MSC_VER
#include <windows.h>

extern "C" int cinder_pause_guard(void (*run)(void*), void* context) {
    __try {
        run(context);
        return 1;
    } __except ((GetExceptionCode() == EXCEPTION_ACCESS_VIOLATION ||
                 GetExceptionCode() == EXCEPTION_IN_PAGE_ERROR)
                    ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        return 0;
    }
}
#endif
