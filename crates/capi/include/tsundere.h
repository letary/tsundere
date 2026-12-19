/* tsun: the C API of the engine, what a host that is not written in Rust embeds it through.
 *
 * One VM per process (the runtime state is the process's), used from one thread: the one that
 * made it. The VM has one or more CONTEXTS: each a global object and a set of builtins of its own,
 * so that a program does not see what another did to `Array.prototype` or to the globals. The
 * heap is the VM's: a value of one context can be handed to another. Every function here takes a
 * context (`ctx`), and what it makes is made with that context's builtins. It may run JS (a getter,
 * a conversion's method) unless its comment says it does not.
 *
 * A JS function belongs to the context its program ran in, and reads that context's globals
 * whoever calls it. What the host runs of it (`tsun_call`, `tsun_construct`, a getter, a setter or
 * a `toString` an operation here runs) runs in that context, whichever `ctx` the host names; a
 * call from JS to a function of another context keeps the caller's context current (the function
 * still reads its own globals, and what it makes has the caller's builtins). A generator or an
 * async function resumes in its own context, and a job runs in the context of the code that queued
 * it. A native function is given the context it was made in.
 *
 * Ownership, the rules QuickJS's API has:
 *  - a value a function RETURNS is OWNED by the caller: release it (`tsun_release`), hand it to
 *    something that CONSUMES it, or return it from a native function;
 *  - a value a function TAKES is BORROWED unless its comment says CONSUMES;
 *  - a native function's `this_` and `argv` are borrowed for the call.
 * A value that is not on the heap (a number, a boolean, undefined, null, a symbol) needs no
 * release, and releasing one does nothing.
 *
 * Failure: a function that returns a value returns `TSUN_EXCEPTION` when JS threw, and the thrown
 * value is pending in the VM until `tsun_take_exception`. `TSUN_EXCEPTION` is not a value: it is
 * never passed to a function here. A function that returns `int` returns -1 for a throw.
 *
 * Nothing a program does ends the process: what the engine cannot represent (an accessor as an
 * array's element, a sparse array of millions of holes) throws an error that says so, and a buffer,
 * an array or a string the system has no memory for is a RangeError. What ends it is the engine's
 * own: memory refused for its own small allocations (`tsun_set_out_of_memory_handler`, then an
 * abort), and an internal error (a bug of the engine's, or a handle used past its context's end):
 * a panic, which cannot cross this API, so the process aborts after its message on stderr.
 */
#ifndef TSUNDERE_H
#define TSUNDERE_H

#include <stddef.h>
#include <stdint.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

/** A JS value in one word. Its bits are the engine's own (a number is its IEEE bits, everything
 *  else a tagged NaN); only the constants below may be relied on. */
typedef uint64_t tsun_value;
typedef struct tsun_context tsun_context;

#define TSUN_UNDEFINED ((tsun_value)0xFFFC000000000000ull)
#define TSUN_NULL      ((tsun_value)0xFFFC000000000001ull)
#define TSUN_FALSE     ((tsun_value)0xFFFC000000000002ull)
#define TSUN_TRUE      ((tsun_value)0xFFFC000000000003ull)
#define TSUN_EXCEPTION ((tsun_value)0xFFFC000000000100ull)

/* ---- the layout of a value, for a host that reads arguments without a call ----------------- *
 * Part of this header's contract (a host built with one header runs with that engine):
 *   top 16 bits < FFF8, or the word FFF8000000000000   a double, as its IEEE bits
 *   FFF8 (payload != 0)   an object       FFF9   a string
 *   FFFB                  a BigInt        FFFC   undefined, null, false, true (the constants above)
 *   FFFD                  a symbol        FFFF   an int32 in the low 32 bits
 * A number is either form: an int32 or a double. */

#define TSUN_DEFAULT_NAN ((tsun_value)0xFFF8000000000000ull)
#define TSUN_INT_BASE    ((tsun_value)0xFFFF000000000000ull)

/** Whether `v` is a number. */
static inline int tsun_is_number(tsun_value v) { return v <= TSUN_DEFAULT_NAN || v >= TSUN_INT_BASE; }
/** Whether `v` is an object (a function included). */
static inline int tsun_is_object(tsun_value v) { return (v >> 48) == 0xFFF8 && v != TSUN_DEFAULT_NAN; }
static inline int tsun_is_string(tsun_value v) { return (v >> 48) == 0xFFF9; }
/** The number `v` is into `*out`: 1, or 0 when `v` is not a number (`tsun_to_number` converts). */
static inline int tsun_get_number(tsun_value v, double* out) {
  if (v >= TSUN_INT_BASE) { *out = (double)(int32_t)(uint32_t)v; return 1; }
  if (v <= TSUN_DEFAULT_NAN) { memcpy(out, &v, sizeof v); return 1; }
  return 0;
}
/** A number value (what `tsun_number` makes, without the call). */
static inline tsun_value tsun_make_number(double x) {
  tsun_value bits;
  memcpy(&bits, &x, sizeof bits);
  return x != x ? (tsun_value)0x7FF8000000000000ull : bits;
}

/* ---- the VM ------------------------------------------------------------------------------- */

/** The VM with the builtins: its first context. One VM exists at a time, in the process: NULL
 *  while another lives. A library built with the JIT (cargo's `--features dere`) compiles the
 *  functions with typed code to machine code from here on, unless the environment has
 *  `TSUN_DERE=0`; its programs give the same results. */
tsun_context* tsun_new(void);
/** Releases the VM (given any of its contexts) and all its contexts. Every value the host still
 *  owns must be released before. */
void tsun_free(tsun_context* ctx);
/** One more context of the same VM, with a fresh global object and fresh builtins. */
tsun_context* tsun_context_new(tsun_context* ctx);
/** The host is done with a context: its global object, its globals and the top-level
 *  declarations of what was evaluated in it are dropped, and with them what only they held.
 *  Not from inside a call that context's code made. Values of it the host still owns stay good.
 *  A JS function of it is a late callback from then on: `tsun_call` and `tsun_construct` do not
 *  run it (`TSUN_EXCEPTION`, an Error pending whose message says so, and `tsun_refusal` is
 *  `TSUN_REFUSED_FREED`), its jobs are dropped, and
 *  called from JS it runs in the caller's context with no globals of its own (a bare global name
 *  is not defined, its top-level names read as undefined). The handle stays valid (a native
 *  function made in the context is still given it). */
void tsun_context_free(tsun_context* ctx);
/** 1 until `tsun_context_free` (or the Rust API's drop of the context, through `interop`), then 0.
 *  Runs no JS. */
int tsun_context_live(tsun_context* ctx);
/** The context a JS function was made in (its program's; a bound function's target's), NULL for a
 *  native function (the host's or a builtin) and any other value. With `tsun_context_live`, what a
 *  host's queue of callbacks asks to drop a late one (its context swapped out) without calling it.
 *  Runs no JS. */
tsun_context* tsun_function_context(tsun_context* ctx, tsun_value f);
/** The native stack JS may use below the host's call into the VM, in bytes. It is measured from each
 *  of the host's outermost calls, on the thread that makes it. */
void tsun_set_stack_budget(tsun_context* ctx, size_t bytes);
/** What the engine calls when the system refuses it memory it cannot go on without, with the size of
 *  the request in bytes (NULL removes it): a small allocation in the middle of an operation, where
 *  no exception can be raised without leaving the operation half done. A size a program chose never
 *  comes here: a buffer, an array's elements or a string the system refuses is a RangeError the
 *  program can catch. One handler for the process; it may be set before `tsun_new`. It runs on the
 *  VM's thread inside the VM's operation: it must not call into the VM. It may report, save what the
 *  host must not lose and end the process its own way (`exit`); when it returns, the process aborts
 *  (after a message on stderr). */
typedef void (*tsun_out_of_memory)(size_t bytes);
void tsun_set_out_of_memory_handler(tsun_out_of_memory handler);
/** The VM continues on the calling thread: a host that made it on one thread and goes on with it on
 *  another (a VR host's XR thread) calls this once on the new thread, before any other call there.
 *  The thread that used the VM until now is not inside a call into it, and what it did happens
 *  before this call (the host's hand-over synchronizes the two threads); it makes no call and
 *  releases no value afterwards (compiling there waits for the VM to be freed, as on any thread
 *  that does not run it). Nothing else of the VM is the thread's. */
void tsun_adopt_thread(tsun_context* ctx);

/* ---- the engine's build -------------------------------------------------------------------- */

/** `tsun_info`'s `jit`. */
#define TSUN_JIT_NOT_BUILT   0 /* the library was built without it (cargo's `--features dere`) */
#define TSUN_JIT_OFF         1 /* built in, switched off by the environment (`TSUN_DERE=0`) */
#define TSUN_JIT_ON          2 /* built in and on; it starts at its first compile */
#define TSUN_JIT_UNAVAILABLE 3 /* built in and on, but it could not start: everything runs
                                  interpreted (`jit_unavailable` says why) */

/** What this build of the engine is, for a host to log when it starts or to show in an "about"
 *  screen. More fields may be added at the end in a release; the library owns the struct. */
typedef struct tsun_info {
  /** The engine's version ("0.5.2"). */
  const char* version;
  /** The bytecode format it reads and writes, and the fingerprint of its opcode table: a bytecode
   *  file loads only when both match (two builds of one version can still differ in the second). */
  uint32_t bytecode;
  uint32_t opcodes;
  /** 1 when the interpreter was compiled optimised; 0 in a debug build, several times slower. */
  int optimized;
  /** 1 when the interpreter dispatches through tail calls (x86-64, AArch64), 0 for its loop. */
  int tail_dispatch;
  /** A `TSUN_JIT_*`, and for `TSUN_JIT_UNAVAILABLE` why (NULL otherwise). The JIT's state is the
   *  process's at the call: `TSUN_JIT_ON` until a failed start says otherwise. */
  int jit;
  const char* jit_unavailable;
  /** 1 when the library compiles source text (`tsun_eval` of a script); 0 when it runs bytecode
   *  files only. */
  int compiler;
  /** The features of a build for measuring or testing, never for shipping, comma-separated
   *  ("profile, stats"); "" in a build to ship. */
  const char* diagnostics;
} tsun_info;

/** This build of the engine (see `tsun_info`). Needs no VM, runs no JS, may be called from any
 *  thread. The struct and its strings are the library's, good until the next `tsun_engine_info`
 *  or `tsun_engine_info_text` on the same thread. */
const tsun_info* tsun_engine_info(void);
/** The same as one line of text, worded as every host words it:
 *  "tsundere 0.5.2 (bytecode 16, opcodes 3fa91c07), optimized, tail dispatch, JIT on, compiler on".
 *  Good until the next call of either on the same thread. */
const char* tsun_engine_info_text(void);
/** Compiles `len` bytes of source (UTF-8) and runs its top-level code: undefined, or
 *  `TSUN_EXCEPTION` (a SyntaxError for source that does not compile). `filename` is for messages.
 *  Bytes that are a bytecode file (`tsun_compile`'s, `tsun-dev compile`'s: they start with a 0 byte,
 *  as no source does) are loaded in place of compiling: checked in full before anything of them
 *  runs, and refused with a SyntaxError when they are damaged or of another version of the
 *  engine (the host then evaluates the source, and writes the file again). A program whose host
 *  imports do not link to `ctx`'s bridges does not start: an Error pending whose message lists
 *  every problem. `tsun_refusal` tells these apart from what a program threw. */
tsun_value tsun_eval(tsun_context* ctx, const char* source, size_t len, const char* filename);
/** Why the last `tsun_eval`, `tsun_call` or `tsun_construct` through `ctx` ran nothing: read after
 *  it returns `TSUN_EXCEPTION`, before another of the three through `ctx` (each writes it as it
 *  returns, so a nested one, from a native function the JS called, does not stand for the outer
 *  one, and a refusal a native function passed on as its own throw is an outer call that ran): */
enum {
  TSUN_RAN = 0,           /* it ran (or returned no `TSUN_EXCEPTION`): what is pending is what JS threw */
  TSUN_REFUSED_LOAD = 1,  /* `tsun_eval`: source that does not compile, a bytecode file refused (a
                             SyntaxError pending): nothing ran */
  TSUN_REFUSED_LINK = 2,  /* `tsun_eval`: the program's host imports do not link to the context's
                             bridges (an Error pending): nothing ran; `tsun_link_problems` lists why */
  TSUN_REFUSED_FREED = 3  /* `tsun_call`, `tsun_construct`: a JS function of a context the host has
                             freed, a late callback (an Error pending): not run */
};
/** Runs no JS. The pending exception is the same plain Error either way, with no property added:
 *  this, not its text, is the mark. */
int tsun_refusal(tsun_context* ctx);
/** The kind of a problem of a link (`tsun_link_problems`). */
enum {
  TSUN_LINK_LEVEL = 1,     /* a bridge below the level the program needs (or none, `function` NULL) */
  TSUN_LINK_MISSING = 2,   /* a function the program requires, which the bridge lacks */
  TSUN_LINK_SIGNATURE = 3  /* a function whose declared signature is another than the program's */
};
typedef void (*tsun_link_problem)(void* user, int kind, const char* bridge, const char* function, const char* message);
/** The problems of the link that kept the last `tsun_eval` through `ctx` from starting, while
 *  `tsun_refusal(ctx)` is `TSUN_REFUSED_LINK`: `problem` (may be NULL) is called with each, in
 *  the order of the error's lines: its kind (`TSUN_LINK_...`), its bridge, its function (NULL for a
 *  bridge's level) and its line (`gl.rotate: the host has no such function`), NUL-terminated and
 *  borrowed for the call. Returns how many there are; 0 while `tsun_refusal(ctx)` says another
 *  thing. Runs no JS. */
int tsun_link_problems(tsun_context* ctx, tsun_link_problem problem, void* user);
/** The bytecode file of `len` bytes of source, `*out_len` bytes for `tsun_eval` in any context of
 *  any VM of this version of the engine; or, for source that does not compile, the message
 *  (UTF-8, `*out_len` bytes): `tsun_compiled` tells which. Needs no VM. Freed with
 *  `tsun_bytes_free`. A library built without the compiler (cargo's `--no-default-features`)
 *  gives a message for any source, here and in `tsun_eval`: it loads bytecode files only. */
uint8_t* tsun_compile(const char* source, size_t len, const char* filename, size_t* out_len);
/** 1 when the bytes are a bytecode file of this engine's version, one `tsun_eval` goes on to
 *  verify and run; 0 for a file of another version (and for anything else), which `tsun_eval`
 *  would refuse. What a host asks before it commits to a file it could still replace by the
 *  source. Needs no VM. */
int tsun_bytecode_fits(const uint8_t* bytes, size_t len);
/** The preamble of a bytecode file: the `//` comment lines its source started with (a bundler's
 *  header), `*out_len` bytes of UTF-8 inside `bytes`, not NUL-terminated. What a host reads of a
 *  program before it runs it, with no need of the source; it reads the same in a file of any
 *  version of the engine, one `tsun_eval` would refuse too. NULL when the bytes are not a
 *  bytecode file. Needs no VM. */
const char* tsun_bytecode_preamble(const uint8_t* bytes, size_t len, size_t* out_len);
/** 1 when `tsun_compile` returned a bytecode file, 0 when a message. */
int tsun_compiled(const uint8_t* bytes);
void tsun_bytes_free(uint8_t* bytes);
/** Runs one waiting job (a promise's reaction): 1 when one ran, 0 when none waits, -1 when the
 *  one that ran threw (pending). Only when no JS runs (not from a native function). A job runs in
 *  the context of the code that queued it, whichever `ctx` is given; one of a context freed since
 *  is dropped, nothing of it runs (1). */
int tsun_run_job(tsun_context* ctx);
/** Queues a job, as `queueMicrotask` does: `f` (BORROWED, any function) called with `argv`
 *  (BORROWED; the job keeps its own references) and `this` undefined, after every job waiting now,
 *  promise reactions included. It runs in `ctx` when the host runs jobs (`tsun_run_job`, which
 *  returns -1 with what it threw pending), and is dropped if `ctx` is freed first. 0, or -1 with a
 *  TypeError pending (nothing queued) when `f` cannot be called. */
int tsun_enqueue_job(tsun_context* ctx, tsun_value f, int argc, const tsun_value* argv);
/** The listener for promise rejections: called when a promise is rejected while nothing handles
 *  it (`handled` 0), and again with the same promise when a handler is added to it later
 *  (`handled` 1). `ctx` is the context that is current: the one of the code that rejected or
 *  handled the promise, when the host, a job or a resumption entered that code (a call from JS
 *  keeps the caller's). `promise` and `reason` are borrowed. It may call back into the VM (to make
 *  the reason's text), not free a context. */
typedef void (*tsun_rejection)(tsun_context* ctx, void* data, tsun_value promise, tsun_value reason, int handled);
/** Sets the VM's listener for rejections (NULL removes it). */
void tsun_set_rejection_hook(tsun_context* ctx, tsun_rejection hook, void* data);
/** Frees the objects that only keep each other alive (cycles), which counting alone never
 *  frees: returns how many cells went, and in `*cells` (may be NULL) how many cells that can
 *  hold references there were. The host collects when it chooses (a context freed, a quiet
 *  moment); the engine also does on its own, at the start of a call of the host's, as
 *  `tsun_set_auto_collect` says. The time is that of a walk over the whole heap. May run
 *  finalizers, never JS. */
size_t tsun_collect(tsun_context* ctx, size_t* cells);
/** When the engine collects on its own, at the start of a call of the host's (never in the middle
 *  of JS): `headroom` 0, the default, when the heap has grown by half since the last collection (by
 *  1 MB at least; the first at 4 MB); a positive number when it has grown by that many bytes; a
 *  negative one never (a host that collects between frames, so that no pass lands in one). It
 *  counts from the heap's size now, and again from what each collection leaves. */
void tsun_set_auto_collect(tsun_context* ctx, long long headroom);
/** The heap's size in bytes (the pages it has taken, 64 KB each, kept for reuse). */
size_t tsun_heap_bytes(tsun_context* ctx);
/** Cells allocated and freed since the process started: their difference is what is live. */
void tsun_cell_counts(uint64_t* allocated, uint64_t* freed);

/* ---- ownership ---------------------------------------------------------------------------- */

/** One more owner of `v`: returns `v`. Runs no JS. */
tsun_value tsun_dup(tsun_value v);
/** One owner less. May run finalizers of host objects and functions, never JS. */
void tsun_release(tsun_value v);

/* ---- exceptions --------------------------------------------------------------------------- */

/** The pending exception (OWNED; undefined when none), no longer pending. */
tsun_value tsun_take_exception(tsun_context* ctx);
/** Throws `v` (CONSUMED): returns `TSUN_EXCEPTION`, for a native function to return. */
tsun_value tsun_throw(tsun_context* ctx, tsun_value v);
enum {
  TSUN_ERROR = 0, TSUN_TYPE_ERROR = 1, TSUN_RANGE_ERROR = 2, TSUN_REFERENCE_ERROR = 3, TSUN_SYNTAX_ERROR = 4,
  TSUN_EVAL_ERROR = 5, TSUN_URI_ERROR = 6
};
/** A new error object of `kind` with `message` (UTF-8, NUL-terminated). */
tsun_value tsun_error(tsun_context* ctx, int kind, const char* message);
/** `tsun_throw` of `tsun_error`. */
tsun_value tsun_throw_error(tsun_context* ctx, int kind, const char* message);

/* ---- what a value is (borrowed; no JS runs) ----------------------------------------------- */

enum {
  TSUN_T_UNDEFINED = 0, TSUN_T_NULL = 1, TSUN_T_BOOLEAN = 2, TSUN_T_NUMBER = 3, TSUN_T_STRING = 4,
  TSUN_T_SYMBOL = 5, TSUN_T_OBJECT = 6, TSUN_T_FUNCTION = 7, TSUN_T_BIGINT = 8
};
/** The kind of `v`; a function is `TSUN_T_FUNCTION`, any other object `TSUN_T_OBJECT`. A BigInt
 *  (`TSUN_T_BIGINT`) is read through `tsun_to_string` (its decimal text); the API does no
 *  arithmetic on one. */
int tsun_type(tsun_value v);
int tsun_is_array(tsun_value v);
int tsun_is_error(tsun_value v);
/** `a === b`. */
int tsun_strict_equals(tsun_value a, tsun_value b);
/** The address of an object (stable while it is owned), NULL for a primitive. */
const void* tsun_identity(tsun_value v);

/* ---- conversions -------------------------------------------------------------------------- */

/** ToBoolean. Runs no JS. */
int tsun_to_boolean(tsun_value v);
/** ToNumber into `out`: 0, or -1 when it threw (a symbol, an object's method). */
int tsun_to_number(tsun_context* ctx, tsun_value v, double* out);
/** The number a number value holds (no conversion: NaN for anything else). Runs no JS. */
double tsun_number_of(tsun_value v);
/** ToString: a string value, or `TSUN_EXCEPTION`. */
tsun_value tsun_to_string(tsun_context* ctx, tsun_value v);
/** ToString as UTF-8, NUL-terminated (a lone surrogate becomes U+FFFD): `*len` bytes without the
 *  NUL. NULL when the conversion threw. Free with `tsun_free_utf8(text, len)`. */
char* tsun_to_utf8(tsun_context* ctx, tsun_value v, size_t* len);
void tsun_free_utf8(char* text, size_t len);

/* ---- making values (every result OWNED) --------------------------------------------------- */

tsun_value tsun_number(double x);
tsun_value tsun_boolean(int b);
/** A string from `len` bytes of UTF-8 (a broken sequence becomes U+FFFD). */
tsun_value tsun_string(tsun_context* ctx, const char* utf8, size_t len);
tsun_value tsun_object(tsun_context* ctx);
tsun_value tsun_array(tsun_context* ctx);
/** The global object. */
tsun_value tsun_global(tsun_context* ctx);

/* ---- properties (the object borrowed; names are UTF-8, `len` bytes) ------------------------ */

/** `obj[name]`: OWNED, or `TSUN_EXCEPTION` (undefined and null have no properties). */
tsun_value tsun_get(tsun_context* ctx, tsun_value obj, const char* name, size_t len);
/** `obj[name] = v` (`v` borrowed): 0, or -1. */
int tsun_set(tsun_context* ctx, tsun_value obj, const char* name, size_t len, tsun_value v);
/** `name in obj`: 1, 0, or -1. */
int tsun_has(tsun_context* ctx, tsun_value obj, const char* name, size_t len);
/** A property name interned once: what `tsun_get_atom`, `tsun_set_atom` and `tsun_has_atom` take in
 *  place of the text, which they then do not look up. Atoms are the process's and never freed: a host
 *  interns its names once and keeps them, for every context and any later VM. */
typedef uint32_t tsun_atom;
/** The atom of `len` bytes of UTF-8. Runs no JS. */
tsun_atom tsun_intern(tsun_context* ctx, const char* name, size_t len);
/** `tsun_get`, `tsun_set` and `tsun_has` by an atom (a number that is none: a TypeError). */
tsun_value tsun_get_atom(tsun_context* ctx, tsun_value obj, tsun_atom atom);
int tsun_set_atom(tsun_context* ctx, tsun_value obj, tsun_atom atom, tsun_value v);
int tsun_has_atom(tsun_context* ctx, tsun_value obj, tsun_atom atom);
tsun_value tsun_get_index(tsun_context* ctx, tsun_value obj, uint32_t index);
int tsun_set_index(tsun_context* ctx, tsun_value obj, uint32_t index, tsun_value v);
/** `obj[key]` and `obj[key] = v` for a key that is a value (a string, a symbol, a number). */
tsun_value tsun_get_key(tsun_context* ctx, tsun_value obj, tsun_value key);
int tsun_set_key(tsun_context* ctx, tsun_value obj, tsun_value key, tsun_value v);
/** The object's own enumerable string keys, as a new array of strings (`Object.keys`). */
tsun_value tsun_keys(tsun_context* ctx, tsun_value obj);
/** Defines `obj[name]` as a read-only accessor whose getter is `getter` (a function, borrowed):
 *  enumerable, configurable. 0, or -1. */
int tsun_define_getter(tsun_context* ctx, tsun_value obj, const char* name, size_t len, tsun_value getter);

/* ---- calls -------------------------------------------------------------------------------- */

/** `f.call(this_, ...argv)`: OWNED, or `TSUN_EXCEPTION`. A JS function runs in the context it was
 *  made in (`tsun_function_context`), whichever `ctx` is given; one of a freed context is not run:
 *  `TSUN_EXCEPTION`, with an Error pending ("the function's context has been freed: the call was
 *  not run"), and `tsun_refusal(ctx)` is then `TSUN_REFUSED_FREED` (a late callback to drop
 *  quietly; `tsun_function_context` with `tsun_context_live` tells it beforehand). */
tsun_value tsun_call(tsun_context* ctx, tsun_value f, tsun_value this_, int argc, const tsun_value* argv);
/** `new ctor(...argv)`, in the constructor's context, as `tsun_call`. */
tsun_value tsun_construct(tsun_context* ctx, tsun_value ctor, int argc, const tsun_value* argv);

/* ---- native functions --------------------------------------------------------------------- */

/** A function of the host: `data` and `magic` are what it was made with. It returns an OWNED
 *  value, or `TSUN_EXCEPTION` after `tsun_throw`. */
typedef tsun_value (*tsun_native)(tsun_context* ctx, void* data, int32_t magic, tsun_value this_, int argc, const tsun_value* argv);
/** Called once, when the function (or the object) it was given with is freed: never runs JS. */
typedef void (*tsun_finalizer)(void* data);
/** A function value named `name` (NUL-terminated) with `length`; `finalizer` may be NULL. */
tsun_value tsun_function(tsun_context* ctx, const char* name, int length, tsun_native fn, void* data, int32_t magic, tsun_finalizer finalizer);

/* ---- typed functions and bridges (the repository's docs/host-imports.md) ------------------- */

/** `tsun_typedesc`: the type of a parameter or a result in a `tsun_signature`: what the program's declaration of
 *  the function names (`f64`, `u32`, `boolean`, `Float32Array`, ...). The C function converts its
 *  arguments itself as before; the signature is what a program's import is checked against when
 *  it is linked, and what a typed call of it takes. */
enum {
  TSUN_TY_F64 = 0, TSUN_TY_F32 = 1, TSUN_TY_I32 = 2, TSUN_TY_U32 = 3, TSUN_TY_I16 = 4, TSUN_TY_U16 = 5,
  TSUN_TY_I8 = 6, TSUN_TY_U8 = 7, TSUN_TY_I64 = 8, TSUN_TY_U64 = 9, TSUN_TY_BOOL = 10,
  TSUN_TY_STRING = 11,
  TSUN_TY_VIEW = 12,     /* a typed array: `elem` is its element kind (`TSUN_I8` ...) */
  TSUN_TY_CALLBACK = 13, /* a function */
  TSUN_TY_VALUE = 14,    /* any other value (an object, a host object) */
  TSUN_TY_REST = 15,     /* the arguments from here on: the last parameter only */
  TSUN_TY_VOID = 16      /* a result only: undefined */
};
typedef struct tsun_typedesc {
  uint8_t kind;      /* `TSUN_TY_...` */
  uint8_t elem;      /* a view's element kind, else 0 */
  uint8_t optional;  /* 1: a parameter that may be missing, undefined or null; a result that may be null */
} tsun_typedesc;
enum {
  TSUN_SIG_LEAF = 1,     /* it never enters the VM (no value made, nothing called) */
  TSUN_SIG_FALLIBLE = 2, /* it can throw */
  TSUN_SIG_NO_THIS = 8   /* it reads no `this`: it is called with `this` undefined through its fast
                            entry when its parameters are all numbers and booleans (no trampoline,
                            no window read); without the flag it has no fast entry */
};
typedef struct tsun_signature {
  const tsun_typedesc* params;  /* the arguments a call passes, in order (`nparams` of them) */
  int nparams;
  tsun_typedesc result;
  int required;             /* the arguments required; -1: up to the last parameter not optional */
  int flags;                /* `TSUN_SIG_...` */
  /* NULL, or the function as compiled code calls it with its numbers unboxed (a signature of
   * numbers and booleans only, none optional, the result a number, a boolean or void):
   * `r raw(void* data, uint32_t* status, a1, ..., an)`, each argument and the result in its C type
   * (double, float, int32_t, uint32_t, int16_t, uint16_t, int8_t, uint8_t, int64_t, uint64_t, a
   * bool as uint8_t 0 or 1, void). `data` is the function's cell: `*(void**)data` is the `data` it
   * was made with. Its result is that of the same call of `fn`; when it throws (`tsun_throw`, after
   * which it returns any value) it sets `*status` to 1, else it leaves `*status` alone. A function
   * that may enter the VM is called with the VM ready for it. */
  void* raw;
} tsun_signature;
/** `tsun_function` of a function that declares its signature (`sig`, copied): a program that
 *  imports it from a bridge with a declared signature is linked only when the two match, and calls
 *  it with typed arguments where it can. (A function made by `tsun_function` declares none and
 *  links to any declaration: it converts its arguments itself, and a typed call checks its result,
 *  a TypeError where it is no number and the program declares one.) `TSUN_EXCEPTION`, a TypeError
 *  pending, for a signature no program can declare (a kind past `TSUN_TY_VOID`, a view of an
 *  unknown element, a rest that is not the last, ...). */
tsun_value tsun_function_typed(tsun_context* ctx, const char* name, int length, tsun_native fn, void* data, int32_t magic, tsun_finalizer finalizer, const tsun_signature* sig);
/** Puts the native function `fn` (BORROWED; the bridge keeps its own reference) into the host's
 *  bridge `bridge` of `ctx` as `name` (both NUL-terminated UTF-8, 1 to 255 bytes), in place of
 *  what had that name: what a program's `import { name } from "host:bridge"` links to when it is
 *  loaded. The bridge is made at level 0 when `ctx` has none of that name. 0, or -1 (a value that
 *  is no native function, a bad name: nothing pending). */
int tsun_bridge_set(tsun_context* ctx, const char* bridge, const char* name, tsun_value fn);
/** Sets the level of the host's bridge `bridge` of `ctx` (made when it has none): a program that
 *  needs a higher one does not link. 0, or -1 for a bad name. */
int tsun_bridge_level(tsun_context* ctx, const char* bridge, uint32_t level);
/** What a bytecode file of this version imports from its host, read from its host section alone
 *  (no VM, nothing verified): `bridge` is called with each bridge the program needs and its least
 *  level, `function` with each function it imports (its bridge's name, its own, 1 when it is
 *  optional); both may be NULL; the names are NUL-terminated and borrowed for the call. 0, or -1
 *  when the bytes are no bytecode file of this version (nothing called). */
int tsun_bytecode_imports(const uint8_t* bytes, size_t len, void (*bridge)(void* user, const char* name, uint32_t level),
                          void (*function)(void* user, const char* bridge, const char* name, int optional), void* user);

/* ---- objects that carry a host pointer ---------------------------------------------------- */

/** A new class of host objects: an id for `tsun_host_object` / `tsun_opaque`. `finalizer` (may be
 *  NULL) gets an instance's pointer when the instance is freed. Classes are never freed. */
uint32_t tsun_class(tsun_context* ctx, const char* name, tsun_finalizer finalizer);
/** A new plain object that carries `opaque` as an instance of `cls`. */
tsun_value tsun_host_object(tsun_context* ctx, uint32_t cls, void* opaque);
/** The pointer of an instance of `cls`; NULL for anything else. Runs no JS. */
void* tsun_opaque(tsun_value v, uint32_t cls);

/* ---- bytes -------------------------------------------------------------------------------- */

enum {
  TSUN_I8 = 0, TSUN_U8 = 1, TSUN_U8C = 2, TSUN_I16 = 3, TSUN_U16 = 4, TSUN_I32 = 5, TSUN_U32 = 6,
  TSUN_F32 = 7, TSUN_F64 = 8, TSUN_I64 = 9 /* BigInt64Array */, TSUN_U64 = 10 /* BigUint64Array */
};
/** A new ArrayBuffer over its own copy of `bytes` bytes. */
tsun_value tsun_array_buffer(tsun_context* ctx, const void* data, size_t bytes);
/** A new typed array of `elem` over its own copy of `bytes` bytes (a multiple of the element). */
tsun_value tsun_typed_array(tsun_context* ctx, int elem, const void* data, size_t bytes);
/** The bytes of a typed array (`*elem` its element kind, `*count` its elements) or NULL when `v`
 *  is not one. Borrowed: valid while `v` is alive and its buffer is not replaced. Runs no JS. */
void* tsun_typed_array_data(tsun_value v, int* elem, size_t* count);
/** The bytes of an ArrayBuffer, or NULL. */
void* tsun_array_buffer_data(tsun_value v, size_t* bytes);
/** A new ArrayBuffer over `bytes` bytes of the host's at `data`, not copied: JS reads and writes
 *  them there. `release(opaque)` is called exactly once: when the buffer is freed, or at once
 *  when it cannot be made (`TSUN_EXCEPTION`: past the longest buffer). Until then the memory stays
 *  valid, and the host touches it only while no JS runs. */
tsun_value tsun_array_buffer_external(tsun_context* ctx, void* data, size_t bytes, tsun_finalizer release, void* opaque);
/** A new typed array of `elem` over all of such a buffer (`bytes` a multiple of the element,
 *  else `TSUN_EXCEPTION`); `release(opaque)` is called exactly once, as above. */
tsun_value tsun_typed_array_external(tsun_context* ctx, int elem, void* data, size_t bytes, tsun_finalizer release, void* opaque);

/* ---- a VM shared with the Rust API ---------------------------------------------------------- *
 * For a host in transition to the Rust API (tsundere_vm's `interop` feature): its handlers not yet
 * ported run on the VM of a Rust `Engine`, beside the Rust ones. No function of this header changes
 * for it; what differs is where the VM and its contexts come from, and what each API does of the
 * other's:
 *  - The Rust side makes the VM (`tsundere_vm::Engine`) and gives C the handles of its contexts
 *    (`interop::c_context`); `tsun_new` returns NULL while the engine lives, and `tsun_free` given
 *    one of its contexts does nothing (the engine frees the VM when the Rust host drops it).
 *  - A context made by either API is the other's too: `tsun_context_new` makes one the Rust side
 *    runs through a view (`interop::context`); each is freed by the API that made it, and freeing
 *    one through both is harmless.
 *  - Values are the same words: a Rust value gives its word with its count or borrowed, and takes a
 *    word over or dups it (`interop::into_word`, `as_word`, `from_word`, `from_word_borrowed`).
 *    Functions and host objects made by either API are values the other calls and passes on.
 *  - A throw crosses as a throw: a Rust native function's error is the pending exception when a
 *    call here returns `TSUN_EXCEPTION`, and a native function of this API that throws is the Rust
 *    caller's `Err`.
 *  - Rejections: the Rust engine's listener and the one `tsun_set_rejection_hook` sets are both
 *    called, the Rust one first; setting or removing one leaves the other.
 *  - What the Rust API leaves for later (a context it dropped while JS ran, the panic of one of its
 *    native functions) is done when a call through the Rust API returns, not by a call here.
 *  - `tsun_adopt_thread` and the Rust `Engine::adopt_thread` are the same hand-over.
 *  - Before the Rust host drops the engine, C releases every value it owns and stops using its
 *    handles. */

#ifdef __cplusplus
}
#endif
#endif
