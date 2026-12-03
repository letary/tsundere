// Proxy.revocable: the proxy and its revocation function; a revoked proxy's operations are
// TypeErrors, a second revocation does nothing.
const { proxy, revoke } = Proxy.revocable({ a: 1 }, { get(t, k) { return "trap " + String(k); } });
console.log(proxy.a, typeof revoke, revoke.length, JSON.stringify(revoke.name), Object.keys(Proxy.revocable({}, {})).join());
console.log(revoke(), revoke());
for (const op of [() => proxy.a, () => { proxy.b = 1; }, () => "a" in proxy, () => delete proxy.a]) {
  try { op(); console.log("no error"); } catch (e) { console.log(e.name, e.message); }
}
const f = Proxy.revocable(function () { return 1; }, {});
console.log(f.proxy());
f.revoke();
try { f.proxy(); } catch (e) { console.log(e.name, e.message); }
try { new revoke(); } catch (e) { console.log(e.name); }
try { Proxy.revocable(1, {}); } catch (e) { console.log(e.name); }
console.log(Proxy.revocable.length, Proxy.revocable.name, Object.getPrototypeOf(Proxy.revocable({}, {})) === Object.prototype);
