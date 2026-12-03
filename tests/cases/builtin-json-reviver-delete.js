// A reviver drops a member by returning undefined for it: the member is deleted (no setter, no
// `__proto__` meaning: the members are defined, not assigned).
const o = JSON.parse('{"keep": 1, "secret": 2}', (k, v) => (k === "secret" ? undefined : v));
print(JSON.stringify(o), Object.keys(o).length, Object.hasOwn(o, "secret"));
const p = JSON.parse('{"__proto__": 1, "a": {"b": 2, "c": 3}}', (k, v) => (k === "b" ? undefined : v));
print(Object.keys(p).join(), p.__proto__, JSON.stringify(p.a));
