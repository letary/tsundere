//! Where an error came from: its `stack`.
//!
//! **Positions.** The compiler gives a function a table of positions, one per statement
//! (`Proto::with_positions`): the statement's first instruction, and where the statement is, as
//! a source (an index into the module's list of sources, the files its functions came from), a
//! line and a column (`Pos`). A module compiled from one script has one source, the script; one
//! compiled from a bundler's tree has the files of the program (`tsundere-compiler`'s
//! `compile_tree`), and a function's positions are where its statements were in them, before
//! the bundler moved anything. A stack's frames are at instructions that raised or called, so a
//! statement with no such instruction (`opcode::quiet`) has no position: its instructions take
//! the statement's before, which no stack asks for.
//!
//! **Names.** A frame shows the function's real name when the compiler was told one (a bundler
//! that renamed it: `Player.update` for what runs as `t`), else its own (`Proto::name`). Positions,
//! sources and real names are the debug information a bytecode file may leave out
//! (`bytecode.rs`, "The debug section"); a function without it is shown by its place in its
//! module, `#<function>+<instruction>`, which a tool decodes with the section the file was cut
//! from.
//!
//! **The frames are the ones the throw unwinds.** Nothing is recorded when an error is made.
//! When an error object that has no `stack` of its own is thrown (`Vm::throw`), the unwinder
//! notes each frame it passes (`frame`), across native calls in between, and when the exception
//! is taken (a `catch`, the host) the lines become the error's own hidden `stack`. So an error
//! that reaches the host has its whole stack, one caught on the way has the frames up to its
//! handler, and one that is never thrown has none. JS engines record the stack where the
//! error is constructed; for a `new Error` thrown on the spot, which is what programs do, the
//! two agree.
//!
//! The text is the frames only, a line each, innermost first, as QuickJS and JavaScriptCore
//! have it (V8 puts the message on a first line):
//!
//! ```text
//!     at name (file:line:column)
//!     at name (#function+instruction)      a function without debug information
//! ```

use crate::object::{Obj, decref_if_heap};
use crate::property::{Def, define};
use crate::rt::{HIDDEN, intern};
use crate::string;
use crate::value::Value;
use crate::vm::{Proto, Vm};

/// The most frames a stack lists.
const FRAMES: u8 = 24;

/// A file a module's functions came from, as its positions name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    /// The source is the script a bytecode file was compiled from, its preamble cut off: its
    /// lines count the preamble's (`lines_before`). A bundler's files are not: their lines are
    /// theirs whatever header the file has.
    pub script: bool,
    /// The lines in front of the script's text (a bytecode file's preamble): a position's line
    /// counts them, so it is the line of the whole script.
    lines_before: u32,
}

impl Source {
    pub fn new(name: &str, script: bool) -> Source {
        Source { name: name.to_string(), script, lines_before: 0 }
    }

    /// This source as the rest of a script that has `lines` lines in front of it (a script's
    /// only: the lines of any other source are its own).
    pub fn after(mut self, lines: u32) -> Source {
        if self.script {
            self.lines_before = lines;
        }
        self
    }
}

/// Where a statement is: its first instruction, its source (an index into the module's
/// sources), its line and column, both from 1, the column in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    pub pc: u32,
    pub source: u32,
    pub line: u32,
    pub col: u32,
}

impl Proto {
    /// Where instruction `ix` came from, when the compiler said: the source's name, the line
    /// and the column.
    fn position(&self, ix: u32) -> Option<(&str, u64, u32)> {
        let sources = self.sources.as_ref()?;
        let at = self.positions.partition_point(|p| p.pc <= ix).checked_sub(1)?;
        let p = self.positions[at];
        // The reader saw that a position's source is one of the module's.
        let source = sources.get(p.source as usize)?;
        Some((&source.name, p.line as u64 + source.lines_before as u64, p.col))
    }
}

impl Vm {
    /// A throw of `v` starts: its frames are noted when it is an error without a `stack`.
    pub(crate) fn trace_start(&mut self, v: Value) {
        self.trace.clear();
        self.trace_frames = 0;
        self.tracing = v.is_object() && unsafe {
            let o = v.ptr::<Obj>();
            (*o).hdr.kind == crate::object::KIND_OBJECT && crate::error::is_error_object(o) && (*(*o).shape).find(intern("stack")).is_none() && (*(*o).shape).extensible
        };
    }

    /// The unwinder passes a frame of `p`, at instruction `ix`.
    #[cold]
    #[inline(never)]
    pub(crate) fn trace_frame(&mut self, p: &Proto, ix: u32) {
        use core::fmt::Write;
        if self.trace_frames >= FRAMES {
            return;
        }
        self.trace_frames += 1;
        let name = p.real_name.as_deref().unwrap_or(&p.name);
        let named = !name.is_empty() && !name.starts_with('<');
        let main = p.name == "<main>";
        // Without debug information, the function's place in its module stands for the source.
        if p.sources.is_none() {
            let at = p.index;
            let _ = match (named, main) {
                (true, _) => writeln!(self.trace, "    at {name} (#{at}+{ix})"),
                (false, true) => writeln!(self.trace, "    at #{at}+{ix}"),
                (false, false) => writeln!(self.trace, "    at <anonymous> (#{at}+{ix})"),
            };
            return;
        }
        let _ = match (p.position(ix), named) {
            (Some((file, line, col)), true) => writeln!(self.trace, "    at {name} ({file}:{line}:{col})"),
            (Some((file, line, col)), false) if main => writeln!(self.trace, "    at {file}:{line}:{col}"),
            (Some((file, line, col)), false) => writeln!(self.trace, "    at <anonymous> ({file}:{line}:{col})"),
            (None, true) => writeln!(self.trace, "    at {name}"),
            (None, false) => writeln!(self.trace, "    at <anonymous>"),
        };
    }

    /// The exception `e` is taken: the frames noted become its `stack`.
    #[cold]
    #[inline(never)]
    pub(crate) fn trace_end(&mut self, e: Value) {
        self.tracing = false;
        if self.trace.is_empty() || !e.is_object() {
            return;
        }
        unsafe {
            let o = e.ptr::<Obj>();
            let key = intern("stack");
            // What `trace_start` saw may have changed on the way (a `finally` ran).
            if (*(*o).shape).find(key).is_none() && (*(*o).shape).extensible {
                let text = string::from_str(self.trace.trim_end_matches('\n'));
                define(o, key, text, Def::Data, HIDDEN);
                decref_if_heap(text);
            }
        }
        self.trace.clear();
    }
}
