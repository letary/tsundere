// @env: TZ=UTC
// @skip: Date.parse takes the ISO format and what toString / toUTCString write, and gives NaN for anything else; V8's fallback parser takes these forms too (crates/builtins/README.md), all executors
for (const s of ["1970/01/01", "Jan 1 1970", "2020-1-2", "January 2, 2020 03:04", "2020-01-02Z", "  2020-01-02", "1 Jan 2020 GMT"]) {
  print(JSON.stringify(s), Date.parse(s));
}
