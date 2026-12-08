//! Named properties and fields: the inline forms a site's cache proves, the guarded field reads
//! and writes of struct instances, and their misses (codegen's "Properties").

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

    /// `GetProp*`: an own inline slot, an own slot of the overflow array and a slot up the chain
    /// inline (the cached forms `GetPropOwn`, `GetPropExtra`, `GetPropProto`), anything else
    /// through `vmj::get_prop`.
    ///
    /// Each test is its own branch (the shape, then the form): a compare joined to another by
    /// `band` is a flag made into a byte first, three instructions more on every read.
    pub(super) fn get_prop(&mut self, i: &Ins) {
        let x = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (w, op) = self.word_at(pcp);
        let (objb, sameb, own, chain, slow, hit, join) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        let got = self.b.append_block_param(hit, I64);
        let v = self.b.append_block_param(join, I64);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);

        // Every cached form this reads inline is proved by the receiver's shape; a site that sees
        // several shapes (`GetPropPoly`, which it then stays) by the cache such sites share.
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        if !poly_off() {
            let (polyb, monob) = (self.b.create_block(), self.b.create_block());
            let is_poly = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::GetPropPoly as i64);
            self.b.ins().brif(is_poly, polyb, &[], monob, &[]);
            self.b.switch_to_block(polyb);
            self.poly_probe(xp, self.p.code[i.pc + 1], hit, slow);
            self.b.switch_to_block(monob);
        }
        let same = self.same_shape(xp, pcp, 2);
        self.b.ins().brif(same, sameb, &[], slow, &[]);
        self.b.switch_to_block(sameb);
        let is_own = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::GetPropOwn as i64);
        let next = self.b.create_block();
        self.b.ins().brif(is_own, own, &[], next, &[]);
        self.b.switch_to_block(next);
        let is_proto = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::GetPropProto as i64);
        let (protob, next2) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(is_proto, protob, &[], next2, &[]);
        self.b.switch_to_block(protob);
        let epoch = self.b.ins().load(I32, raw(), pcp, 4 * (opcode::len(Op::GetProp) as i32 - 1));
        let now = self.k64(vmj::proto_epoch() as u64);
        let now = self.b.ins().load(I32, mem(), now, 0);
        let fresh = self.b.ins().icmp(IntCC::Equal, epoch, now);
        self.b.ins().brif(fresh, chain, &[], slow, &[]);
        // An own property past the inline slots (a function's, a class's static method:
        // `Mat4.compose`), after the commoner forms.
        self.b.switch_to_block(next2);
        let is_extra = self.b.ins().icmp_imm_u(IntCC::Equal, op, Op::GetPropExtra as i64);
        let extrab = self.b.create_block();
        self.b.ins().brif(is_extra, extrab, &[], slow, &[]);
        self.b.switch_to_block(extrab);
        let extra = self.b.ins().load(I64, mem(), xp, layout::EXTRA);
        let at = self.slot_c(extra, w, 0);
        let r = self.b.ins().load(I64, mem(), at, 0);
        self.b.ins().jump(hit, &[r.into()]);

        self.b.switch_to_block(own);
        let at = self.slot_c(xp, w, layout::INLINE);
        let r = self.b.ins().load(I64, mem(), at, 0);
        self.b.ins().jump(hit, &[r.into()]);

        self.b.switch_to_block(chain);
        let at = self.b.ins().load(I64, raw(), pcp, 16);
        let r = self.b.ins().load(I64, mem(), at, 0);
        self.b.ins().jump(hit, &[r.into()]);

        // A value read inline gets its count here; the VM's comes with one.
        self.b.switch_to_block(hit);
        self.incref_if_heap(got);
        self.b.ins().jump(join, &[got.into()]);

        self.b.switch_to_block(slow);
        let (vm, base) = (self.vm, self.base);
        self.count("property read through the VM", i.pc);
        let r = self.call_fn(vmj::get_prop as *const () as usize, &[I64, I64, I64, I64], Some(I64), &[vm, base, pcp, x]).unwrap();
        self.throw_if_exception(r, i.pc);
        self.leave_if(r, i.pc);
        self.b.ins().jump(join, &[r.into()]);

        self.b.switch_to_block(join);
        self.write_through(i.a(), v, true);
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

    /// `SetProp*`: an own inline slot inline (`SetPropOwn`), a struct's field (`SetPropNum`), a
    /// property added to a free inline slot (`SetPropAdd`), anything else through `vmj::set_prop`.
    pub(super) fn set_prop(&mut self, i: &Ins) {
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

        // A struct's field (`SetPropNum`): a number stored as the slot's kind (the epoch word: 0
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

    /// The cell of the struct in R[`r`] for a pooled field access (`plan/fields.rs`), proved to
    /// hold its group's fields: a follower's with no test; a lead's after the group's one test
    /// (the value's shape against the one the group proved last, else `vmj::prove_fields`), and
    /// compiled code leaves before the instruction when the value is not such a struct. `None`
    /// for an access that is in no group.
    pub(super) fn pooled(&mut self, i: &Ins, r: usize) -> Option<ir::Value> {
        let g = match self.plan.pooled.get(&i.pc)? {
            Pooled::Follow => {
                let x = self.bits(r);
                return Some(self.ptr(x));
            }
            Pooled::Lead(g) => self.groups[*g],
        };
        let x = self.bits(r);
        let (objb, proveb, out, hitb) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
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
        let saved = self.reps.clone();
        self.exit(i.pc, false);
        self.reps = saved;
        self.b.switch_to_block(hitb);
        Some(xp)
    }

    /// `GetFieldF` / `W` / `V`: the cached shape inline, else the handler (which proves a new
    /// shape and caches it, or takes the miss).
    pub(super) fn get_field(&mut self, i: &Ins, kind: Kind, edges: &Edges) {
        if let Some(xp) = self.pooled(i, i.b()) {
            let ty = if kind == Kind::W { I32 } else { F64 };
            let v = self.b.ins().load(ty, mem(), xp, layout::INLINE + 8 * i.c() as i32);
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
        // array, a function) misses (`fields.rs`, `prove`).
        self.b.switch_to_block(other);
        let kind_byte = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, kind_byte, kinds::OBJECT as i64);
        let missb = self.b.create_block();
        self.b.ins().brif(plain, slow, &[], missb, &[]);
        self.b.switch_to_block(missb);
        let before = self.reps.clone();
        self.miss(i, edges);
        self.reps = before;

        self.b.switch_to_block(hitb);
        let before = self.reps.clone();
        let v = match kind {
            Kind::F => self.b.ins().load(F64, mem(), xp, layout::INLINE + 8 * i.c() as i32),
            Kind::W => self.b.ins().load(I32, mem(), xp, layout::INLINE + 8 * i.c() as i32),
            Kind::V => {
                // C is the slot the site proved last (`prove_data` rewrites it).
                let (w, _) = self.word_at(pcp);
                let at = self.slot_c(xp, w, layout::INLINE);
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

    /// `GetFieldNF` / `GetFieldNW`: the cached shape inline (the slot a double, or an int32 widened),
    /// else the handler (which proves a new shape, or reads and converts the property), whose
    /// double R[A] then holds.
    pub(super) fn get_field_num(&mut self, i: &Ins, int: bool) {
        if let Some(xp) = self.pooled(i, i.b()) {
            let at = layout::INLINE + 8 * i.c() as i32;
            let f = if int {
                let n = self.b.ins().load(I32, mem(), xp, at);
                self.b.ins().fcvt_from_sint(F64, n)
            } else {
                self.b.ins().load(F64, mem(), xp, at)
            };
            self.set(i.a(), Rep::Float, f);
            return;
        }
        let x = self.bits(i.b());
        let pcp = self.code_at(i.pc);
        let (objb, hitb, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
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
        let at = layout::INLINE + 8 * i.c() as i32;
        let f = if int {
            let n = self.b.ins().load(I32, mem(), xp, at);
            self.b.ins().fcvt_from_sint(F64, n)
        } else {
            self.b.ins().load(F64, mem(), xp, at)
        };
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
        let at = self.slot_c(xp, w, layout::INLINE);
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
        if let Some(xp) = self.pooled(i, i.a()) {
            self.b.ins().store(mem(), v, xp, layout::INLINE + 8 * i.c() as i32);
            let (fall, _) = self.succs();
            self.goto(fall);
            return;
        }
        let pcp = self.code_at(i.pc);
        let (objb, hitb, slow) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let same = self.same_shape(xp, pcp, 2);
        let same = self.guard(same);
        self.b.ins().brif(same, hitb, &[], slow, &[]);

        self.b.switch_to_block(hitb);
        // Nothing is released or counted: both are numbers.
        self.b.ins().store(mem(), v, xp, layout::INLINE + 8 * i.c() as i32);
        let (fall, _) = self.succs();
        self.goto(fall);

        self.b.switch_to_block(slow);
        let edges = (State { rep: self.reps.clone(), init: self.init.clone(), some: self.some.clone() }, None);
        self.guarded_step(i, None, &edges);
    }
}

/// `TSUN_DERE_POLY=0`: a site that sees several shapes reads through the VM, as before the probe
/// was compiled (a comparison). Read once.
fn poly_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var("TSUN_DERE_POLY").as_deref() == Ok("0"))
}
