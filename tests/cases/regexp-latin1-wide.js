// A Latin-1 string (a byte per unit) and a wide string of the same content match alike: the same
// positions, groups and lastIndex, with and without i and u, for classes, \w, \b, case beyond
// ASCII (é É, ÿ Ÿ, µ Μ), back references and lookbehind. The wide twins: the content followed by
// a unit above 255 (the match never reaches it), and the content sliced out of a wide string.
const j = (v) => JSON.stringify(v);
const twins = (s) => [s, s + "Ā", ("Ā" + s).slice(1)];
const cases = [
  [/caf(é+)/i, "un CAFÉÉ noir"],
  [/[à-ÿ]+/, "naïve résumé"],
  [/[À-Þ]+/i, "naïve résumé"],
  [/\w+/g, "abc été x_1"],
  [/\b\w/g, "été ab-cd"],
  [/ÿ/i, "xŸ"],
  [/µ/i, "xΜμ"],
  [/µ/iu, "xΜμ"],
  [/(é)\1/i, "aéÉb"],
  [/(?<=é)\d+/, "xé12"],
  [/[^\x00-\x7f]+/, "abcéÿ d"],
  [/\s+/g, "a b \tc"],
  [/(\w)(?:\1|é)*$/u, "zzzé"],
  [/./gs, "a\nb"],
];
for (const [re, base] of cases) {
  const results = twins(base).map((s) => {
    re.lastIndex = 0;
    const r = [];
    let m;
    while ((m = re.exec(s))) {
      r.push([m.index, ...m.map((x) => x ?? null)]);
      if (!re.global) break;
      if (m[0] === "") re.lastIndex++;
    }
    return j(r);
  });
  print(String(re), results[0], results[1] === results[0] && results[2] === results[0]);
}
// Sticky at each position, and replace / split / search over both.
for (const s of twins("aébéc")) {
  const y = /[é]/y;
  const at = [];
  for (let i = 0; i <= 5; i++) {
    y.lastIndex = i;
    at.push(y.test(s) ? i : "-");
  }
  print(at.join(""), s.slice(0, 5).replace(/é/g, "E"), j(s.slice(0, 5).split(/é/)), s.search(/b/));
}
