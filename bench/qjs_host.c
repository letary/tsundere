// The QuickJS baseline: a minimal host over the same quickjs.lib the LeCodes desktop host links
// (Bellard's QuickJS, built with clang-cl /O2). It defines the globals the benchmarks use,
// `print`, `now` and the host-call benchmark's `api`, and evaluates one file as a module, the way
// a bundled app is loaded.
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

// The functions of the host-call benchmark (bench/hostcalls, docs/benchmarks.md) on the global
// object `api`, the same as tsun-dev's (`TSUN_HOST=bench`), the node addon's (bench/napi) and
// bench/native's: `set4(id, x, y, z)` stores three floats in a table of 1024 positions,
// `getMatrix(id, out)` copies one of 64 matrices into a Float32Array, `sum()` adds up the table.
// Arguments are read as the LeCodes host's QuickJS bridges read them (runtime/native/src/js:
// `JS_ToUint32`, `JS_ToFloat64` cut to a float, a typed array's bytes through its buffer).
static float g_pos[1024][3];
static float g_mats[64][16];

static JSValue js_set4(JSContext *ctx, JSValueConst this_val, int argc, JSValueConst *argv) {
    uint32_t id;
    double x, y, z;
    if (JS_ToUint32(ctx, &id, argv[0]) || JS_ToFloat64(ctx, &x, argv[1]) || JS_ToFloat64(ctx, &y, argv[2]) ||
        JS_ToFloat64(ctx, &z, argv[3]))
        return JS_EXCEPTION;
    float *p = g_pos[id & 1023];
    p[0] = (float)x;
    p[1] = (float)y;
    p[2] = (float)z;
    return JS_UNDEFINED;
}

static JSValue js_get_matrix(JSContext *ctx, JSValueConst this_val, int argc, JSValueConst *argv) {
    uint32_t id;
    if (JS_ToUint32(ctx, &id, argv[0])) return JS_EXCEPTION;
    size_t offset = 0, length = 0, per = 0, size = 0;
    JSValue ab = JS_GetTypedArrayBuffer(ctx, argv[1], &offset, &length, &per);
    if (JS_IsException(ab)) return JS_EXCEPTION;
    uint8_t *data = JS_GetArrayBuffer(ctx, &size, ab);
    JS_FreeValue(ctx, ab);
    if (!data || per != 4) return JS_ThrowTypeError(ctx, "getMatrix: not a Float32Array");
    if (length >= 64) memcpy(data + offset, g_mats[id & 63], 64);
    return JS_UNDEFINED;
}

static JSValue js_sum(JSContext *ctx, JSValueConst this_val, int argc, JSValueConst *argv) {
    double s = 0;
    for (int i = 0; i < 1024; i++) s += (double)g_pos[i][0] + (double)g_pos[i][1] + (double)g_pos[i][2];
    return JS_NewFloat64(ctx, s);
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
    for (int k = 0; k < 64; k++)
        for (int j = 0; j < 16; j++) g_mats[k][j] = (float)(k * 16 + j) * 0.5f;
    JSValue api = JS_NewObject(ctx);
    JS_SetPropertyStr(ctx, api, "set4", JS_NewCFunction(ctx, js_set4, "set4", 4));
    JS_SetPropertyStr(ctx, api, "getMatrix", JS_NewCFunction(ctx, js_get_matrix, "getMatrix", 2));
    JS_SetPropertyStr(ctx, api, "sum", JS_NewCFunction(ctx, js_sum, "sum", 0));
    JS_SetPropertyStr(ctx, global, "api", api);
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
