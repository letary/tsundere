//! Allocation: array and object literals, `new` of a class with a cached instance shape,
//! `NewStruct`, typed arrays, each off the heap's free list in machine code.

use super::*;
use super::scalar::Virtual;

impl<'a> Gen<'a> {
    // ---------------------------------------------------------------------------------------------
    // Allocation

    /// Pops a cell of `size` bytes (a size class's: at most `MAX_SMALL`) off the heap's free list,
    /// as `rt::alloc` does: its address. An empty list goes to `slow` (the VM allocates), and so
    /// does every third pop in the fuel mode (`guard`). Nothing collects here, and nothing between
    /// the pop and the store of the new value can: no call runs.
    pub(super) fn pop_cell(&mut self, size: usize, slow: Block) -> ir::Value {
        let head = self.k64(vmj::free_list(size) as u64);
        let cell = self.b.ins().load(I64, mem(), head, 0);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, cell, 0);
        let some = self.guard(some);
        let pop = self.b.create_block();
        self.b.ins().brif(some, pop, &[], slow, &[]);
        self.b.switch_to_block(pop);
        let next = self.b.ins().load(I64, mem(), cell, layout::FREE_NEXT);
        self.b.ins().store(mem(), next, head, 0);
        if let Some(c) = vmj::alloc_counter() {
            let at = self.k64(c as u64);
            let n = self.b.ins().load(I64, mem(), at, 0);
            let n = self.b.ins().iadd_imm_s(n, 1);
            self.b.ins().store(mem(), n, at, 0);
        }
        cell
    }

    /// The value of the object at `cell`.
    pub(super) fn object_value(&mut self, cell: ir::Value) -> ir::Value {
        let tag = self.k64(layout::OBJECT_TAG);
        self.b.ins().bor(cell, tag)
    }

    /// The values `NewArr` / `NewObj` move in: R[B..B+n] as bits (a frame register's count moves).
    pub(super) fn gather(&mut self, b: usize, n: usize) -> (Vec<ir::Value>, Vec<bool>) {
        let moved: Vec<bool> = (b..b + n).map(|r| self.reps[r].in_frame()).collect();
        let vals = (b..b + n).map(|r| self.bits(r)).collect();
        (vals, moved)
    }

    /// The VM's slow path of an allocation: `vals` stored on the stack and handed to `f` (`args`
    /// first, then their address and their number), which returns the new value.
    pub(super) fn alloc_call(&mut self, f: usize, args: &[ir::Value], vals: &[ir::Value]) -> ir::Value {
        let slot = self.scratch();
        for (j, v) in vals.iter().enumerate() {
            self.b.ins().stack_store(I64, *v, slot, (8 * j) as i32);
        }
        let at = self.b.ins().stack_addr(I64, slot, 0);
        let len = self.k64(vals.len() as u64);
        let mut all = args.to_vec();
        all.extend([at, len]);
        let types = vec![I64; all.len()];
        self.call_fn(f, &types, Some(I64), &all).unwrap()
    }

    /// After a literal took the values of R[B..]: each is undefined (a frame register's count went
    /// into the new value), and R[A] holds the new value.
    pub(super) fn literal_made(&mut self, a: usize, b: usize, moved: &[bool], v: ir::Value) {
        let undef = self.k64(Value::UNDEFINED.bits());
        for (j, &m) in moved.iter().enumerate() {
            let r = b + j;
            if m {
                self.b.ins().store(mem(), undef, self.base, (8 * r) as i32);
                self.reps[r] = Rep::Frame;
            } else {
                self.set(r, Rep::Boxed, undef);
            }
        }
        self.write_through(a, v, true);
    }

    /// The kind of dense array (`DENSE_F64`, `DENSE_I32`) an array literal is made as at once: the
    /// next instruction makes it one (`ToDense` of R[A]) and each of its values is a number of the
    /// kind compiled code holds, which it stores as the conversion would (an int32 widened). The
    /// `ToDense` then finds the array of its kind and does nothing.
    pub(super) fn dense_literal(&self, i: &Ins) -> Option<u8> {
        let next = self.plan.ins.get(self.at + 1)?;
        if next.pc != i.next() || next.class != Class::ToDense || next.a() != i.a() {
            return None;
        }
        let int = next.b() == 1;
        let vals = i.b()..i.b() + i.c();
        if int {
            vals.clone().all(|r| self.reps[r] == Rep::Int).then_some(kinds::DENSE_I32)
        } else {
            vals.clone().all(|r| matches!(self.reps[r], Rep::Int | Rep::Float)).then_some(kinds::DENSE_F64)
        }
    }

    /// The kind of dense array (`DENSE_F64`, `DENSE_I32`) an array of the template `t` is made as at
    /// once: the next instruction makes it one (`ToDense` of R[A]) and every value is a number.
    pub(super) fn dense_template(&self, i: &Ins, t: &[Value]) -> Option<u8> {
        let next = self.plan.ins.get(self.at + 1)?;
        if next.pc != i.next() || next.class != Class::ToDense || next.a() != i.a() || !t.iter().all(|v| v.to_f64().is_some()) {
            return None;
        }
        Some(if next.b() == 1 { kinds::DENSE_I32 } else { kinds::DENSE_F64 })
    }

    /// The bits of R[r] as an element of a dense array of the kind `dense`: a double, or an int32.
    pub(super) fn dense_bits(&mut self, r: usize, dense: u8) -> ir::Value {
        if dense == kinds::DENSE_I32 {
            return self.bits(r);
        }
        let f = match self.reps[r] {
            Rep::Int => {
                let x = self.b.use_var(self.vi[r]);
                self.b.ins().fcvt_from_sint(F64, x)
            }
            _ => self.b.use_var(self.vf[r]),
        };
        self.b.ins().bitcast(I64, MemFlagsData::new(), f)
    }

    /// A new array at `cell` of `size` bytes, holding `elems` in its own room (`object.rs`,
    /// "Storage" at `Array`), `hdr_a` its bits (a dense kind): `alloc_array` and the stores of
    /// `new_array_moved`.
    pub(super) fn init_array(&mut self, cell: ir::Value, size: usize, hdr_a: u8, elems: &[ir::Value]) -> ir::Value {
        let room = (size - layout::ARRAY_HEAD as usize) / 8;
        let hdr = self.k64(vmj::header_word(kinds::ARRAY, hdr_a, 0, room as u8));
        self.b.ins().store(mem(), hdr, cell, 0);
        let shape_at = self.k64(vmj::array_shape_at() as u64);
        let shape = self.b.ins().load(I64, mem(), shape_at, 0);
        self.b.ins().store(mem(), shape, cell, layout::SHAPE);
        let zero = self.k64(0);
        self.b.ins().store(mem(), zero, cell, layout::EXTRA);
        let len_cap = self.k64(elems.len() as u64 | (room as u64) << 32);
        self.b.ins().store(mem(), len_cap, cell, layout::ARRAY_LEN);
        let own = self.b.ins().iadd_imm_s(cell, layout::ARRAY_HEAD as i64);
        self.b.ins().store(mem(), own, cell, layout::ARRAY_ELEMS);
        // `holes`, and the padding after it.
        self.b.ins().store(mem(), zero, cell, layout::ARRAY_HOLES);
        for (j, v) in elems.iter().enumerate() {
            self.b.ins().store(mem(), *v, cell, layout::ARRAY_HEAD + 8 * j as i32);
        }
        self.object_value(cell)
    }

    /// `NewArr A B C`: the C values at R[B..] (compiled ones boxed, the frame's moved out of it)
    /// made an array inline, in a cell off the free list, or by the VM (`vmj::new_array`); R[B..]
    /// are undefined after it. An array literal that the next instruction makes dense is made
    /// dense at once when its values allow (`dense_literal`).
    pub(super) fn new_arr(&mut self, i: &Ins) {
        let (a, b, n) = (i.a(), i.b(), i.c());
        let dense = if n <= layout::ARRAY_INLINE_MAX { self.dense_literal(i) } else { None };
        let elems: Option<Vec<ir::Value>> = dense.map(|kind| (b..b + n).map(|r| self.dense_bits(r, kind)).collect());
        let (vals, moved) = self.gather(b, n);
        let (slow, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let arr = self.b.append_block_param(join, I64);
        if n <= layout::ARRAY_INLINE_MAX {
            let size = vmj::cell_room(layout::ARRAY_HEAD as usize + 8 * n);
            let cell = self.pop_cell(size, slow);
            let v = self.init_array(cell, size, dense.unwrap_or(0), elems.as_deref().unwrap_or(&vals));
            self.b.ins().jump(join, &[v.into()]);
        } else {
            self.b.ins().jump(slow, &[]);
        }
        self.b.switch_to_block(slow);
        let made = self.alloc_call(vmj::new_array as *const () as usize, &[], &vals);
        self.b.ins().jump(join, &[made.into()]);
        self.b.switch_to_block(join);
        self.literal_made(a, b, &moved, arr);
    }

    /// `NewArrK A Bx`: an array of the function's template Bx (numbers and primitives: nothing to
    /// count), made inline as `NewArr` makes one, or by the VM from the template itself (which
    /// lives as long as the function's code).
    pub(super) fn new_arr_k(&mut self, i: &Ins) {
        let t: &[Value] = &self.p.arrays[opcode::bx(i.w)];
        let (n, at) = (t.len(), t.as_ptr() as u64);
        let (slow, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let arr = self.b.append_block_param(join, I64);
        if n <= layout::ARRAY_INLINE_MAX {
            // A template of numbers that the next instruction makes dense is made dense at once, each
            // number as `dense::make` converts it (`Value::number`, an int32 through ToInt32).
            let dense = self.dense_template(i, t);
            let vals: Vec<ir::Value> = match dense {
                Some(kind) => t
                    .iter()
                    .map(|v| {
                        let f = v.to_f64().unwrap();
                        let b = if kind == kinds::DENSE_I32 { Value::int(tsundere_core::number::to_int32(f)) } else { Value::number(f) };
                        self.k64(b.bits())
                    })
                    .collect(),
                None => t.iter().map(|v| self.k64(v.bits())).collect(),
            };
            let size = vmj::cell_room(layout::ARRAY_HEAD as usize + 8 * n);
            let cell = self.pop_cell(size, slow);
            let v = self.init_array(cell, size, dense.unwrap_or(0), &vals);
            self.b.ins().jump(join, &[v.into()]);
        } else {
            self.b.ins().jump(slow, &[]);
        }
        self.b.switch_to_block(slow);
        let (at, len) = (self.k64(at), self.k64(n as u64));
        let made = self.call_fn(vmj::new_array as *const () as usize, &[I64, I64], Some(I64), &[at, len]).unwrap();
        self.b.ins().jump(join, &[made.into()]);
        self.b.switch_to_block(join);
        self.write_through(i.a(), arr, true);
    }

    /// `NewObj A B C` with its shape: an object literal of the C values at R[B..], made inline as
    /// `op_newobj` makes it (the slots past the values undefined), or by the VM
    /// (`vmj::new_object`).
    pub(super) fn new_obj(&mut self, i: &Ins) {
        let (a, b, n) = (i.a(), i.b(), i.c());
        // The literal's shape, in the realm that runs it (the words after the instruction, set
        // when the module was loaded: `Proto::literals_in_realm`).
        let shape = self.p.code[i.pc + 1] as u64 | (self.p.code[i.pc + 2] as u64) << 32;
        let cap = unsafe { vmj::literal_cap(shape as usize) };
        let (vals, moved) = self.gather(b, n);
        let (slow, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let obj = self.b.append_block_param(join, I64);
        let size = layout::INLINE as usize + 8 * cap;
        if size <= layout::MAX_SMALL {
            let cell = self.pop_cell(vmj::cell_room(size), slow);
            let hdr = self.k64(vmj::header_word(kinds::OBJECT, 0, 0, 0));
            self.b.ins().store(mem(), hdr, cell, 0);
            let s = self.k64(shape);
            self.b.ins().store(mem(), s, cell, layout::SHAPE);
            let zero = self.k64(0);
            self.b.ins().store(mem(), zero, cell, layout::EXTRA);
            let undef = self.k64(Value::UNDEFINED.bits());
            for j in 0..cap {
                let v = if j < n { vals[j] } else { undef };
                self.b.ins().store(mem(), v, cell, layout::INLINE + 8 * j as i32);
            }
            let v = self.object_value(cell);
            self.b.ins().jump(join, &[v.into()]);
        } else {
            self.b.ins().jump(slow, &[]);
        }
        self.b.switch_to_block(slow);
        let s = self.k64(shape);
        let made = self.alloc_call(vmj::new_object as *const () as usize, &[s], &vals);
        self.b.ins().jump(join, &[made.into()]);
        self.b.switch_to_block(join);
        self.literal_made(a, b, &moved, obj);
    }

    /// `NewTarget A C`: R[A] takes the new target from the VM (undefined after: a call without
    /// `new` finds it so); a class constructor called without `new` (C) raises in the handler.
    pub(super) fn new_target(&mut self, i: &Ins) {
        let nt = self.b.ins().load(I64, mem(), self.vm, layout::VM_NEW_TARGET);
        let (take, slow, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        if i.c() != 0 {
            let none = self.b.ins().icmp_imm_u(IntCC::Equal, nt, Value::UNDEFINED.bits() as i64);
            self.b.ins().brif(none, slow, &[], take, &[]);
        } else {
            self.b.ins().jump(take, &[]);
        }
        self.b.switch_to_block(take);
        // The VM's count moves to the register.
        let undef = self.k64(Value::UNDEFINED.bits());
        self.b.ins().store(mem(), undef, self.vm, layout::VM_NEW_TARGET);
        let before = self.reps.clone();
        self.set_frame(i.a(), nt);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(slow);
        self.step_vm(i);
        self.b.ins().jump(done, &[]);
        self.reps = before;
        self.b.switch_to_block(done);
        self.reps[i.a()] = Rep::Frame;
    }

    /// `ToDense A B`: nothing when R[A] is an array of the kind already (an array literal of
    /// doubles the VM has just made dense, a Mat4's own array), else `dense::make`.
    pub(super) fn to_dense(&mut self, i: &Ins) {
        let x = self.bits(i.a());
        let int = i.b() == 1;
        let (objb, call, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], done, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let want = Self::kind_word(kinds::ARRAY, if int { kinds::DENSE_I32 } else { kinds::DENSE_F64 });
        let already = self.b.ins().icmp_imm_u(IntCC::Equal, kind, want as i64);
        self.b.ins().brif(already, done, &[], call, &[]);
        self.b.switch_to_block(call);
        let mode = self.k32(int as i64);
        self.call_fn(vmj::to_dense as *const () as usize, &[I64, I32], None, &[x, mode]);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    /// `NewSelf A B C` with its window stored: the instance made inline when the constructor's proto
    /// caches it and the cache holds for this closure (`func::new_this`'s fast path: the closure's
    /// shape, its `prototype` the one the instance's shape was made for, still a prototype), then
    /// the constructor entered (`vmj::enter_new`): the call's status. Anything else jumps to
    /// `generic` before it has done anything. The instance's count is 2 (R[C], `this`); the
    /// prototype gets the count its instances hold (`Shape::counted`: every cached instance shape
    /// has one); a constructor that reads its new target (`NEW_TARGET`) finds the callee in the VM.
    pub(super) fn new_inline(&mut self, i: &Ins, pcp: ir::Value, generic: Block) -> ir::Value {
        let (a, c) = (i.a(), i.c());
        let f = self.load_slot(a);
        let next = |s: &mut Self, ok: ir::Value| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], generic, &[]);
            s.b.switch_to_block(b);
        };
        let obj = self.is_object(f);
        next(self, obj);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
        next(self, closure);
        let p = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_PROTO);
        let fl = self.b.ins().uload8(I32, mem(), p, layout::PROTO_FLAGS);
        let m = self.b.ins().band_imm_u(fl, (vmj::flags::CTOR | vmj::flags::DERIVED | vmj::flags::FORWARD) as i64);
        let plain = self.b.ins().icmp_imm_u(IntCC::Equal, m, vmj::flags::CTOR as i64);
        next(self, plain);
        let free = self.b.ins().load(I64, mem(), p, layout::PROTO_INST_FREE);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, free, 0);
        next(self, some);
        let fs = self.b.ins().load(I64, mem(), p, layout::PROTO_INST_FN_SHAPE);
        let cs = self.b.ins().load(I64, mem(), fp, layout::SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, fs, cs);
        next(self, same);
        // The shape still holds (a class's layout is proved under the prototype epoch).
        let ea = self.b.ins().load(I64, mem(), p, layout::PROTO_INST_EPOCH_AT);
        let now = self.b.ins().load(I32, raw(), ea, 0);
        let then = self.b.ins().load(I32, mem(), p, layout::PROTO_INST_EPOCH);
        let stands = self.b.ins().icmp(IntCC::Equal, now, then);
        next(self, stands);
        let slot = self.b.ins().uload32(mem(), p, layout::PROTO_INST_PROTO_SLOT);
        let extra = self.b.ins().load(I64, mem(), fp, layout::EXTRA);
        let off = self.b.ins().ishl_imm_u(slot, 3);
        let at = self.b.ins().iadd(extra, off);
        let pv = self.b.ins().load(I64, mem(), at, 0);
        let pobj = self.is_object(pv);
        next(self, pobj);
        let pp = self.ptr(pv);
        let shape = self.b.ins().load(I64, mem(), p, layout::PROTO_INST_SHAPE);
        let sp = self.b.ins().load(I64, mem(), shape, layout::SHAPE_PROTO);
        let made_for = self.b.ins().icmp(IntCC::Equal, sp, pp);
        next(self, made_for);
        let ps = self.b.ins().load(I64, mem(), pp, layout::SHAPE);
        let marked = self.b.ins().uload8(I32, mem(), ps, layout::SHAPE_IS_PROTO);
        let marked = self.b.ins().icmp_imm_u(IntCC::NotEqual, marked, 0);
        next(self, marked);
        // The cell, off the free list of its size class.
        let cell = self.b.ins().load(I64, mem(), free, 0);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, cell, 0);
        let some = self.guard(some);
        next(self, some);
        let link = self.b.ins().load(I64, mem(), cell, layout::FREE_NEXT);
        self.b.ins().store(mem(), link, free, 0);
        if let Some(n) = vmj::alloc_counter() {
            let at = self.k64(n as u64);
            let n = self.b.ins().load(I64, mem(), at, 0);
            let n = self.b.ins().iadd_imm_s(n, 1);
            self.b.ins().store(mem(), n, at, 0);
        }
        let hdr = self.k64(vmj::header_word(kinds::OBJECT, 0, 0, 0) + 1);
        self.b.ins().store(mem(), hdr, cell, 0);
        self.b.ins().store(mem(), shape, cell, layout::SHAPE);
        let zero = self.k64(0);
        self.b.ins().store(mem(), zero, cell, layout::EXTRA);
        // A layout's fields: each a zero of its kind (`Proto::inst_zeros`).
        let nz = self.b.ins().uload32(mem(), p, layout::PROTO_INST_NZEROS);
        let zs = self.b.ins().load(I64, mem(), p, layout::PROTO_INST_ZEROS);
        let (head, body, out) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let k = self.b.append_block_param(head, I64);
        self.b.ins().jump(head, &[zero.into()]);
        self.b.switch_to_block(head);
        let more = self.b.ins().icmp(IntCC::UnsignedLessThan, k, nz);
        self.b.ins().brif(more, body, &[], out, &[]);
        self.b.switch_to_block(body);
        let off = self.b.ins().ishl_imm_u(k, 3);
        let from = self.b.ins().iadd(zs, off);
        let z = self.b.ins().load(I64, mem(), from, 0);
        let to = self.b.ins().iadd(cell, off);
        self.b.ins().store(mem(), z, to, layout::INLINE);
        let k1 = self.b.ins().iadd_imm_s(k, 1);
        self.b.ins().jump(head, &[k1.into()]);
        self.b.switch_to_block(out);
        // The prototype's count, which every instance of a counted shape holds.
        let rc = self.b.ins().load(I32, mem(), pp, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(mem(), rc, pp, layout::RC);
        let this = self.object_value(cell);
        self.set_frame(c, this);
        self.set_frame(a + 3, this);
        // The new target, for a constructor whose first instruction takes it.
        let wants = self.b.ins().band_imm_u(fl, vmj::flags::NEW_TARGET as i64);
        let (give, enter) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(wants, give, &[], enter, &[]);
        self.b.switch_to_block(give);
        let rc = self.b.ins().load(I32, mem(), fp, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(mem(), rc, fp, layout::RC);
        let old = self.b.ins().load(I64, mem(), self.vm, layout::VM_NEW_TARGET);
        self.b.ins().store(mem(), f, self.vm, layout::VM_NEW_TARGET);
        self.release_if_heap(old);
        self.b.ins().jump(enter, &[]);
        self.b.switch_to_block(enter);
        let (via_vm, after) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(via_vm);
        let status = self.b.append_block_param(after, I32);
        let r = self.direct_call(i, fp, pcp, false, via_vm);
        self.b.ins().jump(after, &[r.into()]);
        self.b.switch_to_block(via_vm);
        let (vm, base) = (self.vm, self.base);
        let r = self.call_fn(vmj::enter_new as *const () as usize, &[I64, I64, I64], Some(I32), &[vm, base, pcp]).unwrap();
        self.b.ins().jump(after, &[r.into()]);
        self.b.switch_to_block(after);
        status
    }

    /// `NewStruct A B C` (`calls::new_struct`): the callee a closure of the constructor the
    /// instruction names (a function of the module, whose fields are known here), each number
    /// field's argument a number, then the arrays of the dense fields made dense (`to_dense`), the
    /// instance made inline as `new_inline` makes it (the constructor's cached instance shape, its
    /// prototype the one that shape was made for, a cell off its free list, under the epoch it was
    /// proved under, and the layout of its own fields: `Proto::inst_whole`) and its fields stored:
    /// R[C] holds it, a reference's count moved out of the window, a field given no argument its
    /// initialiser's constant (`Proto::layout_values`; a string field always takes an argument, the
    /// string the compiler loaded, counted in the frame before this as any argument). Any other callee, a number field given no number, miss
    /// before anything is done (the `new` as written); an empty or stale cache, an empty free
    /// list, go to the VM's `new_struct`, which makes it or misses, and so does every third pass in
    /// the fuel mode.
    ///
    /// One whose instance is not made (`Plan::removed`: `scalar.rs`) makes the same tests but the
    /// free list's, and its fields' values and its layout go to variables (`Virtual`) with a count
    /// on the prototype; one the VM made is taken apart into them, its cell freed. R[C] holds
    /// undefined.
    pub(super) fn new_struct(&mut self, i: &Ins, edges: &Edges) {
        use tsundere_core::vm::Ty;
        let (a, n, c) = (i.a(), i.b(), i.c());
        let (map, dense) = (self.p.code[i.pc + 2] as u64 | (self.p.code[i.pc + 3] as u64) << 32, self.p.code[i.pc + 4]);
        let q = vmj::module_proto(self.p, self.p.code[i.pc + 1] as usize);
        // SAFETY: the verifier proved the function a base class's constructor of the module with a
        // layout and its fields' values.
        let (field_kinds, values): (Vec<Ty>, Vec<u64>) = unsafe { ((*q).layout_fields.iter().map(|f| f.1).collect(), (*q).layout_values.iter().map(|v| v.bits()).collect()) };
        let arg = |j: usize| -> Option<usize> {
            let x = ((map >> (4 * j)) & 0xF) as usize;
            ((dense >> (2 * j)) & 3 != tsundere_core::interp::NEW_STRUCT_NONE).then_some(a + 4 + x)
        };
        let f = self.bits(a);
        // The plan reads every argument (`plan::step`).
        let vals: Vec<ir::Value> = (a + 4..a + 4 + n).map(|r| self.bits(r)).collect();
        let val = |r: usize| vals[r - a - 4];
        let before = self.reps.clone();
        let (missb, slow, hitb) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let next = |s: &mut Self, ok: ir::Value, other: Block| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], other, &[]);
            s.b.switch_to_block(b);
        };
        // The callee: a closure of the constructor.
        let obj = self.is_object(f);
        next(self, obj, missb);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let closure = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::CLOSURE as i64);
        next(self, closure, missb);
        let p = self.b.ins().load(I64, mem(), fp, layout::CLOSURE_PROTO);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, p, q as i64);
        next(self, same, missb);
        // A number field's argument is a number (compiled ones are).
        for (j, k) in field_kinds.iter().enumerate() {
            if let Some(r) = arg(j)
                && *k != Ty::Dyn
                && !matches!(self.reps[r], Rep::Int | Rep::Float)
            {
                let v = val(r);
                let (int, dbl) = (self.is_int(v), self.is_double(v));
                let num = self.b.ins().bor(int, dbl);
                next(self, num, missb);
            }
        }
        // The arrays of the dense fields, made dense as the constructor's store makes them.
        for (j, k) in field_kinds.iter().enumerate() {
            let d = (dense >> (2 * j)) & 3;
            if let (Some(r), true, Ty::Dyn) = (arg(j), d != 0, k) {
                let v = val(r);
                let (objb, call, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                let obj = self.is_object(v);
                self.b.ins().brif(obj, objb, &[], done, &[]);
                self.b.switch_to_block(objb);
                let xp = self.ptr(v);
                let word = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
                let want = Self::kind_word(kinds::ARRAY, if d == 2 { kinds::DENSE_I32 } else { kinds::DENSE_F64 });
                let already = self.b.ins().icmp_imm_u(IntCC::Equal, word, want as i64);
                self.b.ins().brif(already, done, &[], call, &[]);
                self.b.switch_to_block(call);
                let mode = self.k32((d == 2) as i64);
                self.call_fn(vmj::to_dense as *const () as usize, &[I64, I32], None, &[v, mode]);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
            }
        }
        // The instance, as `func::new_this`'s fast path makes it (`new_inline`'s checks).
        let virt = self.plan.removed.contains_key(&i.pc).then(|| self.new_virtual(q, false));
        let qv = self.k64(q as u64);
        let free = self.b.ins().load(I64, mem(), qv, layout::PROTO_INST_FREE);
        if virt.is_none() {
            let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, free, 0);
            next(self, some, slow);
        }
        let fs = self.b.ins().load(I64, mem(), qv, layout::PROTO_INST_FN_SHAPE);
        let cs = self.b.ins().load(I64, mem(), fp, layout::SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, fs, cs);
        next(self, same, slow);
        // The layout is proved under the prototype epoch, and must be the layout of exactly the
        // class's own fields, which the stores below take by their places.
        let ea = self.b.ins().load(I64, mem(), qv, layout::PROTO_INST_EPOCH_AT);
        let now = self.b.ins().load(I32, raw(), ea, 0);
        let then = self.b.ins().load(I32, mem(), qv, layout::PROTO_INST_EPOCH);
        let stands = self.b.ins().icmp(IntCC::Equal, now, then);
        next(self, stands, slow);
        let whole = self.b.ins().uload8(I32, mem(), qv, layout::PROTO_INST_WHOLE);
        let whole = self.b.ins().icmp_imm_u(IntCC::NotEqual, whole, 0);
        next(self, whole, slow);
        let slot = self.b.ins().uload32(mem(), qv, layout::PROTO_INST_PROTO_SLOT);
        let extra = self.b.ins().load(I64, mem(), fp, layout::EXTRA);
        let off = self.b.ins().ishl_imm_u(slot, 3);
        let at = self.b.ins().iadd(extra, off);
        let pv = self.b.ins().load(I64, mem(), at, 0);
        let pobj = self.is_object(pv);
        next(self, pobj, slow);
        let pp = self.ptr(pv);
        let shape = self.b.ins().load(I64, mem(), qv, layout::PROTO_INST_SHAPE);
        let sp = self.b.ins().load(I64, mem(), shape, layout::SHAPE_PROTO);
        let made_for = self.b.ins().icmp(IntCC::Equal, sp, pp);
        next(self, made_for, slow);
        let ps = self.b.ins().load(I64, mem(), pp, layout::SHAPE);
        let marked = self.b.ins().uload8(I32, mem(), ps, layout::SHAPE_IS_PROTO);
        let marked = self.b.ins().icmp_imm_u(IntCC::NotEqual, marked, 0);
        next(self, marked, slow);
        if let Some(v) = virt {
            let mut bits = Vec::new();
            for (j, k) in field_kinds.iter().enumerate() {
                bits.push(match arg(j) {
                    None => self.k64(values[j]),
                    Some(r) => self.slot_bits(*k, r, val(r)),
                });
            }
            return self.new_virtual_struct(i, edges, v, &bits, [shape, pv, pp], [missb, slow, hitb], &before);
        }
        let cell = self.b.ins().load(I64, mem(), free, 0);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, cell, 0);
        let some = self.guard(some);
        next(self, some, slow);
        let link = self.b.ins().load(I64, mem(), cell, layout::FREE_NEXT);
        self.b.ins().store(mem(), link, free, 0);
        if let Some(cnt) = vmj::alloc_counter() {
            let at = self.k64(cnt as u64);
            let x = self.b.ins().load(I64, mem(), at, 0);
            let x = self.b.ins().iadd_imm_s(x, 1);
            self.b.ins().store(mem(), x, at, 0);
        }
        let hdr = self.k64(vmj::header_word(kinds::OBJECT, 0, 0, 0));
        self.b.ins().store(mem(), hdr, cell, 0);
        self.b.ins().store(mem(), shape, cell, layout::SHAPE);
        let zero = self.k64(0);
        self.b.ins().store(mem(), zero, cell, layout::EXTRA);
        // Each field: its argument as the slot's kind holds it (`structs::value_of_kind`), or its
        // initialiser's constant (no heap value).
        for (j, k) in field_kinds.iter().enumerate() {
            let v = match arg(j) {
                None => self.k64(values[j]),
                Some(r) => self.slot_bits(*k, r, val(r)),
            };
            self.b.ins().store(mem(), v, cell, layout::INLINE + 8 * j as i32);
        }
        // The prototype's count, which every instance of a counted shape holds.
        let rc = self.b.ins().load(I32, mem(), pp, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(mem(), rc, pp, layout::RC);
        // A reference's count moved into its field: the window's slot holds undefined. An
        // uncounted argument (`Ins::keeps`) has none to move: its field's is taken here.
        let undef = self.k64(Value::UNDEFINED.bits());
        for (j, k) in field_kinds.iter().enumerate() {
            if let (Some(r), Ty::Dyn) = (arg(j), k) {
                if self.reps[r].in_frame() {
                    self.b.ins().store(mem(), undef, self.base, (8 * r) as i32);
                } else if self.reps[r] == Rep::Borrowed {
                    self.incref_if_heap(val(r));
                }
            }
        }
        let this = self.object_value(cell);
        self.set_frame(c, this);
        self.b.ins().jump(hitb, &[]);

        // The VM: the window and R[C] as the frame holds them.
        self.b.switch_to_block(slow);
        self.count("new struct through the VM", i.pc);
        let mut regs = vec![a];
        regs.extend(a + 4..a + 4 + n);
        regs.push(c);
        self.spill_many(&regs);
        let (base, pcp) = (self.base, self.code_at(i.pc));
        let r = self.call_fn(vmj::new_struct as *const () as usize, &[I64, I64], Some(I32), &[base, pcp]).unwrap();
        self.b.ins().brif(r, hitb, &[], missb, &[]);

        self.b.switch_to_block(missb);
        self.reps = before.clone();
        let (fall, target) = self.succs();
        self.goto_as(target, edges.1.as_ref().unwrap());

        self.b.switch_to_block(hitb);
        self.reps = before;
        for r in a + 1..self.reps.len() {
            self.reps[r] = Rep::Frame;
        }
        let v = self.load_slot(c);
        self.set(c, Rep::Loaded, v);
        self.goto_as(fall, &edges.0);
    }

    /// What `NewStruct` stores into a field of kind `k` given R[`r`] (its bits `v`): the value
    /// as the slot's kind holds it (`structs::value_of_kind`; the plan proved a number field a
    /// number).
    fn slot_bits(&mut self, k: tsundere_core::vm::Ty, r: usize, v: ir::Value) -> ir::Value {
        use tsundere_core::vm::Ty;
        match (k, self.reps[r]) {
            (Ty::Dyn, _) => v,
            (Ty::F64, Rep::Float) => v,
            (Ty::F64, Rep::Int) => {
                let x = self.b.use_var(self.vi[r]);
                let d = self.b.ins().fcvt_from_sint(F64, x);
                self.b.ins().bitcast(I64, MemFlagsData::new(), d)
            }
            (Ty::F64, _) => {
                let is_int = self.is_int(v);
                let x = self.b.ins().ireduce(I32, v);
                let d = self.b.ins().fcvt_from_sint(F64, x);
                let d = self.b.ins().bitcast(I64, MemFlagsData::new(), d);
                self.b.ins().select(is_int, d, v)
            }
            (_, Rep::Int) => v,
            (_, Rep::Float) => {
                let x = self.b.use_var(self.vf[r]);
                let n = self.to_int32(x);
                self.box_int(n)
            }
            (_, _) => {
                let (intb, dblb, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                let res = self.b.append_block_param(join, I64);
                let is_int = self.is_int(v);
                self.b.ins().brif(is_int, intb, &[], dblb, &[]);
                self.b.switch_to_block(intb);
                self.b.ins().jump(join, &[v.into()]);
                self.b.switch_to_block(dblb);
                let d = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
                let x = self.to_int32(d);
                let x = self.box_int(x);
                self.b.ins().jump(join, &[x.into()]);
                self.b.switch_to_block(join);
                res
            }
        }
    }

    /// The rest of a `NewStruct` whose instance is not made (`new_struct`, its tests passed so
    /// far in the current block; `bits` what its slots would hold, `[shape, pv, pp]` its layout and
    /// its prototype's value and cell; `[missb, slow, hitb]` its blocks): the variables of `v`
    /// given them and the count on the prototype taken, R[C] undefined. The VM's `new_struct`
    /// (`slow`, every third pass in the fuel mode too) makes a cell, which is taken apart into the
    /// variables and freed.
    #[allow(clippy::too_many_arguments)]
    fn new_virtual_struct(&mut self, i: &Ins, edges: &Edges, v: Virtual, bits: &[ir::Value], [shape, pv, pp]: [ir::Value; 3], [missb, slow, hitb]: [Block; 3], before: &[Rep]) {
        let (a, n, c) = (i.a(), i.b(), i.c());
        let go = self.b.create_block();
        let ok = self.guard_forced();
        self.b.ins().brif(ok, go, &[], slow, &[]);
        self.b.switch_to_block(go);
        for (f, x) in v.fields.iter().zip(bits) {
            self.b.def_var(*f, *x);
        }
        self.b.def_var(v.shape, shape);
        self.b.def_var(v.proto, pv);
        // The count on the prototype every instance of the layout holds.
        let rc = self.b.ins().load(I32, mem(), pp, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(mem(), rc, pp, layout::RC);
        let undef = self.k64(Value::UNDEFINED.bits());
        self.set_frame(c, undef);
        self.b.ins().jump(hitb, &[]);

        // The VM: the window and R[C] as the frame holds them; what it made taken apart.
        self.b.switch_to_block(slow);
        self.count("new struct through the VM", i.pc);
        let mut regs = vec![a];
        regs.extend(a + 4..a + 4 + n);
        regs.push(c);
        self.spill_many(&regs);
        let (base, pcp) = (self.base, self.code_at(i.pc));
        let r = self.call_fn(vmj::new_struct as *const () as usize, &[I64, I64], Some(I32), &[base, pcp]).unwrap();
        let took = self.b.create_block();
        self.b.ins().brif(r, took, &[], missb, &[]);
        self.b.switch_to_block(took);
        let o = self.load_slot(c);
        self.store_undef(base, (8 * c) as i32);
        let cell = self.ptr(o);
        let shape = self.b.ins().load(I64, mem(), cell, layout::SHAPE);
        let pcell = self.b.ins().load(I64, mem(), shape, layout::SHAPE_PROTO);
        for (j, f) in v.fields.iter().enumerate() {
            let x = self.b.ins().load(I64, mem(), cell, layout::INLINE + 8 * j as i32);
            self.b.def_var(*f, x);
        }
        self.b.def_var(v.shape, shape);
        let pv = self.object_value(pcell);
        self.b.def_var(v.proto, pv);
        let rc = self.b.ins().load(I32, mem(), pcell, layout::RC);
        let rc = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(mem(), rc, pcell, layout::RC);
        self.decref_inline(o);
        self.b.ins().jump(hitb, &[]);

        self.b.switch_to_block(missb);
        self.reps = before.to_vec();
        let (fall, target) = self.succs();
        self.goto_as(target, edges.1.as_ref().unwrap());

        self.b.switch_to_block(hitb);
        self.reps = before.to_vec();
        for r in a + 1..self.reps.len() {
            self.reps[r] = Rep::Frame;
        }
        let undef = self.k64(Value::UNDEFINED.bits());
        self.set(c, Rep::Loaded, undef);
        self.virt.push((c, v));
        self.goto_as(fall, &edges.0);
    }
}
