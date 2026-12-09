//! The dataflow over one function: what each register holds at each instruction (`kind.rs`),
//! from the entry and along every edge the interpreter can take (fall-through, jumps, an
//! exception into a handler, a generator resumed after `GenStart` or `Yield`), and the check of
//! every instruction's operands against it. A function's blocks are walked until nothing changes
//! (the kinds only ever know less, and there are few of them); each instruction's rules are its
//! arm of `step`, which matches every opcode, so an opcode added without its rules does not
//! compile.
//!
//! A check that fails on a state the fixpoint has not reached yet fails on the final one too:
//! every check asks for a kind that knows at least something, and the final state knows less.
//!
//! The rules themselves are `rules.rs`'s (`step`) and, for the opcodes on values (arithmetic,
//! comparisons, the typed opcodes, strings, properties), `values.rs`'s.

use super::kind::{Content, Kind, Mode, State};
use super::structure::{Decoded, jump_target};
use super::{Fail, ModuleInfo, fail};

mod rules;
mod values;
use crate::opcode::{self, Op};
use crate::vm::{Proto, Ty};

/// A closure an instruction makes, with what each of its captured cells holds: the function
/// it is of learns its captured variables' kinds from these (`verify`).
pub(super) struct Site {
    pub(super) proto: usize,
    pub(super) ups: Vec<Content>,
}

/// Where control goes after an instruction, besides its fall-through (the state `step` leaves).
enum Jump {
    None,
    /// The jump target gets the fall-through state.
    Same,
    /// The jump target gets a state of its own.
    Own(State),
}

struct Out {
    /// Control can go on to the next instruction (for `Yield` and `GenStart`, where the frame
    /// continues when it is resumed).
    fall: bool,
    jump: Jump,
    /// The state the instruction can raise in, when a handler covers it.
    raise: Option<State>,
}

struct Walker<'a> {
    m: &'a ModuleInfo<'a>,
    p: &'a Proto,
    /// What each captured variable's cell holds.
    ups: &'a [Content],
    nregs: usize,
    /// The function is typed (`Proto::sig`): its closures never become values.
    typed: bool,
    sites: Vec<(usize, Site)>,
}

/// Whether a register of this kind may hold a heap value (an object, a string, a cell, a
/// BigInt): every kind that holds a value but a number's, and every kind of the VM's own pairs
/// (an iterator's `next`, a `for..in`'s keys). Not `Uninit`, which this frame did not write: what
/// an earlier frame left there is that frame's.
fn may_hold_heap(k: Kind) -> bool {
    !matches!(k, Kind::Uninit | Kind::F64 | Kind::I32 | Kind::ForInPos)
}

/// Marks in `heap` the registers that may hold a heap value in `st`.
fn note_heap(heap: &mut [bool], st: &State) {
    for (h, k) in heap.iter_mut().zip(&st.regs) {
        *h |= may_hold_heap(*k);
    }
}

/// Runs the dataflow of function `p`, whose captured variables' cells hold `ups`: the closures
/// its reachable code makes, and the registers that may ever hold a heap value this frame wrote
/// (`may_hold_heap` in the entry state or in a state any reachable instruction leaves: a write is
/// seen in the state its instruction leaves, before a join can make it `Uninit`; and what a call
/// instruction itself leaves in its window, which its state calls clobbered: `new`'s R[A+3]).
pub(super) fn run(m: &ModuleInfo, p: &Proto, d: &Decoded, ups: &[Content]) -> Result<(Vec<Site>, Vec<bool>), Fail> {
    let n = p.code.len();
    let nregs = p.nregs as usize;
    let typed = p.sig.as_ref().is_some_and(|s| s.typed());
    let mut w = Walker { m, p, ups, nregs, typed, sites: Vec::new() };

    // Blocks start at word 0, at every jump target and handler target, and after every
    // instruction that ends one (a jump, a return, a throw, a suspension).
    const NONE: u32 = u32::MAX;
    let mut block_at = vec![NONE; n];
    let mut leaders = Vec::new();
    let mut lead = |pc: usize, block_at: &mut Vec<u32>| {
        if pc < n && block_at[pc] == NONE {
            block_at[pc] = leaders.len() as u32;
            leaders.push(pc);
        }
    };
    lead(0, &mut block_at);
    for pc in 0..n {
        let Some(op) = d.ops[pc] else { continue };
        if let Some(t) = jump_target(op, &p.code, pc) {
            lead(t as usize, &mut block_at);
            lead(pc + opcode::len(op), &mut block_at);
        }
        if ends_block(op) {
            lead(pc + opcode::len(op), &mut block_at);
        }
    }
    for h in &p.handlers {
        lead(h.target as usize, &mut block_at);
    }

    // The entry: `this` and the parameters hold values (a typed function's, its types); every
    // other register holds whatever an earlier frame left there.
    let mut entry = State { regs: vec![Kind::Uninit; nregs], mode: Mode::Called };
    entry.regs[0] = Kind::Val;
    for i in 0..p.nparams as usize {
        entry.regs[1 + i] = match &p.sig {
            Some(s) if typed => Content::of_ty(s.params[i]).kind(),
            _ => Kind::Val,
        };
    }
    let mut heap = vec![false; nregs];
    note_heap(&mut heap, &entry);
    let mut states: Vec<Option<State>> = vec![None; leaders.len()];
    states[0] = Some(entry);
    let mut queued = vec![false; leaders.len()];
    let mut work = vec![0usize];
    queued[0] = true;
    // The closures made at each word, from the last walk of its block (the final state's).
    let mut sites: std::collections::HashMap<usize, Site> = std::collections::HashMap::new();

    let join = |states: &mut Vec<Option<State>>, work: &mut Vec<usize>, queued: &mut Vec<bool>, block: usize, s: &State| {
        let changed = match &mut states[block] {
            Some(old) => old.join_from(s),
            None => {
                states[block] = Some(s.clone());
                true
            }
        };
        if changed && !queued[block] {
            queued[block] = true;
            work.push(block);
        }
    };

    while let Some(bi) = work.pop() {
        queued[bi] = false;
        let mut st = states[bi].clone().unwrap();
        let mut pc = leaders[bi];
        loop {
            let op = d.ops[pc].unwrap();
            let handler = d.handler.get(pc).copied().unwrap_or(0);
            let out = w.step(pc, op, &mut st, handler != 0).map_err(|e| fail(Some(pc), format!("{op:?}: {e}")))?;
            for (spc, site) in w.sites.drain(..) {
                sites.insert(spc, site);
            }
            note_heap(&mut heap, &st);
            // What the instruction itself may leave in a register its states call clobbered: a
            // `new`'s new target, R[A+3] (which `NewSelf` copies there from R[A]), stays where it
            // is when the constructor is a bound function's (`func::construct_bound`) or none is
            // run (a raise before it).
            if matches!(op, Op::New | Op::NewSelf | Op::NewSpread) {
                let r = opcode::a(p.code[pc]) + 3;
                if r < nregs {
                    heap[r] = true;
                }
            }
            if handler != 0
                && let Some(mut r) = out.raise
            {
                let h = &p.handlers[handler as usize - 1];
                r.regs[h.reg as usize] = Kind::Val;
                note_heap(&mut heap, &r);
                join(&mut states, &mut work, &mut queued, block_at[h.target as usize] as usize, &r);
            }
            match out.jump {
                Jump::None => {}
                Jump::Same | Jump::Own(_) => {
                    if let Jump::Own(s) = &out.jump {
                        note_heap(&mut heap, s);
                    }
                    let t = jump_target(op, &p.code, pc).unwrap() as usize;
                    let s = if let Jump::Own(s) = &out.jump { s } else { &st };
                    join(&mut states, &mut work, &mut queued, block_at[t] as usize, s);
                }
            }
            if !out.fall {
                break;
            }
            let next = pc + opcode::len(op);
            if next >= n {
                return Err(fail(Some(pc), format!("{op:?} goes on past the end of the code")));
            }
            if block_at[next] != NONE {
                join(&mut states, &mut work, &mut queued, block_at[next] as usize, &st);
                break;
            }
            pc = next;
        }
    }
    Ok((sites.into_values().collect(), heap))
}

/// The instructions after which a block ends even without a jump.
fn ends_block(op: Op) -> bool {
    use Op::*;
    matches!(op, Ret | RetUndef | Throw | Yield | GenStart | AsyncStart | IterCheck)
}

/// The kind of a value read from a constant.
fn const_kind(v: crate::value::Value) -> Kind {
    if v.is_double() {
        Kind::F64
    } else if v.is_int() {
        Kind::I32
    } else {
        Kind::Val
    }
}

impl Walker<'_> {
    fn range(&self, r: usize, n: usize, what: &str) -> Result<(), String> {
        if r + n <= self.nregs { Ok(()) } else { Err(format!("{what} r{r}..r{} passes the {} registers", r + n, self.nregs)) }
    }

    fn val(&self, st: &State, r: usize) -> Result<(), String> {
        let k = st.regs[r];
        if k.is_value() { Ok(()) } else { Err(format!("r{r} is read as a value but holds {}", k.name())) }
    }

    fn vals(&self, st: &State, r: usize, n: usize, what: &str) -> Result<(), String> {
        self.range(r, n, what)?;
        (r..r + n).try_for_each(|x| self.val(st, x))
    }

    fn is(&self, st: &State, r: usize, want: Kind) -> Result<(), String> {
        let k = st.regs[r];
        if k == want { Ok(()) } else { Err(format!("r{r} should hold {} but holds {}", want.name(), k.name())) }
    }

    fn f64(&self, st: &State, r: usize) -> Result<(), String> {
        self.is(st, r, Kind::F64)
    }

    fn i32(&self, st: &State, r: usize) -> Result<(), String> {
        match st.regs[r] {
            Kind::I32 | Kind::ForInPos => Ok(()),
            k => Err(format!("r{r} should hold an i32 but holds {}", k.name())),
        }
    }

    /// A value of type `t` (a typed place: a parameter, a result, a slot).
    fn typed_val(&self, st: &State, r: usize, t: Ty) -> Result<(), String> {
        match t {
            Ty::Dyn => self.val(st, r),
            Ty::F64 => self.f64(st, r),
            Ty::I32 => self.i32(st, r),
        }
    }

    /// The two registers of a sync iterator.
    fn iter(&self, st: &State, r: usize) -> Result<(), String> {
        self.range(r, 2, "the iterator")?;
        self.is(st, r, Kind::IterHead)?;
        self.is(st, r + 1, Kind::IterState)
    }

    fn konst(&self, k: usize) -> crate::value::Value {
        self.p.k[k]
    }

    /// A mode field in `0..=max`.
    fn mode(&self, v: usize, max: usize, what: &str) -> Result<(), String> {
        if v <= max { Ok(()) } else { Err(format!("{what} is {v}, past {max}")) }
    }

    /// The state an instruction raises in when it changed nothing before it raised.
    fn raise(st: &State, handler: bool) -> Option<State> {
        handler.then(|| st.clone())
    }

    /// A call window at `a` with `n` arguments: the callee's kind and its arguments' (a typed
    /// function's, exactly its parameters of its types). The kind of the result.
    fn call_args(&self, st: &State, a: usize, n: usize) -> Result<Kind, String> {
        self.range(a, 4 + n, "the call window")?;
        match st.regs[a] {
            Kind::TypedFn(f) => {
                let q = &self.m.protos[f as usize];
                let sig = q.sig.as_ref().expect("a typed function's signature (ModuleInfo)");
                if n != q.nparams as usize {
                    return Err(format!("the typed function fn#{f} takes {} arguments, not {n}", q.nparams));
                }
                for (i, t) in sig.params.iter().enumerate() {
                    self.typed_val(st, a + 4 + i, *t)?;
                }
                Ok(Content::of_ty(sig.ret).kind())
            }
            _ => {
                self.val(st, a)?;
                self.vals(st, a + 4, n, "the arguments")?;
                Ok(Kind::Val)
            }
        }
    }

    /// After a call at window `a`: the result in R[a], and every register above it clobbered
    /// (the callee's frame starts at `a + 3`, its links are at `a + 1`; a native that calls back
    /// into JS builds frames past its arguments). The state a call raises in is the one before
    /// it with the same registers clobbered: the callee's frame, popped, left them so.
    fn clobber(st: &mut State, a: usize, result: Kind) {
        st.regs[a] = result;
        for k in &mut st.regs[a + 1..] {
            *k = Kind::Uninit;
        }
    }

    fn call_raise(st: &State, a: usize, handler: bool) -> Option<State> {
        handler.then(|| {
            let mut r = st.clone();
            let callee = r.regs[a].join(Kind::Val);
            Self::clobber(&mut r, a, callee);
            r
        })
    }

    /// `new` at window `a` keeping its object in R[c] (below the window): R[c] is written on
    /// every path but the raise before the constructor is found (`calls::construct`).
    fn construct(&self, st: &mut State, a: usize, c: usize, handler: bool, out: &mut Out) {
        let before = st.regs[c];
        st.regs[c] = Kind::Val;
        out.raise = Self::call_raise(st, a, handler);
        if let Some(r) = &mut out.raise {
            r.regs[c] = before.join(Kind::Val);
        }
        Self::clobber(st, a, Kind::Val);
    }

    /// The state at the instruction after a suspension (`GenStart`, `Yield`): the frame is
    /// rebuilt from the first `live` registers; the others hold what the stack had there.
    fn suspend(&self, st: &mut State, live: usize) -> Result<(), String> {
        if live > self.nregs {
            return Err(format!("keeps {live} registers of {}", self.nregs));
        }
        for k in &mut st.regs[live..] {
            *k = Kind::Uninit;
        }
        st.mode = Mode::Resumed;
        Ok(())
    }

    fn resumed(&self, st: &State) -> Result<(), String> {
        if st.mode == Mode::Resumed { Ok(()) } else { Err("runs where the frame may not be a generator's".into()) }
    }


    /// A key word (`Aux::Key`): an atom (`structure` checked it), or a register that holds a
    /// value.
    fn key(&self, st: &State, key: u32) -> Result<(), String> {
        if key & crate::interp::SUPER_KEY_REG != 0 { self.val(st, (key & 0xff) as usize) } else { Ok(()) }
    }
}
