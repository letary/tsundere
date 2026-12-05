// The node addon of the host-call benchmark (bench/hostcalls, docs/benchmarks.md): the functions
// tsun-dev's `TSUN_HOST=bench`, bench/qjs_host.c and bench/native define, through Node-API, the
// way a native addon for node is written. `set4(id, x, y, z)` stores three floats in a table of
// 1024 positions, `getMatrix(id, out)` copies one of 64 matrices into a Float32Array, `sum()`
// adds up the table.
//
// Build: bench/build-napi.sh (clang-cl against node-gyp's cached headers and node.lib).
#include <string.h>
#include <node_api.h>

static float g_pos[1024][3];
static float g_mats[64][16];

static napi_value set4(napi_env env, napi_callback_info info) {
    size_t argc = 4;
    napi_value argv[4];
    uint32_t id = 0;
    double x = 0, y = 0, z = 0;
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_get_value_uint32(env, argv[0], &id);
    napi_get_value_double(env, argv[1], &x);
    napi_get_value_double(env, argv[2], &y);
    napi_get_value_double(env, argv[3], &z);
    float *p = g_pos[id & 1023];
    p[0] = (float)x;
    p[1] = (float)y;
    p[2] = (float)z;
    return NULL;
}

static napi_value get_matrix(napi_env env, napi_callback_info info) {
    size_t argc = 2;
    napi_value argv[2];
    uint32_t id = 0;
    napi_typedarray_type type;
    size_t length = 0, offset = 0;
    void *data = NULL;
    napi_value buffer;
    napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
    napi_get_value_uint32(env, argv[0], &id);
    if (napi_get_typedarray_info(env, argv[1], &type, &length, &data, &buffer, &offset) != napi_ok ||
        type != napi_float32_array) {
        napi_throw_type_error(env, NULL, "getMatrix: not a Float32Array");
        return NULL;
    }
    if (length >= 16) memcpy(data, g_mats[id & 63], 64);
    return NULL;
}

static napi_value sum(napi_env env, napi_callback_info info) {
    double s = 0;
    for (int i = 0; i < 1024; i++) s += (double)g_pos[i][0] + (double)g_pos[i][1] + (double)g_pos[i][2];
    napi_value r;
    napi_create_double(env, s, &r);
    return r;
}

NAPI_MODULE_INIT() {
    for (int k = 0; k < 64; k++)
        for (int j = 0; j < 16; j++) g_mats[k][j] = (float)(k * 16 + j) * 0.5f;
    napi_property_descriptor props[] = {
        {"set4", NULL, set4, NULL, NULL, NULL, napi_default, NULL},
        {"getMatrix", NULL, get_matrix, NULL, NULL, NULL, napi_default, NULL},
        {"sum", NULL, sum, NULL, NULL, NULL, napi_default, NULL},
    };
    napi_define_properties(env, exports, 3, props);
    return exports;
}
