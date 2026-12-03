// The eight regular expression literals the 605 example bundles contain (2177 literals, all of
// them the SDK's), used the way the SDK uses them: an easing's `steps(...)` / `cubic-bezier(...)`,
// a CSS-like length, a transform list read with an exec loop, a date format filled in by
// `replace` with a function, `search` for the last segment of a key, a one-digit check.
const j = (v) => JSON.stringify(v);
function easing(t) {
  let r = /^steps\(\s*(\d+)\s*(?:,\s*(start|end|jump-start|jump-end)\s*)?\)$/.exec(t);
  if (r) return { kind: 3, p: [Math.max(1, parseInt(r[1], 10)), +(r[2] === "start" || r[2] === "jump-start")] };
  if ((r = /^cubic-bezier\(\s*([-\d.e]+)\s*,\s*([-\d.e]+)\s*,\s*([-\d.e]+)\s*,\s*([-\d.e]+)\s*\)$/.exec(t))) {
    return { kind: 2, p: [parseFloat(r[1]), parseFloat(r[2]), parseFloat(r[3]), parseFloat(r[4])] };
  }
  return null;
}
for (const t of ["steps(4)", "steps( 3 , jump-start )", "steps(2,end)", "steps(x)", "cubic-bezier(0.25, 0.1, 0.25, 1)", "cubic-bezier(.4,-1e-1,.6,1.5)", "cubic-bezier(1,2,3)"]) {
  print(t, j(easing(t)));
}
const length = /^\s*(-?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)\s*(px|%|vw|vh|vmin|vmax|deg|rad|em|rem)?\s*$/i;
for (const v of ["12px", " -3.5EM ", ".5", "1e3%", "10 deg", "45DEG", "px", "1.2.3", "7vmin"]) {
  const m = length.exec(v);
  print(j(v), m ? parseFloat(m[1]) + " " + (m[2] ?? "").toLowerCase() : "null");
}
function transforms(e) {
  const out = [];
  const re = /([a-zA-Z]+)\s*\(([^)]*)\)/g;
  let t;
  while ((t = re.exec(e.trim())) !== null) out.push(t[1] + "=" + t[2].split(",").map((x) => x.trim()).join("|"));
  return out.join(" ");
}
print(transforms("translate(10px, 20%) rotate(45deg) scale(1.5)"), transforms("none"), transforms(" skewX( 3deg )scaleY(2) "));
const formatRe = /YYYY|YY|MMMM|MMM|MM|M|DD|D|dddd|ddd|HH|H|hh|h|mm|m|ss|s|A|a/g;
const pad = (n) => (n < 10 ? "0" + n : "" + n);
function format(parts, fmt) {
  const months = /D/.test(fmt) ? ["января", "февраля", "марта"] : ["январь", "февраль", "март"];
  return fmt.replace(formatRe, (e) => {
    switch (e) {
      case "YYYY": return "" + parts.y;
      case "YY": return pad(parts.y % 100);
      case "MMMM": return months[parts.mo];
      case "MM": return pad(parts.mo + 1);
      case "M": return "" + (parts.mo + 1);
      case "DD": return pad(parts.d);
      case "D": return "" + parts.d;
      case "HH": return pad(parts.h);
      case "hh": return pad(parts.h % 12 || 12);
      case "mm": return pad(parts.mi);
      case "ss": return pad(parts.s);
      case "A": return parts.h < 12 ? "AM" : "PM";
      case "a": return parts.h < 12 ? "am" : "pm";
      default: return e;
    }
  });
}
const parts = { y: 2026, mo: 2, d: 7, h: 15, mi: 4, s: 9 };
print(format(parts, "YYYY-MM-DD HH:mm:ss"), format(parts, "D MMMM YYYY, hh:mm a"), format(parts, "MMMM YY"), format(parts, "[at] H:m A"));
for (const k of ["a:b:c", "plain", "x|y", "end:", ""]) print(j(k), k.search(/[^:|]*$/), j(k.slice(k.search(/[^:|]*$/))));
print(["1", "7", "0", "8", "12", ""].map((e) => (/^[1-7]$/.test(e) ? null : "A number from 1 to 7")).join(","));
