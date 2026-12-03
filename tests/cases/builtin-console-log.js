// console.log / info / debug write a line to stdout: the arguments joined by a space, a string as
// it is, a number as ToString except -0; a first string argument followed by others has its
// placeholders filled as node's util.format does (%s %d %i %f %c %%; an unknown one stays).
// console.error / warn write to stderr, which the runner does not compare: only that nothing of
// theirs reaches stdout shows here.
console.log("plain", 1, -0, 0.5, true, null, undefined, "x y");
console.log();
console.log("");
console.info("info", 2);
console.debug("debug", 3);
console.error("to stderr");
console.warn("to stderr too", 4);
console.log("%s is %d years", "Ann", 42);
console.log("%d%% done", 50);
console.log("100%");
console.log("a%%b");
console.log("a%%b", 1);
console.log("%s|%s|%s", -0, "x");
console.log("%d %d %d %d", "0x10", true, "", " 7 ");
console.log("%i %i %i %i", "42.9px", -0.5, "0x1f", 1e21);
console.log("%f %f %f", "1.5e3x", "-0", ".5");
console.log("%c styled %c", "color: red", "font-weight: bold", "rest");
console.log("%x %s", 1);
console.log("%", 1);
console.log("trailing %");
console.log("%s");
console.log("%s %s", "only one");
console.log("%s", "a", "b", 3);
console.log("a", "%d", 1);
console.log(5, "%s", "x");
console.log("%s %d", undefined, null);
console.log("%d", NaN, Infinity, -Infinity);
console.log("%s", "é日😀", "\ud800");
console.log("%%s %s", "x");
console.log("%%%s%%", "y");
const r = console.log("returns");
print(r, typeof console.log, console.log.length, console.error.length, console.log.name, console.info.name);
const log = console.log;
log("detached", "works");
