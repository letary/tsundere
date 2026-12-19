/* A host written in C: what `tsundere.h` promises, checked from the side that uses it.
 * Built and run by `tests/capi.ts`; prints `ok` and exits with 0 when every check holds. */
#include "tsundere.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int failures = 0;
#define CHECK(cond) do { if (!(cond)) { failures++; printf("FAILED %s:%d: %s\n", __FILE__, __LINE__, #cond); } } while (0)

static tsun_context* vm;
static int released = 0;
static void release_bytes(void* opaque) { released += *(int*)opaque; }
static int finalized_functions = 0;
static int finalized_objects = 0;
static uint32_t node_class;

static tsun_value str(const char* s) { return tsun_string(vm, s, strlen(s)); }
static tsun_value get(tsun_value o, const char* name) { return tsun_get(vm, o, name, strlen(name)); }
static void set_owned(tsun_value o, const char* name, tsun_value v) {
  CHECK(tsun_set(vm, o, name, strlen(name), v) == 0);
  tsun_release(v);
}
static double num(tsun_value v) {
  double x = NAN;
  CHECK(tsun_to_number(vm, v, &x) == 0);
  return x;
}
/* ToString of an owned value as a C string in a static buffer; the value is released. */
static const char* text_owned(tsun_value v) {
  static char buf[512];
  size_t len = 0;
  char* s = tsun_to_utf8(vm, v, &len);
  snprintf(buf, sizeof buf, "%s", s ? s : "<threw>");
  tsun_free_utf8(s, len);
  tsun_release(v);
  return buf;
}
static tsun_value eval(const char* src) { return tsun_eval(vm, src, strlen(src), "test.js"); }

/* add(a, b) + magic + *data */
static tsun_value host_add(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)this_;
  double a = 0, b = 0;
  if (argc < 2) return tsun_throw_error(v, TSUN_TYPE_ERROR, "add needs two numbers");
  if (tsun_to_number(v, argv[0], &a) != 0 || tsun_to_number(v, argv[1], &b) != 0) return TSUN_EXCEPTION;
  return tsun_number(a + b + magic + *(int*)data);
}
/* evalInner(source): `tsun_eval` of it from inside a native function, its throw passed on. */
static tsun_value host_eval_inner(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)this_;
  if (argc < 1) return TSUN_UNDEFINED;
  size_t len = 0;
  char* src = tsun_to_utf8(v, argv[0], &len);
  if (!src) return TSUN_EXCEPTION;
  tsun_value r = tsun_eval(v, src, len, "inner.js");
  CHECK(r != TSUN_EXCEPTION || tsun_refusal(v) == TSUN_REFUSED_LINK);
  tsun_free_utf8(src, len);
  return r;
}
/* word(): a string, whatever it is called with (a program may declare it gives a number). */
static tsun_value host_word(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)this_; (void)argc; (void)argv;
  return tsun_string(v, "word", 4);
}
/* callTwice(f, x): f(f(x)), a call back into JS from inside a host function. */
static tsun_value host_call_twice(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)this_;
  if (argc < 2) return TSUN_UNDEFINED;
  tsun_value once = tsun_call(v, argv[0], TSUN_UNDEFINED, 1, &argv[1]);
  if (once == TSUN_EXCEPTION) return once;
  tsun_value twice = tsun_call(v, argv[0], TSUN_UNDEFINED, 1, &once);
  tsun_release(once);
  return twice;
}
/* whoAmI(): `this.name`, to see that a method call's receiver arrives. */
static tsun_value host_who(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)argc; (void)argv;
  return tsun_get(v, this_, "name", 4);
}
/* node(id): a host object of the node class carrying a malloc'd int. */
static tsun_value host_node(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)this_;
  int* p = malloc(sizeof *p);
  double id = 0;
  if (argc > 0) tsun_to_number(v, argv[0], &id);
  *p = (int)id;
  return tsun_host_object(v, node_class, p);
}
/* nodeId(o): the int of a node, -1 for anything else. */
static tsun_value host_node_id(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)v; (void)data; (void)magic; (void)this_;
  int* p = argc > 0 ? tsun_opaque(argv[0], node_class) : NULL;
  return tsun_number(p ? *p : -1);
}
/* sum(typedArray): reads the array's own bytes; fill(typedArray, x) writes them. */
static tsun_value host_sum(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)v; (void)data; (void)this_;
  int elem = -1;
  size_t n = 0;
  float* p = argc > 0 ? tsun_typed_array_data(argv[0], &elem, &n) : NULL;
  if (p == NULL || elem != TSUN_F32) return tsun_number(-1);
  double s = 0;
  for (size_t i = 0; i < n; i++) {
    if (magic) p[i] = (float)magic;
    s += p[i];
  }
  return tsun_number(s);
}
/* done(): `{ done: true }`, a host function as an iterator's `next`. */
static tsun_value host_done(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)this_; (void)argc; (void)argv;
  tsun_value r = tsun_object(v);
  tsun_set(v, r, "done", 4, TSUN_TRUE);
  return r;
}
/* run(source): evaluates more source from inside a call, as a launcher starts a project. */
static tsun_value host_run(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)this_;
  size_t len = 0;
  char* src = argc > 0 ? tsun_to_utf8(v, argv[0], &len) : NULL;
  if (src == NULL) return TSUN_EXCEPTION;
  tsun_value r = tsun_eval(v, src, len, "inner.js");
  tsun_free_utf8(src, len);
  return r;
}
static tsun_value host_platform(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)this_; (void)argc; (void)argv;
  return tsun_string(v, "test", 4);
}
/* where(): notes the context it was given. */
static tsun_context* last_context;
static tsun_value host_where(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)this_; (void)argc; (void)argv;
  last_context = v;
  return TSUN_UNDEFINED;
}
/* launch(): a new context, a program evaluated in it; returns what that program computed. */
static tsun_context* launched_context;
static tsun_value host_launch(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)magic; (void)this_; (void)argc; (void)argv;
  launched_context = tsun_context_new(v);
  const char* src = "Array.prototype.mark = 'c'; globalThis.launched = [].mark;";
  tsun_value r = tsun_eval(launched_context, src, strlen(src), "launched.js");
  if (r == TSUN_EXCEPTION) return r;
  tsun_value g = tsun_global(launched_context);
  r = tsun_get(launched_context, g, "launched", 8);
  tsun_release(g);
  return r;
}
static tsun_value get_in(tsun_context* w, tsun_value o, const char* name) { return tsun_get(w, o, name, strlen(name)); }
/* The value of an expression: evaluated as `globalThis.__v = (expr)`, then read back. */
static tsun_value eval_value(const char* expr) {
  char src[512];
  snprintf(src, sizeof src, "globalThis.__v = (%s)", expr);
  if (eval(src) == TSUN_EXCEPTION) return tsun_take_exception(vm);
  tsun_value g = tsun_global(vm);
  tsun_value r = get(g, "__v");
  tsun_release(g);
  return r;
}
/* The out-of-memory handler: what a host does there (report, save its own state, exit). */
static int out_of_memory_calls = 0;
static void on_out_of_memory(size_t bytes) {
  (void)bytes;
  out_of_memory_calls++;
  fputs("the engine is out of memory\n", stderr);
  exit(3);
}

/* The rejections the host heard of: "u:<reason>" unhandled, "h" handled later. */
static char rejections[256];
static const void* rejected_promise;
static void on_rejection(tsun_context* w, void* data, tsun_value promise, tsun_value reason, int handled) {
  (void)data;
  size_t len = 0;
  char* text = handled ? NULL : tsun_to_utf8(w, reason, &len);
  size_t at = strlen(rejections);
  snprintf(rejections + at, sizeof rejections - at, handled ? "h;" : "u:%s;", text ? text : "");
  if (text) tsun_free_utf8(text, len);
  if (!handled) rejected_promise = tsun_identity(promise);
  else if (tsun_identity(promise) != rejected_promise) rejections[0] = '?';
}
static void count_function(void* data) { (void)data; finalized_functions++; }

/* sum4(id, x, y, z): (uint32)id + (float)x + (float)y + (float)z + magic - 7, its own conversions;
 * and its raw entry, which compiled code calls with the numbers unboxed. */
static int sum4_data = 0;
static int finalized_typed = 0;
static void count_typed(void* data) { CHECK(data == &sum4_data); finalized_typed++; }
static tsun_value host_sum4(tsun_context* v, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv) {
  (void)data; (void)this_;
  double a[4] = { 0, 0, 0, 0 };
  for (int i = 0; i < 4 && i < argc; i++)
    if (tsun_to_number(v, argv[i], &a[i]) != 0) return TSUN_EXCEPTION;
  return tsun_number((double)(uint32_t)(int64_t)a[0] + (float)a[1] + (float)a[2] + (float)a[3] + magic - 7);
}
static int raw_calls = 0;
static double raw_sum4(void* cell, uint32_t* status, uint32_t id, float x, float y, float z) {
  (void)status;
  raw_calls++;
  CHECK(*(void**)cell == &sum4_data);
  return (double)id + x + y + z;
}
static char imports_seen[256];
static void seen_bridge(void* user, const char* name, uint32_t level) {
  char* s = user;
  snprintf(s + strlen(s), 256 - strlen(s), "%s@%u ", name, level);
}
static void seen_import(void* user, const char* bridge, const char* name, int optional) {
  char* s = user;
  snprintf(s + strlen(s), 256 - strlen(s), "%s.%s%s ", bridge, name, optional ? "?" : "");
}
static char problems_seen[1024];
static void seen_problem(void* user, int kind, const char* bridge, const char* function, const char* message) {
  char* s = user;
  snprintf(s + strlen(s), 1024 - strlen(s), "%d %s %s: %s|", kind, bridge, function ? function : "-", message);
}
static void free_node(void* data) { free(data); finalized_objects++; }

static void install(tsun_value obj, const char* name, int length, tsun_native fn, void* data, int32_t magic, tsun_finalizer fin) {
  set_owned(obj, name, tsun_function(vm, name, length, fn, data, magic, fin));
}

int main(void) {
  static int ten = 10;
  vm = tsun_new();
  CHECK(vm != NULL);
  node_class = tsun_class(vm, "Node", free_node);

  /* The host's globals, before any source runs. */
  tsun_value global = tsun_global(vm);
  tsun_value host = tsun_object(vm);
  install(host, "add", 2, host_add, &ten, 100, count_function);
  install(host, "callTwice", 2, host_call_twice, NULL, 0, NULL);
  install(host, "whoAmI", 0, host_who, NULL, 0, NULL);
  install(host, "node", 1, host_node, NULL, 0, NULL);
  install(host, "nodeId", 1, host_node_id, NULL, 0, NULL);
  install(host, "sum", 1, host_sum, NULL, 0, NULL);
  install(host, "fill7", 1, host_sum, NULL, 7, NULL);
  install(host, "done", 0, host_done, NULL, 0, NULL);
  install(host, "run", 1, host_run, NULL, 0, NULL);
  tsun_value getter = tsun_function(vm, "platform", 0, host_platform, NULL, 0, NULL);
  CHECK(tsun_define_getter(vm, host, "platform", 8, getter) == 0);
  tsun_release(getter);
  set_owned(host, "name", str("the host"));
  CHECK(tsun_set(vm, global, "_host", 5, host) == 0);
  /* A builtin global the host replaces is the one the bundle sees. */
  tsun_value own_console = tsun_object(vm);
  set_owned(own_console, "mine", TSUN_TRUE);
  CHECK(tsun_set(vm, global, "console", 7, own_console) == 0);
  tsun_release(own_console);

  /* A bundle: it reads the host's globals, keeps results on the global object. */
  tsun_value r = eval(
    "globalThis.results = {\n"
    "  add: _host.add(1, 2),\n"
    "  twice: _host.callTwice(x => x * 3, 2),\n"
    "  who: _host.whoAmI(),\n"
    "  platform: _host.platform,\n"
    "  length: _host.add.length, name: _host.add.name, type: typeof _host.add,\n"
    "  id: _host.nodeId(_host.node(41)), notNode: _host.nodeId({}),\n"
    "  sum: _host.sum(new Float32Array([1, 2, 3.5])),\n"
    "  spread: _host.add(...[5, 6]),\n"
    "  bound: _host.add.bind(null, 1)(1),\n"
    "  console: console.mine === true && globalThis.console === console,\n"
    "  iter: (() => { let n = 0; for (const v of { [Symbol.iterator]() { return { next: _host.done } } }) n++; return n })(),\n"
    "};\n"
    "const filled = new Float32Array(3); _host.fill7(filled); results.filled = filled.join();\n"
    "try { _host.add(1) } catch (e) { results.caught = e instanceof TypeError && e.message }\n"
    "try { _host.callTwice(() => { throw new RangeError('deep') }, 1) } catch (e) { results.through = e.message }\n"
    "_host.run('globalThis.inner = _host.add(1, 1) + [1, 2].length');\n"
    "try { _host.run('throw new Error(`inner threw`)') } catch (e) { results.inner = e.message }\n"
    "globalThis.later = [];\n"
    "Promise.resolve(5).then(v => later.push(v)).then(() => later.push(_host.add(0, 0)));\n"
    "globalThis.square = function (x) { return x * x };\n"
    "globalThis.fail = function () { throw new Error('from js') };\n"
    "globalThis.Point = class { constructor(x, y) { this.x = x; this.y = y } };\n");
  if (r == TSUN_EXCEPTION) printf("eval threw: %s\n", text_owned(tsun_take_exception(vm)));
  CHECK(r == TSUN_UNDEFINED);

  tsun_value results = get(global, "results");
  CHECK(tsun_type(results) == TSUN_T_OBJECT);
  /* A BigInt: its kind, and its text through ToString. */
  CHECK(eval("globalThis.big = 2n ** 64n + 1n;") == TSUN_UNDEFINED);
  tsun_value big = get(global, "big");
  CHECK(tsun_type(big) == TSUN_T_BIGINT && !tsun_is_number(big) && !tsun_is_object(big));
  CHECK(strcmp(text_owned(big), "18446744073709551617") == 0);
  CHECK(num(get(results, "add")) == 113);
  CHECK(num(get(results, "twice")) == 18);
  CHECK(strcmp(text_owned(get(results, "who")), "the host") == 0);
  CHECK(strcmp(text_owned(get(results, "platform")), "test") == 0);
  CHECK(num(get(results, "length")) == 2);
  CHECK(strcmp(text_owned(get(results, "name")), "add") == 0);
  CHECK(strcmp(text_owned(get(results, "type")), "function") == 0);
  CHECK(num(get(results, "id")) == 41);
  CHECK(num(get(results, "notNode")) == -1);
  CHECK(num(get(results, "sum")) == 6.5);
  CHECK(num(get(results, "spread")) == 121);
  CHECK(num(get(results, "bound")) == 112);
  CHECK(get(results, "console") == TSUN_TRUE);
  CHECK(num(get(results, "iter")) == 0);
  CHECK(strcmp(text_owned(get(results, "filled")), "7,7,7") == 0);
  CHECK(strcmp(text_owned(get(results, "caught")), "add needs two numbers") == 0);
  CHECK(strcmp(text_owned(get(results, "through")), "deep") == 0);
  CHECK(strcmp(text_owned(get(results, "inner")), "inner threw") == 0);
  CHECK(num(get(global, "inner")) == 114);

  /* The keys, in the order they were added. */
  tsun_value keys = tsun_keys(vm, results);
  CHECK(tsun_is_array(keys));
  CHECK(num(get(keys, "length")) == 18);
  CHECK(strcmp(text_owned(tsun_get_index(vm, keys, 1)), "twice") == 0);
  tsun_release(keys);
  CHECK(tsun_has(vm, results, "add", 3) == 1);
  CHECK(tsun_has(vm, results, "nope", 4) == 0);
  /* The same by atoms: interned once, the same atom again, read and written with no text. */
  tsun_atom add_atom = tsun_intern(vm, "add", 3), twice_atom = tsun_intern(vm, "twice", 5);
  CHECK(tsun_intern(vm, "add", 3) == add_atom && add_atom != twice_atom);
  CHECK(tsun_has_atom(vm, results, add_atom) == 1);
  CHECK(tsun_has_atom(vm, results, tsun_intern(vm, "nope", 4)) == 0);
  CHECK(tsun_set_atom(vm, results, twice_atom, tsun_number(22)) == 0);
  CHECK(num(tsun_get_atom(vm, results, twice_atom)) == 22);
  CHECK(num(get(results, "twice")) == 22);
  CHECK(tsun_get_atom(vm, results, 0xFFFFFFF0u) == TSUN_EXCEPTION);
  tsun_release(tsun_take_exception(vm));
  tsun_release(results);

  /* Jobs run when the host says so, one at a time. */
  tsun_value later = get(global, "later");
  CHECK(num(get(later, "length")) == 0);
  int ran = 0, step;
  while ((step = tsun_run_job(vm)) == 1) ran++;
  CHECK(step == 0);
  CHECK(ran >= 2);
  CHECK(num(tsun_get_index(vm, later, 0)) == 5);
  CHECK(num(tsun_get_index(vm, later, 1)) == 110);
  /* A job of the host's: `later.push(7, 8)` after the jobs waiting, then one that cannot be called. */
  tsun_value push = get(later, "push"), bind = get(push, "bind");
  tsun_value bound = tsun_call(vm, bind, push, 1, &later);
  tsun_release(bind);
  tsun_value job_args[2] = {tsun_number(7), tsun_number(8)};
  CHECK(tsun_enqueue_job(vm, bound, 2, job_args) == 0);
  CHECK(num(get(later, "length")) == 2);
  CHECK(tsun_run_job(vm) == 1 && tsun_run_job(vm) == 0);
  CHECK(num(get(later, "length")) == 4 && num(tsun_get_index(vm, later, 3)) == 8);
  CHECK(tsun_enqueue_job(vm, tsun_number(5), 0, NULL) == -1);
  tsun_release(tsun_take_exception(vm));
  tsun_release(bound);
  tsun_release(push);
  tsun_release(later);

  /* Calls from the host; a throw comes back as the exception value, pending until taken. */
  tsun_value square = get(global, "square");
  CHECK(tsun_type(square) == TSUN_T_FUNCTION);
  tsun_value seven = tsun_number(7);
  CHECK(num(tsun_call(vm, square, TSUN_UNDEFINED, 1, &seven)) == 49);
  tsun_release(square);
  tsun_value fail = get(global, "fail");
  CHECK(tsun_call(vm, fail, TSUN_UNDEFINED, 0, NULL) == TSUN_EXCEPTION);
  tsun_release(fail);
  tsun_value thrown = tsun_take_exception(vm);
  CHECK(tsun_is_error(thrown));
  CHECK(strcmp(text_owned(get(thrown, "message")), "from js") == 0);
  tsun_release(thrown);
  CHECK(tsun_take_exception(vm) == TSUN_UNDEFINED);

  /* `new`, by index and by key. */
  tsun_value point_class = get(global, "Point");
  tsun_value xy[2] = { tsun_number(3), tsun_number(4) };
  tsun_value point = tsun_construct(vm, point_class, 2, xy);
  CHECK(num(get(point, "y")) == 4);
  tsun_value key = str("x");
  CHECK(num(tsun_get_key(vm, point, key)) == 3);
  CHECK(tsun_set_key(vm, point, key, xy[1]) == 0);
  CHECK(num(get(point, "x")) == 4);
  tsun_release(key);
  CHECK(tsun_identity(point) != NULL && tsun_identity(xy[0]) == NULL);
  tsun_value same = tsun_dup(point);
  CHECK(tsun_strict_equals(same, point));
  tsun_release(same);
  tsun_release(point);
  tsun_release(point_class);
  CHECK(tsun_construct(vm, seven, 0, NULL) == TSUN_EXCEPTION);
  tsun_release(tsun_take_exception(vm));

  /* Arrays and bytes made by the host. */
  tsun_value arr = tsun_array(vm);
  for (uint32_t i = 0; i < 3; i++) CHECK(tsun_set_index(vm, arr, i, tsun_number(i * 2)) == 0);
  CHECK(num(get(arr, "length")) == 3);
  CHECK(num(tsun_get_index(vm, arr, 2)) == 4);
  tsun_release(arr);
  const float floats[2] = { 1.5f, 2.5f };
  tsun_value f32 = tsun_typed_array(vm, TSUN_F32, floats, sizeof floats);
  int elem = -1;
  size_t count = 0;
  float* view = tsun_typed_array_data(f32, &elem, &count);
  CHECK(view != NULL && view != floats && elem == TSUN_F32 && count == 2 && view[1] == 2.5f);
  CHECK(num(tsun_get_index(vm, f32, 0)) == 1.5);
  CHECK(tsun_typed_array_data(seven, NULL, NULL) == NULL);
  tsun_release(f32);
  CHECK(tsun_typed_array(vm, TSUN_F32, floats, 3) == TSUN_EXCEPTION);
  tsun_release(tsun_take_exception(vm));
  /* A BigInt64Array of the host's words: its elements are BigInts, its bytes the host's to read. */
  const int64_t words[2] = { -2, 7 };
  tsun_value i64s = tsun_typed_array(vm, TSUN_I64, words, sizeof words);
  int64_t* wview = tsun_typed_array_data(i64s, &elem, &count);
  CHECK(wview != NULL && elem == TSUN_I64 && count == 2 && wview[0] == -2);
  tsun_value w0 = tsun_get_index(vm, i64s, 0);
  CHECK(tsun_type(w0) == TSUN_T_BIGINT);
  tsun_release(w0);
  tsun_release(i64s);
  tsun_value buf = tsun_array_buffer(vm, "abcd", 4);
  size_t bytes = 0;
  char* raw = tsun_array_buffer_data(buf, &bytes);
  CHECK(raw != NULL && bytes == 4 && raw[3] == 'd');
  CHECK(num(get(buf, "byteLength")) == 4);
  tsun_release(buf);
  /* Bytes of the host's: JS writes them in place; the release runs once, also for a refusal. */
  {
    static uint8_t memory[4] = { 1, 2, 3, 4 };
    static int unit = 1, tenfold = 10;
    tsun_value ext = tsun_array_buffer_external(vm, memory, sizeof memory, release_bytes, &unit);
    set_owned(global, "ext", tsun_dup(ext));
    CHECK(eval("new Uint8Array(ext)[0] = 9; delete globalThis.ext;") == TSUN_UNDEFINED);
    CHECK(memory[0] == 9 && tsun_array_buffer_data(ext, &bytes) == (void*)memory && bytes == 4);
    tsun_release(ext);
    CHECK(released == 1);
    CHECK(tsun_typed_array_external(vm, TSUN_I16, memory, 3, release_bytes, &tenfold) == TSUN_EXCEPTION);
    tsun_release(tsun_take_exception(vm));
    CHECK(released == 11);
    tsun_value words = tsun_typed_array_external(vm, TSUN_U16, memory, 4, release_bytes, &unit);
    CHECK(tsun_typed_array_data(words, &elem, &count) == (void*)memory && elem == TSUN_U16 && count == 2);
    tsun_release(words);
    CHECK(released == 12);
  }

  /* Strings: UTF-8 both ways, a NUL inside, a syntax error as an exception. */
  tsun_value s = tsun_string(vm, "a\0\xD0\xB1", 4);
  CHECK(num(get(s, "length")) == 3);
  size_t len = 0;
  char* utf8 = tsun_to_utf8(vm, s, &len);
  CHECK(len == 4 && memcmp(utf8, "a\0\xD0\xB1", 5) == 0);
  tsun_free_utf8(utf8, len);
  tsun_release(s);
  CHECK(tsun_to_boolean(TSUN_TRUE) && !tsun_to_boolean(TSUN_NULL) && tsun_type(TSUN_NULL) == TSUN_T_NULL);
  CHECK(isnan(tsun_number_of(TSUN_UNDEFINED)) && tsun_number_of(seven) == 7);
  /* The layout a host may read without a call agrees with the engine. */
  {
    double x = 0;
    tsun_value three = tsun_get_index(vm, tsun_number(0), 0);   /* undefined: a number has no elements */
    CHECK(three == TSUN_UNDEFINED && !tsun_is_number(three) && !tsun_get_number(three, &x));
    tsun_value made[4] = { tsun_make_number(1.5), tsun_make_number(-0.0), tsun_make_number(NAN), tsun_make_number(1e300) };
    for (int i = 0; i < 4; i++) CHECK(tsun_is_number(made[i]) && tsun_type(made[i]) == TSUN_T_NUMBER && tsun_get_number(made[i], &x));
    CHECK(tsun_make_number(1.5) == tsun_number(1.5) && tsun_make_number(NAN) == tsun_number(NAN));
    tsun_value len = get(global, "results");
    tsun_value n = get(len, "add");   /* 113: an int32 the engine made */
    CHECK(tsun_is_number(n) && tsun_get_number(n, &x) && x == 113);
    CHECK(tsun_is_object(len) && !tsun_is_object(n) && !tsun_is_string(len) && !tsun_is_object(TSUN_NULL) && !tsun_is_number(TSUN_TRUE));
    tsun_value str1 = str("s");
    CHECK(tsun_is_string(str1) && !tsun_is_object(str1) && !tsun_is_number(str1));
    tsun_release(str1);
    tsun_release(len);
  }

  /* Host objects are freed when their last owner goes; so are functions. */
  CHECK(finalized_objects == 1);
  tsun_value node = tsun_host_object(vm, node_class, malloc(sizeof(int)));
  CHECK(tsun_opaque(node, node_class) != NULL && tsun_opaque(node, node_class + 1) == NULL);
  tsun_release(node);
  CHECK(finalized_objects == 2);
  CHECK(finalized_functions == 0);

  /* What the engine cannot represent is an exception the host gets, never the end of the process,
   * and the VM runs on: an accessor as an array's element (TypeError), a sparse array of millions
   * of holes (RangeError), a buffer past the longest (RangeError). */
  static const char* const refused[][2] = {
    { "Object.defineProperty([], 0, { get() { return 1; } })", "TypeError" },
    { "const holes = []; holes[50000000] = 1", "RangeError" },
    { "new ArrayBuffer(2 ** 52)", "RangeError" },
  };
  for (size_t i = 0; i < sizeof refused / sizeof refused[0]; i++) {
    CHECK(eval(refused[i][0]) == TSUN_EXCEPTION);
    thrown = tsun_take_exception(vm);
    CHECK(tsun_is_error(thrown) && strcmp(text_owned(get(thrown, "name")), refused[i][1]) == 0);
    tsun_release(thrown);
    CHECK(num(eval_value("[1, 2, 3].length")) == 3);
  }
  CHECK(num(eval_value("Array.prototype.pop.call({ length: 2, 0: 5, 1: 7 })")) == 7);
  /* The out-of-memory handler: set and removed (no request of these comes to it). */
  tsun_set_out_of_memory_handler(on_out_of_memory);
  CHECK(num(eval_value("new Uint8Array(1 << 20).length")) == (1 << 20));
  tsun_set_out_of_memory_handler(NULL);
  CHECK(out_of_memory_calls == 0);

  /* Bridges (the repository's docs/host-imports.md): a typed C function and an untyped one in a
   * bridge, a program that imports them (its typed calls, its link), what a file imports. */
  {
    static const tsun_typedesc four[] = { { TSUN_TY_U32, 0, 0 }, { TSUN_TY_F32, 0, 0 }, { TSUN_TY_F32, 0, 0 }, { TSUN_TY_F32, 0, 0 } };
    tsun_signature s4 = { four, 4, { TSUN_TY_F64, 0, 0 }, -1, TSUN_SIG_NO_THIS, (void*)raw_sum4 };
    tsun_value sum4 = tsun_function_typed(vm, "sum4", 4, host_sum4, &sum4_data, 7, count_typed, &s4);
    CHECK(tsun_type(sum4) == TSUN_T_FUNCTION);
    CHECK(tsun_bridge_level(vm, "c", 3) == 0);
    CHECK(tsun_bridge_set(vm, "c", "sum4", sum4) == 0);
    static int forty = 40;
    tsun_value add = tsun_function(vm, "add", 2, host_add, &forty, 102, NULL);
    CHECK(tsun_bridge_set(vm, "c", "add", add) == 0);
    tsun_value word = tsun_function(vm, "word", 0, host_word, NULL, 0, NULL);
    CHECK(tsun_bridge_set(vm, "c", "word", word) == 0);
    tsun_release(word);
    /* No native function, no name: refused, nothing pending. */
    CHECK(tsun_bridge_set(vm, "c", "seven", tsun_number(7)) == -1);
    CHECK(tsun_bridge_set(vm, "", "x", sum4) == -1);
    CHECK(tsun_bridge_level(vm, "", 1) == -1);
    tsun_release(add);
    tsun_release(sum4);
    static const char prog[] =
        "declare module \"host:c\" { type Level = 3; function sum4(id: u32, x: f32, y: f32, z: f32): f64; }\n"
        "import { sum4, add } from \"host:c\";\n"
        "let s: f64 = 0;\n"
        "for (let i: i32 = 0; i < 100; i++) s = s + sum4(i, 0.5, 0.25, -1);\n"
        "globalThis.cs = [s, add(1, 2), sum4('2' as any, 1, 1, 1), sum4.name, typeof add].join(' ');\n";
    CHECK(tsun_eval(vm, prog, strlen(prog), "bridge.ts") == TSUN_UNDEFINED);
    CHECK(strcmp(text_owned(eval_value("cs")), "4925 145 5 sum4 function") == 0);
    /* With the JIT the loop is compiled, and calls the raw entry (100 times) where it holds. */
    if (raw_calls) printf("the raw entry: %d calls\n", raw_calls);
    /* Signatures declared for the untyped functions (`add`, `word`): they link; a typed call gives
     * them numbers and holds the result to the declared type (a string where an `f64` is
     * declared: a TypeError the program catches). */
    static const char declared[] =
        "declare module \"host:c\" { function add(a: f64, b: f64): f64; function word(): f64; }\n"
        "import { add, word } from \"host:c\";\n"
        "let t: f64 = 0;\n"
        "for (let i: i32 = 0; i < 10; i++) t = t + add(f64(i), 1);\n"
        "let w = 'none';\n"
        "try { const x: f64 = word(); w = 'no error ' + x; } catch (e) { w = e.name + ': ' + e.message; }\n"
        "globalThis.dc = t + ' ' + w;\n";
    CHECK(tsun_eval(vm, declared, strlen(declared), "declared.ts") == TSUN_UNDEFINED);
    CHECK(strcmp(text_owned(eval_value("dc")), "1475 TypeError: a host function returned string \"word\", where the program declares a number") == 0);
    /* What does not link: every problem in one error, nothing run. */
    static const char bad[] =
        "declare module \"host:c\" { type Level = 4; function sum4(id: u32): f64; function add(a: f64, b: f64): f64; }\n"
        "import { sum4, add, nothere } from \"host:c\";\nglobalThis.ran = 1;\n";
    CHECK(tsun_eval(vm, bad, strlen(bad), "bad.ts") == TSUN_EXCEPTION);
    /* Told apart without the text: the refusal, and the problems as a list. */
    CHECK(tsun_refusal(vm) == TSUN_REFUSED_LINK);
    CHECK(tsun_link_problems(vm, NULL, NULL) == 3);
    problems_seen[0] = 0;
    CHECK(tsun_link_problems(vm, seen_problem, problems_seen) == 3);
    CHECK(strcmp(problems_seen,
                 "1 c -: c: level 4 needed, the host has 3|"
                 "3 c sum4: c.sum4: declared (u32) -> f64, the host has (u32, f32, f32, f32) -> f64|"
                 "2 c nothere: c.nothere: the host has no such function|") == 0);
    thrown = tsun_take_exception(vm);
    {
      const char* m = text_owned(get(thrown, "message"));
      CHECK(strstr(m, "the program does not link to its host:") == m);
      CHECK(strstr(m, "c: level 4 needed, the host has 3") != NULL);
      CHECK(strstr(m, "c.sum4: declared (u32) -> f64, the host has (u32, f32, f32, f32) -> f64") != NULL);
      CHECK(strstr(m, "c.add") == NULL);   /* untyped: it links to its declaration */
      CHECK(strstr(m, "c.nothere: the host has no such function") != NULL);
      /* A plain Error: no property marks it. */
      CHECK(strcmp(text_owned(get(thrown, "name")), "Error") == 0 && get(thrown, "problems") == TSUN_UNDEFINED);
    }
    tsun_release(thrown);
    CHECK(tsun_refusal(vm) == TSUN_REFUSED_LINK);   /* taking the exception leaves it */
    CHECK(strcmp(text_owned(eval_value("typeof ran")), "undefined") == 0);
    /* Each `tsun_eval` answers for itself: one that ran, one that threw, one that did not compile. */
    CHECK(tsun_refusal(vm) == TSUN_RAN && tsun_link_problems(vm, NULL, NULL) == 0);
    CHECK(eval("throw new Error('the program does not link to its host:')") == TSUN_EXCEPTION);
    tsun_release(tsun_take_exception(vm));
    CHECK(tsun_refusal(vm) == TSUN_RAN && tsun_link_problems(vm, NULL, NULL) == 0);
    CHECK(eval("let let = 1") == TSUN_EXCEPTION);
    tsun_release(tsun_take_exception(vm));
    CHECK(tsun_refusal(vm) == TSUN_REFUSED_LOAD);
    /* A program refused at its link inside a native function the outer program calls: the outer
     * one ran, whatever the inner one's refusal was. */
    install(global, "evalInner", 1, host_eval_inner, NULL, 0, NULL);
    CHECK(eval("evalInner('import { nothere } from \"host:c\";')") == TSUN_EXCEPTION);
    tsun_release(tsun_take_exception(vm));
    CHECK(tsun_refusal(vm) == TSUN_RAN && tsun_link_problems(vm, NULL, NULL) == 0);
    /* A signature no program can declare. */
    static const tsun_typedesc wrong[] = { { 99, 0, 0 } };
    tsun_signature sw = { wrong, 1, { TSUN_TY_VOID, 0, 0 }, -1, 0, NULL };
    CHECK(tsun_function_typed(vm, "w", 1, host_sum4, &sum4_data, 0, NULL, &sw) == TSUN_EXCEPTION);
    thrown = tsun_take_exception(vm);
    CHECK(tsun_is_error(thrown) && strcmp(text_owned(get(thrown, "name")), "TypeError") == 0);
    tsun_release(thrown);
    /* What a file imports, read with no VM. */
    size_t file_len = 0;
    uint8_t* file = tsun_compile(prog, strlen(prog), "bridge.ts", &file_len);
    CHECK(tsun_compiled(file));
    imports_seen[0] = 0;
    CHECK(tsun_bytecode_imports(file, file_len, seen_bridge, seen_import, imports_seen) == 0);
    CHECK(strcmp(imports_seen, "c@3 c.sum4 c.add ") == 0);
    CHECK(tsun_bytecode_imports((const uint8_t*)"x", 1, seen_bridge, seen_import, imports_seen) == -1);
    tsun_bytes_free(file);
  }

  tsun_release(host);
  tsun_release(global);
  tsun_free(vm);
  CHECK(finalized_functions == 1);
  CHECK(finalized_typed == 1);
  uint64_t allocated = 0, freed = 0;
  tsun_cell_counts(&allocated, &freed);
  if (allocated != 0) CHECK(allocated == freed);

  /* A second VM after the first is gone, and a syntax error. */
  vm = tsun_new();
  CHECK(vm != NULL && tsun_new() == NULL);
  CHECK(eval("let let = 1") == TSUN_EXCEPTION);
  thrown = tsun_take_exception(vm);
  CHECK(tsun_is_error(thrown));
  tsun_release(thrown);
  CHECK(eval("globalThis.n = 1 + 1") == TSUN_UNDEFINED);
  global = tsun_global(vm);
  CHECK(num(get(global, "n")) == 2);
  tsun_release(global);

  /* A collection: a cycle the program left goes, with the host object in it (its finalizer
   * runs); what the host or the program still holds stays. */
  {
    const int before = finalized_objects;
    global = tsun_global(vm);
    install(global, "node", 1, host_node, NULL, 0, NULL);
    CHECK(eval("function lose() { const n = node(7); const o = { n }; o.self = o; n.owner = o; }\n"
               "lose();\n"
               "globalThis.kept = { }; kept.self = kept; kept.node = node(8); kept.node.owner = kept;") == TSUN_UNDEFINED);
    tsun_value kept = get(global, "kept");
    tsun_release(global);
    size_t cells = 0;
    const size_t gone = tsun_collect(vm, &cells);
    CHECK(gone >= 2 && cells > gone);
    CHECK(finalized_objects == before + 1);
    tsun_value node8 = get(kept, "node");
    int* p8 = tsun_opaque(node8, node_class);
    CHECK(p8 != NULL && *p8 == 8);
    tsun_release(node8);
    CHECK(tsun_collect(vm, NULL) == 0);
    /* Dropped by the program, held by the host alone: still there. */
    CHECK(eval("delete globalThis.kept") == TSUN_UNDEFINED);
    CHECK(tsun_collect(vm, NULL) == 0 && finalized_objects == before + 1);
    tsun_release(kept);
    CHECK(tsun_collect(vm, NULL) >= 2 && finalized_objects == before + 2);

    /* A program that leaves cycles at every call from the host is collected without being
     * asked, once its heap has grown: the host objects in its garbage are finalized. */
    CHECK(eval("globalThis.churn = function () {\n"
               "  for (let i = 0; i < 5000; i++) { const a = { i }; const b = { a }; a.b = b; }\n"
               "  const o = { n: node(1) }; o.self = o;\n"
               "}") == TSUN_UNDEFINED);
    global = tsun_global(vm);
    tsun_value churn = get(global, "churn");
    tsun_release(global);
    const int churned = finalized_objects;
    for (int i = 0; i < 200; i++) tsun_release(tsun_call(vm, churn, TSUN_UNDEFINED, 0, NULL));
    CHECK(finalized_objects > churned + 100);
    if (finalized_objects <= churned + 100) printf("finalized by itself: %d of 200\n", finalized_objects - churned);
    /* Turned off, it collects when the host asks only. */
    tsun_set_auto_collect(vm, -1);
    tsun_collect(vm, NULL);
    const int quiet = finalized_objects;
    const size_t heap = tsun_heap_bytes(vm);
    for (int i = 0; i < 200; i++) tsun_release(tsun_call(vm, churn, TSUN_UNDEFINED, 0, NULL));
    CHECK(finalized_objects == quiet && tsun_heap_bytes(vm) > heap);
    tsun_collect(vm, NULL);
    CHECK(finalized_objects == quiet + 200);
    tsun_set_auto_collect(vm, 0);
    tsun_release(churn);
  }

  /* Rejections: one nothing handles is reported; a handler in place first means no report; a
   * handler added later is reported for the same promise. */
  tsun_set_rejection_hook(vm, on_rejection, NULL);
  CHECK(eval("async function boom() { throw new Error('lost') }\n"
             "boom();\n"
             "new Promise((_, no) => no(0)).then(() => {}, () => {});\n"
             "Promise.resolve().then(() => { throw 7 }).catch(() => {});\n"
             "globalThis.late = Promise.reject(new RangeError('late'));") == TSUN_UNDEFINED);
  while (tsun_run_job(vm) == 1) {}
  CHECK(strcmp(rejections, "u:Error: lost;u:0;h;u:RangeError: late;") == 0);
  if (strcmp(rejections, "u:Error: lost;u:0;h;u:RangeError: late;") != 0) printf("rejections: %s\n", rejections);
  rejections[0] = 0;
  CHECK(eval("late.catch(() => {})") == TSUN_UNDEFINED);
  while (tsun_run_job(vm) == 1) {}
  CHECK(strcmp(rejections, "h;") == 0);
  tsun_set_rejection_hook(vm, NULL, NULL);
  CHECK(eval("Promise.reject(2)") == TSUN_UNDEFINED && strcmp(rejections, "h;") == 0);

  /* Contexts: a program does not see what another did to the builtins or to the globals. */
  tsun_context* a = vm;
  CHECK(eval("Array.prototype.mark = 'a'; globalThis.shared = 1; let top = 5;\n"
             "globalThis.readTop = () => top; globalThis.mark = () => [].mark;") == TSUN_UNDEFINED);
  tsun_context* b = tsun_context_new(a);
  CHECK(b != NULL && b != a);
  vm = b;
  CHECK(strcmp(text_owned(eval_value("[typeof shared, typeof [].mark, typeof readTop, [1, 2].map(x => x * 2).join()].join(' ')")),
               "undefined undefined undefined 2,4") == 0);
  CHECK(eval("Array.prototype.mark = 'b'") == TSUN_UNDEFINED);
  /* A function is given the context it was made in, whoever calls it. */
  tsun_value ga = tsun_global(a), gb = tsun_global(b);
  CHECK(!tsun_strict_equals(ga, gb));
  tsun_value where_a = tsun_function(a, "where", 0, host_where, NULL, 0, NULL);
  tsun_value where_b = tsun_function(b, "where", 0, host_where, NULL, 0, NULL);
  CHECK(tsun_set(b, gb, "whereA", 6, where_a) == 0 && tsun_set(b, gb, "whereB", 6, where_b) == 0);
  last_context = NULL;
  CHECK(eval("whereA()") == TSUN_UNDEFINED && last_context == a);
  CHECK(eval("whereB()") == TSUN_UNDEFINED && last_context == b);
  tsun_release(where_a);
  tsun_release(where_b);
  /* A value of one context in another; what the host makes in a context is that context's. A
   * function the host calls runs in the context it was made in, whichever the host names. */
  tsun_value mark_a = get_in(a, ga, "mark");
  CHECK(strcmp(text_owned(tsun_call(a, mark_a, TSUN_UNDEFINED, 0, NULL)), "a") == 0);
  CHECK(strcmp(text_owned(tsun_call(b, mark_a, TSUN_UNDEFINED, 0, NULL)), "a") == 0);
  CHECK(tsun_function_context(b, mark_a) == a && tsun_function_context(b, tsun_number(1)) == NULL);
  CHECK(tsun_context_live(a) == 1);
  tsun_value arr_a = tsun_array(a), arr_b = tsun_array(b);
  CHECK(strcmp(text_owned(get_in(a, arr_a, "mark")), "a") == 0);
  CHECK(strcmp(text_owned(get_in(b, arr_b, "mark")), "b") == 0);
  tsun_release(arr_a);
  tsun_release(arr_b);
  /* A launcher: code of context A calls the host, which makes context C and runs a program in it;
   * back in A, the builtins are A's again. */
  tsun_value launch = tsun_function(a, "launch", 0, host_launch, NULL, 0, NULL);
  CHECK(tsun_set(a, ga, "launch", 6, launch) == 0);
  tsun_release(launch);
  vm = a;
  CHECK(strcmp(text_owned(eval_value("[launch(), [].mark, typeof launched].join(' ')")), "c a undefined") == 0);
  CHECK(launched_context != NULL && launched_context != a && launched_context != b);
  /* The host is done with A: B and C go on, and what the host still holds of A stays good. */
  tsun_value read_top = get_in(a, ga, "readTop");
  CHECK(num(tsun_call(a, read_top, TSUN_UNDEFINED, 0, NULL)) == 5);
  tsun_release(ga);
  tsun_context_free(a);
  tsun_context_free(a);
  vm = b;
  CHECK(strcmp(text_owned(eval_value("[].mark + [3, 1, 2].sort().join('')")), "b123") == 0);
  /* A late call: a function of the freed context is not run; the host tells it beforehand. */
  CHECK(tsun_context_live(a) == 0 && tsun_function_context(b, read_top) == a);
  CHECK(tsun_call(b, read_top, TSUN_UNDEFINED, 0, NULL) == TSUN_EXCEPTION);
  /* Told without the text: the call's refusal. */
  CHECK(tsun_refusal(b) == TSUN_REFUSED_FREED && tsun_link_problems(b, NULL, NULL) == 0);
  {
    tsun_value e = tsun_take_exception(b);
    CHECK(tsun_is_error(e) && strcmp(text_owned(get(e, "message")), "the function's context has been freed: the call was not run") == 0);
    tsun_release(e);
  }
  CHECK(tsun_refusal(b) == TSUN_REFUSED_FREED);   /* taking the exception leaves it */
  CHECK(tsun_call(b, mark_a, TSUN_UNDEFINED, 0, NULL) == TSUN_EXCEPTION);
  tsun_release(tsun_take_exception(b));
  CHECK(tsun_construct(b, read_top, 0, NULL) == TSUN_EXCEPTION && tsun_refusal(b) == TSUN_REFUSED_FREED);
  tsun_release(tsun_take_exception(b));
  {
    /* Each call answers for itself: one that runs and throws the same text ran. */
    CHECK(eval("globalThis.boom = () => { throw new Error(\"the function's context has been freed: the call was not run\"); }") == TSUN_UNDEFINED);
    tsun_value boom = get_in(b, gb, "boom");
    CHECK(tsun_call(b, boom, TSUN_UNDEFINED, 0, NULL) == TSUN_EXCEPTION && tsun_refusal(b) == TSUN_RAN);
    tsun_release(tsun_take_exception(b));
    tsun_release(boom);
    /* A native function that calls the late function and passes its throw on: the inner call was
     * refused, the outer one (the native's) ran. */
    tsun_value twice = tsun_function(b, "callTwice", 2, host_call_twice, NULL, 0, NULL);
    tsun_value args2[2] = { read_top, tsun_number(1) };
    CHECK(tsun_call(b, twice, TSUN_UNDEFINED, 2, args2) == TSUN_EXCEPTION && tsun_refusal(b) == TSUN_RAN);
    tsun_release(tsun_take_exception(b));
    CHECK(tsun_call(b, read_top, TSUN_UNDEFINED, 0, NULL) == TSUN_EXCEPTION && tsun_refusal(b) == TSUN_REFUSED_FREED);
    tsun_release(tsun_take_exception(b));
    /* A call that returns: it ran. */
    CHECK(eval("globalThis.inc = (x) => x + 1") == TSUN_UNDEFINED);
    args2[0] = get_in(b, gb, "inc");
    CHECK(num(tsun_call(b, twice, TSUN_UNDEFINED, 2, args2)) == 3 && tsun_refusal(b) == TSUN_RAN);
    tsun_release(args2[0]);
    tsun_release(twice);
  }
  /* Called from JS it runs, in the caller's context, with no globals of its own: `[].mark` is B's. */
  CHECK(tsun_set(b, gb, "markA", 5, mark_a) == 0);
  CHECK(strcmp(text_owned(eval_value("markA()")), "b") == 0);
  tsun_release(read_top);
  tsun_release(mark_a);
  tsun_release(gb);
  tsun_context_free(launched_context);

  /* Reloads: a context made, a program run in it, the context freed, a collection. Nothing of a
   * context is left after it (its builtins and its code go with its heap), so the live cells do
   * not grow from one reload to the next. */
  {
    const char* app =
      "class Entity { constructor() { this.self = this; this.on = () => this; } }\n"
      "const state = { list: [new Entity(), new Entity()], map: new Map() };\n"
      "state.map.set(state, state);\n"
      "Array.prototype.patched = () => state;\n"
      "Object.defineProperty(Object.prototype, 'tagged', { get() { return state; }, configurable: true });\n"
      "globalThis.tick = () => state.list.length + [].patched().list.length;\n"
      "globalThis.keep = (() => { const data = [1, 2, 3]; return () => data.length; })();\n";
    uint64_t live_early = 0, live = 0;
    tsun_value kept_fn = TSUN_UNDEFINED;
    /* The same program as a bytecode file: every second context loads it in place of the source.
     * Source that does not compile gives its message; a damaged file is refused, not run. */
    size_t file_len = 0, msg_len = 0;
    uint8_t* file = tsun_compile(app, strlen(app), "app.js", &file_len);
    CHECK(tsun_compiled(file) == 1 && file_len > 12 && file[0] == 0);
    {
      /* What the engine says it is: the format and opcode table of the files it writes, and its
       * line of text naming them. */
      const tsun_info* info = tsun_engine_info();
      uint32_t version, opcodes;
      memcpy(&version, file + 4, 4);
      memcpy(&opcodes, file + 8, 4);
      CHECK(info->bytecode == version && info->opcodes == opcodes);
      CHECK(info->version != NULL && info->version[0] != 0 && info->compiler == 1);
      CHECK(info->jit >= TSUN_JIT_NOT_BUILT && info->jit <= TSUN_JIT_UNAVAILABLE);
      CHECK((info->jit == TSUN_JIT_UNAVAILABLE) == (info->jit_unavailable != NULL));
      CHECK(info->diagnostics != NULL);
      char head[64];
      snprintf(head, sizeof head, "tsundere %s (bytecode %u, ", info->version, (unsigned)version);
      CHECK(strncmp(tsun_engine_info_text(), head, strlen(head)) == 0);
    }
    uint8_t* msg = tsun_compile("let = ;", 7, "bad.js", &msg_len);
    CHECK(tsun_compiled(msg) == 0 && msg_len > 0);
    tsun_bytes_free(msg);
    {
      uint8_t* cut = malloc(file_len);
      memcpy(cut, file, file_len);
      cut[file_len / 2] ^= 0x55;
      cut[file_len - 1] ^= 0x55;
      tsun_value r = tsun_eval(b, (const char*)cut, file_len - 3, "cut.js");
      CHECK(r == TSUN_EXCEPTION);
      tsun_release(tsun_take_exception(b));
      free(cut);
    }
    for (int i = 0; i < 40; i++) {
      tsun_context* w = tsun_context_new(b);
      if (i & 1) CHECK(tsun_eval(w, (const char*)file, file_len, "app.js") == TSUN_UNDEFINED);
      else CHECK(tsun_eval(w, app, strlen(app), "app.js") == TSUN_UNDEFINED);
      tsun_value g = tsun_global(w);
      tsun_value tick = tsun_get(w, g, "tick", 4);
      CHECK(num(tsun_call(w, tick, TSUN_UNDEFINED, 0, NULL)) == 4);
      tsun_release(tick);
      /* The host keeps one function of the fifth context for a while. */
      if (i == 5) kept_fn = tsun_get(w, g, "keep", 4);
      tsun_release(g);
      tsun_release(tsun_array(b));   /* the host goes on in another context */
      tsun_context_free(w);
      tsun_collect(b, NULL);
      if (i == 20) {
        /* Still good after its context was freed and collected around it (JS calls it: the host's
         * own call of it is refused, a late call); then it goes too. */
        CHECK(tsun_call(b, kept_fn, TSUN_UNDEFINED, 0, NULL) == TSUN_EXCEPTION);
        tsun_release(tsun_take_exception(b));
        tsun_value gk = tsun_global(b);
        CHECK(tsun_set(b, gk, "kept", 4, kept_fn) == 0);
        vm = b;
        CHECK(num(eval_value("kept()")) == 3);
        CHECK(eval("delete globalThis.kept") == TSUN_UNDEFINED);
        tsun_release(gk);
        tsun_release(kept_fn);
        tsun_collect(b, NULL);
      }
      tsun_cell_counts(&allocated, &freed);
      live = allocated - freed;
      if (i == 3) live_early = live;
    }
    tsun_bytes_free(file);
    if (allocated != 0) {
      CHECK(live <= live_early);
      if (live > live_early) printf("live cells after 4 reloads: %llu, after 40: %llu\n", (unsigned long long)live_early, (unsigned long long)live);
    }
  }
  tsun_free(b);
  tsun_cell_counts(&allocated, &freed);
  if (allocated != 0) CHECK(allocated == freed);

  if (failures == 0 && allocated != 0) printf("ok (%llu cells, none live)\n", (unsigned long long)allocated);
  else if (failures == 0) printf("ok\n");
  return failures != 0;
}
