// The generator of `crates/regexp/src/tables.rs`: the Unicode data the matcher needs, from the
// files of the Unicode Character Database.
//
//   bun crates/regexp/gen/tables.ts <dir>
//
// `<dir>` holds these files of Unicode 17.0.0 (the version test262 expects), flat:
//
//   https://www.unicode.org/Public/17.0.0/ucd/{UnicodeData,CaseFolding,SpecialCasing,
//     DerivedCoreProperties,PropList,Scripts,ScriptExtensions,PropertyValueAliases,
//     DerivedNormalizationProps}.txt
//   https://www.unicode.org/Public/17.0.0/ucd/extracted/{DerivedBinaryProperties,
//     DerivedGeneralCategory}.txt
//   https://www.unicode.org/Public/17.0.0/ucd/emoji/emoji-data.txt
//   https://www.unicode.org/Public/17.0.0/emoji/{emoji-sequences,emoji-zwj-sequences}.txt
//
// What it writes (the decoders are in `src/unicode.rs`):
//
// - a set of code points as a byte string: its ranges in order, each as two LEB128 numbers, the
//   gap from the end of the one before (from 0 for the first) and its length less one;
// - the General_Category values (the leaves and the groups `L`, `LC`, ... as sets of their own),
//   the scripts (Script and Script_Extensions of each), the binary properties of ECMA-262's
//   table, each with every name and alias the spec lets a pattern spell;
// - the properties of strings (`v` flag): the single code points as a set, the sequences as a
//   byte string, each sequence as its length shared with the one before, the length of the rest
//   and the rest's code points (LEB128 each);
// - case: the simple case folding (`scf`, CaseFolding.txt's C and S mappings) and the classes of
//   characters that Canonicalize makes equal, with and without the `u` / `v` flags (ECMA-262
//   22.2.2.7.3), each class a cycle: every character maps to the next of its class. A table of
//   these is runs `(first, last, delta, kind)`: kind 0, every code point of the run maps to itself
//   plus delta; kind 1, every other one does (from `first`), the ones between are not in the
//   table; kind 2, pairs: `first`, `first + 2`, ... map to the next code point and the ones after
//   them back.

import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const dir = process.argv[2];
if (!dir) throw new Error("usage: bun crates/regexp/gen/tables.ts <dir with the UCD 17.0.0 files>");
const out = resolve(import.meta.dir, "../src/tables.rs");
const VERSION = "17.0.0";
const MAX = 0x10ffff;

const read = (name: string) => readFileSync(join(dir, name), "utf8");

/** The data lines of a UCD file: the fields before the comment, trimmed. */
function lines(name: string): string[][] {
  const text = read(name);
  if (!text.includes(VERSION) && !name.startsWith("emoji") && name !== "UnicodeData.txt") {
    throw new Error(`${name} is not of Unicode ${VERSION}`);
  }
  const rows: string[][] = [];
  for (const raw of text.split("\n")) {
    const line = raw.replace(/#.*/, "").trim();
    if (line) rows.push(line.split(";").map((f) => f.trim()));
  }
  return rows;
}

const hex = (s: string) => parseInt(s, 16);
/** `0041` or `0041..005A` as a [first, last] pair. */
function span(field: string): [number, number] {
  const [a, b] = field.split("..");
  return [hex(a), b === undefined ? hex(a) : hex(b)];
}

/** A set of code points; `ranges()` gives it as sorted, disjoint, non-adjacent ranges. */
class CpSet {
  private list: [number, number][] = [];
  private sorted = true;
  add(a: number, b = a) {
    this.list.push([a, b]);
    this.sorted = false;
    return this;
  }
  addSet(o: CpSet) {
    for (const [a, b] of o.ranges()) this.add(a, b);
    return this;
  }
  ranges(): [number, number][] {
    if (!this.sorted) {
      const l = this.list.sort((x, y) => x[0] - y[0]);
      const merged: [number, number][] = [];
      for (const [a, b] of l) {
        const last = merged[merged.length - 1];
        if (last && a <= last[1] + 1) last[1] = Math.max(last[1], b);
        else merged.push([a, b]);
      }
      this.list = merged;
      this.sorted = true;
    }
    return this.list;
  }
  has(c: number) {
    const r = this.ranges();
    let lo = 0;
    let hi = r.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (r[mid][1] < c) lo = mid + 1;
      else hi = mid;
    }
    return lo < r.length && r[lo][0] <= c;
  }
  /** Every code point not in this set. */
  complement(): CpSet {
    const s = new CpSet();
    let next = 0;
    for (const [a, b] of this.ranges()) {
      if (a > next) s.add(next, a - 1);
      next = b + 1;
    }
    if (next <= MAX) s.add(next, MAX);
    return s;
  }
  /** The code points of this set not in `o`. */
  minus(o: CpSet): CpSet {
    const out = new CpSet();
    const other = o.ranges();
    let k = 0;
    for (const [a0, b] of this.ranges()) {
      let a = a0;
      while (k < other.length && other[k][1] < a) k++;
      let j = k;
      while (a <= b && j < other.length && other[j][0] <= b) {
        if (other[j][0] > a) out.add(a, other[j][0] - 1);
        a = Math.max(a, other[j][1] + 1);
        j++;
      }
      if (a <= b) out.add(a, b);
    }
    return out;
  }
}

function leb(n: number, into: number[]) {
  do {
    let b = n & 0x7f;
    n = Math.floor(n / 128);
    if (n > 0) b |= 0x80;
    into.push(b);
  } while (n > 0);
}

/** A set as the byte string the decoder reads. */
function encodeSet(s: CpSet): number[] {
  const bytes: number[] = [];
  let next = 0;
  for (const [a, b] of s.ranges()) {
    leb(a - next, bytes);
    leb(b - a, bytes);
    next = b + 1;
  }
  return bytes;
}

/** Bytes as a Rust byte string literal. */
function lit(bytes: number[]): string {
  let s = 'b"';
  for (const b of bytes) {
    if (b >= 0x20 && b < 0x7f && b !== 0x22 && b !== 0x5c) s += String.fromCharCode(b);
    else s += "\\x" + b.toString(16).padStart(2, "0");
  }
  return s + '"';
}

/** Every set a file gives, by property name (lines `range ; Name`, or `range ; Name ; Value`
 *  when `withValue`, keyed `Name=Value`). */
function sets(file: string, withValue = false): Map<string, CpSet> {
  const m = new Map<string, CpSet>();
  for (const f of lines(file)) {
    if (f.length < 2) continue;
    if (!withValue && f.length !== 2) continue;
    const key = withValue ? f.slice(1).join("=") : f[1];
    let s = m.get(key);
    if (!s) m.set(key, (s = new CpSet()));
    const [a, b] = span(f[0]);
    s.add(a, b);
  }
  return m;
}

// ---------------------------------------------------------------------------------------------
// General_Category

const gcLeaves = sets("DerivedGeneralCategory.txt");
const GROUPS: Record<string, string[]> = {
  C: ["Cc", "Cf", "Cn", "Co", "Cs"],
  L: ["Ll", "Lm", "Lo", "Lt", "Lu"],
  LC: ["Ll", "Lt", "Lu"],
  M: ["Mc", "Me", "Mn"],
  N: ["Nd", "Nl", "No"],
  P: ["Pc", "Pd", "Pe", "Pf", "Pi", "Po", "Ps"],
  S: ["Sc", "Sk", "Sm", "So"],
  Z: ["Zl", "Zp", "Zs"],
};
const gc = new Map<string, CpSet>(gcLeaves);
for (const [g, leaves] of Object.entries(GROUPS)) {
  const s = new CpSet();
  for (const l of leaves) {
    const leaf = gcLeaves.get(l);
    if (!leaf) throw new Error(`no gc ${l}`);
    s.addSet(leaf);
  }
  gc.set(g, s);
}
const gcAliases: [string, string][] = [];
const scAliases: [string, string][] = [];
const scLongToShort = new Map<string, string>();
for (const f of lines("PropertyValueAliases.txt")) {
  if (f[0] === "gc") {
    if (!gc.has(f[1])) throw new Error(`gc ${f[1]} has no set`);
    for (const name of f.slice(1)) gcAliases.push([name, f[1]]);
  } else if (f[0] === "sc") {
    for (const name of f.slice(1)) scAliases.push([name, f[1]]);
    scLongToShort.set(f[2], f[1]);
  }
}

// ---------------------------------------------------------------------------------------------
// Script and Script_Extensions

const sc = new Map<string, CpSet>();
for (const [long, s] of sets("Scripts.txt")) {
  const short = scLongToShort.get(long);
  if (!short) throw new Error(`no alias for script ${long}`);
  sc.set(short, s);
}
// Every character not in Scripts.txt is Unknown (Zzzz).
{
  const known = new CpSet();
  for (const s of sc.values()) known.addSet(s);
  sc.set("Zzzz", known.complement());
}
// scx(c) is the list ScriptExtensions.txt gives c, else { sc(c) }.
const listed = new CpSet();
const scxLists: [number, number, string[]][] = [];
for (const f of lines("ScriptExtensions.txt")) {
  const [a, b] = span(f[0]);
  listed.add(a, b);
  scxLists.push([a, b, f[1].split(/\s+/)]);
}
const scripts = [...new Set(scAliases.map(([, short]) => short))].sort();
const scx = new Map<string, CpSet>();
for (const short of scripts) scx.set(short, (sc.get(short) ?? new CpSet()).minus(listed));
for (const [a, b, list] of scxLists) {
  for (const short of list) {
    const s = scx.get(short);
    if (!s) throw new Error(`scx names unknown script ${short}`);
    s.add(a, b);
  }
}

// ---------------------------------------------------------------------------------------------
// Binary properties (ECMA-262, table "Binary Unicode property aliases")

const BINARY: [string, string[]][] = [
  ["ASCII", []], ["ASCII_Hex_Digit", ["AHex"]], ["Alphabetic", ["Alpha"]], ["Any", []], ["Assigned", []],
  ["Bidi_Control", ["Bidi_C"]], ["Bidi_Mirrored", ["Bidi_M"]], ["Case_Ignorable", ["CI"]], ["Cased", []],
  ["Changes_When_Casefolded", ["CWCF"]], ["Changes_When_Casemapped", ["CWCM"]], ["Changes_When_Lowercased", ["CWL"]],
  ["Changes_When_NFKC_Casefolded", ["CWKCF"]], ["Changes_When_Titlecased", ["CWT"]], ["Changes_When_Uppercased", ["CWU"]],
  ["Dash", []], ["Default_Ignorable_Code_Point", ["DI"]], ["Deprecated", ["Dep"]], ["Diacritic", ["Dia"]], ["Emoji", []],
  ["Emoji_Component", ["EComp"]], ["Emoji_Modifier", ["EMod"]], ["Emoji_Modifier_Base", ["EBase"]], ["Emoji_Presentation", ["EPres"]],
  ["Extended_Pictographic", ["ExtPict"]], ["Extender", ["Ext"]], ["Grapheme_Base", ["Gr_Base"]], ["Grapheme_Extend", ["Gr_Ext"]],
  ["Hex_Digit", ["Hex"]], ["IDS_Binary_Operator", ["IDSB"]], ["IDS_Trinary_Operator", ["IDST"]], ["ID_Continue", ["IDC"]],
  ["ID_Start", ["IDS"]], ["Ideographic", ["Ideo"]], ["Join_Control", ["Join_C"]], ["Logical_Order_Exception", ["LOE"]],
  ["Lowercase", ["Lower"]], ["Math", []], ["Noncharacter_Code_Point", ["NChar"]], ["Pattern_Syntax", ["Pat_Syn"]],
  ["Pattern_White_Space", ["Pat_WS"]], ["Quotation_Mark", ["QMark"]], ["Radical", []], ["Regional_Indicator", ["RI"]],
  ["Sentence_Terminal", ["STerm"]], ["Soft_Dotted", ["SD"]], ["Terminal_Punctuation", ["Term"]], ["Unified_Ideograph", ["UIdeo"]],
  ["Uppercase", ["Upper"]], ["Variation_Selector", ["VS"]], ["White_Space", ["space"]], ["XID_Continue", ["XIDC"]],
  ["XID_Start", ["XIDS"]],
];
const binarySources = new Map<string, CpSet>();
for (const file of ["PropList.txt", "DerivedCoreProperties.txt", "DerivedBinaryProperties.txt", "emoji-data.txt"]) {
  for (const [k, s] of sets(file)) if (!binarySources.has(k)) binarySources.set(k, s);
}
{
  const cwkcf = sets("DerivedNormalizationProps.txt").get("Changes_When_NFKC_Casefolded");
  if (!cwkcf) throw new Error("no Changes_When_NFKC_Casefolded");
  binarySources.set("Changes_When_NFKC_Casefolded", cwkcf);
  binarySources.set("ASCII", new CpSet().add(0, 0x7f));
  binarySources.set("Any", new CpSet().add(0, MAX));
  binarySources.set("Assigned", gc.get("Cn")!.complement());
}
const binary = new Map<string, CpSet>();
const binaryAliases: [string, string][] = [];
for (const [name, aliases] of BINARY) {
  const s = binarySources.get(name);
  if (!s) throw new Error(`no data for binary property ${name}`);
  binary.set(name, s);
  for (const a of [name, ...aliases]) binaryAliases.push([a, name]);
}

// ---------------------------------------------------------------------------------------------
// Properties of strings

const STRING_PROPERTIES = [
  "Basic_Emoji", "Emoji_Keycap_Sequence", "RGI_Emoji_Modifier_Sequence", "RGI_Emoji_Flag_Sequence",
  "RGI_Emoji_Tag_Sequence", "RGI_Emoji_ZWJ_Sequence",
];
const stringSingles = new Map<string, CpSet>();
const stringSeqs = new Map<string, number[][]>();
for (const p of STRING_PROPERTIES) {
  stringSingles.set(p, new CpSet());
  stringSeqs.set(p, []);
}
for (const file of ["emoji-sequences.txt", "emoji-zwj-sequences.txt"]) {
  for (const f of lines(file)) {
    const p = f[1];
    const singles = stringSingles.get(p);
    if (!singles) throw new Error(`${file}: unknown type ${p}`);
    if (f[0].includes("..")) {
      const [a, b] = span(f[0]);
      singles.add(a, b);
      continue;
    }
    const cps = f[0].split(/\s+/).map(hex);
    if (cps.length === 1) singles.add(cps[0]);
    else stringSeqs.get(p)!.push(cps);
  }
}
function encodeSeqs(seqs: number[][]): number[] {
  const sorted = [...seqs].sort((x, y) => {
    for (let i = 0; i < Math.min(x.length, y.length); i++) if (x[i] !== y[i]) return x[i] - y[i];
    return x.length - y.length;
  });
  const bytes: number[] = [];
  let prev: number[] = [];
  for (const s of sorted) {
    let shared = 0;
    while (shared < prev.length && shared < s.length && prev[shared] === s[shared]) shared++;
    leb(shared, bytes);
    leb(s.length - shared, bytes);
    for (const c of s.slice(shared)) leb(c, bytes);
    prev = s;
  }
  return bytes;
}

// ---------------------------------------------------------------------------------------------
// Case

const scf = new Map<number, number>();
for (const f of lines("CaseFolding.txt")) {
  if (f[1] === "C" || f[1] === "S") scf.set(hex(f[0]), hex(f[2]));
}
const simpleUpper = new Map<number, number>();
{
  const rows = lines("UnicodeData.txt");
  for (const f of rows) if (f[12]) simpleUpper.set(hex(f[0]), hex(f[12]));
}
// The unconditional full uppercase mappings (SpecialCasing.txt entries without a condition).
const fullUpper = new Map<number, number[]>();
for (const f of lines("SpecialCasing.txt")) {
  const condition = f[4] ?? "";
  if (condition !== "") continue;
  fullUpper.set(hex(f[0]), f[3].split(/\s+/).filter(Boolean).map(hex));
}
/** Canonicalize without u / v (22.2.2.7.3): toUppercase, kept only when it is one code unit,
 *  and never from a non-ASCII character to an ASCII one. */
function canonUcs2(ch: number): number {
  const u = fullUpper.get(ch) ?? [simpleUpper.get(ch) ?? ch];
  if (u.length !== 1 || u[0] > 0xffff) return ch;
  const cu = u[0];
  if (ch >= 128 && cu < 128) return ch;
  return cu;
}

/** The classes of equal canonical values (only those with more than one member), as a map
 *  from each member to the next (ascending, the last back to the first). */
function orbits(changed: Iterable<number>, canon: (c: number) => number): Map<number, number> {
  const byCanon = new Map<number, number[]>();
  for (const c of changed) {
    const k = canon(c);
    if (k === c) continue;
    let list = byCanon.get(k);
    if (!list) byCanon.set(k, (list = []));
    list.push(c);
  }
  const next = new Map<number, number>();
  for (const [k, list] of byCanon) {
    if (canon(k) === k) list.push(k);
    list.sort((a, b) => a - b);
    if (list.length < 2) continue;
    for (let i = 0; i < list.length; i++) next.set(list[i], list[(i + 1) % list.length]);
  }
  return next;
}

type Run = [number, number, number, number];
/** A map from code points as runs (see the header). */
function runs(map: Map<number, number>): Run[] {
  const keys = [...map.keys()].sort((a, b) => a - b);
  const delta = (c: number) => map.get(c)! - c;
  const out: Run[] = [];
  let i = 0;
  while (i < keys.length) {
    const c = keys[i];
    // Pairs: c -> c + 1 -> c.
    let j = i;
    while (j + 1 < keys.length && keys[j] === c + (j - i) && keys[j + 1] === keys[j] + 1 && delta(keys[j]) === 1 && delta(keys[j + 1]) === -1) j += 2;
    if (j - i >= 4) {
      out.push([c, keys[j - 1], 1, 2]);
      i = j;
      continue;
    }
    // Every code point with the same delta.
    j = i + 1;
    while (j < keys.length && keys[j] === keys[j - 1] + 1 && delta(keys[j]) === delta(c)) j++;
    if (j - i >= 2) {
      out.push([c, keys[j - 1], delta(c), 0]);
      i = j;
      continue;
    }
    // Every other code point with the same delta, with nothing between them.
    j = i + 1;
    while (j < keys.length && keys[j] === keys[j - 1] + 2 && delta(keys[j]) === delta(c)) j++;
    out.push([c, keys[j - 1], delta(c), j - i >= 2 ? 1 : 0]);
    i = j;
  }
  // Check: the runs give back the map, and nothing else.
  const back = new Map<number, number>();
  for (const [a, b, d, kind] of out) {
    for (let x = a; x <= b; x++) {
      if (kind === 1 && (x - a) % 2 === 1) continue;
      const y = kind === 2 ? ((x - a) % 2 === 0 ? x + 1 : x - 1) : x + d;
      back.set(x, y);
    }
  }
  if (back.size !== map.size || [...map].some(([k, v]) => back.get(k) !== v)) throw new Error("runs do not give back the map");
  for (let k = 1; k < out.length; k++) if (out[k][0] <= out[k - 1][1]) throw new Error("runs overlap");
  return out;
}

const orbitU = orbits(scf.keys(), (c) => scf.get(c) ?? c);
const orbitUcs2 = orbits(Array.from({ length: 0x10000 }, (_, c) => c), canonUcs2);

// ---------------------------------------------------------------------------------------------
// Output

const rust: string[] = [];
const emit = (s: string) => rust.push(s);
emit(`// Generated by \`bun crates/regexp/gen/tables.ts <dir>\` from the Unicode Character Database
// ${VERSION} (the file list is in the generator's header). Do not edit: change the generator and run
// it again. The formats are the generator's header's; the decoders are in \`unicode.rs\`.

/// The Unicode version of the data.
pub const UNICODE_VERSION: &str = "${VERSION}";
`);
const sortedBy = <T>(xs: [string, T][]) => [...xs].sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
function setTable(name: string, doc: string, entries: [string, CpSet][]) {
  emit(`/// ${doc}`);
  emit(`pub(crate) static ${name}: &[(&str, &[u8])] = &[`);
  for (const [k, s] of sortedBy(entries)) emit(`    (${JSON.stringify(k)}, ${lit(encodeSet(s))}),`);
  emit(`];\n`);
}
function aliasTable(name: string, doc: string, entries: [string, string][]) {
  const seen = new Map<string, string>();
  for (const [a, c] of entries) {
    if (seen.has(a) && seen.get(a) !== c) throw new Error(`${a} names two values`);
    seen.set(a, c);
  }
  emit(`/// ${doc}`);
  emit(`pub(crate) static ${name}: &[(&str, &str)] = &[`);
  for (const [a, c] of sortedBy([...seen])) emit(`    (${JSON.stringify(a)}, ${JSON.stringify(c)}),`);
  emit(`];\n`);
}
setTable("GENERAL_CATEGORY", "The General_Category values by short name, the groups (`L`, `LC`, ...) included.", [...gc]);
aliasTable("GENERAL_CATEGORY_NAMES", "Every name and alias of a General_Category value, and the short name it stands for.", gcAliases);
emit(`/// The scripts by short name: the Script set, then the Script_Extensions set.`);
emit(`pub(crate) static SCRIPTS: &[(&str, &[u8], &[u8])] = &[`);
for (const short of scripts) emit(`    (${JSON.stringify(short)}, ${lit(encodeSet(sc.get(short) ?? new CpSet()))}, ${lit(encodeSet(scx.get(short)!))}),`);
emit(`];\n`);
aliasTable("SCRIPT_NAMES", "Every name and alias of a script, and its short name.", scAliases);
setTable("BINARY", "The binary properties of ECMA-262's table, by canonical name.", [...binary]);
aliasTable("BINARY_NAMES", "Every name and alias of a binary property, and its canonical name.", binaryAliases);
emit(`/// The properties of strings (\`v\` flag) but \`RGI_Emoji\` (their union): the single code points as a
/// set, then the sequences.`);
emit(`pub(crate) static STRING_PROPERTIES: &[(&str, &[u8], &[u8])] = &[`);
for (const p of [...STRING_PROPERTIES].sort()) emit(`    (${JSON.stringify(p)}, ${lit(encodeSet(stringSingles.get(p)!))}, ${lit(encodeSeqs(stringSeqs.get(p)!))}),`);
emit(`];\n`);
function runTable(name: string, doc: string, rs: Run[]) {
  emit(`/// ${doc}`);
  emit(`pub(crate) static ${name}: &[(u32, u32, i32, u8)] = &[`);
  for (let k = 0; k < rs.length; k += 4) {
    emit("    " + rs.slice(k, k + 4).map(([a, b, d, kind]) => `(0x${a.toString(16)}, 0x${b.toString(16)}, ${d}, ${kind})`).join(", ") + ",");
  }
  emit(`];\n`);
}
const scfMap = new Map<number, number>([...scf].filter(([k, v]) => k !== v));
runTable("FOLD", "Simple case folding: the code points scf changes, and what it makes of them.", runs(scfMap));
runTable("ORBIT_UNICODE", "The classes Canonicalize makes with `u` / `v` (scf): each member to the next.", runs(orbitU));
runTable("ORBIT_UCS2", "The classes Canonicalize makes without `u` / `v` (toUppercase): each member to the next.", runs(orbitUcs2));

writeFileSync(out, rust.join("\n"));
console.log(`wrote ${out}: ${rust.join("\n").length} bytes; orbits ${orbitU.size} (u) ${orbitUcs2.size} (no u), fold ${scfMap.size}`);
