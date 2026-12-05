// console.log of every kind of value, as node's inspector prints it (crates/builtins/src/inspect.rs):
// quoting and escapes, the 80-column layout and grouped arrays, depth, cycles, classes, Maps, Sets,
// typed arrays, buffers, functions, boxed primitives, promises, accessors, holes, errors whose stack
// has no frames, proxies, and the %s / %o / %O substitutions.
console.log({a:'x'.repeat(50), b:'y'.repeat(50)})
console.log({a:'x'.repeat(30), b:'y'.repeat(30)})
console.log(["it's", 'say "hi"', `both ' and "`, 'all \' " `', 'a\nb', 'tab\t', '\\', '\x01', ' ', '\x7f', '\ud800', 'é'])
console.log([1,2,3,4,5,6,7], [1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27])
console.log(new Array(120).fill(1))
console.log({ 'a-b': 1, $x: 2, _y: 3, 1: 4, [Symbol('s')]: 5, [Symbol()]: 6, __proto__x: 7 })
console.log('%o', [1,2,3], '%O')
console.log('%s', {a:1}, '%s', [1,[2,[3]]])
console.log({ a: { b: { c: { d: 1 } } } }, { a: { b: { c: {} } } }, [[[[1]]]], [[[[]]]])
console.log(new Map([['a', 1], [{ x: 1 }, [2]]]), new Map(), new Set([1, 'two', [3]]), new Set())
class Foo { constructor() { this.x = 1; this.s = 'str' } }
class Bar extends Foo {}
class Empty {}
console.log(new Foo(), new Bar(), new Empty(), [new Empty()], { e: new Foo() })
const o = { name: 'o' }; o.self = o; o.list = [o, { o }]
console.log(o)
const a = [1]; a.push(a); console.log(a)
function f() {} const g = function () {}; const h = () => {}
async function af() {} function* gf() {} async function* agf() {}
console.log(f, g, h, af, gf, agf, Foo, Bar, class {}, f.bind(null), Math.max, [f, Foo])
f.prop = 1; console.log(f)
console.log(Object.create(null), Object.assign(Object.create(null), { a: 1 }))
console.log(new Uint8Array([1, 2, 3]), new Float64Array(2), new BigInt64Array([1n, -2n]), new Uint8Array(0))
console.log(new ArrayBuffer(4), new DataView(new ArrayBuffer(2)))
console.log(new Date(0), new Date(NaN), /ab+c/gi, [new Date(86400000)], { r: /x/ })
console.log(new Number(3), new String('ab'), new Boolean(false), Object(Symbol('q')), Object(10n))
console.log(Promise.resolve(42), new Promise(() => {}), Promise.reject(new Error('no')).catch(() => {}) && 0)
console.log(new WeakMap(), new WeakSet(), Symbol('s'), Symbol.iterator, 10n, -0, [-0], [undefined, null, true, NaN])
console.log({ get a() { return 1 }, set b(v) {}, get c() { return 1 }, set c(v) {} })
console.log([1, , 3], [, , ,], new Array(5), [1, 2, , , 5, , ], Object.assign([1, 2], { k: 'v' }))
console.log({ s: 'line1\nline2\nline3 is a long line that goes past the break length of the inspector, surely' })
console.log([{ a: 1, b: 2 }, { a: 3, b: 4 }], { arr: [1, 2, 3], nested: { deep: [{ x: 1 }] } })
console.log('%s|%s|%s|%s', [1, [2, [3]]], { a: { b: { c: 1 } } }, new Foo(), { toString() { return 'TS' } })
console.log('%O|%o', { a: { b: { c: { d: { e: 1 } } } } }, { a: { b: { c: { d: { e: 1 } } } } })
console.log('%d %i %f %j %%', 1.5, 2.7, '3.5', { j: 1 }, 'extra', { x: 1 })
console.log([['a', 1], ['b', 2]], { 'key with space': [1, 2], [Symbol.toStringTag]: 'T' })
class Tagged { get [Symbol.toStringTag]() { return 'TG' } }
console.log(new Tagged(), Object.create(Foo.prototype))
console.log(Array.from({ length: 26 }, (_, i) => String.fromCharCode(97 + i).repeat(i % 5 + 1)))
console.log([1.5, -2.25, 100, 3], [1n, 22n, 333n, 4n, 5n, 6n, 7n])
console.log({ a: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10] })
console.log([new Error('in array')].length, typeof console.log)
console.log({ undef: undefined, nul: null, fn() {}, arrow: () => 1, sym: Symbol('v') })
const e = new Error('boom'); e.stack = 'Error: boom'
console.log(e, [e], { e })
const t = new TypeError('bad'); t.stack = 'TypeError: bad\n    at f (a.js:1:2)\n    at g (a.js:3:4)'
console.log(t, { t })
const c = new Error('outer', { cause: 'why' }); c.stack = 'Error: outer'
console.log(c)
const x = new RangeError('r'); x.stack = 'RangeError: r'; x.code = 42
console.log(x)
class MyErr extends Error {} const m = new MyErr('mine'); m.stack = 'Error: mine'
console.log(m)
const n = new Error('named'); n.name = 'Custom'; n.stack = 'Custom: named'
console.log(n)
const p = new Proxy({ a: 1 }, { get() { return 'trap' } })
console.log(p, [p])
const r = Proxy.revocable({}, {}); r.revoke(); console.log(r.proxy)
console.log([function () {}, class {}, Symbol(), 'x'.repeat(100)])
console.log(Object.assign(() => {}, { a: 1 }), Object.assign(class Q {}, { b: 2 }))
console.log({ __proto__: { inherited: 1 }, own: 2 })
console.log({ 'a\nb': 1, "it's": 2, 'ünï': 3, 'café': 4 })
console.log(new (class extends Array {})(3).fill(0), Object.setPrototypeOf([1, 2], null))
const matrix = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]
console.log(matrix, [matrix], [[matrix]])
console.log(Array.from({ length: 10 }, (_, i) => ({ id: i, name: 'item' + i })))
console.log(Array.from({ length: 8 }, (_, i) => [i, i * i]))
const big = {}; for (let i = 0; i < 30; i++) big['key' + i] = i
console.log(big)
console.log({ a: 1, b: { c: [1, 2, { d: new Map([['k', { deep: [1] }]]) }] } })
class Point { constructor(x, y) { this.x = x; this.y = y } get len() { return 1 } }
console.log([new Point(1, 2), new Point(3, 4)], { p: { q: { r: new Point(0, 0) } } })
console.log(new Uint8Array(130), new Set(Array.from({ length: 105 }, (_, i) => i)).size)
console.log(new ArrayBuffer(105))
console.log('x'.repeat(10010).length, ['y'.repeat(10003)].length)
console.log('%o', { f() {}, a: [1, { b: 2 }] })
console.log('%o', [[1, [2, [3, [4, [5]]]]]])
console.log([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102].map(x => x * 1000))
console.log([0.1, 0.25, -1, 1e21, 1e-7, NaN, Infinity, -Infinity])
console.log(['a', 1, 'b', 2, 'c', 3, 'd', 4])
console.log({ s: 'a\nb', t: 'short\n', u: 'x'.repeat(70) + '\n' + 'y'.repeat(10) })
console.log([[]], [{}], {}, [], [[], []], { a: [], b: {} })
const frozen = Object.freeze([1, 2]); console.log(frozen, Object.freeze({ z: 1 }))
console.log(Object.defineProperty({}, 'hidden', { value: 1, enumerable: false }), Object.defineProperty([1], 'h', { value: 2 }))
console.log('%s %s %s %s %s', 1.5, -0, 5n, Symbol('w'), null, undefined)
console.log('%s', new Date(0), '%s', 'lit')
console.log('%s|%s', new Map([[1, 2]]), new Error('m').message)
console.log('%d|%i|%f|%c|%O', '42', 3.9, '1.5e3', 'css', [1, { a: [2, [3]] }])
console.log('100%', 'done', '%x', '%')
console.log(new Map([[new Map([[1, { a: { b: 1 } }]]), new Set([[1]])]]))
console.log(Object.assign(Object.create({ inherited: 1 }), { own: 1 }), Object.create(Object.create(null)))
console.log([undefined, , null].length, [, 'a'], ['a', ,])
console.log({ 'ünicode': 'ü', emoji: '😀', '😀': 1 })
console.log(new Promise((r) => r({ v: [1, 2] })), Promise.reject(3).catch(() => {}) ? 1 : 0)
const rej = Promise.reject(new RangeError('x')); rej.catch(() => {}); console.log([rej].length)
console.log([Symbol.iterator, Symbol.for('reg'), Symbol('a\nb')], { [Symbol('k\'q')]: 1 })
console.log(new Boolean(true), new Number(-0), new String(''), [new Number(1)])
console.log([function named() {}, async () => {}, function* () {}, Math, JSON, globalThis === undefined])
console.log(Math.max, Array.prototype.push, Object, Map, Symbol)
console.log('%s', { [Symbol.toPrimitive]() { return 'TP' } })
class A { [Symbol.toPrimitive]() { return 'ATP' } }
console.log('%s', new A())
class B { toString() { return 'BTS' } }
console.log('%s', new B())
class D extends Date {}
console.log('%s', new D(0))
console.log('%s', Object.assign(new Date(0), { toString() { return 'own' } }))
console.log('%s', new Error('e1').message, '%s')
console.log('%s', [1, 2], '%s')
console.log('%s', Object.create(null))
class E extends Error {}
console.log('%s', Object.assign(new E('x'), { stack: 'E: x' }))
console.log('%s', Object.assign(new Error('x'), { stack: 'Error: x' }))
