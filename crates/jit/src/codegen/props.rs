//! Named properties and fields: the inline forms a site's cache proves, the guarded field reads
//! and writes of instances of typed layouts, and their misses (codegen's "Properties").

use super::*;

impl<'a> Gen<'a> {
    // ---------------------------------------------------------------------------------------------
    // Properties

    /// The receiver's shape against the cache at word `at` of the instruction at `pcp`: an `i8`,
    /// the receiver being an object (`xp` its cell).
    pub(super) fn same_shape(&mut self, xp: ir::Value, pcp: ir::Value, at: i32) -> ir::Value {
        let shape = self.b.ins().load(I64, mem(), xp, layout::SHAPE);
        let cached = self.b.ins().load(I64, raw(), pcp, 4 * at);
        self.b.ins().icmp(IntCC::Equal, shape, cached)
    }

    /// Whether the shape of the object at `xp` is a typed layout (`Shape::typed`).
    pub(super) fn typed_shape(&mut self, xp: ir::Value) -> ir::Value {
        let shape = self.b.ins().load(I64, mem(), xp, layout::SHAPE);
        let typed = self.b.ins().uload8(I32, mem(), shape, layout::SHAPE_TYPED);
        self.b.ins().icmp_imm_u(IntCC::NotEqual, typed, 0)
    }

    /// The opcode byte of the instruction at `pcp` (as it is now: a site rewrites itself) and its
    /// word.
    pub(super) fn word_at(&mut self, pcp: ir::Value) -> (ir::Value, ir::Value) {
        let w = self.b.ins().load(I32, raw(), pcp, 0);
        let op = self.b.ins().band_imm_u(w, 0xff);
        (w, op)
    }

    /// The address of inline slot C (`w >> 24`, as the site has it now) of the object at `xp`.
    pub(super) fn slot_c(&mut self, xp: ir::Value, w: ir::Value, base: i32) -> ir::Value {
        let c = self.b.ins().ushr_imm_u(w, 24);
        let c = self.b.ins().uextend(I64, c);
        let off = self.b.ins().ishl_imm_u(c, 3);
        let at = self.b.ins().iadd(xp, off);
        self.b.ins().iadd_imm_s(at, base as i64)
    }

    /// `GetProp*`: one cached form inline, anything else through `vmj::get_prop`. The form is the
    /// one the site has when the function is compiled: a slot up the chain (`GetPropProto`), an
    /// own slot of the overflow array (`GetPropExtra`), the probe of the cache the sites that see
    /// several shapes share (`GetPropPoly`, which a site then stays), else an own inline slot
    /// (`GetPropOwn`: also the guess for a site that has not run yet). The site may rewrite itself
    /// later, so the form is tested where it is used: a site that became another takes the VM's
    /// read, which is right for every form. One form, not all of them one after another: a read
    /// was 645 bytes of machine code, and a program's code past the cache is slower than the
    /// interpreter (docs/jit.md, "Code size").
    ///
    /// Each test is its own branch (the shape, then the form): a compare joined to another by
    /// `band` is a flag made into a byte first, three instructions more on every read.
    pub(super) fn get_prop(&mut self, i: &Ins) {
        // In a field group (`plan/fields.rs`: its site's cache found an own inline slot): the
        // slot's load, with no test past the group's lead.
        if let Some((xp, at)) = self.pooled(i, i.b()) {
            let v = self.b.ins().load(I64, mem(), xp, at);
            self.held(i, v);
            return;
        }
        let x = self.bits(i.b());
        // A `length` whose receiver the source declared an array, a typed array or a string (a
        // guess): that one's length alone, an int32 (`plan::step`); anything else leaves.
        if i.guess && let Some(of) = plan::declared_len(self.p, i.pc) {
            let len = self.len_exact(i, x, of);
            self.set(i.a(), Rep::Int, len);
            return;
        }
        let pcp = self.code_at(i.pc);
        let (objb, sameb, formb, slow, hit, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let got = self.b.append_block_param(hit, I64);
        let v = self.b.append_block_param(join, I64);
        // The site as it is now, when the function is compiled; one that has not run yet (a
        // function with a loop is compiled at its first call) as what it is likely to become.
        let form = self.read_form(i);
        // In a function that ran before it was compiled (`plan::warm`), a site that still has not
        // run is on a path seldom taken: the handler's call alone, no form of a cache it has not.
        let unrun = plan::warm() && form == Op::GetProp;
        if unrun {
            self.b.ins().jump(slow, &[]);
        } else {
            let obj = self.is_object(x);
            let obj = self.guard(obj);
            self.b.ins().brif(obj, objb, &[], slow, &[]);

            self.b.switch_to_block(objb);
            let xp = self.ptr(x);
            let (w, op) = self.word_at(pcp);
            if form == Op::GetArrLen {
                // `length` of an array or a typed array, as `op_getarrlen` reads it (the cell's own
                // count, whatever the shape); a string's and anything else's is the VM's.
                let is_len = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::GetArrLen as i64);
                self.b.ins().brif(is_len, formb, &[], slow, &[]);
                self.b.switch_to_block(formb);
                let (arr, other, typed) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
                let is_arr = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::ARRAY as i64);
                self.b.ins().brif(is_arr, arr, &[], other, &[]);
                self.b.switch_to_block(other);
                let is_typed = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::TYPED as i64);
                self.b.ins().brif(is_typed, typed, &[], slow, &[]);
                self.b.switch_to_block(arr);
                let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
                let v = self.box_int(len);
                self.b.ins().jump(hit, &[v.into()]);
                self.b.switch_to_block(typed);
                let len = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
                let v = self.box_int(len);
                self.b.ins().jump(hit, &[v.into()]);
            } else if form == Op::GetPropPoly && !poly_off() {
                let is_poly = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::GetPropPoly as i64);
                self.b.ins().brif(is_poly, formb, &[], slow, &[]);
                self.b.switch_to_block(formb);
                self.poly_probe(xp, self.p.code[i.pc + 1], hit, slow);
            } else {
                // The forms a shape's cache proves: the site's own, or all three for a site that has
                // not run (each a test of the site's opcode as it is then).
                let forms: &[Op] = match form {
                    Op::GetPropProto => &[Op::GetPropProto],
                    Op::GetPropExtra => &[Op::GetPropExtra],
                    Op::GetProp => &[Op::GetPropOwn, Op::GetPropProto, Op::GetPropExtra],
                    _ => &[Op::GetPropOwn],
                };
                let same = self.same_shape(xp, pcp, 2);
                self.b.ins().brif(same, sameb, &[], slow, &[]);
                self.b.switch_to_block(sameb);
                for (k, &form) in forms.iter().enumerate() {
                    let then = if k == 0 { formb } else { self.b.create_block() };
                    let next = if k + 1 == forms.len() { slow } else { self.b.create_block() };
                    let is_form = self.b.ins().icmp_imm_u(IntCC::Equal, op, form as i64);
                    self.b.ins().brif(is_form, then, &[], next, &[]);
                    self.b.switch_to_block(then);
                    let r = match form {
                        Op::GetPropProto => {
                            let fresh = self.b.create_block();
                            let epoch = self.b.ins().load(I32, raw(), pcp, 4 * (opcode::len(Op::GetProp) as i32 - 1));
                            let now = self.k64(vmj::proto_epoch() as u64);
                            let now = self.b.ins().load(I32, mem(), now, 0);
                            let ok = self.b.ins().icmp(IntCC::Equal, epoch, now);
                            self.b.ins().brif(ok, fresh, &[], slow, &[]);
                            self.b.switch_to_block(fresh);
                            let at = self.b.ins().load(I64, raw(), pcp, 16);
                            self.b.ins().load(I64, mem(), at, 0)
                        }
                        // An own property past the inline slots (a function's, a class's static
                        // method: `Mat4.compose`; a namespace's: `Math.floor`).
                        Op::GetPropExtra => {
                            let extra = self.b.ins().load(I64, mem(), xp, layout::EXTRA);
                            let at = self.slot_c(extra, w, 0);
                            self.b.ins().load(I64, mem(), at, 0)
                        }
                        _ => {
                            let at = self.slot_c(xp, w, layout::INLINE);
                            self.b.ins().load(I64, mem(), at, 0)
                        }
                    };
                    self.b.ins().jump(hit, &[r.into()]);
                    if next != slow {
                        self.b.switch_to_block(next);
                    }
                }
            }
        }

        // A value read inline gets its count here; the VM's comes with one. Where the result is
        // held uncounted (`Ins::keeps`), the inline one is left as it is (the object or its chain
        // holds it) and the VM's is stored with its count: kept.
        self.b.switch_to_block(hit);
        if !i.keeps {
            self.incref_if_heap(got);
        }
        self.b.ins().jump(join, &[got.into()]);

        self.b.switch_to_block(slow);
        let (vm, base) = (self.vm, self.base);
        self.count("property read through the VM", i.pc);
        // A site that had not run: counted where it runs now with a form of its cache, and given
        // it inline when the function is compiled again (`vmj::get_prop_unrun`, the JIT's `left`).
        // Not inside a body: the VM's read would tell the callee's function, whose code this is not.
        let read = if unrun && self.inl.is_none() {
            self.spec.push((i.pc as u32, Vec::new()));
            vmj::get_prop_unrun as *const () as usize
        } else {
            vmj::get_prop as *const () as usize
        };
        let r = self.call_fn(read, &[I64, I64, I64, I64], Some(I64), &[vm, base, pcp, x]).unwrap();
        self.throw_if_exception(r, i.pc);
        self.leave_if(r, i.pc);
        if i.keeps {
            let before = self.reps.clone();
            self.set_frame(i.a(), r);
            self.reps = before;
        }
        self.b.ins().jump(join, &[r.into()]);

        self.b.switch_to_block(join);
        if i.keeps {
            self.set(i.a(), Rep::Borrowed, v);
        } else {
            self.write_through(i.a(), v, true);
        }
    }

    /// The form a `GetProp` site is compiled for: the one it has; for a site that has not run (a
    /// function with a loop is compiled at its first call), `GetArrLen` when it reads `length` (an
    /// array's or a typed array's, mostly), else `GetProp`: every form one shape's cache proves
    /// (`get_prop`). The VM's read makes the site what it is, and the inline path tests the
    /// site's form and cache where it runs.
    fn read_form(&self, i: &Ins) -> Op {
        let form = opcode::op_of(self.p.code[i.pc]);
        if form == Op::GetProp && vmj::atom_name(self.p.code[i.pc + 1]) == "length" {
            return Op::GetArrLen;
        }
        form
    }

    /// The probe of the cache the sites that see several shapes share (`poly.rs`), as
    /// `GetPropPoly`'s handler makes it, from the current block: the entry of the shape of the
    /// object at `xp` and the name `atom`, and what it proves when that is an own inline slot or
    /// a slot up the chain under the prototype epoch (a field of any of several classes, a method
    /// of any of several prototypes): the value read (not counted yet) goes to `hit`. Anything
    /// else (no entry, a getter, an own slot past the inline ones) goes to `slow`.
    fn poly_probe(&mut self, xp: ir::Value, atom: u32, hit: Block, slow: Block) {
        let t = vmj::poly_table();
        let (nameb, kindb, inlineb, chainb, freshb, readb) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let shape = self.b.ins().load(I64, mem(), xp, layout::SHAPE);
        let h = self.b.ins().ushr_imm_u(shape, 4);
        let name = self.k64((atom as usize).wrapping_mul(t.name_mul) as u64);
        let h = self.b.ins().bxor(h, name);
        let h = self.b.ins().band_imm_u(h, t.mask as i64);
        let off = self.b.ins().imul_imm_s(h, t.entry as i64);
        let table = self.k64(t.table as u64);
        let e = self.b.ins().iadd(table, off);
        let es = self.b.ins().load(I64, raw(), e, t.shape);
        let same = self.b.ins().icmp(IntCC::Equal, es, shape);
        self.b.ins().brif(same, nameb, &[], slow, &[]);
        self.b.switch_to_block(nameb);
        let ea = self.b.ins().load(I32, raw(), e, t.atom);
        let named = self.b.ins().icmp_imm_u(IntCC::Equal, ea, atom as i64);
        self.b.ins().brif(named, kindb, &[], slow, &[]);
        self.b.switch_to_block(kindb);
        let payload = self.b.ins().load(I64, raw(), e, t.payload);
        let kind = self.b.ins().band_imm_u(payload, 7);
        let is_inline = self.b.ins().icmp_imm_u(IntCC::Equal, kind, t.get_inline as i64);
        self.b.ins().brif(is_inline, inlineb, &[], chainb, &[]);

        self.b.switch_to_block(inlineb);
        let slot = self.b.ins().ushr_imm_u(payload, 3);
        let off = self.b.ins().ishl_imm_u(slot, 3);
        let at = self.b.ins().iadd(xp, off);
        let r = self.b.ins().load(I64, mem(), at, layout::INLINE);
        self.b.ins().jump(hit, &[r.into()]);

        self.b.switch_to_block(chainb);
        let is_chain = self.b.ins().icmp_imm_u(IntCC::Equal, kind, t.get_chain as i64);
        self.b.ins().brif(is_chain, freshb, &[], slow, &[]);
        self.b.switch_to_block(freshb);
        let epoch = self.b.ins().load(I32, raw(), e, t.epoch);
        let now = self.k64(vmj::proto_epoch() as u64);
        let now = self.b.ins().load(I32, mem(), now, 0);
        let fresh = self.b.ins().icmp(IntCC::Equal, epoch, now);
        self.b.ins().brif(fresh, readb, &[], slow, &[]);
        self.b.switch_to_block(readb);
        let at = self.b.ins().band_imm_s(payload, !7);
        let r = self.b.ins().load(I64, mem(), at, 0);
        self.b.ins().jump(hit, &[r.into()]);
    }

    /// `SetProp*`: an own inline slot inline (`SetPropOwn`), a typed field (`SetPropNum`), a
    /// property added to a free inline slot (`SetPropAdd`), anything else through `vmj::set_prop`.
    pub(super) fn set_prop(&mut self, i: &Ins) {
        if self.plan.pooled.contains_key(&i.pc) {
            if let Some(int) = plan::num_store(i, self.p) {
                return self.set_num_pooled(i, int);
            }
            let v = self.bits(i.b());
            let (xp, at) = self.pooled(i, i.a()).expect("a pooled write");
            self.incref_if_heap(v);
            self.set_at(xp, at, v);
            return;
        }
        let x = self.bits(i.a());
        let v = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (w, op) = self.word_at(pcp);
        let (objb, sameb, own, slow, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);

        // Both forms written inline are proved by the receiver's shape; each test its own branch.
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        let addb = self.b.create_block();
        self.b.ins().brif(same, sameb, &[], addb, &[]);

        // An add (`SetPropAdd`, `op_setpropadd`): the receiver's shape is the parent of the one
        // cached, under the prototype epoch the add was proved under; the value goes to the free
        // slot C (nothing to release) and the receiver takes the new shape.
        self.b.switch_to_block(addb);
        let is_add = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::SetPropAdd as i64);
        let (addshape, addepoch, addhit) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.ins().brif(is_add, addshape, &[], slow, &[]);
        self.b.switch_to_block(addshape);
        let child = self.b.ins().load(I64, raw(), pcp, 8);
        let parent = self.b.ins().load(I64, mem(), child, layout::SHAPE_PARENT);
        let shape = self.b.ins().load(I64, mem(), xp, layout::SHAPE);
        let from = self.b.ins().icmp(IntCC::Equal, shape, parent);
        self.b.ins().brif(from, addepoch, &[], slow, &[]);
        self.b.switch_to_block(addepoch);
        let epoch = self.b.ins().load(I32, raw(), pcp, 4 * (opcode::len(Op::SetProp) as i32 - 1));
        let now = self.k64(vmj::proto_epoch() as u64);
        let now = self.b.ins().load(I32, mem(), now, 0);
        let fresh = self.b.ins().icmp(IntCC::Equal, epoch, now);
        self.b.ins().brif(fresh, addhit, &[], slow, &[]);
        self.b.switch_to_block(addhit);
        self.incref_if_heap(v);
        let at = self.slot_c(xp, w, layout::INLINE);
        self.b.ins().store(mem(), v, at, 0);
        self.b.ins().store(mem(), child, xp, layout::SHAPE);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(sameb);
        let is_own = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::SetPropOwn as i64);
        let numb = self.b.create_block();
        self.b.ins().brif(is_own, own, &[], numb, &[]);

        self.b.switch_to_block(own);
        self.incref_if_heap(v);
        let at = self.slot_c(xp, w, layout::INLINE);
        self.set_at(at, 0, v);
        self.b.ins().jump(done, &[]);

        // A typed field (`SetPropNum`): a number stored as the slot's kind (the epoch word: 0
        // `F64`, 1 `I32`), as `structs::value_of_kind` makes it; a double into an `I32` slot and
        // anything but a number through the VM.
        self.b.switch_to_block(numb);
        let is_num = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::SetPropNum as i64);
        let (numhit, f64slot, i32slot, store) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let stored = self.b.append_block_param(store, I64);
        self.b.ins().brif(is_num, numhit, &[], slow, &[]);
        self.b.switch_to_block(numhit);
        let kind = self.b.ins().load(I32, raw(), pcp, 4 * (opcode::len(Op::SetProp) as i32 - 1));
        let is_i32 = self.b.ins().icmp_imm_u(IntCC::NotEqual, kind, 0);
        let is_int = self.is_int(v);
        self.b.ins().brif(is_i32, i32slot, &[], f64slot, &[]);
        self.b.switch_to_block(i32slot);
        self.b.ins().brif(is_int, store, &[v.into()], slow, &[]);
        self.b.switch_to_block(f64slot);
        let (intv, other) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(is_int, intv, &[], other, &[]);
        self.b.switch_to_block(intv);
        let n = self.b.ins().ireduce(I32, v);
        let f = self.b.ins().fcvt_from_sint(F64, n);
        let f = self.b.ins().bitcast(I64, MemFlagsData::new(), f);
        self.b.ins().jump(store, &[f.into()]);
        self.b.switch_to_block(other);
        let is_double = self.is_double(v);
        self.b.ins().brif(is_double, store, &[v.into()], slow, &[]);
        self.b.switch_to_block(store);
        // Nothing is released: the slot holds a number.
        let at = self.slot_c(xp, w, layout::INLINE);
        self.b.ins().store(mem(), stored, at, 0);
        self.b.ins().jump(done, &[]);

        self.b.switch_to_block(slow);
        let (vm, base) = (self.vm, self.base);
        self.count("property write through the VM", i.pc);
        let r = self.call_fn(vmj::set_prop as *const () as usize, &[I64, I64, I64, I64, I64], Some(I64), &[vm, base, pcp, x, v]).unwrap();
        self.throw_if_exception(r, i.pc);
        self.leave_if(r, i.pc);
        self.b.ins().jump(done, &[]);

        self.b.switch_to_block(done);
    }

    /// A pooled write into a number's slot of a typed layout (`plan::num_store`: a property's
    /// write whose site is `SetPropNum`, the slot `int` an `I32` one): the value as the slot's
    /// kind holds it (`structs::value_of_kind`), stored at the slot the group proved, nothing
    /// released or counted. A number compiled code holds as one takes no test (an int32 widened,
    /// a double into an `I32` slot through ToInt32, as the write converts it); a value in the
    /// frame is tested, and what the generic write would have to convert (anything but a number;
    /// a double for an `I32` slot) is its guess failed: the interpreter writes.
    fn set_num_pooled(&mut self, i: &Ins, int: bool) {
        let r = i.b();
        let rep = self.reps[r];
        let v = if matches!(rep, Rep::Float | Rep::Int) { None } else { Some(self.bits(r)) };
        let (xp, at) = self.pooled(i, i.a()).expect("a pooled write");
        let stored = match (rep, v) {
            (Rep::Float, _) => {
                let f = self.b.use_var(self.vf[r]);
                if int {
                    let n = self.to_int32(f);
                    self.box_int(n)
                } else {
                    self.b.ins().bitcast(I64, MemFlagsData::new(), f)
                }
            }
            (Rep::Int, _) => {
                let n = self.b.use_var(self.vi[r]);
                if int {
                    self.box_int(n)
                } else {
                    let f = self.b.ins().fcvt_from_sint(F64, n);
                    self.b.ins().bitcast(I64, MemFlagsData::new(), f)
                }
            }
            (_, Some(v)) => {
                let (store, out) = (self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(out);
                let stored = self.b.append_block_param(store, I64);
                let is_int = self.is_int(v);
                if int {
                    self.b.ins().brif(is_int, store, &[v.into()], out, &[]);
                } else {
                    let (intv, other) = (self.b.create_block(), self.b.create_block());
                    self.b.ins().brif(is_int, intv, &[], other, &[]);
                    self.b.switch_to_block(intv);
                    let n = self.b.ins().ireduce(I32, v);
                    let f = self.b.ins().fcvt_from_sint(F64, n);
                    let f = self.b.ins().bitcast(I64, MemFlagsData::new(), f);
                    self.b.ins().jump(store, &[f.into()]);
                    self.b.switch_to_block(other);
                    let is_double = self.is_double(v);
                    self.b.ins().brif(is_double, store, &[v.into()], out, &[]);
                }
                self.b.switch_to_block(out);
                let saved = self.reps.clone();
                self.guess_failed(i.pc, Vec::new());
                self.reps = saved;
                self.b.switch_to_block(store);
                stored
            }
            _ => unreachable!("a register's bits"),
        };
        self.b.ins().store(mem(), stored, xp, at);
    }

    /// `DefField A B` (a class's instance field, a step to the plan: it reads R[A] and R[B] and
    /// writes no register): the forms its cache proves inline, as `define::op_deffield` writes them,
    /// anything else through `vmj::def_field`. The field there from the instance's `new` (a class's
    /// layout, `FIELD_THERE`), proved by the receiver's shape itself: its slot takes the value, a
    /// typed layout's number a number as its kind holds it (`structs::value_of_kind`: a double into
    /// an `I32` slot and anything but a number through the VM, which converts); or an add into a
    /// free inline slot, proved by the shape the cached one grew from (a definition looks nothing up
    /// the chain: no epoch). Each form a branch of its own, as `set_prop`'s.
    pub(super) fn def_field(&mut self, i: &Ins) {
        use vmj::field_word as fw;
        let x = self.peek_bits(i.a());
        let v = self.peek_bits(i.b());
        let pcp = self.code_at(i.pc);
        let (objb, thereb, dynb, numb, f64b, i32b, intv, other, store, addb, addchild, addhit, slow, done) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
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
        let stored = self.b.append_block_param(store, I64);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);

        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let word = self.b.ins().load(I32, raw(), pcp, 4 * (opcode::len(Op::DefField) as i32 - 1));
        let same = self.same_shape(xp, pcp, 2);
        self.b.ins().brif(same, thereb, &[], addb, &[]);

        // The field there: its slot (the word's low bits) takes the value.
        self.b.switch_to_block(thereb);
        let there = self.b.ins().band_imm_u(word, fw::THERE as i64);
        let kind = self.b.ins().band_imm_u(word, (fw::F64 | fw::I32) as i64);
        let slot = self.b.ins().band_imm_u(word, fw::SLOT as i64);
        let slot = self.b.ins().uextend(I64, slot);
        let off = self.b.ins().ishl_imm_u(slot, 3);
        let at = self.b.ins().iadd(xp, off);
        let at = self.b.ins().iadd_imm_s(at, layout::INLINE as i64);
        let kindb = self.b.create_block();
        self.b.ins().brif(there, kindb, &[], slow, &[]);
        self.b.switch_to_block(kindb);
        self.b.ins().brif(kind, numb, &[], dynb, &[]);

        // Any value: counted, the old one released.
        self.b.switch_to_block(dynb);
        self.incref_if_heap(v);
        self.set_at(at, 0, v);
        self.b.ins().jump(done, &[]);

        // A number's slot: nothing to count or release.
        self.b.switch_to_block(numb);
        let is_int = self.is_int(v);
        let is_i32 = self.b.ins().icmp_imm_u(IntCC::Equal, kind, fw::I32 as i64);
        self.b.ins().brif(is_i32, i32b, &[], f64b, &[]);
        self.b.switch_to_block(i32b);
        self.b.ins().brif(is_int, store, &[v.into()], slow, &[]);
        self.b.switch_to_block(f64b);
        self.b.ins().brif(is_int, intv, &[], other, &[]);
        self.b.switch_to_block(intv);
        let n = self.b.ins().ireduce(I32, v);
        let f = self.b.ins().fcvt_from_sint(F64, n);
        let f = self.b.ins().bitcast(I64, MemFlagsData::new(), f);
        self.b.ins().jump(store, &[f.into()]);
        self.b.switch_to_block(other);
        let is_double = self.is_double(v);
        self.b.ins().brif(is_double, store, &[v.into()], slow, &[]);
        self.b.switch_to_block(store);
        self.b.ins().store(mem(), stored, at, 0);
        self.b.ins().jump(done, &[]);

        // An add: the receiver's shape is the one the cached shape grew from; the value goes to
        // the free slot the word names (nothing to release) and the receiver takes the new shape.
        self.b.switch_to_block(addb);
        let child = self.b.ins().load(I64, raw(), pcp, 8);
        let there = self.b.ins().band_imm_u(word, fw::THERE as i64);
        let addable = self.b.ins().icmp_imm_u(IntCC::Equal, there, 0);
        let cached = self.b.ins().icmp_imm_u(IntCC::NotEqual, child, 0);
        let addable = self.b.ins().band(addable, cached);
        self.b.ins().brif(addable, addchild, &[], slow, &[]);
        self.b.switch_to_block(addchild);
        let parent = self.b.ins().load(I64, mem(), child, layout::SHAPE_PARENT);
        let shape = self.b.ins().load(I64, mem(), xp, layout::SHAPE);
        let from = self.b.ins().icmp(IntCC::Equal, shape, parent);
        self.b.ins().brif(from, addhit, &[], slow, &[]);
        self.b.switch_to_block(addhit);
        self.incref_if_heap(v);
        let slot = self.b.ins().uextend(I64, word);
        let off = self.b.ins().ishl_imm_u(slot, 3);
        let at = self.b.ins().iadd(xp, off);
        self.b.ins().store(mem(), v, at, layout::INLINE);
        self.b.ins().store(mem(), child, xp, layout::SHAPE);
        self.b.ins().jump(done, &[]);

        self.b.switch_to_block(slow);
        let (vm, base) = (self.vm, self.base);
        self.count("field definition through the VM", i.pc);
        let r = self.call_fn(vmj::def_field as *const () as usize, &[I64, I64, I64, I64, I64], Some(I64), &[vm, base, pcp, x, v]).unwrap();
        self.throw_if_exception(r, i.pc);
        self.leave_if(r, i.pc);
        self.b.ins().jump(done, &[]);

        self.b.switch_to_block(done);
    }

    /// `InitFields A` + jump (`classes::op_initfields`; a step with a jump to the plan: it reads
    /// R[A] and writes no register), inline: R[A] a plain object whose shape is the instance shape
    /// this constructor's `new` caches (`Proto::inst_shape`, of this function, whose address is
    /// known here) and the layout of exactly its fields (`Proto::inst_whole`): each slot takes its
    /// field's value (`Proto::layout_values`, constants known here: a number's slot holds a number,
    /// nothing to count; a slot of any value has its old value released) and the jump is taken;
    /// else the fall-through, the definitions.
    pub(super) fn init_fields(&mut self, i: &Ins) {
        use tsundere_core::vm::Ty;
        let x = self.peek_bits(i.a());
        let p = self.p as *const Proto as u64;
        let kinds: Vec<Ty> = self.p.layout_fields.iter().map(|f| f.1).collect();
        let values: Vec<u64> = self.p.layout_values.iter().map(|v| v.bits()).collect();
        let (objb, shapeb, hitb, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let took = self.b.append_block_param(join, I8);
        let no = self.b.ins().iconst(I8, 0);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], join, &[no.into()]);

        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::OBJECT as i64);
        self.b.ins().brif(plain, shapeb, &[], join, &[no.into()]);

        self.b.switch_to_block(shapeb);
        let shape = self.b.ins().load(I64, mem(), xp, layout::SHAPE);
        let pv = self.k64(p);
        let inst = self.b.ins().load(I64, mem(), pv, layout::PROTO_INST_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, shape, inst);
        let whole = self.b.ins().uload8(I32, mem(), pv, layout::PROTO_INST_WHOLE);
        let whole = self.b.ins().icmp_imm_u(IntCC::NotEqual, whole, 0);
        let ok = self.b.ins().band(same, whole);
        self.b.ins().brif(ok, hitb, &[], join, &[no.into()]);

        self.b.switch_to_block(hitb);
        for (j, (k, v)) in kinds.iter().zip(&values).enumerate() {
            let v = self.k64(*v);
            let off = layout::INLINE + 8 * j as i32;
            if *k == Ty::Dyn {
                self.set_at(xp, off, v);
            } else {
                self.b.ins().store(mem(), v, xp, off);
            }
        }
        let yes = self.b.ins().iconst(I8, 1);
        self.b.ins().jump(join, &[yes.into()]);

        self.b.switch_to_block(join);
        self.branch(took, false);
    }

    /// The miss edge of a guarded read: R[A] as it was, stored; then the jump target.
    pub(super) fn miss(&mut self, i: &Ins, edges: &Edges) {
        self.spill(i.a());
        self.reps[i.a()] = Rep::Frame;
        let (_, target) = self.succs();
        self.goto_as(target, edges.1.as_ref().unwrap());
    }

    /// The hit of a guarded read: R[A] = `v` in the kind's representation; then the next block.
    pub(super) fn hit(&mut self, i: &Ins, kind: Kind, v: ir::Value, edges: &Edges) {
        match kind {
            Kind::F => self.set(i.a(), Rep::Float, v),
            Kind::W => self.set(i.a(), Rep::Int, v),
            Kind::V => self.set(i.a(), Rep::Loaded, v),
        }
        let (fall, _) = self.succs();
        self.goto_as(fall, &edges.0);
    }

    /// R[A] as the VM's handler left it, in the kind's representation (`Frame` before).
    pub(super) fn reload(&mut self, a: usize, kind: Kind) -> ir::Value {
        let v = self.load_slot(a);
        match kind {
            Kind::F => self.b.ins().bitcast(F64, MemFlagsData::new(), v),
            Kind::W => self.b.ins().ireduce(I32, v),
            Kind::V => v,
        }
    }

    /// A guarded instruction's slow path: its handler, which goes on to the next instruction (a
    /// hit: `then_hit` with R[A] reloaded when it is a read) or to the miss.
    pub(super) fn guarded_step(&mut self, i: &Ins, read: Option<Kind>, edges: &Edges) {
        let before = self.reps.clone();
        let r = self.step_vm(i);
        let at_next = self.b.ins().icmp_imm_u(IntCC::Equal, r, i.next() as i64);
        let (hitb, missb) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(at_next, hitb, &[], missb, &[]);
        let after = self.reps.clone();
        self.b.switch_to_block(hitb);
        match read {
            Some(kind) => {
                let v = self.reload(i.a(), kind);
                self.reps = before.clone();
                self.hit(i, kind, v, edges);
            }
            None => {
                self.reps = before.clone();
                let (fall, _) = self.succs();
                self.goto_as(fall, &edges.0);
            }
        }
        self.b.switch_to_block(missb);
        self.reps = after;
        let (_, target) = self.succs();
        match read {
            Some(_) => self.goto_as(target, edges.1.as_ref().unwrap()),
            None => self.goto_as(target, &edges.0),
        }
        self.reps = before;
    }

    /// The cell of the object in R[`r`] for a pooled field access (`plan/fields.rs`), proved to
    /// hold its group's fields, and the offset of the access's slot in it: a follower's with no
    /// test; a lead's after the group's one test (the value's shape against the one the group
    /// proved last, else `vmj::prove_fields`), and compiled code leaves before the instruction when
    /// the value is not such an object. `None` for an access that is in no group.
    pub(super) fn pooled(&mut self, i: &Ins, r: usize) -> Option<(ir::Value, i32)> {
        let pooled = *self.plan.pooled.get(&i.pc)?;
        let at = layout::INLINE + 8 * pooled.slot() as i32;
        let g = match pooled {
            Pooled::Follow(..) => {
                let x = self.bits(r);
                return Some((self.ptr(x), at));
            }
            Pooled::Lead(g, _) => g,
        };
        let x = self.bits(r);
        let out = self.b.create_block();
        Some((self.lead_test(i, g, x, out), at))
    }

    /// A group's lead's test of the value `x` (`pooled`): its cell, in the block where the test
    /// passed. Compiled code leaves before the instruction from `out` (a new block, which this
    /// fills; the caller's other tests may jump to it first) when `x` is not such an object.
    fn lead_test(&mut self, i: &Ins, group: usize, x: ir::Value, out: Block) -> ir::Value {
        let g = self.groups[group];
        let (objb, proveb, hitb) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(proveb);
        self.b.set_cold_block(out);
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], out, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let shape = self.b.ins().load(I64, mem(), xp, layout::SHAPE);
        let gp = self.k64(g as u64);
        let proved = self.b.ins().load(I64, mem(), gp, 0);
        let same = self.b.ins().icmp(IntCC::Equal, shape, proved);
        let same = self.guard(same);
        self.b.ins().brif(same, hitb, &[], proveb, &[]);
        self.b.switch_to_block(proveb);
        self.count("field group proved", i.pc);
        let gp = self.k64(g as u64);
        let ok = self.call_fn(vmj::prove_fields as *const () as usize, &[I64, I64], Some(I32), &[gp, x]).unwrap();
        self.b.ins().brif(ok, hitb, &[], out, &[]);
        self.b.switch_to_block(out);
        // A value that is not such an object: the group's guess, given up as one.
        let with: Vec<u32> = self.plan.pooled.iter().filter(|(_, q)| matches!(q, Pooled::Lead(g, _) | Pooled::Follow(g, _) if *g == group)).map(|(pc, _)| *pc as u32).collect();
        let saved = self.reps.clone();
        self.guess_failed(i.pc, with);
        self.reps = saved;
        self.b.switch_to_block(hitb);
        xp
    }

    /// `GetFieldF` / `W` / `V`: the cached shape inline, else the handler (which proves a new
    /// shape and caches it, or takes the miss). The slot is C as the site has it now: the one its
    /// cached shape was proved for (`interp/fields.rs`).
    pub(super) fn get_field(&mut self, i: &Ins, kind: Kind, edges: &Edges) {
        if let Some((xp, at)) = self.pooled(i, i.b()) {
            let ty = if kind == Kind::W { I32 } else { F64 };
            let v = self.b.ins().load(ty, mem(), xp, at);
            self.hit(i, kind, v, edges);
            return;
        }
        let x = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (objb, hitb, slow) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        let same = self.guard(same);
        let other = self.b.create_block();
        self.b.ins().brif(same, hitb, &[], other, &[]);
        // Another shape of a plain object may be one the handler proves; anything else (an
        // array, a function) misses (`fields.rs`, `prove`), and so does a plain object whose shape
        // is no typed layout (an ordinary literal in an array of an interface's objects), which
        // the handler proves nothing of: no call at each one. `GetFieldV` proves any data slot.
        self.b.switch_to_block(other);
        let kind_byte = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, kind_byte, kinds::OBJECT as i64);
        let missb = self.b.create_block();
        if kind == Kind::V {
            self.b.ins().brif(plain, slow, &[], missb, &[]);
        } else {
            let typedb = self.b.create_block();
            self.b.ins().brif(plain, typedb, &[], missb, &[]);
            self.b.switch_to_block(typedb);
            let typed = self.typed_shape(xp);
            self.b.ins().brif(typed, slow, &[], missb, &[]);
        }
        self.b.switch_to_block(missb);
        let before = self.reps.clone();
        self.miss(i, edges);
        self.reps = before;

        self.b.switch_to_block(hitb);
        let before = self.reps.clone();
        // C is the slot the site proved last (`prove` and `prove_data` rewrite it).
        let (w, _) = self.word_at(pcp);
        let at = self.slot_c(xp, w, layout::INLINE);
        let v = match kind {
            Kind::F => self.b.ins().load(F64, mem(), at, 0),
            Kind::W => self.b.ins().load(I32, mem(), at, 0),
            Kind::V => {
                let v = self.b.ins().load(I64, mem(), at, 0);
                self.write_through(i.a(), v, false);
                v
            }
        };
        self.hit(i, kind, v, edges);
        self.reps = before;

        self.b.switch_to_block(slow);
        self.guarded_step(i, Some(kind), edges);
    }

    /// `GetFieldD`: a declared field read as a value. Pooled (every such read is, when groups are
    /// made: `plan/fields.rs`), the load of its slot with no test past its group's lead, whose
    /// proof leaves compiled code where it fails (the handler's slow path is the interpreter's,
    /// never compiled), and the value written through with its count. Outside a group
    /// (`TSUN_DERE_GROUPS=0`), the cached shape inline (C as the site has it now), else the VM's
    /// slow path (`vmj::decl_get`).
    pub(super) fn get_field_decl(&mut self, i: &Ins) {
        if let Some((xp, at)) = self.pooled(i, i.b()) {
            // A field declared a number, its slot proved of that kind: the number itself.
            // (As `plan::step` has it: only where the instruction keeps uncounted values.)
            match plan::declared_field(self.p, i.pc).filter(|_| i.keeps) {
                Some(true) => {
                    let n = self.b.ins().load(I32, mem(), xp, at);
                    self.set(i.a(), Rep::Int, n);
                }
                Some(false) => {
                    let f = self.b.ins().load(F64, mem(), xp, at);
                    self.set(i.a(), Rep::Float, f);
                }
                None => {
                    let v = self.b.ins().load(I64, mem(), xp, at);
                    self.held(i, v);
                }
            }
            return;
        }
        let x = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (objb, hitb, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let v = self.b.append_block_param(join, I64);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        self.b.ins().brif(same, hitb, &[], slow, &[]);
        self.b.switch_to_block(hitb);
        let (w, _) = self.word_at(pcp);
        let at = self.slot_c(xp, w, layout::INLINE);
        let got = self.b.ins().load(I64, mem(), at, 0);
        self.incref_if_heap(got);
        self.b.ins().jump(join, &[got.into()]);
        self.b.switch_to_block(slow);
        let (vm, base) = (self.vm, self.base);
        self.count("declared field read through the VM", i.pc);
        let r = self.call_fn(vmj::decl_get as *const () as usize, &[I64, I64, I64, I64], Some(I64), &[vm, base, pcp, x]).unwrap();
        self.throw_if_exception(r, i.pc);
        self.leave_if(r, i.pc);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.write_through(i.a(), v, true);
    }

    /// `SetFieldD`: a declared field written with any value. Pooled, the store into its slot (the
    /// value counted, the old one released) with no test past its group's lead, as `get_field_decl`
    /// reads; outside a group, the cached shape inline, else the VM's slow path (`vmj::decl_set`).
    pub(super) fn set_field_decl(&mut self, i: &Ins) {
        let v = self.bits(i.b());
        if let Some((xp, at)) = self.pooled(i, i.a()) {
            self.incref_if_heap(v);
            self.set_at(xp, at, v);
            return;
        }
        let x = self.bits(i.a());
        let pcp = self.code_at(i.pc);
        let (objb, hitb, slow, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        self.b.ins().brif(same, hitb, &[], slow, &[]);
        self.b.switch_to_block(hitb);
        self.incref_if_heap(v);
        let (w, _) = self.word_at(pcp);
        let at = self.slot_c(xp, w, layout::INLINE);
        self.set_at(at, 0, v);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(slow);
        let (vm, base) = (self.vm, self.base);
        self.count("declared field write through the VM", i.pc);
        let r = self.call_fn(vmj::decl_set as *const () as usize, &[I64, I64, I64, I64, I64], Some(I64), &[vm, base, pcp, x, v]).unwrap();
        self.throw_if_exception(r, i.pc);
        self.leave_if(r, i.pc);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    /// `GetFieldNF` / `GetFieldNW`: in a field group, the slot its proof fixed (a double, or an
    /// int32 widened); alone, as `GetPropN` (the cached shape inline and the slot's number tested),
    /// since the site's slow path may turn it into one and cache an ordinary object's shape, whose
    /// slot holds any value (`interp/fields.rs`, `quicken`); a typed layout's slot holds a number
    /// of its kind, which the test takes. Its step runs the handler of the opcode the site has now.
    pub(super) fn get_field_num(&mut self, i: &Ins, int: bool) {
        if let Some((xp, at)) = self.pooled(i, i.b()) {
            let f = if int {
                let n = self.b.ins().load(I32, mem(), xp, at);
                self.b.ins().fcvt_from_sint(F64, n)
            } else {
                self.b.ins().load(F64, mem(), xp, at)
            };
            self.set(i.a(), Rep::Float, f);
            return;
        }
        self.get_prop_num(i);
    }

    /// `GetElemFN` / `GetElemFNI`: an array without holes with the index inside it (`array_guard`,
    /// `GetElem`'s test), its element of the cached shape and a number in the slot (the site's
    /// last word's low byte as it is now, an inline or an overflow slot as `GetPropN`'s C) inline,
    /// as a double; anything else the handler, which
    /// reads the element and its field as `GetElem` and `GetFieldNF` / `GetPropN` would, and whose
    /// double R[A] then holds. The element is never counted or put in a register.
    ///
    /// A typed field's (`F64`, `I32`) in a group of its own (`plan/fields.rs`: unless its guess
    /// was given up): the element's test is the group's proof, the slot fixed when compiled and of
    /// its kind, and compiled code leaves before the instruction where the array, the index or
    /// the element is another.
    pub(super) fn get_elem_field(&mut self, i: &Ins, imm: bool) {
        let x = self.bits(i.b());
        let ix = if imm { self.k32(opcode::sc(i.w) as i64) } else { self.int_index(i.c()) };
        if let Some(&Pooled::Lead(g, slot)) = self.plan.pooled.get(&i.pc) {
            let int = self.p.code[i.pc + 4] & tsundere_core::interp::ELEM_FIELD_I32 != 0;
            let (then, out) = (self.b.create_block(), self.b.create_block());
            let (xp, _) = self.array_guard(x, ix, Self::kind_word(0xff, kinds::HOLEY), Self::kind_word(kinds::ARRAY, 0), then, out);
            self.b.switch_to_block(then);
            let at = self.elem_addr(xp, ix);
            let e = self.b.ins().load(I64, mem(), at, 0);
            let ep = self.lead_test(i, g, e, out);
            let at = layout::INLINE + 8 * slot as i32;
            let f = if int {
                let n = self.b.ins().load(I32, mem(), ep, at);
                self.b.ins().fcvt_from_sint(F64, n)
            } else {
                self.b.ins().load(F64, mem(), ep, at)
            };
            self.set(i.a(), Rep::Float, f);
            return;
        }
        let pcp = self.code_at(i.pc);
        let (then, objb, hitb, other, intb, dbl, slow, join) = (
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
        let v = self.b.append_block_param(join, F64);
        let (xp, _) = self.array_guard(x, ix, Self::kind_word(0xff, kinds::HOLEY), Self::kind_word(kinds::ARRAY, 0), then, slow);
        self.b.switch_to_block(then);
        let at = self.elem_addr(xp, ix);
        let e = self.b.ins().load(I64, mem(), at, 0);
        let obj = self.is_object(e);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let ep = self.ptr(e);
        let same = self.same_shape(ep, pcp, 2);
        let same = self.guard(same);
        self.b.ins().brif(same, hitb, &[], slow, &[]);
        self.b.switch_to_block(hitb);
        // The low byte of the last word as `GetPropN`'s C: below `NUM_EXTRA` an inline slot, else
        // one of the overflow array.
        let c = self.b.ins().uload8(I64, raw(), pcp, 16);
        let extra = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, c, layout::NUM_EXTRA);
        let ext = self.b.ins().load(I64, mem(), ep, layout::EXTRA);
        let inl = self.b.ins().iadd_imm_s(ep, layout::INLINE as i64);
        let base = self.b.ins().select(extra, ext, inl);
        let k = self.b.ins().band_imm_u(c, layout::NUM_EXTRA - 1);
        let off = self.b.ins().ishl_imm_u(k, 3);
        let at = self.b.ins().iadd(base, off);
        let n = self.b.ins().load(I64, mem(), at, 0);
        let is_double = self.is_double(n);
        self.b.ins().brif(is_double, dbl, &[], other, &[]);
        self.b.switch_to_block(dbl);
        let f = self.b.ins().bitcast(F64, MemFlagsData::new(), n);
        self.b.ins().jump(join, &[f.into()]);
        self.b.switch_to_block(other);
        let is_int = self.is_int(n);
        self.b.ins().brif(is_int, intb, &[], slow, &[]);
        self.b.switch_to_block(intb);
        let k = self.b.ins().ireduce(I32, n);
        let f = self.b.ins().fcvt_from_sint(F64, k);
        self.b.ins().jump(join, &[f.into()]);
        self.b.switch_to_block(slow);
        let before = self.reps.clone();
        self.step_vm(i);
        let f = self.reload(i.a(), Kind::F);
        self.b.ins().jump(join, &[f.into()]);
        self.reps = before;
        self.b.switch_to_block(join);
        self.set(i.a(), Rep::Float, v);
    }

    /// `GetPropN`: the cached shape inline and the slot's number as a double (the slot is the one
    /// the site proved last: C as it is now), else the handler (which proves a new shape, or reads
    /// and converts the property), whose double R[A] then holds.
    pub(super) fn get_prop_num(&mut self, i: &Ins) {
        let x = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (objb, hitb, other, intb, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let v = self.b.append_block_param(join, F64);
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        let same = self.guard(same);
        self.b.ins().brif(same, hitb, &[], slow, &[]);
        self.b.switch_to_block(hitb);
        let (w, _) = self.word_at(pcp);
        // C below `NUM_EXTRA` an inline slot, else one of the overflow array (`interp/fields.rs`).
        let c = self.b.ins().ushr_imm_u(w, 24);
        let c = self.b.ins().uextend(I64, c);
        let extra = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, c, layout::NUM_EXTRA);
        let ext = self.b.ins().load(I64, mem(), xp, layout::EXTRA);
        let inl = self.b.ins().iadd_imm_s(xp, layout::INLINE as i64);
        let base = self.b.ins().select(extra, ext, inl);
        let k = self.b.ins().band_imm_u(c, layout::NUM_EXTRA - 1);
        let off = self.b.ins().ishl_imm_u(k, 3);
        let at = self.b.ins().iadd(base, off);
        let n = self.b.ins().load(I64, mem(), at, 0);
        let dbl = self.b.create_block();
        let is_double = self.is_double(n);
        self.b.ins().brif(is_double, dbl, &[], other, &[]);
        self.b.switch_to_block(dbl);
        let f = self.b.ins().bitcast(F64, MemFlagsData::new(), n);
        self.b.ins().jump(join, &[f.into()]);
        self.b.switch_to_block(other);
        let is_int = self.is_int(n);
        self.b.ins().brif(is_int, intb, &[], slow, &[]);
        self.b.switch_to_block(intb);
        let k = self.b.ins().ireduce(I32, n);
        let f = self.b.ins().fcvt_from_sint(F64, k);
        self.b.ins().jump(join, &[f.into()]);
        self.b.switch_to_block(slow);
        let before = self.reps.clone();
        self.step_vm(i);
        let f = self.reload(i.a(), Kind::F);
        self.b.ins().jump(join, &[f.into()]);
        self.reps = before;
        self.b.switch_to_block(join);
        self.set(i.a(), Rep::Float, v);
    }

    /// `SetFieldF` / `W`: the cached shape inline, else the handler.
    pub(super) fn set_field(&mut self, i: &Ins, kind: Kind) {
        let x = self.bits(i.a());
        let v = match kind {
            Kind::F => {
                let f = self.f(i.b());
                self.b.ins().bitcast(I64, MemFlagsData::new(), f)
            }
            _ => {
                let n = self.w(i.b());
                self.box_int(n)
            }
        };
        if let Some((xp, at)) = self.pooled(i, i.a()) {
            self.b.ins().store(mem(), v, xp, at);
            let (fall, _) = self.succs();
            self.goto(fall);
            return;
        }
        let pcp = self.code_at(i.pc);
        let edges = (State { rep: self.reps.clone(), init: self.init.clone(), some: self.some.clone() }, None);
        let (objb, hitb, slow) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        let same = self.guard(same);
        // Another shape that is no typed layout misses with no call (`get_field`): the handler
        // proves nothing of it.
        let other = self.b.create_block();
        self.b.ins().brif(same, hitb, &[], other, &[]);
        self.b.switch_to_block(other);
        let typed = self.typed_shape(xp);
        let missb = self.b.create_block();
        self.b.ins().brif(typed, slow, &[], missb, &[]);
        self.b.switch_to_block(missb);
        let (_, miss) = self.succs();
        self.goto_as(miss, &edges.0);

        self.b.switch_to_block(hitb);
        // Nothing is released or counted: both are numbers. C is the slot the site proved last.
        let (w, _) = self.word_at(pcp);
        let at = self.slot_c(xp, w, layout::INLINE);
        self.b.ins().store(mem(), v, at, 0);
        let (fall, _) = self.succs();
        self.goto(fall);

        self.b.switch_to_block(slow);
        self.guarded_step(i, None, &edges);
    }
}

/// `TSUN_DERE_POLY=0`: a site that sees several shapes reads through the VM, as before the probe
/// was compiled (a comparison). Read once.
fn poly_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var("TSUN_DERE_POLY").as_deref() == Ok("0"))
}
