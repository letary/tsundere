// @error: Invalid regular expression
// A regular expression literal the matcher rejects fails the compilation (an early error in JS),
// before any of the program runs.
print("not reached");
const re = /a(b/;
