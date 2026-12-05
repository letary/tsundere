// @env: TSUN_HOST=1
// @engine: node detaches and resizes buffers (`transfer`, `resize`, `maxByteLength`); this engine never does (crates/vm/src/limits.rs), so the expected output is this engine's, written by hand
// Typed host functions of views (tsun-dev's `host`, TSUN_HOST=1) and buffers that could change
// under them. JS has no way here to detach or resize a buffer: no `transfer`, no `resize`, and a
// buffer made with `maxByteLength` is one of fixed length, whose view is a fixed one. While a host
// function is lent a view no JS runs (an entry that could run JS panics: crates/vm/tests/typed.rs),
// so a callback that would change the buffer runs only when the function is lent none (an optional
// view given null) or once its views are given back (a result made with `make`), and the view is
// what it was at the next call. Each call is made twice from its site: the generic call, then the
// fast entry. The day the engine detaches or resizes buffers, this case fails: the fast entry and
// the ordinary call must then refuse a detached view and read a length-tracking one's length at
// each call.
const show = (f) => {
  try {
    return String(f());
  } catch (e) {
    return `${e.name}: ${e.message}`;
  }
};
const twice = (f) => {
  for (let k = 0; k < 2; k++) print(show(f));
};
const proto = ArrayBuffer.prototype;
print(typeof proto.transfer, typeof proto.transferToFixedLength, typeof proto.resize, "detached" in proto, "resizable" in proto, typeof structuredClone);
const rab = new ArrayBuffer(16, { maxByteLength: 64 });
const lt = new Float32Array(rab);
print(rab.byteLength, lt.length, rab.resizable, rab.maxByteLength);
twice(() => rab.resize(32));
twice(() => rab.transfer());
twice(() => `${host.getMatrix(1, lt)} ${lt.length} ${Array.from(lt).join()}`);
// A callback that tries to change the buffer: from a function lent no view, and from one whose
// view is given back.
globalThis.handler = (x) => {
  try {
    rab.resize(64);
    return 1;
  } catch (e) {
    return -x;
  }
};
twice(() => `${host.viewCall(2, null)} ${host.viewThen(lt)} ${lt.length} ${Array.from(lt).join()}`);
twice(() => `${host.rev_f32(lt)} ${host.optLen(lt)} ${Array.from(lt).join()}`);
// Two views of the buffer, one written: refused as for any buffer.
twice(() => host.copy(lt, new Float32Array(rab, 8)));
