// @engine: a function that runs before the declaration of a module's constant it reads gets what the slot holds then (docs/language.md, "Where it differs"): `undefined` in JavaScript text, which types no binding; node throws a ReferenceError. Folding the constant's reads must not change that (compile/scope.rs, "The temporal dead zone").
// @skip(tree): by design: a bundler's tree infers the constants' types, so the early read there gives 0 (as const-fold-early.ts shows), not `undefined`
"use strict";
const EARLY = 1;
function early() {
  return EARLY + 1;
}
function before() {
  return [AFTER, HALF, AFTER === 3, AFTER + 1];
}
function run() {
  try {
    return before().map(String).join(" ");
  } catch (e) {
    return e.name;
  }
}
print(early(), run());
const AFTER = 3;
const HALF = 0.5;
print(early(), run());
