// An anonymous function, arrow or class given as the default of a name in a pattern or a
// parameter list is named after that name (NamedEvaluation); one with a name of its own keeps it.
const [a = function () {}, b = () => {}, c = class {}, d = function own() {}] = [];
const { e = async function* () {}, x: renamed = function* () {} } = {};
let f, g;
[f = async () => {}] = [];
({ g = class {} } = {});
function p(h = function () {}, { i = () => {} } = {}) {
  return [h.name, i.name].join(",");
}
console.log(a.name, b.name, c.name, d.name, e.name, renamed.name, f.name, g.name, p());
