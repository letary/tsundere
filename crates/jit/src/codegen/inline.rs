//! Inlined callees (docs/jit.md, "Inlined callees"): a call site's callee compiled into its
//! caller's code, behind a test of the closure's function.
//!
//! **The frame.** A body runs on the frame a direct call would build above the caller's
//! registers (`base + nregs`: the callee slot, the links, `this`, the parameters): its registers
//! are that frame's, each an SSA variable of its own as any function's are (the generator's state
//! for the body is a `Ctx` of its own, swapped with the caller's while the body is made). The
//! callee slot holds the closure without a count of its own (R[A] holds one throughout), which
//! the VM's functions find there as they find a frame's closure; the links are not written.
//! `this` and the arguments come as the caller holds them: a number in a machine register stays
//! one (the callee's gates on it fold), a value the caller's frame holds moves to the body's slot
//! (the caller's is left undefined, as a direct call leaves it), where the body's return releases
//! it as a callee's return releases its parameters. A captured variable is read through the
//! closure the test proved.
//!
//! **The way out.** A return of the body is its caller's way on: the registers released as the
//! callee's own return releases them, the result in R[A], whose count on the closure goes. Every
//! place the body's code would leave (an exit at a guess, an exception, the fuel, a call when the
//! native stack is low) stores the body's registers as an exit stores them and jumps to the site's
//! `handover`: the links written, the frame handed to the interpreter (`vmj::finish_inline`), which
//! finishes the callee as a direct call's callee is finished; the caller then goes on after the
//! call in its own code, or leaves with what the callee raised. A guess that failed inside a body
//! is the caller's to count (the JIT's `left`, by its `vpc`), so the caller is compiled again
//! without it; the callee's function is told nothing.
//!
//! **The test.** R[A] a closure of one of the site's functions: one compare of its `Proto` each.
//! A closure of another function goes on to the call as written, counted down from the caller's
//! limit of exits (`crate::left_limit`): at its end the JIT compiles the caller again
//! (`crate::inline_missed`), with the site's bodies of what it saw by then.

use super::*;
use super::scalar::Virtual;
use crate::plan::{Body, Site};

/// What the generator knows of the body it makes (`Gen::inl`).
pub struct BodyCtx {
    /// The caller's block every way out of the body but its returns jumps to, with the
    /// instruction (and `JIT_THROW`) it left at and the guess it stands for (`Gen::exit_gid`).
    pub handover: Block,
    /// The closure the site's test proved.
    pub closure: ir::Value,
    /// The pcs from the function compiled down to the call.
    pub path: Vec<u32>,
    /// The name `TSUN_DERE_COUNT` gives its sites.
    pub name: String,
}

/// The generator's state of one frame's code: the function's own, or a body's.
pub(super) struct Ctx<'a> {
    p: &'a Proto,
    plan: &'a Plan,
    vi: Vec<Variable>,
    vf: Vec<Variable>,
    vb: Vec<Variable>,
    reps: Vec<Rep>,
    init: Vec<bool>,
    some: Vec<bool>,
    base: ir::Value,
    blocks: Vec<Block>,
    cur: usize,
    slots: *mut Value,
    scratch: Option<ir::StackSlot>,
    num_cache: Option<(usize, ir::Value, ir::Value)>,
    at: usize,
    facts: Vec<Option<TypedFact>>,
    ret_block: Option<Block>,
    sites: HashMap<usize, *mut vmj::Site>,
    groups: Vec<*mut vmj::FieldGroup>,
    self_ref: Option<ir::FuncRef>,
    konst: Vec<Option<u64>>,
    kept: Option<ir::StackSlot>,
    guess_exits: HashMap<usize, (Block, Vec<Rep>)>,
    inl: Option<BodyCtx>,
    virt: Vec<(usize, Virtual)>,
}

impl<'a> Gen<'a> {
    /// The state of a body of `p` (its plan `plan`) on the frame at `base`.
    fn body_ctx(&mut self, p: &'a Proto, plan: &'a Plan, base: ir::Value, inl: BodyCtx) -> Ctx<'a> {
        let n = plan.entry.rep.len();
        Ctx {
            p,
            plan,
            vi: (0..n).map(|_| self.b.declare_var(I32)).collect(),
            vf: (0..n).map(|_| self.b.declare_var(F64)).collect(),
            vb: (0..n).map(|_| self.b.declare_var(I64)).collect(),
            reps: plan.entry.rep.clone(),
            init: plan.entry.init.clone(),
            some: plan.entry.some.clone(),
            base,
            blocks: plan.starts.iter().map(|_| self.b.create_block()).collect(),
            cur: 0,
            slots: vmj::module_slots(p),
            scratch: None,
            num_cache: None,
            at: 0,
            facts: vec![None; n],
            ret_block: None,
            sites: call_sites(p, plan),
            groups: field_groups(plan),
            self_ref: None,
            konst: vec![None; n],
            kept: None,
            guess_exits: HashMap::new(),
            inl: Some(inl),
            virt: Vec::new(),
        }
    }

    /// Exchanges the generator's frame state with `c`'s.
    fn swap_ctx(&mut self, c: &mut Ctx<'a>) {
        use core::mem::swap;
        swap(&mut self.p, &mut c.p);
        swap(&mut self.plan, &mut c.plan);
        swap(&mut self.vi, &mut c.vi);
        swap(&mut self.vf, &mut c.vf);
        swap(&mut self.vb, &mut c.vb);
        swap(&mut self.reps, &mut c.reps);
        swap(&mut self.init, &mut c.init);
        swap(&mut self.some, &mut c.some);
        swap(&mut self.base, &mut c.base);
        swap(&mut self.blocks, &mut c.blocks);
        swap(&mut self.cur, &mut c.cur);
        swap(&mut self.slots, &mut c.slots);
        swap(&mut self.scratch, &mut c.scratch);
        swap(&mut self.num_cache, &mut c.num_cache);
        swap(&mut self.at, &mut c.at);
        swap(&mut self.facts, &mut c.facts);
        swap(&mut self.ret_block, &mut c.ret_block);
        swap(&mut self.sites, &mut c.sites);
        swap(&mut self.groups, &mut c.groups);
        swap(&mut self.self_ref, &mut c.self_ref);
        swap(&mut self.konst, &mut c.konst);
        swap(&mut self.kept, &mut c.kept);
        swap(&mut self.guess_exits, &mut c.guess_exits);
        swap(&mut self.inl, &mut c.inl);
        swap(&mut self.virt, &mut c.virt);
    }

    /// The bodies of the `Call` / `CallM` `i` (`site`): R[A] tested against each body's function,
    /// the body of the one it is, which goes on to `done` with the call made (R[A] the result in
    /// the frame, as the VM's call leaves it); any other callee goes on to `miss` with nothing
    /// done, the state as it was. Every third test in the fuel mode goes there too.
    ///
    /// An argument whose instance the `NewStruct` before the call did not make (`Site::virt`) is
    /// each body's parameter as it is (`scalar.rs`), and is made before the call as written.
    pub(super) fn inline_site(&mut self, i: &Ins, site: &'a Site, done: Block, miss: Block) {
        let a = i.a();
        let before = self.reps.clone();
        let virt = site.virt.map(|s| {
            let at = self.virt.iter().position(|(r, v)| *r == s.reg && !v.param).expect("the instance the site's NewStruct did not make");
            (s, self.virt.remove(at).1)
        });
        let (miss, written) = match &virt {
            Some(_) => (self.b.create_block(), Some(miss)),
            None => (miss, None),
        };
        let f = self.bits(a);
        let (objb, closb, other) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(other);
        let obj = self.is_object(f);
        self.b.ins().brif(obj, objb, &[], miss, &[]);
        self.b.switch_to_block(objb);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
        self.b.ins().brif(closure, closb, &[], miss, &[]);
        self.b.switch_to_block(closb);
        let proto = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_PROTO);
        let mut entries = Vec::new();
        for (k, body) in site.bodies.iter().enumerate() {
            let is = self.b.ins().icmp_imm_u(IntCC::Equal, proto, body.proto as i64);
            let hit = self.guard(is);
            let (bb, next) = (self.b.create_block(), if k + 1 == site.bodies.len() { other } else { self.b.create_block() });
            if self.fuel.is_some() {
                // A test the fuel sent on is no miss: the call as written, uncounted.
                let forced = self.b.create_block();
                self.b.ins().brif(hit, bb, &[], forced, &[]);
                self.b.switch_to_block(forced);
                self.b.ins().brif(is, miss, &[], next, &[]);
            } else {
                self.b.ins().brif(hit, bb, &[], next, &[]);
            }
            entries.push(bb);
            if next != other {
                self.b.switch_to_block(next);
            }
        }
        // A closure of another function: the call as written. One the site saw and does not
        // inline is no miss; any other is counted toward the caller's compile without the site's
        // bodies, or with more (`crate::inline_missed`).
        self.b.switch_to_block(other);
        for &q in &site.known {
            let is = self.b.ins().icmp_imm_u(IntCC::Equal, proto, q as i64);
            let next = self.b.create_block();
            self.b.ins().brif(is, miss, &[], next, &[]);
            self.b.switch_to_block(next);
        }
        self.count("inlined callee's test missed", i.pc);
        let id = self.inline_sites.len() as u32;
        self.inline_sites.push((site.path.clone(), site.bodies.iter().map(|b| b.proto as usize).collect()));
        let left: &'static mut i64 = Box::leak(Box::new(crate::left_limit(self.root) as i64));
        let at = self.k64(left as *mut i64 as u64);
        let n = self.b.ins().load(I64, mem(), at, 0);
        let n = self.b.ins().iadd_imm_s(n, -1);
        self.b.ins().store(mem(), n, at, 0);
        let last = self.b.create_block();
        self.b.ins().brif(n, miss, &[], last, &[]);
        self.b.switch_to_block(last);
        let (root, id) = (self.k64(self.root as *const Proto as u64), self.k32(id as i64));
        self.call_fn(crate::inline_missed as *const () as usize, &[I64, I32], None, &[root, id]);
        self.b.ins().jump(miss, &[]);
        for (body, bb) in site.bodies.iter().zip(entries) {
            self.b.switch_to_block(bb);
            self.reps = before.clone();
            let given = virt.as_ref().map(|(s, v)| (s.param, Virtual { param: true, ..v.clone() }));
            self.body(i, body, &site.path, f, done, given);
        }
        self.reps = before;
        // The call as written: the instance made into its register first.
        if let (Some((s, v)), Some(written)) = (virt, written) {
            self.b.switch_to_block(miss);
            self.materialize_into(s.reg, &v);
            self.b.ins().jump(written, &[]);
        }
    }

    /// The body `body` of the call `i`, its callee `f` (a closure of the body's function), made
    /// in the current block (see the header): on to `done` with the call made, or leaving where
    /// the caller would leave at the call (what the callee raised).
    ///
    /// `virt`: the parameter that holds an instance not made (`scalar.rs`), which the body's
    /// accesses read and write in its variables, its return lets go, and its handover makes.
    fn body(&mut self, i: &Ins, body: &'a Body, path: &[u32], f: ir::Value, done: Block, virt: Option<(usize, Virtual)>) {
        let a = i.a();
        let nregs = self.reps.len();
        // SAFETY: a function some closure had, which lives as long as its module.
        let q: &'a Proto = unsafe { &*body.proto };
        let plan: &'a Plan = &body.plan;
        if let Some(counters) = vmj::profile_counters() {
            for c in counters {
                let at = self.k64(c as u64);
                let v = self.b.ins().load(I64, mem(), at, 0);
                let v = self.b.ins().iadd_imm_s(v, 1);
                self.b.ins().store(mem(), v, at, 0);
            }
        }
        let up = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        // The callee slot: the closure, with no count of its own; a dead register of a frame
        // further out that lay there is released (the frame rules let it lie above this one).
        let old = self.b.ins().load(I64, mem(), up, 0);
        self.b.ins().store(mem(), f, up, 0);
        self.release_if_heap(old);
        // `this` and the arguments as the body takes them: a number as it is, a value moved out
        // of this frame.
        let srcs: Vec<Option<usize>> = core::iter::once(body.this).chain(body.args.iter().map(|&r| Some(r))).collect();
        let mut vals = Vec::new();
        for (j, src) in srcs.iter().enumerate() {
            let want = plan.entry.rep[j];
            let v = match *src {
                None => self.k64(Value::UNDEFINED.bits()),
                // An instance not made: undefined in the body's slot.
                Some(_) if virt.as_ref().is_some_and(|(p, _)| *p == j) => self.k64(Value::UNDEFINED.bits()),
                Some(r) if matches!(want, Rep::Int | Rep::Float | Rep::Boxed) && self.reps[r] != want => {
                    panic!("tsundere-jit: {}: an argument of an inlined call left the plan at pc {}", self.p.name, i.pc)
                }
                Some(r) => match want {
                    Rep::Int => self.b.use_var(self.vi[r]),
                    Rep::Float => self.b.use_var(self.vf[r]),
                    Rep::Boxed => self.b.use_var(self.vb[r]),
                    _ => {
                        let held = self.reps[r].in_frame();
                        assert!(held, "tsundere-jit: {}: an argument of an inlined call left the plan at pc {}", self.p.name, i.pc);
                        let v = self.bits(r);
                        let base = self.base;
                        self.store_undef(base, (8 * r) as i32);
                        v
                    }
                },
            };
            vals.push((want, v));
        }
        let handover = self.b.create_block();
        self.b.set_cold_block(handover);
        self.b.append_block_param(handover, I32);
        self.b.append_block_param(handover, I32);
        let back = self.b.create_block();
        let result = self.b.append_block_param(back, I64);
        let nb = self.b.ins().iadd_imm_s(up, 24);
        let name = format!("{} (inlined into {})", if q.name.is_empty() { "<anonymous>" } else { &q.name }, self.root.name);
        let mut ctx = self.body_ctx(q, plan, nb, BodyCtx { handover, closure: f, path: path.to_vec(), name });
        self.swap_ctx(&mut ctx);
        for (j, (want, v)) in vals.into_iter().enumerate() {
            match want {
                Rep::Int => self.b.def_var(self.vi[j], v),
                Rep::Float => self.b.def_var(self.vf[j], v),
                Rep::Boxed => self.b.def_var(self.vb[j], v),
                _ => {
                    self.set_frame(j, v);
                    self.b.def_var(self.vb[j], v);
                }
            }
        }
        if let Some((p, v)) = &virt {
            self.virt.push((*p, v.clone()));
        }
        for &r in &self.plan.invariant {
            if virt.as_ref().is_none_or(|(p, _)| *p != r) {
                self.facts[r] = Some(self.typed_fact(r));
            }
        }
        let start = if self.fuel.is_some() { self.b.create_block() } else { self.blocks[0] };
        self.coerce(0);
        self.b.ins().jump(start, &[]);
        self.blocks_of_plan(start);
        // The returns: the frame's registers released as the callee's return releases them, the
        // callee slot left with nothing in it, and the result on to the caller.
        if let Some(block) = self.ret_block {
            self.b.switch_to_block(block);
            let v = self.b.block_params(block)[0];
            let quiet = core::mem::replace(&mut self.quiet, true);
            let base = self.base;
            self.store_undef(base, -24);
            self.release_heap();
            // The instance not made goes with the frame, as the parameter's release frees it.
            if let Some((_, o)) = &virt {
                self.drop_virtual(o);
            }
            self.quiet = quiet;
            self.b.ins().jump(back, &[v.into()]);
        }
        self.swap_ctx(&mut ctx);
        // The result to R[A], whose count on the closure goes.
        self.b.switch_to_block(back);
        self.b.ins().store(mem(), result, self.base, (8 * a) as i32);
        self.decref_inline(f);
        self.prof_code();
        self.b.ins().jump(done, &[]);
        // Anything else: the frame to the interpreter, which finishes the call (`finish_inline`).
        self.b.switch_to_block(handover);
        let (r, gid) = (self.b.block_params(handover)[0], self.b.block_params(handover)[1]);
        let (count, go) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(gid, count, &[], go, &[]);
        self.b.switch_to_block(count);
        let root = self.k64(self.root as *const Proto as u64);
        self.call_fn(crate::inline_left as *const () as usize, &[I64, I32], None, &[root, gid]);
        self.b.ins().jump(go, &[]);
        self.b.switch_to_block(go);
        self.count("inlined callee finished by the VM", i.pc);
        // An instance not made, made into the parameter's slot for the interpreter, with what its
        // fields hold here; gone with the frame an exception unwinds.
        if let Some((p, o)) = &virt {
            let (make, unwound, go) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            let threw = self.b.ins().band_imm_u(r, JIT_THROW as i64);
            self.b.ins().brif(threw, unwound, &[], make, &[]);
            self.b.switch_to_block(make);
            let x = self.materialize(o);
            self.b.ins().store(mem(), x, nb, (8 * p) as i32);
            self.b.ins().jump(go, &[]);
            self.b.switch_to_block(unwound);
            self.drop_virtual(o);
            self.b.ins().jump(go, &[]);
            self.b.switch_to_block(go);
        }
        let (vm, base) = (self.vm, self.base);
        let st = self.call_fn(vmj::finish_inline as *const () as usize, &[I64, I64, I64, I32], Some(I32), &[vm, base, up, r]).unwrap();
        let (threw, got) = (self.b.create_block(), self.b.create_block());
        let raised = self.b.ins().icmp_imm_u(IntCC::Equal, st, vmj::CALL_THREW as i64);
        self.b.ins().brif(raised, threw, &[], got, &[]);
        // An exception: the frame above is gone (the unwinder released it); R[A] gives back its
        // count on the closure, as the window's slot would have, and what this frame holds above
        // R[A] is dead.
        self.b.switch_to_block(threw);
        let saved = self.reps.clone();
        let base = self.base;
        self.store_undef(base, (8 * a) as i32);
        self.decref_inline(f);
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        self.exit(i.pc, true);
        self.reps = saved;
        // The result, in the callee slot: to R[A], whose count on the closure goes.
        self.b.switch_to_block(got);
        let v = self.b.ins().load(I64, mem(), up, 0);
        self.store_undef(up, 0);
        self.b.ins().store(mem(), v, self.base, (8 * a) as i32);
        self.decref_inline(f);
        self.prof_code();
        self.b.ins().jump(done, &[]);
    }

    /// Before the VM's call of the `Call` / `CallM` `i`, its window stored: the function of its
    /// callee recorded for the site (`crate::inline::Seen`). A record that is `over` costs one
    /// test; a closure is counted, compared with the record's first, and given to `record` when it
    /// is another function while the record is not full; anything else (a native: `push` in a
    /// loop, a bound function) makes the record `over` for good (`record_other`, which notes a
    /// builtin whose read compiled code makes itself: `Plan::quick`), so that such a site pays the
    /// one test from then on (1 million `push`es: 0.7 ns a call with the closure's test, which the
    /// VM's call makes again).
    pub(super) fn record_callee(&mut self, i: &Ins) {
        let seen = crate::inline::seen(self.p, i.pc);
        let at = self.k64(seen as u64);
        let over_at = core::mem::offset_of!(crate::inline::Seen, over) as i32;
        let (look, objb, closb, other, rec, never, cont) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(rec);
        self.b.set_cold_block(never);
        let over = self.b.ins().load(I64, mem(), at, over_at);
        self.b.ins().brif(over, cont, &[], look, &[]);
        self.b.switch_to_block(look);
        let f = self.load_slot(i.a());
        let obj = self.is_object(f);
        self.b.ins().brif(obj, objb, &[], never, &[]);
        self.b.switch_to_block(objb);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
        self.b.ins().brif(closure, closb, &[], never, &[]);
        self.b.switch_to_block(closb);
        let proto = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_PROTO);
        let off = core::mem::offset_of!(crate::inline::Seen, calls) as i32;
        let calls = self.b.ins().load(I64, mem(), at, off);
        let calls = self.b.ins().iadd_imm_s(calls, 1);
        self.b.ins().store(mem(), calls, at, off);
        let first = self.b.ins().load(I64, mem(), at, core::mem::offset_of!(crate::inline::Seen, first) as i32);
        let same = self.b.ins().icmp(IntCC::Equal, proto, first);
        self.b.ins().brif(same, cont, &[], other, &[]);
        self.b.switch_to_block(other);
        self.b.ins().jump(rec, &[]);
        self.b.switch_to_block(rec);
        self.call_fn(crate::inline::record as *const () as usize, &[I64, I64], None, &[at, proto]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(never);
        self.call_fn(crate::inline::record_other as *const () as usize, &[I64, I64], None, &[at, f]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }
}
