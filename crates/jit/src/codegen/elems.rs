//! Elements: dense arrays and typed arrays read and written inline (the guards, the invariant
//! facts of a typed array, the converting reads), and the generic element paths.

use super::*;

impl<'a> Gen<'a> {
    /// The index in R[r] as the guarded element instructions take it (`elements.rs`, `index`):
    /// an int32, or a double that is one; anything else `u32::MAX`, past every length.
    pub(super) fn index(&mut self, r: usize) -> ir::Value {
        let exact = |s: &mut Self, d: ir::Value| {
            let n = s.b.ins().fcvt_to_sint_sat(I32, d);
            let back = s.b.ins().fcvt_from_sint(F64, n);
            let ok = s.b.ins().fcmp(FloatCC::Equal, back, d);
            (n, ok)
        };
        match self.reps[r] {
            Rep::Int => self.b.use_var(self.vi[r]),
            Rep::Float => {
                let d = self.b.use_var(self.vf[r]);
                let (n, ok) = exact(self, d);
                let none = self.k32(-1);
                self.b.ins().select(ok, n, none)
            }
            _ => {
                let v = self.bits(r);
                let is_int = self.is_int(v);
                let is_double = self.is_double(v);
                let n_int = self.b.ins().ireduce(I32, v);
                let d = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
                let (n_dbl, ok) = exact(self, d);
                let ok = self.b.ins().band(ok, is_double);
                let none = self.k32(-1);
                let n_dbl = self.b.ins().select(ok, n_dbl, none);
                self.b.ins().select(is_int, n_int, n_dbl)
            }
        }
    }

    /// The index in R[r] when it is an int32 value (the untyped element paths' fast test), else
    /// `u32::MAX`.
    pub(super) fn int_index(&mut self, r: usize) -> ir::Value {
        // A double that is an int32 exactly is that index (`a[2.0]` is `a[2]`): an index computed
        // with the program's numbers (`base + i * stride`, `perm[x] + y`) is one, in a `Float`
        // register or boxed.
        self.index(r)
    }

    /// Whether `x` is an object whose kind and `hdr.a`, under `mask`, are `want`, and `ix` is below
    /// its length (`len_at`): an `i8`. On a hit, `(cell, the element's address)` are computed in
    /// the block `then` it jumps to.
    pub(super) fn array_guard(&mut self, x: ir::Value, ix: ir::Value, mask: u16, want: u16, then: Block, miss: Block) -> (ir::Value, ir::Value) {
        let (objb, kindb) = (self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], miss, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let kind = self.b.ins().band_imm_u(kind, mask as i64);
        let ok = self.b.ins().icmp_imm_u(IntCC::Equal, kind, want as i64);
        let ok = self.guard(ok);
        self.b.ins().brif(ok, kindb, &[], miss, &[]);
        self.b.switch_to_block(kindb);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        self.b.ins().brif(inside, then, &[], miss, &[]);
        (xp, len)
    }

    /// The address of element `ix` (an `i32` below the length) of the array at `xp`.
    pub(super) fn elem_addr(&mut self, xp: ir::Value, ix: ir::Value) -> ir::Value {
        let elems = self.b.ins().load(I64, mem(), xp, layout::ARRAY_ELEMS);
        let ix = self.b.ins().uextend(I64, ix);
        let off = self.b.ins().ishl_imm_u(ix, 3);
        self.b.ins().iadd(elems, off)
    }

    pub(super) fn kind_word(kind: u8, a: u8) -> u16 {
        u16::from_ne_bytes([kind, a])
    }

    /// `GetElemF` / `W` / `V`: the dense array's kind (any array without holes for `V`) and the
    /// index, exactly the handler's test; a miss is the jump.
    pub(super) fn get_dense(&mut self, i: &Ins, kind: Kind, edges: &Edges) {
        let x = self.bits(i.b());
        let ix = self.index(i.c());
        let (then, missb) = (self.b.create_block(), self.b.create_block());
        let (mask, want) = match kind {
            Kind::F => (0xffff, Self::kind_word(kinds::ARRAY, kinds::DENSE_F64)),
            Kind::W => (0xffff, Self::kind_word(kinds::ARRAY, kinds::DENSE_I32)),
            Kind::V => (Self::kind_word(0xff, kinds::HOLEY), Self::kind_word(kinds::ARRAY, 0)),
        };
        let (xp, _) = self.array_guard(x, ix, mask, want, then, missb);
        self.b.switch_to_block(then);
        let before = self.reps.clone();
        let at = self.elem_addr(xp, ix);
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
        self.b.switch_to_block(missb);
        self.miss(i, edges);
    }

    /// `SetElemF` / `W`: the dense array's kind and the index; a miss is the jump.
    pub(super) fn set_dense(&mut self, i: &Ins, kind: Kind) {
        let x = self.bits(i.a());
        let ix = self.index(i.b());
        let v = match kind {
            Kind::F => {
                let f = self.f(i.c());
                self.b.ins().bitcast(I64, MemFlagsData::new(), f)
            }
            _ => {
                let n = self.w(i.c());
                self.box_int(n)
            }
        };
        let (then, missb) = (self.b.create_block(), self.b.create_block());
        let bits = if kind == Kind::F { kinds::DENSE_F64 } else { kinds::DENSE_I32 };
        let (xp, _) = self.array_guard(x, ix, 0xffff, Self::kind_word(kinds::ARRAY, bits), then, missb);
        self.b.switch_to_block(then);
        let at = self.elem_addr(xp, ix);
        self.b.ins().store(mem(), v, at, 0);
        let (fall, target) = self.succs();
        self.goto(fall);
        self.b.switch_to_block(missb);
        self.goto(target);
    }

    /// The typed array R[r] holds at the entry, if it holds one (`TypedFact`): its element type,
    /// data and length loaded once, here.
    pub(super) fn typed_fact(&mut self, r: usize) -> TypedFact {
        let x = self.load_slot(r);
        let (objb, tb, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let ok = self.b.append_block_param(join, I8);
        let elem = self.b.append_block_param(join, I32);
        let data = self.b.append_block_param(join, I64);
        let len = self.b.append_block_param(join, I32);
        let (no, z32, z64) = (self.b.ins().iconst(I8, 0), self.k32(0), self.k64(0));
        let none = [no.into(), z32.into(), z64.into(), z32.into()];
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], join, &none);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let typed = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::TYPED as i64);
        self.b.ins().brif(typed, tb, &[], join, &none);
        self.b.switch_to_block(tb);
        let yes = self.b.ins().iconst(I8, 1);
        let e = self.b.ins().uload8(I32, mem(), xp, layout::HDR_A);
        let d = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
        let l = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
        self.b.ins().jump(join, &[yes.into(), e.into(), d.into(), l.into()]);
        self.b.switch_to_block(join);
        TypedFact { ok, elem, data, len }
    }

    /// When R[r] is a typed array known at the entry (`facts`): to `typed` if it is one (a guard),
    /// else on in a new block.
    pub(super) fn typed_known(&mut self, r: usize, typed: Block) {
        let Some(f) = self.facts[r] else { return };
        let ok = self.guard(f.ok);
        let other = self.b.create_block();
        self.b.ins().brif(ok, typed, &[], other, &[]);
        self.b.switch_to_block(other);
    }

    /// A typed array's guard: `x` (R[r]) a typed array and `ix` below its length; then, in `then`,
    /// its element type and its data. A typed array known at the entry (`facts`) tests the index
    /// alone.
    pub(super) fn typed_guard(&mut self, r: usize, x: ir::Value, ix: ir::Value, then: Block, miss: Block) -> (ir::Value, ir::Value) {
        let elem = self.b.append_block_param(then, I32);
        let data = self.b.append_block_param(then, I64);
        // R[r] holds what it held at the entry: no typed array there, none here.
        if let Some(f) = self.facts[r] {
            let (fast, fin) = (self.b.create_block(), self.b.create_block());
            let ok = self.guard(f.ok);
            self.b.ins().brif(ok, fast, &[], miss, &[]);
            self.b.switch_to_block(fast);
            let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, f.len);
            self.b.ins().brif(inside, fin, &[], miss, &[]);
            self.b.switch_to_block(fin);
            self.b.ins().jump(then, &[f.elem.into(), f.data.into()]);
            self.b.switch_to_block(then);
            return (elem, data);
        }
        let (objb, kindb, inb) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], miss, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let ok = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::TYPED as i64);
        let ok = self.guard(ok);
        self.b.ins().brif(ok, kindb, &[], miss, &[]);
        self.b.switch_to_block(kindb);
        let len = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        self.b.ins().brif(inside, inb, &[], miss, &[]);
        self.b.switch_to_block(inb);
        let e = self.b.ins().uload8(I32, mem(), xp, layout::HDR_A);
        let d = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
        self.b.ins().jump(then, &[e.into(), d.into()]);
        self.b.switch_to_block(then);
        (elem, data)
    }

    /// The address of element `ix` of `size` bytes at `data`.
    pub(super) fn typed_addr(&mut self, data: ir::Value, ix: ir::Value, size: i64) -> ir::Value {
        let ix = self.b.ins().uextend(I64, ix);
        let off = if size == 1 { ix } else { self.b.ins().imul_imm_s(ix, size) };
        self.b.ins().iadd(data, off)
    }

    /// Branches on the element type `elem` to one block per type in `cases`, else to `other`.
    pub(super) fn switch_elem(&mut self, elem: ir::Value, cases: &[(&[Elem], Block)], other: Block) {
        for (n, (types, block)) in cases.iter().enumerate() {
            let mut c = None;
            for t in types.iter() {
                let e = self.b.ins().icmp_imm_u(IntCC::Equal, elem, *t as i64);
                c = Some(match c {
                    None => e,
                    Some(c) => self.b.ins().bor(c, e),
                });
            }
            let next = if n + 1 == cases.len() { other } else { self.b.create_block() };
            self.b.ins().brif(c.unwrap(), *block, &[], next, &[]);
            if n + 1 < cases.len() {
                self.b.switch_to_block(next);
            }
        }
    }

    /// `GetTypedF` / `W`: the common element types inline (bytes, int32s, floats), the others
    /// through the handler; a miss is the jump.
    pub(super) fn get_typed(&mut self, i: &Ins, kind: Kind, edges: &Edges) {
        let x = self.bits(i.b());
        let ix = self.index(i.c());
        let (then, missb, slow) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let (elem, data) = self.typed_guard(i.b(), x, ix, then, missb);
        let before = self.reps.clone();
        let (u8b, i32b) = (self.b.create_block(), self.b.create_block());
        if kind == Kind::F {
            let (f64b, f32b) = (self.b.create_block(), self.b.create_block());
            self.switch_elem(
                elem,
                &[(&[Elem::Uint8, Elem::Uint8Clamped], u8b), (&[Elem::Float64], f64b), (&[Elem::Float32], f32b), (&[Elem::Int32], i32b)],
                slow,
            );
            self.b.switch_to_block(f64b);
            let at = self.typed_addr(data, ix, 8);
            let v = self.b.ins().load(F64, raw(), at, 0);
            let v = self.canonical(v);
            self.hit(i, kind, v, edges);
            self.reps = before.clone();
            self.b.switch_to_block(f32b);
            let at = self.typed_addr(data, ix, 4);
            let v = self.b.ins().load(F32, raw(), at, 0);
            let v = self.b.ins().fpromote(F64, v);
            let v = self.canonical(v);
            self.hit(i, kind, v, edges);
            self.reps = before.clone();
        } else {
            self.switch_elem(elem, &[(&[Elem::Uint8, Elem::Uint8Clamped], u8b), (&[Elem::Int32], i32b)], slow);
        }
        self.b.switch_to_block(u8b);
        let at = self.typed_addr(data, ix, 1);
        let n = self.b.ins().uload8(I32, raw(), at, 0);
        let v = if kind == Kind::F { self.b.ins().fcvt_from_sint(F64, n) } else { n };
        self.hit(i, kind, v, edges);
        self.reps = before.clone();
        self.b.switch_to_block(i32b);
        let at = self.typed_addr(data, ix, 4);
        let n = self.b.ins().load(I32, raw(), at, 0);
        let v = if kind == Kind::F { self.b.ins().fcvt_from_sint(F64, n) } else { n };
        self.hit(i, kind, v, edges);
        self.reps = before.clone();

        self.b.switch_to_block(slow);
        self.guarded_step(i, Some(kind), edges);
        self.b.switch_to_block(missb);
        self.miss(i, edges);
    }

    /// `SetTypedF` / `W`: the common element types inline, the others through the handler; a
    /// miss is the jump.
    pub(super) fn set_typed(&mut self, i: &Ins, kind: Kind) {
        let x = self.bits(i.a());
        let ix = self.index(i.b());
        let (then, missb, slow, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let val = if kind == Kind::F { self.f(i.c()) } else { self.w(i.c()) };
        let (elem, data) = self.typed_guard(i.a(), x, ix, then, missb);
        let (clampb, i32b) = (self.b.create_block(), self.b.create_block());
        if kind == Kind::F {
            let (f64b, f32b, u8b) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            self.switch_elem(
                elem,
                &[(&[Elem::Uint8Clamped], clampb), (&[Elem::Float64], f64b), (&[Elem::Float32], f32b), (&[Elem::Uint8, Elem::Int8], u8b), (&[Elem::Int32, Elem::Uint32], i32b)],
                slow,
            );
            self.b.switch_to_block(f64b);
            let at = self.typed_addr(data, ix, 8);
            self.b.ins().store(raw(), val, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(f32b);
            let at = self.typed_addr(data, ix, 4);
            let v = self.b.ins().fdemote(F32, val);
            self.b.ins().store(raw(), v, at, 0);
            self.b.ins().jump(done, &[]);
            // Clamped to [0, 255], rounded to even, NaN 0 (`typedarray::store`).
            self.b.switch_to_block(clampb);
            let zero = self.b.ins().f64const(0.0);
            let max = self.b.ins().f64const(255.0);
            let c = self.b.ins().fmax(val, zero);
            let c = self.b.ins().fmin(c, max);
            let c = self.b.ins().nearest(c);
            let n = self.b.ins().fcvt_to_uint_sat(I32, c);
            let at = self.typed_addr(data, ix, 1);
            self.b.ins().istore8(raw(), n, at, 0);
            self.b.ins().jump(done, &[]);
            // ToInt32, whose low bits are an `Int8` / `Uint8` element's, all of an `Int32` / `Uint32`
            // one's (ToUint32 has the same bits).
            self.b.switch_to_block(u8b);
            let n = self.to_int32(val);
            let at = self.typed_addr(data, ix, 1);
            self.b.ins().istore8(raw(), n, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(i32b);
            let n = self.to_int32(val);
            let at = self.typed_addr(data, ix, 4);
            self.b.ins().store(raw(), n, at, 0);
            self.b.ins().jump(done, &[]);
        } else {
            let u8b = self.b.create_block();
            self.switch_elem(elem, &[(&[Elem::Uint8, Elem::Int8], u8b), (&[Elem::Uint8Clamped], clampb), (&[Elem::Int32, Elem::Uint32], i32b)], slow);
            self.b.switch_to_block(u8b);
            let at = self.typed_addr(data, ix, 1);
            self.b.ins().istore8(raw(), val, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(clampb);
            let lo = self.k32(0);
            let hi = self.k32(255);
            let n = self.b.ins().smax(val, lo);
            let n = self.b.ins().smin(n, hi);
            let at = self.typed_addr(data, ix, 1);
            self.b.ins().istore8(raw(), n, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(i32b);
            let at = self.typed_addr(data, ix, 4);
            self.b.ins().store(raw(), val, at, 0);
            self.b.ins().jump(done, &[]);
        }
        let (fall, target) = self.succs();
        self.b.switch_to_block(done);
        self.goto(fall);
        self.b.switch_to_block(slow);
        let edges = (State { rep: self.reps.clone(), init: self.init.clone(), some: self.some.clone() }, None);
        self.guarded_step(i, None, &edges);
        self.b.switch_to_block(missb);
        self.goto(target);
    }

    /// The guard of a guess (`Ins::guess`) that `x` is what the source declared the receiver of a
    /// `length` to be (`plan::LenOf`): its length, an `i32`, in a new block; anything else leaves
    /// before the instruction (`guess_failed`), with the representations as they are now; so
    /// does an array's count past `i32::MAX`.
    pub(super) fn len_exact(&mut self, i: &Ins, x: ir::Value, of: plan::LenOf) -> ir::Value {
        let (hit, miss) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(miss);
        let at = match of {
            plan::LenOf::Str => {
                let tag = self.b.ins().ushr_imm_u(x, 48);
                let is_str = self.b.ins().icmp_imm_u(IntCC::Equal, tag, layout::STRING_TAG as i64);
                self.b.ins().brif(is_str, hit, &[], miss, &[]);
                layout::STR_LEN
            }
            plan::LenOf::Array | plan::LenOf::Typed => {
                let (kind, at) = if of == plan::LenOf::Array { (kinds::ARRAY, layout::ARRAY_LEN) } else { (kinds::TYPED, layout::TYPED_LEN) };
                let objb = self.b.create_block();
                let obj = self.is_object(x);
                self.b.ins().brif(obj, objb, &[], miss, &[]);
                self.b.switch_to_block(objb);
                let xp = self.ptr(x);
                let k = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
                let ok = self.b.ins().icmp_imm_u(IntCC::Equal, k, kind as i64);
                self.b.ins().brif(ok, hit, &[], miss, &[]);
                at
            }
        };
        self.b.switch_to_block(miss);
        let before = self.reps.clone();
        self.guess_failed(i.pc, Vec::new());
        self.reps = before;
        self.b.switch_to_block(hit);
        let xp = self.ptr(x);
        let len = self.b.ins().load(I32, mem(), xp, at);
        if of == plan::LenOf::Array {
            // An array's count is a `u32`: one past `i32::MAX` is no int32, as in `len_w`.
            let fitb = self.b.create_block();
            let fits = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, len, 0);
            self.b.ins().brif(fits, fitb, &[], miss, &[]);
            self.b.switch_to_block(fitb);
        }
        len
    }

    /// `GetLenW`: an array's length up to `i32::MAX`, a typed array's, a string's; anything else
    /// the jump. A receiver the source declared one of them (a guess): that one's alone, anything
    /// else leaves.
    pub(super) fn len_w(&mut self, i: &Ins, edges: &Edges) {
        let x = self.bits(i.b());
        if i.guess && let Some(of) = plan::declared_len(self.p, i.pc) {
            let len = self.len_exact(i, x, of);
            self.hit(i, Kind::W, len, edges);
            return;
        }
        let (objb, arr, other, typed, missb) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let (prim, strb) = (self.b.create_block(), self.b.create_block());
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], prim, &[]);
        // A string: its length in units.
        self.b.switch_to_block(prim);
        let tag = self.b.ins().ushr_imm_u(x, 48);
        let is_str = self.b.ins().icmp_imm_u(IntCC::Equal, tag, layout::STRING_TAG as i64);
        self.b.ins().brif(is_str, strb, &[], missb, &[]);
        self.b.switch_to_block(strb);
        let before_str = self.reps.clone();
        let sp = self.ptr(x);
        let len = self.b.ins().load(I32, mem(), sp, layout::STR_LEN);
        self.hit(i, Kind::W, len, edges);
        self.reps = before_str;
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload8(I32, mem(), xp, layout::KIND);
        let is_arr = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::ARRAY as i64);
        self.b.ins().brif(is_arr, arr, &[], other, &[]);
        self.b.switch_to_block(other);
        let is_typed = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::TYPED as i64);
        self.b.ins().brif(is_typed, typed, &[], missb, &[]);
        let before = self.reps.clone();
        self.b.switch_to_block(arr);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let fits = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, len, 0);
        let fitb = self.b.create_block();
        self.b.ins().brif(fits, fitb, &[], missb, &[]);
        self.b.switch_to_block(fitb);
        self.hit(i, Kind::W, len, edges);
        self.reps = before.clone();
        self.b.switch_to_block(typed);
        let len = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
        self.hit(i, Kind::W, len, edges);
        self.reps = before;
        self.b.switch_to_block(missb);
        self.miss(i, edges);
    }

    /// The element `ix` of a typed array (its element type `elem`, its `data`, `ix` below its length) for the
    /// common element types, each case handed to `on` (which ends its block): bytes and int32s as
    /// an `i32`, floats as an `f64` (exact, as `typedarray::load` reads them). Any other type
    /// goes to `other`.
    pub(super) fn typed_cases(&mut self, elem: ir::Value, data: ir::Value, ix: ir::Value, other: Block, on: &mut dyn FnMut(&mut Self, Elt)) {
        let (u8b, i32b, f64b, f32b) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let (u16b, i16b, i8b) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.switch_elem(
            elem,
            &[
                (&[Elem::Uint8, Elem::Uint8Clamped], u8b),
                (&[Elem::Int32], i32b),
                (&[Elem::Float64], f64b),
                (&[Elem::Float32], f32b),
                (&[Elem::Uint16], u16b),
                (&[Elem::Int16], i16b),
                (&[Elem::Int8], i8b),
            ],
            other,
        );
        // The 16-bit elements (a mesh's indices) and a signed byte, widened as their type reads.
        self.b.switch_to_block(u16b);
        let at = self.typed_addr(data, ix, 2);
        let n = self.b.ins().uload16(I32, raw(), at, 0);
        on(self, Elt::I(n));
        self.b.switch_to_block(i16b);
        let at = self.typed_addr(data, ix, 2);
        let n = self.b.ins().sload16(I32, raw(), at, 0);
        on(self, Elt::I(n));
        self.b.switch_to_block(i8b);
        let at = self.typed_addr(data, ix, 1);
        let n = self.b.ins().sload8(I32, raw(), at, 0);
        on(self, Elt::I(n));
        self.b.switch_to_block(u8b);
        let at = self.typed_addr(data, ix, 1);
        let n = self.b.ins().uload8(I32, raw(), at, 0);
        on(self, Elt::I(n));
        self.b.switch_to_block(i32b);
        let at = self.typed_addr(data, ix, 4);
        let n = self.b.ins().load(I32, raw(), at, 0);
        on(self, Elt::I(n));
        self.b.switch_to_block(f64b);
        let at = self.typed_addr(data, ix, 8);
        let f = self.b.ins().load(F64, raw(), at, 0);
        on(self, Elt::F(f));
        self.b.switch_to_block(f32b);
        let at = self.typed_addr(data, ix, 4);
        let f = self.b.ins().load(F32, raw(), at, 0);
        let f = self.b.ins().fpromote(F64, f);
        on(self, Elt::F(f));
    }

    /// `GetNumF` / `W`: a number of an array without holes or of a typed array at an int32 index
    /// inline (`number_at`); anything else (a hole, a getter, a string) through the handler.
    pub(super) fn get_num(&mut self, i: &Ins, int: bool, imm: bool) {
        let x = self.bits(i.b());
        let ix = if imm { self.k32(opcode::sc(i.w) as i64) } else { self.int_index(i.c()) };
        if i.guess && let Some(elem) = plan::declared_elem(self.p, i.pc) {
            let data = self.typed_exact(i, x, ix, elem);
            let r = match (self.typed_read(elem, data, ix), int) {
                (Elt::I(n), true) => n,
                (Elt::I(n), false) => self.b.ins().fcvt_from_sint(F64, n),
                (Elt::F(f), true) => self.to_int32(f),
                (Elt::F(f), false) => self.canonical(f),
            };
            self.set(i.a(), if int { Rep::Int } else { Rep::Float }, r);
            self.num_cache = None;
            return;
        }
        if i.guess && let Some(d) = plan::declared_array(self.p, i.pc) {
            let at = self.array_exact(i, x, ix, d);
            let e = match d {
                plan::Declared::DenseF => Elt::F(self.b.ins().load(F64, mem(), at, 0)),
                plan::Declared::DenseW => Elt::I(self.b.ins().load(I32, mem(), at, 0)),
                // Any value: a number converted, anything else (a hole's undefined is none: the
                // array has no holes) leaves.
                plan::Declared::Plain => {
                    let v = self.b.ins().load(I64, mem(), at, 0);
                    self.number_exact(i, v, !int)
                }
            };
            let r = match (e, int) {
                (Elt::I(n), true) => n,
                (Elt::I(n), false) => self.b.ins().fcvt_from_sint(F64, n),
                (Elt::F(f), true) => self.to_int32(f),
                (Elt::F(f), false) => f,
            };
            self.set(i.a(), if int { Rep::Int } else { Rep::Float }, r);
            self.num_cache = None;
            return;
        }
        let (then, typed, tthen, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let res = self.b.append_block_param(join, if int { I32 } else { F64 });
        // The array the last read of this register proved (`num_cache`): its length and elements,
        // or a length of 0 when it is none.
        let len_out = self.b.append_block_param(join, I32);
        let elems_out = self.b.append_block_param(join, I64);
        let none = (self.k32(0), self.k64(0));
        // An element `v` read at `elems`: a number converted, anything else the slow path.
        let number = |g: &mut Self, v: ir::Value, len: ir::Value, elems: ir::Value| {
            let (intb, other, dblb) = (g.b.create_block(), g.b.create_block(), g.b.create_block());
            let is_int = g.is_int(v);
            g.b.ins().brif(is_int, intb, &[], other, &[]);
            g.b.switch_to_block(other);
            let is_double = g.is_double(v);
            g.b.ins().brif(is_double, dblb, &[], slow, &[]);
            g.b.switch_to_block(intb);
            let n = g.b.ins().ireduce(I32, v);
            let r = if int { n } else { g.b.ins().fcvt_from_sint(F64, n) };
            g.b.ins().jump(join, &[r.into(), len.into(), elems.into()]);
            g.b.switch_to_block(dblb);
            let d = g.b.ins().bitcast(F64, MemFlagsData::new(), v);
            let r = if int { g.to_int32(d) } else { g.canonical(d) };
            g.b.ins().jump(join, &[r.into(), len.into(), elems.into()]);
        };
        // A typed array known at the entry: straight to its element.
        self.typed_known(i.b(), typed);
        let full = self.b.create_block();
        match self.num_cache.filter(|c| c.0 == i.b()) {
            Some((_, len, elems)) => {
                // No code ran since that read: the array is the same, and so are its length and
                // its elements' block.
                let cached = self.b.create_block();
                let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
                self.b.ins().brif(inside, cached, &[], full, &[]);
                self.b.switch_to_block(cached);
                let ix64 = self.b.ins().uextend(I64, ix);
                let off = self.b.ins().ishl_imm_u(ix64, 3);
                let at = self.b.ins().iadd(elems, off);
                let v = self.b.ins().load(I64, mem(), at, 0);
                number(self, v, len, elems);
            }
            None => {
                self.b.ins().jump(full, &[]);
            }
        }
        self.b.switch_to_block(full);
        let (xp, len) = self.array_guard(x, ix, Self::kind_word(0xff, kinds::HOLEY), Self::kind_word(kinds::ARRAY, 0), then, typed);
        self.b.switch_to_block(then);
        let elems = self.b.ins().load(I64, mem(), xp, layout::ARRAY_ELEMS);
        let ix64 = self.b.ins().uextend(I64, ix);
        let off = self.b.ins().ishl_imm_u(ix64, 3);
        let at = self.b.ins().iadd(elems, off);
        let v = self.b.ins().load(I64, mem(), at, 0);
        number(self, v, len, elems);

        self.b.switch_to_block(typed);
        let (elem, data) = self.typed_guard(i.b(), x, ix, tthen, slow);
        self.typed_cases(elem, data, ix, slow, &mut |g: &mut Self, e| {
            let r = match (e, int) {
                (Elt::I(n), true) => n,
                (Elt::I(n), false) => g.b.ins().fcvt_from_sint(F64, n),
                (Elt::F(f), true) => g.to_int32(f),
                (Elt::F(f), false) => g.canonical(f),
            };
            g.b.ins().jump(join, &[r.into(), none.0.into(), none.1.into()]);
        });

        self.b.switch_to_block(slow);
        let before = self.reps.clone();
        self.step_vm(i);
        let r = self.reload(i.a(), if int { Kind::W } else { Kind::F });
        self.b.ins().jump(join, &[r.into(), none.0.into(), none.1.into()]);
        self.reps = before;

        self.b.switch_to_block(join);
        self.set(i.a(), if int { Rep::Int } else { Rep::Float }, res);
        // The read wrote R[A]: an array in it is no longer the one proved.
        self.num_cache = (i.a() != i.b()).then_some((i.b(), len_out, elems_out));
    }

    /// `GetNumsF A B C` (`elements.rs`): a dense `f64[]` array, a `Float32Array` or a
    /// `Float64Array` that has the n elements from s read inline, one test of its kind (and element
    /// type) and length for all, each element as `Value::number` gives it (the canonical NaN);
    /// anything else through the handler (a step), whose registers are reloaded. The fuel mode
    /// sends every third to the handler.
    pub(super) fn get_nums(&mut self, i: &Ins) {
        let (a, b) = (i.a(), i.b());
        let (start, n) = (i.c() & 15, (i.c() >> 4) + 1);
        let x = self.bits(b);
        let (objb, lenb, then, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let typedb = self.b.create_block();
        self.b.set_cold_block(slow);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let word = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let dense = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::ARRAY, kinds::DENSE_F64) as i64);
        self.b.ins().brif(dense, lenb, &[], typedb, &[]);
        self.b.switch_to_block(lenb);
        let len = self.b.ins().uload32(mem(), xp, layout::ARRAY_LEN);
        let all = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, len, (start + n) as i64);
        self.b.ins().brif(all, then, &[], slow, &[]);
        self.b.switch_to_block(then);
        let before = self.reps.clone();
        let elems = self.b.ins().load(I64, mem(), xp, layout::ARRAY_ELEMS);
        for k in 0..n {
            let d = self.b.ins().load(F64, mem(), elems, (8 * (start + k)) as i32);
            let d = self.canonical(d);
            self.set(a + k, Rep::Float, d);
        }
        self.b.ins().jump(join, &[]);
        let after = self.reps.clone();
        // A typed array of floats: its elements as doubles, each as `Value::number` gives it.
        self.b.switch_to_block(typedb);
        for (elem, size) in [(Elem::Float32, 4), (Elem::Float64, 8)] {
            let (hit, inb, other) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            let is = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::TYPED, elem as u8) as i64);
            self.b.ins().brif(is, hit, &[], other, &[]);
            self.b.switch_to_block(hit);
            let len = self.b.ins().uload32(mem(), xp, layout::TYPED_LEN);
            let all = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, len, (start + n) as i64);
            self.b.ins().brif(all, inb, &[], slow, &[]);
            self.b.switch_to_block(inb);
            self.reps = before.clone();
            let data = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
            for k in 0..n {
                let at = (size * (start + k)) as i32;
                let d = if size == 4 {
                    let f = self.b.ins().load(F32, mem(), data, at);
                    self.b.ins().fpromote(F64, f)
                } else {
                    self.b.ins().load(F64, mem(), data, at)
                };
                let d = self.canonical(d);
                self.set(a + k, Rep::Float, d);
            }
            self.b.ins().jump(join, &[]);
            assert!(self.reps == after, "tsundere-jit: {}: GetNumsF's paths disagree at pc {}", self.p.name, i.pc);
            self.b.switch_to_block(other);
        }
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(slow);
        self.reps = before;
        self.step_vm(i);
        for k in 0..n {
            let d = self.reload(a + k, Kind::F);
            self.set(a + k, Rep::Float, d);
        }
        self.b.ins().jump(join, &[]);
        assert!(self.reps == after, "tsundere-jit: {}: GetNumsF's paths disagree at pc {}", self.p.name, i.pc);
        self.b.switch_to_block(join);
    }

    /// `GetElems A B C` (`elems.rs`): the n elements from s of an array without holes, a
    /// `Float32Array` or a `Float64Array` that has them all read inline, one test of its kind (and
    /// element type) and length for all, each as `GetElemI` gives it (an array's element with its
    /// count, a float as `Value::number` makes it), written to the frame at once; anything else
    /// through the handler (a step). The fuel mode sends every third to the handler.
    pub(super) fn get_elems(&mut self, i: &Ins) {
        let (a, b) = (i.a(), i.b());
        let (start, n) = (i.c() & 15, (i.c() >> 4) + 1);
        let x = self.bits(b);
        let (objb, arrb, arrin, typedb, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let word = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let masked = self.b.ins().band_imm_u(word, Self::kind_word(0xff, kinds::HOLEY) as i64);
        let holeless = self.b.ins().icmp_imm_u(IntCC::Equal, masked, Self::kind_word(kinds::ARRAY, 0) as i64);
        self.b.ins().brif(holeless, arrb, &[], typedb, &[]);
        self.b.switch_to_block(arrb);
        let len = self.b.ins().uload32(mem(), xp, layout::ARRAY_LEN);
        let all = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, len, (start + n) as i64);
        self.b.ins().brif(all, arrin, &[], slow, &[]);
        self.b.switch_to_block(arrin);
        let before = self.reps.clone();
        let elems = self.b.ins().load(I64, mem(), xp, layout::ARRAY_ELEMS);
        let vals: Vec<ir::Value> = (0..n).map(|k| self.b.ins().load(I64, mem(), elems, (8 * (start + k)) as i32)).collect();
        // Each counted before any register's old value is released (the array holds them all).
        for &v in &vals {
            self.incref_if_heap(v);
        }
        for (k, &v) in vals.iter().enumerate() {
            self.set_frame(a + k, v);
            self.set(a + k, Rep::Loaded, v);
        }
        self.b.ins().jump(join, &[]);
        let after = self.reps.clone();
        self.b.switch_to_block(typedb);
        for (elem, size) in [(Elem::Float32, 4), (Elem::Float64, 8)] {
            let (hit, inb, other) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            let is = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::TYPED, elem as u8) as i64);
            self.b.ins().brif(is, hit, &[], other, &[]);
            self.b.switch_to_block(hit);
            let len = self.b.ins().uload32(mem(), xp, layout::TYPED_LEN);
            let all = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, len, (start + n) as i64);
            self.b.ins().brif(all, inb, &[], slow, &[]);
            self.b.switch_to_block(inb);
            self.reps = before.clone();
            let data = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
            for k in 0..n {
                let at = (size * (start + k)) as i32;
                let d = if size == 4 {
                    let f = self.b.ins().load(F32, mem(), data, at);
                    self.b.ins().fpromote(F64, f)
                } else {
                    self.b.ins().load(F64, mem(), data, at)
                };
                let d = self.canonical(d);
                let v = self.b.ins().bitcast(I64, MemFlagsData::new(), d);
                self.set_frame(a + k, v);
                self.set(a + k, Rep::Loaded, v);
            }
            self.b.ins().jump(join, &[]);
            assert!(self.reps == after, "tsundere-jit: {}: GetElems' paths disagree at pc {}", self.p.name, i.pc);
            self.b.switch_to_block(other);
        }
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(slow);
        self.reps = before;
        self.step_vm(i);
        for k in 0..n {
            let v = self.load_slot(a + k);
            self.set(a + k, Rep::Loaded, v);
        }
        self.b.ins().jump(join, &[]);
        assert!(self.reps == after, "tsundere-jit: {}: GetElems' paths disagree at pc {}", self.p.name, i.pc);
        self.b.switch_to_block(join);
    }

    /// `GetElem` / `GetElemI`: an element of an array without holes or of a typed array at an
    /// int32 index inline; anything else through the handler.
    /// The guard of a guess (`Ins::guess`) that `x` is a typed array of the element type `elem`
    /// with `ix` inside it: its data, in a new block; anything else leaves before the instruction
    /// (`guess_failed`), with the representations as they are now.
    fn typed_exact(&mut self, i: &Ins, x: ir::Value, ix: ir::Value, elem: Elem) -> ir::Value {
        let (objb, kindb, inb, miss) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(miss);
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], miss, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        // The kind and the element type, one after the other in the header: one compare.
        let kind = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let ok = self.b.ins().icmp_imm_u(IntCC::Equal, kind, Self::kind_word(kinds::TYPED, elem as u8) as i64);
        self.b.ins().brif(ok, kindb, &[], miss, &[]);
        self.b.switch_to_block(kindb);
        let len = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        self.b.ins().brif(inside, inb, &[], miss, &[]);
        self.b.switch_to_block(miss);
        let before = self.reps.clone();
        self.guess_failed(i.pc, Vec::new());
        self.reps = before;
        self.b.switch_to_block(inb);
        self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA)
    }

    /// The guard of a guess that `x` is the array the source declared (`plan::Declared`: its kind
    /// word under the mask) with `ix` inside it: the element's address, in a new block; anything
    /// else leaves before the instruction.
    fn array_exact(&mut self, i: &Ins, x: ir::Value, ix: ir::Value, d: plan::Declared) -> ir::Value {
        let (mask, want) = match d {
            plan::Declared::DenseF => (0xffff, Self::kind_word(kinds::ARRAY, kinds::DENSE_F64)),
            plan::Declared::DenseW => (0xffff, Self::kind_word(kinds::ARRAY, kinds::DENSE_I32)),
            plan::Declared::Plain => (Self::kind_word(0xff, kinds::HOLEY), Self::kind_word(kinds::ARRAY, 0)),
        };
        let (objb, kindb, inb, miss) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(miss);
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], miss, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let kind = self.b.ins().band_imm_u(kind, mask as i64);
        let ok = self.b.ins().icmp_imm_u(IntCC::Equal, kind, want as i64);
        self.b.ins().brif(ok, kindb, &[], miss, &[]);
        self.b.switch_to_block(kindb);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        self.b.ins().brif(inside, inb, &[], miss, &[]);
        self.b.switch_to_block(miss);
        let before = self.reps.clone();
        self.guess_failed(i.pc, Vec::new());
        self.reps = before;
        self.b.switch_to_block(inb);
        self.elem_addr(xp, ix)
    }

    /// The element `ix` of a typed array of the element type `elem` at `data`, as its type reads
    /// it: an int32, or a double (a float, and a `Uint32Array`'s, which may be past int32).
    fn typed_read(&mut self, elem: Elem, data: ir::Value, ix: ir::Value) -> Elt {
        let at = self.typed_addr(data, ix, elem.size() as i64);
        match elem {
            Elem::Int8 => Elt::I(self.b.ins().sload8(I32, raw(), at, 0)),
            Elem::Uint8 | Elem::Uint8Clamped => Elt::I(self.b.ins().uload8(I32, raw(), at, 0)),
            Elem::Int16 => Elt::I(self.b.ins().sload16(I32, raw(), at, 0)),
            Elem::Uint16 => Elt::I(self.b.ins().uload16(I32, raw(), at, 0)),
            Elem::Int32 => Elt::I(self.b.ins().load(I32, raw(), at, 0)),
            Elem::Uint32 => {
                let n = self.b.ins().load(I32, raw(), at, 0);
                Elt::F(self.b.ins().fcvt_from_uint(F64, n))
            }
            Elem::Float32 => {
                let f = self.b.ins().load(F32, raw(), at, 0);
                Elt::F(self.b.ins().fpromote(F64, f))
            }
            _ => Elt::F(self.b.ins().load(F64, raw(), at, 0)),
        }
    }

    /// Stores a number into element `ix` of a typed array of the element type `elem` at `data`,
    /// as its type converts it: `n` an int32 (`int`), else `f` a double. Not a clamped byte's.
    fn typed_write(&mut self, elem: Elem, data: ir::Value, ix: ir::Value, v: Elt) {
        let at = self.typed_addr(data, ix, elem.size() as i64);
        match elem {
            Elem::Float32 | Elem::Float64 => {
                let f = match v {
                    Elt::I(n) => self.b.ins().fcvt_from_sint(F64, n),
                    Elt::F(f) => f,
                };
                if elem == Elem::Float32 {
                    let g = self.b.ins().fdemote(F32, f);
                    self.b.ins().store(raw(), g, at, 0);
                } else {
                    self.b.ins().store(raw(), f, at, 0);
                }
            }
            _ => {
                // ToInt32's low bits are what an integer element keeps.
                let n = match v {
                    Elt::I(n) => n,
                    Elt::F(f) => self.to_int32(f),
                };
                match elem.size() {
                    1 => self.b.ins().istore8(raw(), n, at, 0),
                    2 => self.b.ins().istore16(raw(), n, at, 0),
                    _ => self.b.ins().store(raw(), n, at, 0),
                };
            }
        }
    }

    /// A boxed value `v` as a number for a typed array's store: an int32 as it is, a double as
    /// one; anything else leaves (a guess's).
    fn number_exact(&mut self, i: &Ins, v: ir::Value, to_double: bool) -> Elt {
        let (miss, join) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(miss);
        let r = if to_double {
            let f = self.number_or(v, miss);
            Elt::F(f)
        } else {
            let n = self.int32_or(v, miss);
            Elt::I(n)
        };
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(miss);
        let before = self.reps.clone();
        self.guess_failed(i.pc, Vec::new());
        self.reps = before;
        self.b.switch_to_block(join);
        r
    }

    pub(super) fn get_elem(&mut self, i: &Ins, imm: bool) {
        let x = self.bits(i.b());
        let ix = if imm { self.k32(opcode::sc(i.w) as i64) } else { self.int_index(i.c()) };
        // The receiver was declared a typed array of one element type: that one alone.
        if i.guess && let Some(elem) = plan::declared_elem(self.p, i.pc) {
            let data = self.typed_exact(i, x, ix, elem);
            let v = match self.typed_read(elem, data, ix) {
                Elt::I(n) => self.box_int(n),
                Elt::F(f) => {
                    let f = self.canonical(f);
                    self.b.ins().bitcast(I64, MemFlagsData::new(), f)
                }
            };
            self.set(i.a(), Rep::Boxed, v);
            return;
        }
        // The receiver was declared an array: a dense one's number, any other's element as the
        // array holds it (uncounted: `held`).
        if i.guess && let Some(d) = plan::declared_array(self.p, i.pc) {
            let at = self.array_exact(i, x, ix, d);
            match d {
                plan::Declared::DenseF => {
                    let v = self.b.ins().load(I64, mem(), at, 0);
                    self.set(i.a(), Rep::Boxed, v);
                }
                plan::Declared::DenseW => {
                    let n = self.b.ins().load(I32, mem(), at, 0);
                    let v = self.box_int(n);
                    self.set(i.a(), Rep::Boxed, v);
                }
                plan::Declared::Plain => {
                    let v = self.b.ins().load(I64, mem(), at, 0);
                    self.held(i, v);
                }
            }
            return;
        }
        let (then, typed, tthen, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let res = self.b.append_block_param(join, I64);
        // A typed array's element is a number: its fast path stores it without a count.
        let numb = self.b.create_block();
        let num = self.b.append_block_param(numb, I64);
        self.typed_known(i.b(), typed);
        let (xp, _) = self.array_guard(x, ix, Self::kind_word(0xff, kinds::HOLEY), Self::kind_word(kinds::ARRAY, 0), then, typed);
        self.b.switch_to_block(then);
        let at = self.elem_addr(xp, ix);
        let v = self.b.ins().load(I64, mem(), at, 0);
        self.incref_if_heap(v);
        let before = self.reps.clone();
        self.write_through(i.a(), v, true);
        self.b.ins().jump(join, &[v.into()]);
        self.reps = before.clone();

        self.b.switch_to_block(typed);
        let (elem, data) = self.typed_guard(i.b(), x, ix, tthen, slow);
        self.typed_cases(elem, data, ix, slow, &mut |g: &mut Self, e| {
            let v = match e {
                Elt::I(n) => g.box_int(n),
                Elt::F(f) => {
                    let f = g.canonical(f);
                    g.b.ins().bitcast(I64, MemFlagsData::new(), f)
                }
            };
            g.b.ins().jump(numb, &[v.into()]);
        });
        self.b.switch_to_block(numb);
        self.write_through(i.a(), num, true);
        self.b.ins().jump(join, &[num.into()]);
        self.reps = before.clone();

        self.b.switch_to_block(slow);
        self.step_vm(i);
        let r = self.load_slot(i.a());
        self.b.ins().jump(join, &[r.into()]);
        self.reps = before;

        self.b.switch_to_block(join);
        self.set(i.a(), Rep::Loaded, res);
    }

    /// `SetElem`: an element of an ordinary array without holes, open, below its length, and a
    /// number into a typed array of a common element type, inline; anything else through the
    /// handler.
    pub(super) fn set_elem(&mut self, i: &Ins) {
        let x = self.bits(i.a());
        let ix = self.int_index(i.b());
        let v = self.bits(i.c());
        // The receiver was declared a typed array of one element type: a number stored as that
        // type converts it.
        if i.guess && let Some(elem) = plan::declared_elem(self.p, i.pc) {
            let data = self.typed_exact(i, x, ix, elem);
            let n = self.number_exact(i, v, matches!(elem, Elem::Float32 | Elem::Float64));
            self.typed_write(elem, data, ix, n);
            return;
        }
        let (then, typed, tthen, slow, done) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let denseb = self.b.create_block();
        self.typed_known(i.a(), typed);
        let (xp, _) = self.array_guard(x, ix, 0xffff, Self::kind_word(kinds::ARRAY, 0), then, denseb);
        self.b.switch_to_block(then);
        let at = self.elem_addr(xp, ix);
        self.incref_if_heap(v);
        self.set_at(at, 0, v);
        self.b.ins().jump(done, &[]);

        // A number into a dense array, as its kind holds it (`elems.rs`, `dense_number`): a double
        // or an int32 into an `f64[]` (the int32 as a double), an int32 into an `i32[]`.
        self.b.switch_to_block(denseb);
        let (objb, f64b, inside, store) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let stored = self.b.append_block_param(inside, I64);
        let obj = self.is_object(x);
        self.b.ins().brif(obj, objb, &[], typed, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let kind = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let is_f64 = self.b.ins().icmp_imm_u(IntCC::Equal, kind, Self::kind_word(kinds::ARRAY, kinds::DENSE_F64) as i64);
        let v_int = self.is_int(v);
        let other = self.b.create_block();
        self.b.ins().brif(is_f64, f64b, &[], other, &[]);
        self.b.switch_to_block(other);
        let is_i32 = self.b.ins().icmp_imm_u(IntCC::Equal, kind, Self::kind_word(kinds::ARRAY, kinds::DENSE_I32) as i64);
        let int_ok = self.b.ins().band(is_i32, v_int);
        self.b.ins().brif(int_ok, inside, &[v.into()], typed, &[]);
        self.b.switch_to_block(f64b);
        let (intv, notint) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(v_int, intv, &[], notint, &[]);
        self.b.switch_to_block(intv);
        let n = self.b.ins().ireduce(I32, v);
        let f = self.b.ins().fcvt_from_sint(F64, n);
        let f = self.b.ins().bitcast(I64, MemFlagsData::new(), f);
        self.b.ins().jump(inside, &[f.into()]);
        self.b.switch_to_block(notint);
        let v_dbl = self.is_double(v);
        self.b.ins().brif(v_dbl, inside, &[v.into()], typed, &[]);
        self.b.switch_to_block(inside);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let below = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        self.b.ins().brif(below, store, &[], typed, &[]);
        self.b.switch_to_block(store);
        // Nothing is released: the element is a number.
        let at = self.elem_addr(xp, ix);
        self.b.ins().store(mem(), stored, at, 0);
        self.b.ins().jump(done, &[]);

        // A number into a typed array, converted as its element type converts it.
        self.b.switch_to_block(typed);
        let (elem, data) = self.typed_guard(i.a(), x, ix, tthen, slow);
        let (intv, other, dblv) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let is_int = self.is_int(v);
        self.b.ins().brif(is_int, intv, &[], other, &[]);
        self.b.switch_to_block(other);
        let is_double = self.is_double(v);
        self.b.ins().brif(is_double, dblv, &[], slow, &[]);
        for int in [true, false] {
            self.b.switch_to_block(if int { intv } else { dblv });
            let n = self.b.ins().ireduce(I32, v);
            let d = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
            let (u8b, clampb, i32b, f64b, f32b) =
                (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
            let u16b = self.b.create_block();
            let cases: Vec<(&[Elem], Block)> = vec![
                (&[Elem::Uint16, Elem::Int16], u16b),
                (&[Elem::Uint8Clamped], clampb),
                (&[Elem::Float64], f64b),
                (&[Elem::Float32], f32b),
                (&[Elem::Uint8, Elem::Int8], u8b),
                (&[Elem::Int32, Elem::Uint32], i32b),
            ];
            self.switch_elem(elem, &cases, slow);
            // A 16-bit element keeps the low 16 bits of ToInt32.
            self.b.switch_to_block(u16b);
            let n16 = if int { n } else { self.to_int32(d) };
            let at = self.typed_addr(data, ix, 2);
            self.b.ins().istore16(raw(), n16, at, 0);
            self.b.ins().jump(done, &[]);
            let f = if int {
                self.b.switch_to_block(u8b);
                let at = self.typed_addr(data, ix, 1);
                self.b.ins().istore8(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(i32b);
                let at = self.typed_addr(data, ix, 4);
                self.b.ins().store(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(clampb);
                let lo = self.k32(0);
                let hi = self.k32(255);
                let c = self.b.ins().smax(n, lo);
                let c = self.b.ins().smin(c, hi);
                let at = self.typed_addr(data, ix, 1);
                self.b.ins().istore8(raw(), c, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(f64b);
                self.b.ins().fcvt_from_sint(F64, n)
            } else {
                // ToInt32 (`to_int32`): its low bits are what a byte or an int32 element keeps.
                self.b.switch_to_block(u8b);
                let n = self.to_int32(d);
                let at = self.typed_addr(data, ix, 1);
                self.b.ins().istore8(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(i32b);
                let n = self.to_int32(d);
                let at = self.typed_addr(data, ix, 4);
                self.b.ins().store(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                let f = d;
                self.b.switch_to_block(clampb);
                let zero = self.b.ins().f64const(0.0);
                let max = self.b.ins().f64const(255.0);
                let c = self.b.ins().fmax(f, zero);
                let c = self.b.ins().fmin(c, max);
                let c = self.b.ins().nearest(c);
                let n = self.b.ins().fcvt_to_uint_sat(I32, c);
                let at = self.typed_addr(data, ix, 1);
                self.b.ins().istore8(raw(), n, at, 0);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(f64b);
                f
            };
            let at = self.typed_addr(data, ix, 8);
            self.b.ins().store(raw(), f, at, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(f32b);
            let f = if int { self.b.ins().fcvt_from_sint(F64, n) } else { d };
            let g = self.b.ins().fdemote(F32, f);
            let at = self.typed_addr(data, ix, 4);
            self.b.ins().store(raw(), g, at, 0);
            self.b.ins().jump(done, &[]);
        }

        self.b.switch_to_block(slow);
        let before = self.reps.clone();
        self.step_vm(i);
        self.b.ins().jump(done, &[]);
        self.reps = before;
        self.b.switch_to_block(done);
    }

    /// `SetNumF` / `SetNumW`: the typed value R[C] into an element below the length of a typed
    /// array (converted as its element type converts), of a dense array (as its kind holds it) or
    /// of an open array without holes (the number boxed, the element it replaces released),
    /// inline; anything else (another receiver, an index past the length, an element type with no
    /// inline store) through the handler, whose slow path is the generic write.
    pub(super) fn set_num(&mut self, i: &Ins, int: bool) {
        let x = self.bits(i.a());
        let ix = self.index(i.b());
        let val = if int { self.w(i.c()) } else { self.f(i.c()) };
        if i.guess && let Some(elem) = plan::declared_elem(self.p, i.pc) {
            let data = self.typed_exact(i, x, ix, elem);
            self.typed_write(elem, data, ix, if int { Elt::I(val) } else { Elt::F(val) });
            return;
        }
        let (objb, typedb, tin, arrb, slow, done) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let elem = self.b.append_block_param(tin, I32);
        let data = self.b.append_block_param(tin, I64);
        // A typed array known at the entry: the index alone.
        if let Some(f) = self.facts[i.a()] {
            let (fast, fin, general) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
            let ok = self.guard(f.ok);
            self.b.ins().brif(ok, fast, &[], general, &[]);
            self.b.switch_to_block(fast);
            let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, f.len);
            self.b.ins().brif(inside, fin, &[], slow, &[]);
            self.b.switch_to_block(fin);
            self.b.ins().jump(tin, &[f.elem.into(), f.data.into()]);
            self.b.switch_to_block(general);
        }
        let obj = self.is_object(x);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], slow, &[]);
        self.b.switch_to_block(objb);
        let xp = self.ptr(x);
        let word = self.b.ins().uload16(I32, mem(), xp, layout::KIND);
        let kind = self.b.ins().band_imm_u(word, 0xff);
        let is_typed = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::TYPED as i64);
        self.b.ins().brif(is_typed, typedb, &[], arrb, &[]);

        // A typed array's element.
        self.b.switch_to_block(typedb);
        let len = self.b.ins().load(I32, mem(), xp, layout::TYPED_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        let tload = self.b.create_block();
        self.b.ins().brif(inside, tload, &[], slow, &[]);
        self.b.switch_to_block(tload);
        let e = self.b.ins().uload8(I32, mem(), xp, layout::HDR_A);
        let d = self.b.ins().load(I64, mem(), xp, layout::TYPED_DATA);
        self.b.ins().jump(tin, &[e.into(), d.into()]);
        self.b.switch_to_block(tin);
        let (u8b, clampb, i32b, f64b, f32b) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.switch_elem(
            elem,
            &[(&[Elem::Uint8, Elem::Int8], u8b), (&[Elem::Uint8Clamped], clampb), (&[Elem::Int32, Elem::Uint32], i32b), (&[Elem::Float64], f64b), (&[Elem::Float32], f32b)],
            slow,
        );
        // An int32 as it is, a double through ToInt32: the low bits are a byte's, all of them an
        // int32 element's.
        let n = |g: &mut Self| if int { val } else { g.to_int32(val) };
        let d = |g: &mut Self| if int { g.b.ins().fcvt_from_sint(F64, val) } else { val };
        self.b.switch_to_block(u8b);
        let v = n(self);
        let at = self.typed_addr(data, ix, 1);
        self.b.ins().istore8(raw(), v, at, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(i32b);
        let v = n(self);
        let at = self.typed_addr(data, ix, 4);
        self.b.ins().store(raw(), v, at, 0);
        self.b.ins().jump(done, &[]);
        // Clamped to [0, 255]: an int32 at once, a double rounded to even, NaN 0 (`typedarray::store`).
        self.b.switch_to_block(clampb);
        let c = if int {
            let lo = self.k32(0);
            let hi = self.k32(255);
            let c = self.b.ins().smax(val, lo);
            self.b.ins().smin(c, hi)
        } else {
            let zero = self.b.ins().f64const(0.0);
            let max = self.b.ins().f64const(255.0);
            let c = self.b.ins().fmax(val, zero);
            let c = self.b.ins().fmin(c, max);
            let c = self.b.ins().nearest(c);
            self.b.ins().fcvt_to_uint_sat(I32, c)
        };
        let at = self.typed_addr(data, ix, 1);
        self.b.ins().istore8(raw(), c, at, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(f64b);
        let v = d(self);
        let at = self.typed_addr(data, ix, 8);
        self.b.ins().store(raw(), v, at, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(f32b);
        let v = d(self);
        let v = self.b.ins().fdemote(F32, v);
        let at = self.typed_addr(data, ix, 4);
        self.b.ins().store(raw(), v, at, 0);
        self.b.ins().jump(done, &[]);

        // An array's element: a dense one's of its kind, an ordinary one's (open, no holes).
        self.b.switch_to_block(arrb);
        let (arrin, f64a, i32a, plain, n1, n2, store) = (
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
            self.b.create_block(),
        );
        let bits = self.b.append_block_param(store, I64);
        let is_arr = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::ARRAY as i64);
        self.b.ins().brif(is_arr, arrin, &[], slow, &[]);
        self.b.switch_to_block(arrin);
        let len = self.b.ins().load(I32, mem(), xp, layout::ARRAY_LEN);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, len);
        let wf = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::ARRAY, kinds::DENSE_F64) as i64);
        let wf = self.b.ins().band(wf, inside);
        self.b.ins().brif(wf, f64a, &[], n1, &[]);
        self.b.switch_to_block(n1);
        let wi = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::ARRAY, kinds::DENSE_I32) as i64);
        let wi = self.b.ins().band(wi, inside);
        self.b.ins().brif(wi, i32a, &[], n2, &[]);
        self.b.switch_to_block(n2);
        let wp = self.b.ins().icmp_imm_u(IntCC::Equal, word, Self::kind_word(kinds::ARRAY, 0) as i64);
        let wp = self.b.ins().band(wp, inside);
        self.b.ins().brif(wp, plain, &[], slow, &[]);
        self.b.switch_to_block(f64a);
        let v = d(self);
        let v = self.b.ins().bitcast(I64, MemFlagsData::new(), v);
        self.b.ins().jump(store, &[v.into()]);
        self.b.switch_to_block(i32a);
        let v = n(self);
        let v = self.box_int(v);
        self.b.ins().jump(store, &[v.into()]);
        // Nothing is released: a dense array's element is a number.
        self.b.switch_to_block(store);
        let at = self.elem_addr(xp, ix);
        self.b.ins().store(mem(), bits, at, 0);
        self.b.ins().jump(done, &[]);
        // The number as a value (boxed); the element it replaces may be a heap value.
        self.b.switch_to_block(plain);
        let v = if int { self.box_int(val) } else { self.b.ins().bitcast(I64, MemFlagsData::new(), val) };
        let at = self.elem_addr(xp, ix);
        self.set_at(at, 0, v);
        self.b.ins().jump(done, &[]);

        self.b.switch_to_block(slow);
        let before = self.reps.clone();
        self.step_vm(i);
        self.b.ins().jump(done, &[]);
        self.reps = before;
        self.b.switch_to_block(done);
    }
}
