// An array that contains itself joins the inner reference as empty (as V8 does), directly and
// one level down.
const cyc = [1, 2];
cyc.push(cyc);
print(cyc + "", "<" + [cyc, cyc] + ">", `${[0, [cyc]]}`);
