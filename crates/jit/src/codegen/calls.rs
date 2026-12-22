//! Calls and returns: through the VM, direct calls of compiled callees, host functions by their
//! fast and raw entries, a typed function's result, the return block.

use super::*;

impl<'a> Gen<'a> {
    /// `GuardFn A` + F + body (`interp/guards.rs`): R[A] an object, a closure, whose proto is the
    /// module's function F (an address known here), jumps to the inlined body; anything else goes
    /// on to the call as written. Both edges have the state as it was. Every third pass in the
    /// fuel mode goes on to the call (`guard`).
    pub(super) fn guard_fn(&mut self, i: &Ins) {
        let q = vmj::module_proto(self.p, self.p.code[i.pc + 1] as usize);
        let f = self.bits(i.a());
        let (objb, closb, hitb, missb) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(f);
        self.b.ins().brif(obj, objb, &[], missb, &[]);
        self.b.switch_to_block(objb);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
        self.b.ins().brif(closure, closb, &[], missb, &[]);
        self.b.switch_to_block(closb);
        let p = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_PROTO);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, p, q as i64);
        let same = self.guard(same);
        self.b.ins().brif(same, hitb, &[], missb, &[]);
        let (fall, taken) = self.succs();
        self.b.switch_to_block(hitb);
        self.goto(taken);
        self.b.switch_to_block(missb);
        self.goto(fall);
    }

    /// `GuardGetter A` + atom, cache, F, body (`interp/guards.rs`; a step with a jump to the plan:
    /// it reads R[A] and writes no register): the site's own cache inline, as `guard_getter` reads
    /// it (R[A] a plain object of the cached shape, under the prototype epoch the cache was proved
    /// under; the accessor pair read from the cached address, its getter a closure of the module's
    /// function F: the inlined body), anything else the handler's as a step (the shared cache, the
    /// lookup, which fill the caches).
    pub(super) fn guard_getter(&mut self, i: &Ins, edges: &Edges) {
        let e = plan::effects(i.w);
        self.spill_for(&e);
        let len = opcode::len(Op::GuardGetter);
        let q = vmj::module_proto(self.p, self.p.code[i.pc + len - 2] as usize);
        let x = self.peek_bits(i.a());
        let pcp = self.code_at(i.pc);
        let (objb, shapeb, epochb, pairb, closb, protob, slow, fb, tb) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        self.b.set_cold_block(slow);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::OBJECT as i64);
        self.b.ins().brif(plain, shapeb, &[], slow, &[]);
        self.b.switch_to_block(shapeb);
        let same = self.same_shape(xp, pcp, 2);
        self.b.ins().brif(same, epochb, &[], slow, &[]);
        self.b.switch_to_block(epochb);
        let epoch = self.b.ins().load(I32, raw(), pcp, 4 * (opcode::len(Op::GetProp) as i32 - 1));
        let now = self.k64(vmj::proto_epoch() as u64);
        let now = self.b.ins().load(I32, mem(), now, 0);
        let fresh = self.b.ins().icmp(IntCC::Equal, epoch, now);
        self.b.ins().brif(fresh, pairb, &[], slow, &[]);
        // The pair at the cached address, as it is now (a getter replaced in place is seen).
        self.b.switch_to_block(pairb);
        let at = self.b.ins().load(I64, raw(), pcp, 16);
        let pair = self.b.ins().load(I64, mem(), at, 0);
        let pp = self.ptr(pair);
        let get = self.b.ins().load(I64, mem(), pp, layout::ACCESSOR_GET);
        let is_obj = self.is_object(get);
        self.b.ins().brif(is_obj, closb, &[], fb, &[]);
        self.b.switch_to_block(closb);
        let gp = self.ptr(get);
        let kind = self.b.ins().uload8(I32, mem(), gp, layout::KIND);
        let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
        self.b.ins().brif(closure, protob, &[], fb, &[]);
        self.b.switch_to_block(protob);
        let p = self.b.ins().load(I64, mem(), gp, layout::CLOSURE_PROTO);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, p, q as i64);
        self.b.ins().brif(same, tb, &[], fb, &[]);

        self.b.switch_to_block(slow);
        let r = self.step_call(i);
        let at_next = self.b.ins().icmp_imm_u(IntCC::Equal, r, i.next() as i64);
        self.b.ins().brif(at_next, fb, &[], tb, &[]);

        self.vm_wrote(&e);
        self.init = edges.0.init.clone();
        self.some = edges.0.some.clone();
        let (fall, taken) = self.succs();
        self.b.switch_to_block(fb);
        self.goto(fall);
        self.b.switch_to_block(tb);
        self.goto(taken);
    }

    /// `Ret A` / `RetUndef` made here (`JIT_DONE`): the result (R[A], whose count moves out of the
    /// frame when the frame holds it; undefined) is written over the callee in its slot, whose count
    /// is the caller's to give back (the VM's, or none: a direct call's), and the registers compiled
    /// code may have left a heap value in (`Plan::heap`: `this` and the parameters among them) are
    /// released, as `op_ret` releases them; the rest of the window is the caller's
    /// (`calls::release_window`). Each return jumps to the one block that does it
    /// (`fill_ret_block`), with its result and its index: up to `ret_inline()` such registers
    /// inline there, more through the VM's loop over them (`vmj::release_mask`; `release_list` past register 63).
    pub(super) fn ret_done(&mut self, i: &Ins) {
        let v = if i.class == Class::Ret {
            let a = i.a();
            let v = self.bits(a);
            if self.reps[a].in_frame() {
                let undef = self.k64(Value::UNDEFINED.bits());
                self.b.ins().store(mem(), undef, self.base, (8 * a) as i32);
            } else if self.reps[a] == Rep::Borrowed {
                // The result's own count, which the caller takes.
                self.incref_if_heap(v);
            }
            v
        } else {
            self.k64(Value::UNDEFINED.bits())
        };
        let pc = self.k32((i.pc as u32 | tsundere_core::object::JIT_DONE) as i64);
        let block = match self.ret_block {
            Some(b) => b,
            None => {
                let b = self.b.create_block();
                // Laid out after the function's other code: it runs once per call, and in
                // the middle of the code it moves the loops (`intloop`'s, by 14 % of its cycles).
                // A body's return is its caller's way on (`inline.rs`).
                if self.inl.is_none() {
                    self.b.set_cold_block(b);
                }
                self.b.append_block_param(b, I64);
                self.b.append_block_param(b, I32);
                self.ret_block = Some(b);
                b
            }
        };
        self.b.ins().jump(block, &[v.into(), pc.into()]);
    }

    /// The returns' block (`ret_done`), once every return jumps to it: the result in the callee
    /// slot, the registers released, then the return. The result is stored first: what computes it
    /// then runs before the releases, so nothing it reads lives across their calls of the VM (in a
    /// small function, that kept its parameters in registers the function had to save and restore).
    pub(super) fn fill_ret_block(&mut self) {
        let Some(block) = self.ret_block else { return };
        self.b.switch_to_block(block);
        let (v, pc) = (self.b.block_params(block)[0], self.b.block_params(block)[1]);
        // No register is uncounted here (a return's result got its count where it was made:
        // `ret_done`), whatever the last instruction generated left in `reps`.
        self.quiet = true;
        self.b.ins().store(mem(), v, self.base, -24);
        self.release_heap();
        self.b.ins().return_(&[pc]);
    }

    /// What a return releases (`fill_ret_block`): the registers compiled code may have left a heap
    /// value in (`Plan::heap`), each left undefined.
    pub(super) fn release_heap(&mut self) {
        let regs: Vec<usize> = (0..self.reps.len()).filter(|&r| self.plan.heap.has(r)).collect();
        if regs.len() <= ret_inline() {
            for r in regs {
                let x = self.load_slot(r);
                let heap = self.is_heap(x);
                let (rel, cont) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(heap, rel, &[], cont, &[]);
                self.b.switch_to_block(rel);
                let undef = self.k64(Value::UNDEFINED.bits());
                self.b.ins().store(mem(), undef, self.base, (8 * r) as i32);
                self.decref_inline(x);
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
            }
        } else if regs.iter().all(|&r| r < 64) {
            let mask = self.k64(regs.iter().fold(0u64, |m, &r| m | 1 << r));
            let base = self.base;
            self.call_fn(vmj::release_mask as *const () as usize, &[I64, I64], None, &[base, mask]);
        } else {
            // The list lives as long as the code (a compiled function is never freed).
            let list: &'static [u8] = Box::leak(regs.iter().map(|&r| r as u8).collect::<Vec<u8>>().into_boxed_slice());
            let (at, n) = (self.k64(list.as_ptr() as u64), self.k64(list.len() as u64));
            let base = self.base;
            self.call_fn(vmj::release_list as *const () as usize, &[I64, I64, I64], None, &[base, at, n]);
        }
    }

    /// `decref` of a heap value inline: its cell is freed by the VM when this was its last count.
    pub(super) fn decref_inline(&mut self, v: ir::Value) {
        let p = self.ptr(v);
        let rc = self.b.ins().load(I32, mem(), p, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, -1);
        self.b.ins().store(mem(), rc, p, layout::RC);
        let (freeb, cont) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(freeb);
        self.b.ins().brif(rc, cont, &[], freeb, &[]);
        self.b.switch_to_block(freeb);
        self.call_fn(vmj::free as *const () as usize, &[I64], None, &[v]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// The call of the closure at `fp` (R[A]'s cell) on the window at R[A], which the frame holds:
    /// its compiled code entered from here, and its return at a `Ret` / `RetUndef` made here as
    /// `op_ret` makes it (the callee's registers released, the result in R[A], the count on the
    /// callee given back). It needs the closure to have compiled code, every parameter given (no
    /// default to fill, no rest to gather: `calls::fill_missing`), room for its registers on the
    /// register stack and on the native stack as `vmj::call` does (`NATIVE_RESERVE`); else `slow`,
    /// where nothing has been done yet. `undef_this`: `Call`'s `this`. What the callee's code
    /// leaves to the interpreter, and what it raises, the VM finishes (`vmj::finish`). The call's
    /// status: `CALL_DONE` or `CALL_THREW`.
    pub(super) fn direct_call(&mut self, i: &Ins, fp: ir::Value, pcp: ir::Value, undef_this: bool, slow: Block) -> ir::Value {
        let (a, nargs) = (i.a(), i.b());
        let next = |s: &mut Self, ok: ir::Value| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], slow, &[]);
            s.b.switch_to_block(b);
        };
        let entry = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_DIRECT);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, entry, 0);
        let some = self.guard(some);
        next(self, some);
        let nparams = self.b.ins().uload8(I32, mem(), fp, layout::HDR_A);
        let given = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, nparams, nargs as i64);
        next(self, given);
        let nregs = self.b.ins().uload8(I64, mem(), fp, layout::HDR_B);
        let nb = self.b.ins().iadd_imm_s(self.base, 8 * (a as i64 + 3));
        let size = self.b.ins().ishl_imm_u(nregs, 3);
        let top = self.b.ins().iadd(nb, size);
        let end = self.b.ins().load(I64, mem(), self.vm, layout::VM_STACK_END);
        let fits = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, top, end);
        next(self, fits);
        let sp = self.b.ins().get_stack_pointer(I64);
        let at = self.k64(vmj::stack_limit_at() as u64);
        let limit = self.b.ins().load(I64, mem(), at, 0);
        let limit = self.b.ins().iadd_imm_s(limit, vmj::STACK_RESERVE as i64);
        let room = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, sp, limit);
        next(self, room);
        // The window's links (raw pointers) and, for `Call`, its `this`.
        let ret = self.k64(vmj::jit_ret() as u64);
        self.set_frame(a + 1, ret);
        let base = self.base;
        self.set_frame(a + 2, base);
        if undef_this {
            let u = self.k64(Value::UNDEFINED.bits());
            self.set_frame(a + 3, u);
        }
        let mut sig = Signature::new(self.call_conv);
        sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
        sig.returns.push(AbiParam::new(I32));
        let sig = self.b.import_signature(sig);
        let vm = self.vm;
        let call = self.b.ins().call_indirect(sig, entry, &[nb, vm]);
        self.prof_code();
        let r = self.b.inst_results(call)[0];
        // The callee's code stopped at its return: the return, here.
        let (retb, done) = (self.b.create_block(), self.b.create_block());
        let finb = self.b.create_block();
        self.b.set_cold_block(finb);
        let status = self.b.append_block_param(done, I32);
        // It made its return itself (`JIT_DONE`): its slots past its parameters that are this
        // frame's registers (dead after the call) or arguments past its parameters are released here
        // (`calls::release_window`).
        let ownb = self.b.create_block();
        let returned = self.b.ins().band_imm_u(r, JIT_DONE as i64);
        let notdone = self.b.create_block();
        // `JIT_LEAVE` (nothing done) has `JIT_DONE`'s bit: the VM runs the constructor (`finish`).
        let left = self.b.ins().icmp_imm_u(IntCC::Equal, r, tsundere_core::object::JIT_LEAVE as i64);
        let own = self.b.create_block();
        self.b.ins().brif(left, finb, &[], own, &[]);
        self.b.switch_to_block(own);
        self.b.ins().brif(returned, ownb, &[], notdone, &[]);
        self.b.switch_to_block(ownb);
        {
            let nparams64 = self.b.ins().uextend(I64, nparams);
            let from = self.b.ins().iadd_imm_s(nparams64, 1);
            // The caller's registers the callee's frame overlaps: up to its own `nregs`.
            let room = self.reps.len().saturating_sub(a + 3) as i64;
            let k = self.k64(room as u64);
            let own = self.b.ins().umin(nregs, k);
            let extra = self.k64(1 + nargs as u64);
            let extra = self.b.ins().umin(extra, nregs);
            let end = self.b.ins().umax(own, extra);
            let (head, body, rel, out) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
            let j = self.b.append_block_param(head, I64);
            self.b.ins().jump(head, &[from.into()]);
            self.b.switch_to_block(head);
            let more = self.b.ins().icmp(IntCC::UnsignedLessThan, j, end);
            self.b.ins().brif(more, body, &[], out, &[]);
            self.b.switch_to_block(body);
            let off = self.b.ins().ishl_imm_u(j, 3);
            let at = self.b.ins().iadd(nb, off);
            let x = self.b.ins().load(I64, mem(), at, 0);
            let j1 = self.b.ins().iadd_imm_s(j, 1);
            let heap = self.is_heap(x);
            self.b.ins().brif(heap, rel, &[], head, &[j1.into()]);
            self.b.switch_to_block(rel);
            let u = self.k64(Value::UNDEFINED.bits());
            self.b.ins().store(mem(), u, at, 0);
            self.decref_inline(x);
            self.b.ins().jump(head, &[j1.into()]);
            self.b.switch_to_block(out);
            // The slot's count on the callee, which its return left to the caller (`JIT_DONE`).
            let f = self.object_value(fp);
            self.decref_inline(f);
            let d = self.k32(vmj::CALL_DONE as i64);
            self.b.ins().jump(done, &[d.into()]);
        }
        self.b.switch_to_block(notdone);
        let code = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_CODE);
        let thrown = self.b.ins().band_imm_u(r, JIT_THROW as i64);
        let ok = self.b.ins().icmp_imm_u(IntCC::Equal, thrown, 0);
        let atb = self.b.create_block();
        self.b.ins().brif(ok, atb, &[], finb, &[]);
        self.b.switch_to_block(atb);
        let r64 = self.b.ins().uextend(I64, r);
        let off = self.b.ins().ishl_imm_u(r64, 2);
        let wat = self.b.ins().iadd(code, off);
        let w = self.b.ins().load(I32, raw(), wat, 0);
        let op = self.b.ins().band_imm_u(w, 0xff);
        let is_ret = self.b.ins().icmp_imm_u(IntCC::Equal, op, vmj::ops::RET as i64);
        let is_undef = self.b.ins().icmp_imm_u(IntCC::Equal, op, vmj::ops::RET_UNDEF as i64);
        let (retv, undefb) = (self.b.create_block(), self.b.create_block());
        let result = self.b.append_block_param(retb, I64);
        let maybe = self.b.create_block();
        self.b.ins().brif(is_ret, retv, &[], maybe, &[]);
        self.b.switch_to_block(maybe);
        self.b.ins().brif(is_undef, undefb, &[], finb, &[]);
        self.b.switch_to_block(undefb);
        let u = self.k64(Value::UNDEFINED.bits());
        self.b.ins().jump(retb, &[u.into()]);
        // `Ret A`: R[A] of the callee leaves with its count.
        self.b.switch_to_block(retv);
        let ra = self.b.ins().ushr_imm_u(w, 8);
        let ra = self.b.ins().band_imm_u(ra, 0xff);
        let ra = self.b.ins().uextend(I64, ra);
        let off = self.b.ins().ishl_imm_u(ra, 3);
        let slot = self.b.ins().iadd(nb, off);
        let v = self.b.ins().load(I64, mem(), slot, 0);
        let u = self.k64(Value::UNDEFINED.bits());
        self.b.ins().store(mem(), u, slot, 0);
        self.b.ins().jump(retb, &[v.into()]);
        // The callee's registers released, as `ret` releases them.
        self.b.switch_to_block(retb);
        let (head, body, rel, out) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let j = self.b.append_block_param(head, I64);
        let zero = self.k64(0);
        self.b.ins().jump(head, &[zero.into()]);
        self.b.switch_to_block(head);
        let more = self.b.ins().icmp(IntCC::UnsignedLessThan, j, nregs);
        self.b.ins().brif(more, body, &[], out, &[]);
        self.b.switch_to_block(body);
        let off = self.b.ins().ishl_imm_u(j, 3);
        let at = self.b.ins().iadd(nb, off);
        let x = self.b.ins().load(I64, mem(), at, 0);
        let j1 = self.b.ins().iadd_imm_s(j, 1);
        let heap = self.is_heap(x);
        self.b.ins().brif(heap, rel, &[], head, &[j1.into()]);
        self.b.switch_to_block(rel);
        let u = self.k64(Value::UNDEFINED.bits());
        self.b.ins().store(mem(), u, at, 0);
        self.decref_inline(x);
        self.b.ins().jump(head, &[j1.into()]);
        self.b.switch_to_block(out);
        // The result replaces the callee, whose count goes.
        let callee = self.load_slot(a);
        self.b.ins().store(mem(), result, self.base, (8 * a) as i32);
        self.decref_inline(callee);
        let d = self.k32(vmj::CALL_DONE as i64);
        self.b.ins().jump(done, &[d.into()]);
        // Anything else: the VM.
        self.b.switch_to_block(finb);
        let (vm, base) = (self.vm, self.base);
        let st = self.call_fn(vmj::finish as *const () as usize, &[I64, I64, I64, I32], Some(I32), &[vm, base, pcp, r]).unwrap();
        self.b.ins().jump(done, &[st.into()]);
        self.b.switch_to_block(done);
        status
    }

    /// `Call` / `CallM` / `New` / `NewSelf`: the window stored, then the VM's call
    /// (`vmj::call`, `vmj::construct`), which leaves the result in R[A]. Everything above R[A]
    /// is dead after it. A call in `Plan::direct` (every `Call`, `CallM`, `CallT` but those of a
    /// `Math` function or a typed array's builtin) is made on a frame above this function's
    /// registers instead (`call_up`).
    pub(super) fn call(&mut self, i: &Ins) {
        if let Some(d) = self.plan.direct.get(&i.pc).copied() {
            return self.call_up(i, d);
        }
        let a = i.a();
        let nregs = self.reps.len();
        let intrinsic = self.plan.intrinsics.get(&i.pc).copied();
        let done = intrinsic.map(|m| {
            let (done, generic) = (self.b.create_block(), self.b.create_block());
            let before = self.reps.clone();
            self.intrinsic(i, m, done, generic);
            self.reps = before;
            self.b.switch_to_block(generic);
            done
        });
        for r in a..(a + 4 + plan::call_args(i.w, self.p)).min(nregs) {
            self.spill(r);
        }
        if i.class == Class::New {
            self.spill(i.c());
        }
        self.count("call", i.pc);
        let f = if i.class == Class::New { vmj::construct as *const () as usize } else { vmj::call as *const () as usize };
        let pcp = self.code_at(i.pc);
        // A typed array's builtin in a form of its own (`plan::natives`): what it gives, or on to
        // the call.
        let native = self.plan.natives.get(&i.pc).copied().map(|call| {
            let (generic, after) = (self.b.create_block(), self.b.create_block());
            let status = self.b.append_block_param(after, I32);
            let done = self.native_call(i, call, generic);
            self.b.ins().jump(after, &[done.into()]);
            self.b.switch_to_block(generic);
            (after, status)
        });
        let (vm, base) = (self.vm, self.base);
        // `new` makes its instance inline (`new_inline`) and enters the constructor itself
        // (`direct_call`).
        let r = if i.op() == Op::NewSelf {
            let (generic, after) = (self.b.create_block(), self.b.create_block());
            let status = self.b.append_block_param(after, I32);
            let r = self.new_inline(i, pcp, generic);
            self.b.ins().jump(after, &[r.into()]);
            self.b.switch_to_block(generic);
            let r = self.call_fn(f, &[I64, I64, I64], Some(I32), &[vm, base, pcp]).unwrap();
            self.b.ins().jump(after, &[r.into()]);
            self.b.switch_to_block(after);
            status
        } else {
            self.call_fn(f, &[I64, I64, I64], Some(I32), &[vm, base, pcp]).unwrap()
        };
        let r = match native {
            Some((after, status)) => {
                self.b.ins().jump(after, &[r.into()]);
                self.b.switch_to_block(after);
                status
            }
            None => r,
        };
        // An exception: the callee's window is gone (the unwinder released it), so what the
        // frame holds above R[A] is the VM's.
        let before = self.reps.clone();
        for r in a + 1..nregs {
            self.reps[r] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, r, vmj::CALL_THREW as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = before;
        let left = self.b.ins().icmp_imm_u(IntCC::Equal, r, vmj::CALL_LEAVE as i64);
        self.exit_if(left, i.pc, false);
        if let Some(done) = done {
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(done);
        }
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        if i.class == Class::New {
            self.reps[i.c()] = Rep::Frame;
        }
    }

    /// A call compiled code may make itself ("Calls", in the crate's docs): the callee's compiled
    /// code entered from here, on a frame above this function's registers, when the guard holds
    /// (`direct`); else the VM's call of the window the bytecode has (`vmj::call`). R[A] holds the
    /// result after either as the VM's call leaves it (in the frame), or a typed function's result
    /// as its type (`Ins::call_ret`).
    pub(super) fn call_up(&mut self, i: &Ins, d: Direct) {
        let (a, n) = (i.a(), plan::call_args(i.w, self.p));
        let nregs = self.reps.len();
        let typed = i.call_ret;
        let (done, generic) = (self.b.create_block(), self.b.create_block());
        if let Some(t) = typed {
            self.b.append_block_param(done, if t == Ty::F64 { F64 } else { I32 });
        }
        let before = self.reps.clone();
        if let Some(t) = d.host
            && let Some(fast) = t.fast
            && a + 4 + n <= nregs
        {
            // A host function the module imports, read from its slot in this block (`plan::Direct`):
            // what R[A] holds once it holds an object, so one test and its fast entry.
            let f = self.bits(a);
            let obj = self.is_object(f);
            let obj = self.guard(obj);
            let hb = self.b.create_block();
            self.b.ins().brif(obj, hb, &[], generic, &[]);
            self.b.switch_to_block(hb);
            let r = self.host_fast(i, a, n, fast as usize, t.data, generic);
            // The result to R[A], whose count on the callee goes (an object: no test).
            let f = self.load_slot(a);
            self.b.ins().store(mem(), r, self.base, (8 * a) as i32);
            self.decref_inline(f);
            self.b.ins().jump(done, &[]);
        } else if let Some(&mark) = self.plan.quick.get(&i.pc) {
            // A builtin whose read is made here (`quick_call`); any other callee, or a receiver it
            // does not read, is the VM's call, with the uncounted registers as they are (the call
            // keeps them, `call_fn`): no direct entry, no host function's (each moves or lends
            // what the window holds, which they take to be counted).
            self.quick_call(i, mark, done, generic);
        } else {
            // The callees compiled here, each behind a test of the closure's function; any other
            // callee goes on below (`inline.rs`).
            let plan: &'a Plan = self.plan;
            if let Some(site) = plan.inlines.get(&i.pc) {
                let rest = self.b.create_block();
                self.inline_site(i, site, done, rest);
                self.reps = before.clone();
                self.b.switch_to_block(rest);
            }
            // A host function's fast entry, called from here (`host_call`), at a site that enters
            // no callee directly; else the VM's call, on the window where the bytecode has it.
            let host = (typed.is_none() && i.op() != Op::CallT && a + 4 + n <= nregs).then(|| self.b.create_block());
            if typed.is_none() && d.callee.is_none() && !inline_calls() {
                // A callee known only where the call runs (a method, a value called): the VM's
                // call, which enters the callee's compiled code itself, or a host function's fast
                // entry (`vmj::call`). The same guards, frame and returns made here took a
                // kilobyte at every such site for a fifth of the call's time ("Calls").
                self.b.ins().jump(generic, &[]);
            } else {
                self.direct(i, d, generic, done, host);
                if let Some(hb) = host {
                    self.reps = before.clone();
                    self.b.switch_to_block(hb);
                    self.host_call(i, a, n, done, generic);
                }
            }
        }
        self.reps = before.clone();
        self.b.switch_to_block(generic);
        for r in a..(a + 4 + n).min(nregs) {
            self.spill(r);
        }
        self.count("call", i.pc);
        if self.plan.record.contains(&i.pc) {
            self.record_callee(i);
        }
        let (vm, base, pcp) = (self.vm, self.base, self.code_at(i.pc));
        let st = self.call_fn(vmj::call as *const () as usize, &[I64, I64, I64], Some(I32), &[vm, base, pcp]).unwrap();
        // An exception: the callee's window is gone (the unwinder released it), so what the
        // frame holds above R[A] is the VM's. Nothing done (the native stack is low): the
        // interpreter makes the call.
        for r in a + 1..nregs {
            self.reps[r] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, st, vmj::CALL_THREW as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = before;
        let left = self.b.ins().icmp_imm_u(IntCC::Equal, st, vmj::CALL_LEAVE as i64);
        self.exit_if(left, i.pc, false);
        match typed {
            Some(t) => {
                let v = self.load_slot(a);
                let x = if t == Ty::F64 { self.b.ins().bitcast(F64, MemFlagsData::new(), v) } else { self.b.ins().ireduce(I32, v) };
                self.b.ins().jump(done, &[x.into()]);
            }
            None => {
                self.b.ins().jump(done, &[]);
            }
        }
        self.b.switch_to_block(done);
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        if let Some(t) = typed {
            let x = self.b.block_params(done)[0];
            self.set(a, if t == Ty::F64 { Rep::Float } else { Rep::Int }, x);
        }
    }

    /// The `CallM` `i` of the builtin of the mark `mark` (`Plan::quick`: `Map.prototype.get`,
    /// `has`, `Set.prototype.has`; docs/jit.md, "Reads of a map"), its read of the receiver's table
    /// made here: R[A] a native of that mark with no host function, as the VM's `call` tests it
    /// (the function object itself: a replaced method, a subclass's override, a bound or proxied
    /// function are another callee), then the VM's read (`vmj::quick_fn`) of `this` and the key
    /// (undefined with no argument) as values, which runs no code of the program and releases
    /// nothing. Its answer, owned, goes to R[A] (the count of what the slot held given back, inline
    /// but for the last: `drop_count`), and on to `done`, the window dead as after the call; the
    /// window's slots keep what they held (counted values, which a later write or the return
    /// releases: `Plan::heap`). Another callee, or a receiver the builtin does not read (another
    /// object, a proxy, a primitive: the VM's read says so), goes on to `miss`, the call as
    /// written, with nothing done and the state as it was. Every third test in the fuel mode goes
    /// there too.
    pub(super) fn quick_call(&mut self, i: &Ins, mark: u8, done: Block, miss: Block) {
        let (a, nregs) = (i.a(), self.reps.len());
        let read = vmj::quick_fn(mark).expect("a mark the plan takes");
        let next = |s: &mut Self, ok: ir::Value| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], miss, &[]);
            s.b.switch_to_block(b);
        };
        let f = self.bits(a);
        let obj = self.is_object(f);
        next(self, obj);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let native = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::NATIVE as i64);
        next(self, native);
        let c = self.b.ins().uload8(I32, mem(), fp, layout::HDR_C);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, c, mark as i64);
        next(self, same);
        let host = self.b.ins().load(I64, mem(), fp, layout::NATIVE_HOST);
        let builtin = self.b.ins().icmp_imm_u(IntCC::Equal, host, 0);
        let builtin = self.guard(builtin);
        next(self, builtin);
        let this = self.bits(a + 3);
        let key = if i.b() > 0 { self.bits(a + 4) } else { self.k64(Value::UNDEFINED.bits()) };
        let r = self.call_fn(read, &[I64, I64], Some(I64), &[this, key]).unwrap();
        let other = self.b.ins().icmp_imm_u(IntCC::Equal, r, vmj::QUICK_NONE as i64);
        let hit = self.b.create_block();
        self.b.ins().brif(other, miss, &[], hit, &[]);
        self.b.switch_to_block(hit);
        // Nothing above R[A] is read again; R[A] is the frame's from here, so that the release
        // below keeps none of them (`call_fn`) over the answer.
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        let old = self.load_slot(a);
        self.b.ins().store(mem(), r, self.base, (8 * a) as i32);
        self.drop_count(old, i.pc);
        self.b.ins().jump(done, &[]);
    }

    /// A call of a host function by its fast entry (`host::FastCall`, "Calls of host functions" in
    /// the crate's docs), made here: when R[A] is a native whose `HostFn` has a fast entry, the
    /// entry is called with the B arguments as they are (it converts them itself, and calls the
    /// ordinary path for what it does not take; it makes the VM enterable itself, so this code
    /// does not touch the VM: one value fewer for the function's registers): the function may call
    /// back into JS, make values, throw. The result replaces the callee in R[A], whose count on it
    /// goes (R[A] holds one for the whole call), and on to `done`; an exception leaves with
    /// `JIT_THROW` at the call, R[A] still the callee's, as after the VM's call. Anything else goes
    /// on to `generic`, the VM's call, with nothing done; it makes the site `SITE_VM`, which the
    /// direct guard sends there at once from then on (every third pass in the fuel mode goes there
    /// too, and marks nothing). Only a `SITE_NEVER` site comes here (`direct`): one that has
    /// entered a callee directly keeps that entry.
    ///
    /// The arguments are lent, not moved: their bits are stored above this function's registers
    /// (as a direct call's frame is, with plain stores, once the slots hold nothing to release:
    /// `clear_above`), not in the window, which is dead after the call (nothing above R[A] is
    /// read before it is written) and so is not stored at all. A slot there that got a value which
    /// may be a heap value (a register the frame holds) is given undefined back after the call. Room for them on the register stack, and on
    /// the native stack, is the function's entry's test: a call in `Plan::direct` is made in a
    /// function that tests both for its direct calls.
    pub(super) fn host_call(&mut self, i: &Ins, a: usize, n: usize, done: Block, generic: Block) {
        let nregs = self.reps.len();
        // Every way to the VM's call but the fuel's marks the site `SITE_VM` (`no_fast`).
        let no_fast = self.b.create_block();
        self.b.set_cold_block(no_fast);
        let next = |s: &mut Self, ok: ir::Value, to: Block| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], to, &[]);
            s.b.switch_to_block(b);
        };
        let f = self.bits(a);
        let obj = self.is_object(f);
        next(self, obj, no_fast);
        let p = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), p, layout::KIND);
        let native = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::NATIVE as i64);
        next(self, native, no_fast);
        let host = self.b.ins().load(I64, mem(), p, layout::NATIVE_HOST);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, host, 0);
        next(self, some, no_fast);
        let fast = self.b.ins().load(I64, mem(), host, layout::HOSTFN_FAST);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, fast, 0);
        next(self, some, no_fast);
        let forced = self.guard_forced();
        next(self, forced, generic);
        self.count("host function's fast entry", i.pc);
        if let Some(hook) = vmj::native_hook() {
            let vm = self.vm;
            self.call_fn(hook as usize, &[I64], None, &[vm]);
        }
        let data = self.b.ins().load(I64, mem(), host, layout::HOSTFN_DATA);
        // The arguments above the registers, lent. What reading them does to the representations
        // (a register loaded from the frame) is this branch's: the VM's call starts from before.
        let before = self.reps.clone();
        let argv = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        let offs: Vec<i32> = (0..n).map(|j| (8 * j) as i32).collect();
        self.clear_above(argv, &offs, n, generic);
        let mut lent = Vec::new();
        for j in 0..n {
            let r = a + 4 + j;
            let heap = !matches!(self.reps[r], Rep::Int | Rep::Float | Rep::Boxed);
            let v = self.bits(r);
            self.b.ins().store(mem(), v, argv, (8 * j) as i32);
            if heap {
                lent.push(j);
            }
        }
        let argc = self.k64(n as u64);
        let mut sig = Signature::new(self.call_conv);
        sig.params.extend([AbiParam::new(I64), AbiParam::new(I64), AbiParam::new(I64)]);
        sig.returns.push(AbiParam::new(I64));
        let sig = self.b.import_signature(sig);
        self.prof_put(0, vmj::PROF_HOST);
        let call = self.b.ins().call_indirect(sig, fast, &[data, argv, argc]);
        self.prof_code();
        let r = self.b.inst_results(call)[0];
        // What the call needs after it is made again from the frame's base (R[A] still holds the
        // callee): fewer values live across it, more registers for the rest of the function.
        let argv = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        for j in lent {
            self.store_undef(argv, (8 * j) as i32);
        }
        let f = self.load_slot(a);
        // An exception: what the frame holds above R[A] is the VM's, as after its call.
        let saved = self.reps.clone();
        for reg in a + 1..nregs {
            self.reps[reg] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, r, Value::EXCEPTION.bits() as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = saved;
        // The result to R[A], whose count on the callee goes (an object: no test).
        self.b.ins().store(mem(), r, self.base, (8 * a) as i32);
        self.decref_inline(f);
        self.b.ins().jump(done, &[]);
        self.reps = before;
        // Another callee: the site goes to the VM's call from now on (`SITE_VM`).
        self.b.switch_to_block(no_fast);
        let site = self.sites[&i.pc];
        let at = self.k64(site as u64);
        let vm_seen = self.k64(vmj::SITE_VM as u64);
        self.b.ins().store(mem(), vm_seen, at, core::mem::offset_of!(vmj::Site, seen) as i32);
        self.b.ins().jump(generic, &[]);
    }

    /// The call of a host function's fast entry (`fast`, with its `data`) known when this function
    /// is compiled, on the `n` arguments of the window at R[A] lent above this function's registers
    /// (as `host_call` lends them: `clear_above` first, which may go to `generic` with nothing
    /// done): the result's bits (owned). An exception leaves with `JIT_THROW` at the call, what
    /// the frame holds above R[A] the VM's. `stats` and `profile` builds call the VM's hook first.
    pub(super) fn host_fast(&mut self, i: &Ins, a: usize, n: usize, fast: usize, data: usize, generic: Block) -> ir::Value {
        let nregs = self.reps.len();
        self.count("host import's fast entry", i.pc);
        if let Some(hook) = vmj::native_hook() {
            let vm = self.vm;
            self.call_fn(hook as usize, &[I64], None, &[vm]);
        }
        let argv = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        let offs: Vec<i32> = (0..n).map(|j| (8 * j) as i32).collect();
        self.clear_above(argv, &offs, n, generic);
        let mut lent = Vec::new();
        for j in 0..n {
            let r = a + 4 + j;
            let heap = !matches!(self.reps[r], Rep::Int | Rep::Float | Rep::Boxed);
            let v = self.bits(r);
            self.b.ins().store(mem(), v, argv, (8 * j) as i32);
            if heap {
                lent.push(j);
            }
        }
        let (data, argc) = (self.k64(data as u64), self.k64(n as u64));
        let r = self.call_fn(fast, &[I64, I64, I64], Some(I64), &[data, argv, argc]).unwrap();
        let argv = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        for j in lent {
            self.store_undef(argv, (8 * j) as i32);
        }
        let saved = self.reps.clone();
        for reg in a + 1..nregs {
            self.reps[reg] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, r, Value::EXCEPTION.bits() as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = saved;
        r
    }

    /// `CallI` (docs/host-imports.md, "Calls"): a host function the module imports, called with
    /// its arguments in their representations. The function its slot holds is known now
    /// (`vmj::import_target`): the slot holds it from the link on, or undefined once its context
    /// is freed, so the one test of the slot for an object is the guard, and its fast entry and
    /// data are constants (`host_fast`; a typed register's bits are the number the entry takes).
    /// The result is held as `rep` says (a double, an int32: a number of the other form is
    /// converted inline, anything else is `vmj::calli_result`'s TypeError; a value goes to the
    /// frame). Anything else (no function now, one with no fast entry, the fuel's every third
    /// pass) runs the instruction's handler, a step, with the arguments stored.
    pub(super) fn call_import(&mut self, i: &Ins, n: usize, rep: u8) {
        let a = i.a();
        let nregs = self.reps.len();
        let (done, generic) = (self.b.create_block(), self.b.create_block());
        let ty = match rep {
            1 => Some(F64),
            2 => Some(I32),
            _ => None,
        };
        if let Some(t) = ty {
            self.b.append_block_param(done, t);
        }
        let before = self.reps.clone();
        let target = vmj::import_target(self.p, opcode::bx(i.w));
        // SAFETY: a host function's signature lives as long as the function, which the slot holds
        // whenever it holds an object.
        let raw = target.and_then(|t| (!t.signature.is_null()).then(|| unsafe { &*t.signature })).filter(|s| !s.raw.is_null() && !raw_off());
        let fast = target.and_then(|t| t.fast).filter(|_| a + 4 + n <= nregs);
        if let Some(tg) = target
            && (raw.is_some() || fast.is_some())
        {
            let at = self.k64(unsafe { self.slots.add(opcode::bx(i.w)) } as u64);
            let f = self.b.ins().load(I64, mem(), at, 0);
            let obj = self.is_object(f);
            let obj = self.guard(obj);
            let hb = self.b.create_block();
            self.b.ins().brif(obj, hb, &[], generic, &[]);
            self.b.switch_to_block(hb);
            // The raw entry, its numbers unboxed; else the fast entry on the boxed window.
            let unboxed = match raw {
                Some(sig) => self.raw_import(i, n, rep, sig, tg.data),
                None => None,
            };
            match (unboxed, ty) {
                (Some(x), Some(_)) => {
                    self.b.ins().jump(done, &[x.into()]);
                }
                (Some(v), None) => {
                    self.set_frame(a, v);
                    self.b.ins().jump(done, &[]);
                }
                (None, _) if fast.is_none() => {
                    self.b.ins().jump(generic, &[]);
                }
                (None, None) => {
                    let r = self.host_fast(i, a, n, fast.unwrap() as usize, tg.data, generic);
                    self.set_frame(a, r);
                    self.b.ins().jump(done, &[]);
                }
                (None, Some(t)) => {
                    let r = self.host_fast(i, a, n, fast.unwrap() as usize, tg.data, generic);
                    let x = self.typed_result(i, r, rep, t);
                    self.b.ins().jump(done, &[x.into()]);
                }
            }
        } else {
            self.b.ins().jump(generic, &[]);
        }
        // The handler, on the arguments stored: it writes R[A] (the callee, then the result in
        // its representation) and R[A + 3]; nothing above R[A] is read after it.
        self.reps = before;
        self.b.switch_to_block(generic);
        for r in a + 4..a + 4 + n {
            self.spill(r);
        }
        self.count("step", i.pc);
        let f = vmj::STEPS[Op::CallI as usize].expect("CallI's step") as usize;
        let pc = self.code_at(i.pc);
        let (base, vm) = (self.base, self.vm);
        let st = self.call_fn(f, &[I64, I64, I64], Some(I32), &[pc, base, vm]).unwrap();
        let saved = self.reps.clone();
        for r in a + 1..nregs {
            self.reps[r] = Rep::Frame;
        }
        let threw = self.b.ins().icmp_imm_u(IntCC::Equal, st, JIT_THROW as i64);
        self.exit_if(threw, i.pc, true);
        self.reps = saved;
        match ty {
            None => {
                self.b.ins().jump(done, &[]);
            }
            Some(t) => {
                let v = self.load_slot(a);
                let x = if t == F64 { self.b.ins().bitcast(F64, MemFlagsData::new(), v) } else { self.b.ins().ireduce(I32, v) };
                self.b.ins().jump(done, &[x.into()]);
            }
        }
        self.b.switch_to_block(done);
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        match ty {
            Some(t) => {
                let x = self.b.block_params(done)[0];
                self.set(a, if t == F64 { Rep::Float } else { Rep::Int }, x);
            }
            None => self.reps[a] = Rep::Frame,
        }
    }

    /// The raw entry of the host function a `CallI` calls (`Signature::raw`, docs/host-imports.md,
    /// "The unboxed call"): `r raw(data, status, a1, ..., an)`, each argument in the machine
    /// register of its C type, made from its typed register as the host's own conversion makes it
    /// (a double cut to a single, an int32 to its width, a double to a 64-bit integer saturating,
    /// a value to its truthiness), the result taken back the same way. No window, no boxing, no
    /// fast entry. The VM is made enterable first (`Vm::native.top` past this frame's registers,
    /// as a native's call makes it), for every function: one that calls back into JS, makes a
    /// value or throws enters the VM, and so does a leaf's panic (made an error). Nothing else is
    /// synced: a heap value is never only in a machine register (the frame holds it), and what
    /// the callee runs cannot read this frame's typed registers. `status` (a stack slot, 0 before)
    /// says it threw (1) or panicked (2): either way the exception is pending, and compiled code
    /// leaves with `JIT_THROW` at the call, where the interpreter unwinds.
    pub(super) fn raw_import(&mut self, i: &Ins, n: usize, rep: u8, sig: &tsundere_core::host::Signature, data: usize) -> Option<ir::Value> {
        use tsundere_core::host::TypeKind as K;
        let a = i.a();
        let nregs = self.reps.len();
        let params: Vec<_> = sig.params.iter().copied().filter(|t| t.kind != K::Context && t.flags & tsundere_core::host::TypeDesc::THIS == 0).collect();
        if params.len() != n {
            return None;
        }
        self.count("host import's raw entry", i.pc);
        if let Some(hook) = vmj::native_hook() {
            let vm = self.vm;
            self.call_fn(hook as usize, &[I64], None, &[vm]);
        }
        // The VM ready for the function as for any native's call: past this frame's registers. A
        // leaf that cannot throw needs it too: its panic is made an error, which enters the VM.
        let top = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        let vm = self.vm;
        self.b.ins().store(mem(), top, vm, layout::VM_NATIVE_TOP);
        let status = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 4, 2));
        let zero = self.k32(0);
        self.b.ins().stack_store(I64, zero, status, 0);
        let status_at = self.b.ins().stack_addr(I64, status, 0);
        let mut csig = Signature::new(self.call_conv);
        csig.params.push(AbiParam::new(I64));
        csig.params.push(AbiParam::new(I64));
        let mut args = vec![self.k64(data as u64), status_at];
        for (j, t) in params.iter().enumerate() {
            let r = a + 4 + j;
            let (param, v) = match t.kind {
                K::F64 => (AbiParam::new(F64), self.f(r)),
                K::F32 => {
                    let x = self.f(r);
                    (AbiParam::new(F32), self.b.ins().fdemote(F32, x))
                }
                K::I64 => {
                    let x = self.f(r);
                    (AbiParam::new(I64), self.b.ins().fcvt_to_sint_sat(I64, x))
                }
                K::U64 => {
                    let x = self.f(r);
                    (AbiParam::new(I64), self.b.ins().fcvt_to_uint_sat(I64, x))
                }
                K::I32 | K::U32 => (AbiParam::new(I32), self.w(r)),
                K::I16 => {
                    let x = self.w(r);
                    (AbiParam::new(I16).sext(), self.b.ins().ireduce(I16, x))
                }
                K::U16 => {
                    let x = self.w(r);
                    (AbiParam::new(I16).uext(), self.b.ins().ireduce(I16, x))
                }
                K::I8 => {
                    let x = self.w(r);
                    (AbiParam::new(I8).sext(), self.b.ins().ireduce(I8, x))
                }
                K::U8 => {
                    let x = self.w(r);
                    (AbiParam::new(I8).uext(), self.b.ins().ireduce(I8, x))
                }
                K::Bool => (AbiParam::new(I8).uext(), self.truthy(r)),
                _ => return None,
            };
            csig.params.push(param);
            args.push(v);
        }
        let ret = match sig.result.kind {
            K::F64 => Some(AbiParam::new(F64)),
            K::F32 => Some(AbiParam::new(F32)),
            K::I32 | K::U32 => Some(AbiParam::new(I32)),
            K::I16 => Some(AbiParam::new(I16).sext()),
            K::U16 => Some(AbiParam::new(I16).uext()),
            K::I8 => Some(AbiParam::new(I8).sext()),
            K::U8 | K::Bool => Some(AbiParam::new(I8).uext()),
            K::I64 | K::U64 => Some(AbiParam::new(I64)),
            K::Undefined => None,
            _ => return None,
        };
        csig.returns.extend(ret);
        let sref = self.b.import_signature(csig);
        let callee = self.k64(sig.raw as u64);
        self.prof_put(0, vmj::PROF_HOST);
        let call = self.b.ins().call_indirect(sref, callee, &args);
        self.prof_code();
        let r = self.b.inst_results(call).first().copied();
        let st = self.b.ins().stack_load(I64, I32, status, 0);
        let threw = self.b.ins().icmp_imm_u(IntCC::NotEqual, st, 0);
        let saved = self.reps.clone();
        for reg in a + 1..nregs {
            self.reps[reg] = Rep::Frame;
        }
        self.exit_if(threw, i.pc, true);
        self.reps = saved;
        // The result as the number it is (a double, or an int32 for the narrower integers), as
        // `finish` would make the value; a NaN made the one pattern (`Value::number`).
        let num = match (sig.result.kind, r) {
            (K::F64, Some(x)) => Some(self.canonical(x)),
            (K::F32, Some(x)) => {
                let d = self.b.ins().fpromote(F64, x);
                Some(self.canonical(d))
            }
            (K::U32, Some(x)) => Some(self.b.ins().fcvt_from_uint(F64, x)),
            (K::I64, Some(x)) => Some(self.b.ins().fcvt_from_sint(F64, x)),
            (K::U64, Some(x)) => Some(self.b.ins().fcvt_from_uint(F64, x)),
            (K::I32, Some(x)) => Some(x),
            (K::I16 | K::I8, Some(x)) => Some(self.b.ins().sextend(I32, x)),
            (K::U16 | K::U8, Some(x)) => Some(self.b.ins().uextend(I32, x)),
            _ => None,
        };
        // In the representation the mode says: a double, an int32, or a value (the bits of the
        // number, a boolean, undefined: a result the program drops, or one of no number).
        Some(match (rep, num) {
            (1 | 2, Some(x)) => x,
            (_, Some(x)) if self.b.func.dfg.value_type(x) == F64 => self.b.ins().bitcast(I64, MemFlagsData::new(), x),
            (_, Some(x)) => self.box_int(x),
            (_, None) if sig.result.kind == K::Bool => {
                let x = r.expect("a boolean result");
                let (t, f) = (self.k64(Value::TRUE.bits()), self.k64(Value::FALSE.bits()));
                let on = self.b.ins().icmp_imm_u(IntCC::NotEqual, x, 0);
                self.b.ins().select(on, t, f)
            }
            (_, None) => self.k64(Value::UNDEFINED.bits()),
        })
    }

    /// A `CallI` result's bits `r` (owned) as its representation (`rep` 1: a double, 2: an int32;
    /// `t` the type of either): a number of that form as it is, an int32 made a double, anything
    /// else through `vmj::calli_result` (an int32 a C host gave as a double; else the TypeError,
    /// which leaves).
    pub(super) fn typed_result(&mut self, i: &Ins, r: ir::Value, rep: u8, t: ir::Type) -> ir::Value {
        let (fast, slow, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        self.b.append_block_param(done, t);
        if t == F64 {
            let dbl = self.is_double(r);
            let (d, other) = (self.b.create_block(), self.b.create_block());
            self.b.ins().brif(dbl, d, &[], other, &[]);
            self.b.switch_to_block(d);
            let x = self.b.ins().bitcast(F64, MemFlagsData::new(), r);
            self.b.ins().jump(done, &[x.into()]);
            self.b.switch_to_block(other);
            let int = self.is_int(r);
            self.b.ins().brif(int, fast, &[], slow, &[]);
            self.b.switch_to_block(fast);
            let w = self.b.ins().ireduce(I32, r);
            let x = self.b.ins().fcvt_from_sint(F64, w);
            self.b.ins().jump(done, &[x.into()]);
        } else {
            let int = self.is_int(r);
            self.b.ins().brif(int, fast, &[], slow, &[]);
            self.b.switch_to_block(fast);
            let x = self.b.ins().ireduce(I32, r);
            self.b.ins().jump(done, &[x.into()]);
        }
        self.b.switch_to_block(slow);
        let (vm, k) = (self.vm, self.k32(rep as i64));
        let v = self.call_fn(vmj::calli_result as *const () as usize, &[I64, I64, I32], Some(I64), &[vm, r, k]).unwrap();
        let saved = self.reps.clone();
        for reg in i.a() + 1..self.reps.len() {
            self.reps[reg] = Rep::Frame;
        }
        self.throw_if_exception(v, i.pc);
        self.reps = saved;
        let x = if t == F64 { self.b.ins().bitcast(F64, MemFlagsData::new(), v) } else { self.b.ins().ireduce(I32, v) };
        self.b.ins().jump(done, &[x.into()]);
        self.b.switch_to_block(done);
        self.b.block_params(done)[0]
    }

    /// A direct call ("Calls", in the crate's docs): the callee's compiled code entered from here,
    /// on a frame built above this function's registers, and its return taken from there; on to
    /// `done` with the call made as the VM's call leaves it (R[A] the result in the frame, or a
    /// typed function's result as `done`'s parameter), or to `generic` before anything was done.
    ///
    /// The guard: R[A] holds the typed function `Direct::callee` whose code is known here (a
    /// closure of it, which its slot proves once it holds an object), or a closure whose compiled
    /// code is the one the site entered last (`Site::seen`, which the VM fills:
    /// `vmj::direct_entry`): that entry stands for a function that takes exactly the call's
    /// arguments and makes its returns itself, and is the address of code that is never freed, so
    /// no other function's closure can have it. Then room for the frame on the native stack (as
    /// `vmj::call`) and on the register stack for a frame of any size (near its end the VM's call
    /// decides where the stack-overflow RangeError comes, as without compiled code). In the fuel
    /// mode every third pass takes the VM's call.
    ///
    /// The frame is built above this function's registers with plain stores, once the slots it
    /// writes hold nothing to release (`clear_above`: a dead register of an interpreted frame
    /// further out may lie there, which the frame rules allow): the callee without a count of its
    /// own (R[A] holds one throughout the call, or the typed function's slot, and nothing the
    /// callee runs can write this frame's registers), `this` and the arguments moved there (a
    /// value the frame held leaves an undefined behind it: the callee releases its parameters, as
    /// it would in the window), the links not written: nothing reads them while the callee's
    /// compiled code runs (an unwinding stops at the frames it calls through the VM, whose links
    /// it writes), and when it leaves to the VM the frame becomes one the interpreter runs
    /// (`vmj::finish_up`). The callee's return leaves the result in its callee slot, which moves
    /// to R[A]; the slot is left undefined.
    pub(super) fn direct(&mut self, i: &Ins, d: Direct, generic: Block, done: Block, host: Option<Block>) {
        let (a, n) = (i.a(), plan::call_args(i.w, self.p));
        let nregs = self.reps.len();
        let callt = i.op() == Op::CallT;
        let site = self.sites[&i.pc];
        // `CallT`'s callee is its slot's, which holds it throughout (its function's closure from
        // before any code runs to the end of its context): R[A] is not written.
        let f = if callt {
            let at = self.k64(unsafe { self.slots.add(opcode::bx(i.w)) } as u64);
            self.b.ins().load(I64, mem(), at, 0)
        } else {
            self.bits(a)
        };
        let next = |s: &mut Self, ok: ir::Value| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], generic, &[]);
            s.b.switch_to_block(b);
        };
        // A body has no code of its own to call (`self_ref`): its function's own call of itself is
        // tested as any callee is.
        let body = self.inl.is_some();
        let entry = match d.callee.and_then(|q| static_entry(self.p, q)).filter(|e| !(body && matches!(e, StaticEntry::Itself))) {
            Some(e) => {
                let obj = self.is_object(f);
                let obj = self.guard(obj);
                next(self, obj);
                Err(e)
            }
            None => {
                // A site that will never enter its callee directly goes on at once; one whose
                // callee is not the one it entered last tells the VM (`vmj::fill_site`), which
                // records it when it can be entered, or that the site never will.
                let at = self.k64(site as u64);
                let seen = self.b.ins().load(I64, mem(), at, core::mem::offset_of!(vmj::Site, seen) as i32);
                // `SITE_NEVER` or `SITE_VM`, the two below `SITE_OFF`. A `SITE_NEVER` site may
                // call a host function's fast entry (`host`); a `SITE_VM` one does not.
                let never = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, seen, vmj::SITE_OFF as i64);
                let (fill, go) = (self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(fill);
                match host {
                    Some(hb) => {
                        let off = self.b.create_block();
                        self.b.ins().brif(never, off, &[], go, &[]);
                        self.b.switch_to_block(off);
                        let vm = self.b.ins().icmp_imm_u(IntCC::Equal, seen, vmj::SITE_VM as i64);
                        self.b.ins().brif(vm, generic, &[], hb, &[]);
                    }
                    None => {
                        self.b.ins().brif(never, generic, &[], go, &[]);
                    }
                }
                self.b.switch_to_block(go);
                let to_fill = |s: &mut Self, ok: ir::Value| {
                    let b = s.b.create_block();
                    s.b.ins().brif(ok, b, &[], fill, &[]);
                    s.b.switch_to_block(b);
                };
                let obj = self.is_object(f);
                to_fill(self, obj);
                let fp = self.ptr(f);
                let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
                let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
                to_fill(self, closure);
                let entry = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_DIRECT);
                let same = self.b.ins().icmp(IntCC::Equal, entry, seen);
                // A polymorphic site (`SITE_POLY`) tests the callee as `vmj::direct_entry` does:
                // compiled code, the call's arguments as its parameters, no generator or async
                // function; what fails goes to the VM's call.
                let (polyb, hit) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(same, hit, &[], polyb, &[]);
                self.b.switch_to_block(polyb);
                let poly = self.b.ins().icmp_imm_u(IntCC::Equal, seen, vmj::SITE_POLY as i64);
                to_fill(self, poly);
                let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, entry, 0);
                next(self, some);
                // A closure of a function the JIT has not compiled yet (`vmj::lazy_entry`), whose
                // `JIT_LEAVE` would make this caller leave its compiled code: the VM's call.
                let lazy = self.k64(vmj::lazy_entry_at() as u64);
                let compiled = self.b.ins().icmp(IntCC::NotEqual, entry, lazy);
                next(self, compiled);
                let nparams = self.b.ins().uload8(I32, mem(), fp, layout::HDR_A);
                let given = self.b.ins().icmp_imm_u(IntCC::Equal, nparams, n as i64);
                next(self, given);
                let proto = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_PROTO);
                let flags = self.b.ins().uload8(I32, mem(), proto, layout::PROTO_FLAGS);
                let odd = self.b.ins().band_imm_u(flags, (vmj::flags::GENERATOR | vmj::flags::ASYNC) as i64);
                let plain = self.b.ins().icmp_imm_u(IntCC::Equal, odd, 0);
                next(self, plain);
                self.b.ins().jump(hit, &[]);
                self.b.switch_to_block(hit);
                let forced = self.guard_forced();
                next(self, forced);
                let cont = self.b.current_block().unwrap();
                self.b.switch_to_block(fill);
                self.call_fn(vmj::fill_site as *const () as usize, &[I64, I64], None, &[at, f]);
                self.b.ins().jump(generic, &[]);
                self.b.switch_to_block(cont);
                Ok(entry)
            }
        };
        // The slots the frame takes must hold nothing to release (`clear_above`).
        let up = self.b.ins().iadd_imm_s(self.base, 8 * nregs as i64);
        let writes_this = i.op() == Op::CallM || d.callee.is_none_or(|q| plan::reads_this(unsafe { &*q }));
        let offs: Vec<i32> = core::iter::once(0).chain(writes_this.then_some(24)).chain((0..n).map(|j| 32 + 8 * j as i32)).collect();
        self.clear_above(up, &offs, 4 + n, generic);
        if let Some(counters) = vmj::profile_counters() {
            for c in counters {
                let at = self.k64(c as u64);
                let v = self.b.ins().load(I64, mem(), at, 0);
                let v = self.b.ins().iadd_imm_s(v, 1);
                self.b.ins().store(mem(), v, at, 0);
            }
        }
        // The frame: the callee, `this`, the arguments.
        self.b.ins().store(mem(), f, up, 0);
        // A typed function's parameter of a number type holds a number: nothing to move.
        // SAFETY: a function of the module.
        let number = |j: usize| d.callee.is_some_and(|q| unsafe { (*q).sig.as_ref() }.is_some_and(|s| s.params.get(j).is_some_and(|t| *t != Ty::Dyn)));
        let mut moves = Vec::new();
        if i.op() == Op::CallM {
            moves.push((a + 3, 24, false));
        } else if d.callee.is_none_or(|q| plan::reads_this(unsafe { &*q })) {
            // `this` of a call; a function that never reads it finds a value that needs no
            // release there, which its return releases as such.
            self.store_undef(up, 24);
        }
        moves.extend((0..n).map(|j| (a + 4 + j, 32 + 8 * j as i32, number(j))));
        let reps_before = self.reps.clone();
        let mut moved = Vec::new();
        for (r, off, number) in moves {
            let held = self.reps[r].in_frame();
            let v = self.bits(r);
            self.b.ins().store(mem(), v, up, off);
            if held && !number {
                let base = self.base;
                self.store_undef(base, (8 * r) as i32);
                moved.push((r, off, v));
            }
        }
        let nb = self.b.ins().iadd_imm_s(up, 24);
        let vm = self.vm;
        let status = match entry {
            Err(StaticEntry::Itself) => {
                let call = self.b.ins().call(self.self_ref.expect("a function's own code"), &[nb, vm]);
                self.prof_code();
                self.b.inst_results(call)[0]
            }
            Err(StaticEntry::At(e)) => self.call_fn(e, &[I64, I64], Some(I32), &[nb, vm]).unwrap(),
            Ok(entry) => {
                let mut sig = Signature::new(self.call_conv);
                sig.params.extend([AbiParam::new(I64), AbiParam::new(I64)]);
                sig.returns.push(AbiParam::new(I32));
                let sig = self.b.import_signature(sig);
                let call = self.b.ins().call_indirect(sig, entry, &[nb, vm]);
                self.prof_code();
                self.b.inst_results(call)[0]
            }
        };
        // It made its return (`JIT_DONE`), or the VM finishes the call (`vmj::finish_up`), or it
        // did nothing (`JIT_LEAVE`: too little stack for its own direct calls): the window goes
        // back where the bytecode has it and the interpreter makes the call.
        let (got, slow, threw, notdone, leave) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        for b in [slow, threw, notdone, leave] {
            self.b.set_cold_block(b);
        }
        let left = self.b.ins().icmp_imm_u(IntCC::Equal, status, tsundere_core::object::JIT_LEAVE as i64);
        let checked = self.b.create_block();
        self.b.ins().brif(left, leave, &[], checked, &[]);
        self.b.switch_to_block(checked);
        let returned = self.b.ins().band_imm_u(status, JIT_DONE as i64);
        self.b.ins().brif(returned, got, &[], notdone, &[]);
        self.b.switch_to_block(leave);
        for &(r, off, v) in &moved {
            self.b.ins().store(mem(), v, self.base, (8 * r) as i32);
            self.store_undef(up, off);
        }
        self.store_undef(up, 0);
        let saved = core::mem::replace(&mut self.reps, reps_before);
        self.exit(i.pc, false);
        self.reps = saved;
        self.b.switch_to_block(notdone);
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(slow);
        self.count("direct call finished by the VM", i.pc);
        let base = self.base;
        let st = self.call_fn(vmj::finish_up as *const () as usize, &[I64, I64, I64, I32], Some(I32), &[vm, base, up, status]).unwrap();
        let raised = self.b.ins().icmp_imm_u(IntCC::Equal, st, vmj::CALL_THREW as i64);
        self.b.ins().brif(raised, threw, &[], got, &[]);
        // An exception: the frame above is gone (the unwinder released it, the slot's count
        // included); R[A] gives back its count on the callee, as the window's slot would have, and
        // what this frame holds above R[A] is dead.
        self.b.switch_to_block(threw);
        let saved = self.reps.clone();
        if !callt {
            let base = self.base;
            self.store_undef(base, (8 * a) as i32);
            self.decref_inline(f);
        }
        for r in a..nregs {
            self.reps[r] = Rep::Frame;
        }
        self.exit(i.pc, true);
        self.reps = saved;
        // The result, in the callee slot: to R[A], whose count on the callee goes.
        self.b.switch_to_block(got);
        let v = self.b.ins().load(I64, mem(), up, 0);
        match i.call_ret {
            Some(t) => {
                // A number: nothing to move, and R[A] keeps what it held (its module slot holds the callee).
                let x = if t == Ty::F64 { self.b.ins().bitcast(F64, MemFlagsData::new(), v) } else { self.b.ins().ireduce(I32, v) };
                self.b.ins().jump(done, &[x.into()]);
            }
            None if callt => {
                self.store_undef(up, 0);
                self.set_frame(a, v);
                self.b.ins().jump(done, &[]);
            }
            None => {
                self.store_undef(up, 0);
                self.b.ins().store(mem(), v, self.base, (8 * a) as i32);
                self.decref_inline(f);
                self.b.ins().jump(done, &[]);
            }
        }
    }
}

/// How many registers a compiled return releases inline (`fill_ret_block`); more go through the
/// VM's loop. `TSUN_DERE_RET_INLINE=n` sets it, for measuring: a register released inline is
/// about 45 bytes of machine code, and a function has `this`, its parameters and its temporaries
/// to release (a function that returns 1: 352 bytes, 62 with none inline), yet 500 functions of
/// 24 instructions called in turn ran no faster for it (docs/jit.md, "Code size"). Up to 4: a
/// small hot function releases what it has without a call (fib.ts with none inline: 84 ms to
/// 104), and one with more goes through the loop (8 inline made events.ts's sixteen functions 64 KB
/// where they are 58.5, aspects.ts's five 14.4 where 11.9, at the same speed in every program of
/// bench/typed; 3 cost aspects, raysphere and vecmath 2 to 4 %).
fn ret_inline() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("TSUN_DERE_RET_INLINE").ok().and_then(|v| v.parse().ok()).unwrap_or(4))
}

/// `TSUN_DERE_INLINE_CALLS=1`: a call of a callee known only where it runs enters it from the
/// site, as every such call did (a comparison: docs/jit.md, "Calls").
fn inline_calls() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("TSUN_DERE_INLINE_CALLS").is_ok_and(|v| v != "0"))
}
