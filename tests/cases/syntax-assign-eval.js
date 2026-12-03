// @error: Unexpected eval or arguments in strict mode
// `eval` is no assignment target in strict code, also as a pattern's.
({ eval } = {});
