// @error: `for await` is only valid in an async function
// `for await` at the top level: there is no top-level `await` (the program is no module with
// a promise of its own to settle).
for await (const x of [1, 2]) print(x);
