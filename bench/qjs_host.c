// The QuickJS baseline: a minimal host over the same quickjs.lib the LeCodes desktop host links
// (Bellard's QuickJS, built with clang-cl /O2). It defines the two globals the benchmarks use,
// `print` and `now`, and evaluates one file as a module, the way a bundled app is loaded.
//
// Build: bench/build-qjs.sh (Windows), bench/phone/push.sh (Android)
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <time.h>
#endif
#include "quickjs.h"

static JSValue js_print(JSContext *ctx, JSValueConst this_val, int argc, JSValueConst *argv) {
    for (int i = 0; i < argc; i++) {
        const char *s = JS_ToCString(ctx, argv[i]);
        if (!s) return JS_EXCEPTION;
        printf(i ? " %s" : "%s", s);
        JS_FreeCString(ctx, s);
    }
    printf("\n");
    return JS_UNDEFINED;
}

static JSValue js_now(JSContext *ctx, JSValueConst this_val, int argc, JSValueConst *argv) {
#ifdef _WIN32
    LARGE_INTEGER f, c;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&c);
    return JS_NewFloat64(ctx, (double)c.QuadPart * 1000.0 / (double)f.QuadPart);
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return JS_NewFloat64(ctx, (double)ts.tv_sec * 1000.0 + (double)ts.tv_nsec / 1e6);
#endif
}

int main(int argc, char **argv) {
    if (argc < 2) {
        fprintf(stderr, "usage: qjs <file> [--script]\n");
        return 2;
    }
    FILE *fp = fopen(argv[1], "rb");
    if (!fp) {
        fprintf(stderr, "qjs: cannot open %s\n", argv[1]);
        return 1;
    }
    fseek(fp, 0, SEEK_END);
    long len = ftell(fp);
    fseek(fp, 0, SEEK_SET);
    char *buf = malloc(len + 1);
    fread(buf, 1, len, fp);
    buf[len] = 0;
    fclose(fp);

    JSRuntime *rt = JS_NewRuntime();
    JS_SetMaxStackSize(rt, 0);
    JSContext *ctx = JS_NewContext(rt);
    JSValue global = JS_GetGlobalObject(ctx);
    JS_SetPropertyStr(ctx, global, "print", JS_NewCFunction(ctx, js_print, "print", 1));
    JS_SetPropertyStr(ctx, global, "now", JS_NewCFunction(ctx, js_now, "now", 0));
    JS_FreeValue(ctx, global);

    int flags = (argc > 2 && !strcmp(argv[2], "--script")) ? JS_EVAL_TYPE_GLOBAL : JS_EVAL_TYPE_MODULE;
    JSValue v = JS_Eval(ctx, buf, len, argv[1], flags);
    int failed = JS_IsException(v);
    JSContext *c2;
    while (!failed && JS_ExecutePendingJob(rt, &c2) > 0) {}
    if (failed) {
        JSValue e = JS_GetException(ctx);
        const char *s = JS_ToCString(ctx, e);
        fprintf(stderr, "qjs: %s\n", s ? s : "exception");
        return 1;
    }
    return 0;
}
