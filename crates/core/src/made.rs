//! How this build of the engine was made, as the interpreter has it: what `tsundere_vm::info`
//! reports (with what the other crates know: the version, the JIT, the compiler).

/// The interpreter dispatches through guaranteed tail calls (`interp/tail.rs`), not the loop of
/// `interp/mod.rs`: the choice of build.rs (`dispatch`) for the target and features.
pub const TAIL_DISPATCH: bool = cfg!(tail_dispatch);

/// The optimisation level this crate, the interpreter, was compiled at (cargo's `OPT_LEVEL`:
/// `0` to `3`, `s`, `z`): the profile's, so `0` in an unoptimised build, several times slower.
pub const OPT_LEVEL: &str = env!("TSUN_OPT_LEVEL");

/// The features of this crate that make a build for measuring or testing, never for shipping
/// (Cargo.toml), in that order: those this build has.
pub fn diagnostics() -> &'static [&'static str] {
    const ALL: [(&str, bool); 6] = [
        ("profile", cfg!(feature = "profile")),
        ("profile-ops", cfg!(feature = "profile-ops")),
        ("profile-pairs", cfg!(feature = "profile-pairs")),
        ("stats", cfg!(feature = "stats")),
        ("no-ic", cfg!(feature = "no-ic")),
        ("fuzz", cfg!(feature = "fuzz")),
    ];
    static ON: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    ON.get_or_init(|| ALL.iter().filter(|(_, on)| *on).map(|(name, _)| *name).collect())
}
