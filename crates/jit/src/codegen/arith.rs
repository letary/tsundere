//! Arithmetic and comparisons on values, the `Math` intrinsics and the natives compiled code
//! computes itself.

use super::*;

impl<'a> Gen<'a> {
    /// `JLooseEq` / `JLooseNe`: two int32s, and any two values none of which needs ToPrimitive,
    /// inline (`ops.rs`); an object against a primitive through the handler, which jumps itself.
    pub(super) fn loose_eq(&mut self, i: &Ins, neg: bool) {
        let x = self.bits(i.a());
        let y = self.bits(i.b());
        let (prim, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let taken = self.b.append_block_param(join, I8);
        // ToPrimitive is needed for one object against a primitive that is not undefined or null.
        let ox = self.is_object(x);
        let oy = self.is_object(y);
        let one = self.b.ins().bxor(ox, oy);
        let nil = |s: &mut Self, v: ir::Value| {
            let u = s.b.ins().icmp_imm_u(IntCC::Equal, v, Value::UNDEFINED.bits() as i64);
            let n = s.b.ins().icmp_imm_u(IntCC::Equal, v, Value::NULL.bits() as i64);
            s.b.ins().bor(u, n)
        };
        let nx = nil(self, x);
        let ny = nil(self, y);
        let some_nil = self.b.ins().bor(nx, ny);
        let no_nil = self.b.ins().bxor_imm_s(some_nil, 1);
        let needs = self.b.ins().band(one, no_nil);
        self.b.ins().brif(needs, slow, &[], prim, &[]);
        self.b.switch_to_block(prim);
        let r = self.call_fn(vmj::loose_eq_primitive as *const () as usize, &[I64, I64], Some(I32), &[x, y]).unwrap();
        let eq = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
        let t = if neg { self.b.ins().bxor_imm_s(eq, 1) } else { eq };
        self.b.ins().jump(join, &[t.into()]);
        let before = self.reps.clone();
        self.b.switch_to_block(slow);
        let r = self.step_vm(i);
        let t = self.b.ins().icmp_imm_u(IntCC::Equal, r, i.target.unwrap() as i64);
        self.b.ins().jump(join, &[t.into()]);
        self.reps = before;
        self.b.switch_to_block(join);
        self.branch(taken, false);
    }

    /// A call of a typed array's builtin in a form of its own (`plan::natives`), its window stored:
    /// when the callee R[A] is the builtin (its `Native::f`) and the VM's lean form takes the
    /// operands (`vmj::typed_from`, `typed_set`, `array_from`), or for `new T(n)` the array made
    /// inline, what the call leaves (R[A] its result, the callee released; a `new`'s R[A+3] and
    /// R[C] undefined, as `construct` leaves them) and `CALL_DONE`; anything else jumps to
    /// `generic` before anything was done. The fuel mode sends every third to `generic`.
    pub(super) fn native_call(&mut self, i: &Ins, call: NativeCall, generic: Block) -> ir::Value {
        let a = i.a();
        let f = self.load_slot(a);
        let next = |s: &mut Self, ok: ir::Value| {
            let b = s.b.create_block();
            s.b.ins().brif(ok, b, &[], generic, &[]);
            s.b.switch_to_block(b);
        };
        let obj = self.is_object(f);
        let obj = self.guard(obj);
        next(self, obj);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let native = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::NATIVE as i64);
        next(self, native);
        let nf = self.b.ins().load(I64, mem(), fp, layout::NATIVE_F);
        let done = self.k32(vmj::CALL_DONE as i64);
        match call {
            NativeCall::From(typed, array) => {
                let (other, made) = (self.b.create_block(), self.b.create_block());
                let result = self.b.append_block_param(made, I64);
                let this = self.load_slot(a + 3);
                let src = self.load_slot(a + 4);
                for (k, (want, lean)) in [(typed, vmj::typed_from as *const () as usize), (array, vmj::array_from as *const () as usize)].into_iter().enumerate() {
                    let miss = if k == 0 { other } else { generic };
                    if want == 0 {
                        self.b.ins().jump(miss, &[]);
                    } else {
                        let (yes, got) = (self.b.create_block(), self.b.create_block());
                        let is = self.b.ins().icmp_imm_u(IntCC::Equal, nf, want as i64);
                        self.b.ins().brif(is, yes, &[], miss, &[]);
                        self.b.switch_to_block(yes);
                        let r = self.call_fn(lean, &[I64, I64], Some(I64), &[this, src]).unwrap();
                        let ok = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
                        self.b.ins().brif(ok, got, &[], generic, &[]);
                        self.b.switch_to_block(got);
                        self.b.ins().jump(made, &[r.into()]);
                    }
                    if k == 0 {
                        self.b.switch_to_block(other);
                    }
                }
                self.b.switch_to_block(made);
                self.set_frame(a, result);
            }
            NativeCall::Set(want) => {
                let is = self.b.ins().icmp_imm_u(IntCC::Equal, nf, want as i64);
                next(self, is);
                let this = self.load_slot(a + 3);
                let src = self.load_slot(a + 4);
                let r = self.call_fn(vmj::typed_set as *const () as usize, &[I64, I64], Some(I32), &[this, src]).unwrap();
                next(self, r);
                let undef = self.k64(Value::UNDEFINED.bits());
                self.set_frame(a, undef);
            }
            NativeCall::NewTyped { f: want, elem, len } => {
                let is = self.b.ins().icmp_imm_u(IntCC::Equal, nf, want as i64);
                next(self, is);
                let bytes = len.filter(|n| *n >= 0 && *n as usize * elem.size() <= layout::TYPED_OWN_MAX).map(|n| n as usize * elem.size());
                let t = match bytes {
                    // Its length known: the cell off the free list of its size class, its
                    // fields and its zeroed bytes stored here (`typedarray::new_own`).
                    Some(bytes) => {
                        let at = self.k64(vmj::typed_shape_at(elem) as u64);
                        let shape = self.b.ins().load(I64, mem(), at, 0);
                        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, shape, 0);
                        next(self, some);
                        let cell = self.pop_cell(layout::TYPED_HEAD + bytes, generic);
                        let hdr = self.k64(vmj::header_word(kinds::TYPED, elem as u8, kinds::TYPED_OWN_BYTES, 0));
                        self.b.ins().store(mem(), hdr, cell, 0);
                        self.b.ins().store(mem(), shape, cell, layout::SHAPE);
                        let zero = self.k64(0);
                        self.b.ins().store(mem(), zero, cell, layout::EXTRA);
                        let data = self.b.ins().iadd_imm_s(cell, layout::TYPED_HEAD as i64);
                        self.b.ins().store(mem(), data, cell, layout::TYPED_DATA);
                        // `len` and `offset` (0) as one word.
                        let lw = self.k64(len.unwrap() as u32 as u64);
                        self.b.ins().store(mem(), lw, cell, layout::TYPED_LEN);
                        let undef = self.k64(Value::UNDEFINED.bits());
                        self.b.ins().store(mem(), undef, cell, layout::TYPED_BUFFER);
                        // The bytes, a word at a time: the cell has room for them rounded up.
                        for w in 0..bytes.div_ceil(8) {
                            self.b.ins().store(mem(), zero, cell, (layout::TYPED_HEAD + 8 * w) as i32);
                        }
                        self.object_value(cell)
                    }
                    None => {
                        let e = self.k32(elem as i64);
                        let n = self.load_slot(a + 4);
                        let r = self.call_fn(vmj::typed_new as *const () as usize, &[I32, I64], Some(I64), &[e, n]).unwrap();
                        let ok = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
                        next(self, ok);
                        r
                    }
                };
                // As `construct` leaves a native constructor's window: the new target and the save
                // register undefined, the result in R[A].
                let undef = self.k64(Value::UNDEFINED.bits());
                self.set_frame(a + 3, undef);
                self.set_frame(i.c(), undef);
                self.set_frame(a, t);
            }
        }
        done
    }

    /// A `Math` call compiled code computes itself (`plan::intrinsics`): when the callee is the
    /// builtin and every argument a number, the result is stored to R[A] (the builtin's
    /// `Handle::number`) and the call is done; otherwise `generic`.
    pub(super) fn intrinsic(&mut self, i: &Ins, m: Intrinsic, done: Block, generic: Block) {
        let a = i.a();
        let f = self.bits(a);
        let (objb, nativeb, argsb) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let obj = self.is_object(f);
        let obj = self.guard(obj);
        self.b.ins().brif(obj, objb, &[], generic, &[]);
        self.b.switch_to_block(objb);
        let fp = self.ptr(f);
        let kind = self.b.ins().uload8(I32, mem(), fp, layout::KIND);
        let is_native = self.b.ins().icmp_imm_u(IntCC::Equal, kind, kinds::NATIVE as i64);
        self.b.ins().brif(is_native, nativeb, &[], generic, &[]);
        self.b.switch_to_block(nativeb);
        let nf = self.b.ins().load(I64, mem(), fp, layout::NATIVE_F);
        let same = self.b.ins().icmp_imm_u(IntCC::Equal, nf, m.native as i64);
        self.b.ins().brif(same, argsb, &[], generic, &[]);
        self.b.switch_to_block(argsb);
        if m.f == MathFn::Imul {
            // Each operand's ToInt32 (an int32 as it is, a double converted; anything else is
            // the call's), their product's low 32 bits: an int32 in the callee's slot.
            let mut ns = Vec::new();
            for j in 0..2 {
                let r = a + 4 + j;
                let n = match self.reps[r] {
                    Rep::Int => self.b.use_var(self.vi[r]),
                    Rep::Float => {
                        let x = self.b.use_var(self.vf[r]);
                        self.to_int32(x)
                    }
                    _ => {
                        let v = self.bits(r);
                        self.int32_or(v, generic)
                    }
                };
                ns.push(n);
            }
            let r = self.b.ins().imul(ns[0], ns[1]);
            let v = self.box_int(r);
            self.set_frame(a, v);
            self.b.ins().jump(done, &[]);
            return;
        }
        let mut xs = Vec::new();
        for j in 0..m.f.arity() {
            let r = a + 4 + j;
            let x = match self.reps[r] {
                Rep::Float => self.b.use_var(self.vf[r]),
                Rep::Int => {
                    let n = self.b.use_var(self.vi[r]);
                    self.b.ins().fcvt_from_sint(F64, n)
                }
                _ => {
                    let v = self.bits(r);
                    self.number_or(v, generic)
                }
            };
            xs.push(x);
        }
        let r = self.math_value(m.f, &xs);
        let r = self.canonical(r);
        let v = self.b.ins().bitcast(I64, MemFlagsData::new(), r);
        // The result replaces the callee, as `call` sets it.
        self.set_frame(a, v);
        self.b.ins().jump(done, &[]);
    }

    /// What the `Math` function `f` (no `Imul`) computes for the doubles `xs`, as its builtin
    /// does (`builtins/math.rs`), before its NaN is made the canonical one.
    fn math_value(&mut self, f: MathFn, xs: &[ir::Value]) -> ir::Value {
        let x = xs[0];
        match f {
            MathFn::Sqrt => self.b.ins().sqrt(x),
            MathFn::Abs => self.b.ins().fabs(x),
            MathFn::Floor => self.b.ins().floor(x),
            MathFn::Ceil => self.b.ins().ceil(x),
            MathFn::Trunc => self.b.ins().trunc(x),
            MathFn::Round => {
                // `builtins/math.rs`: floor, up from a half, -0 for -0.5 <= x < 0.
                let r = self.b.ins().floor(x);
                let d = self.b.ins().fsub(x, r);
                let half = self.b.ins().f64const(0.5);
                let up = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, d, half);
                let one = self.b.ins().f64const(1.0);
                let r1 = self.b.ins().fadd(r, one);
                let r = self.b.ins().select(up, r1, r);
                let zero = self.b.ins().f64const(0.0);
                let is_zero = self.b.ins().fcmp(FloatCC::Equal, r, zero);
                let neg = self.b.ins().fcmp(FloatCC::LessThan, x, zero);
                let negz = self.b.ins().band(is_zero, neg);
                let mz = self.b.ins().f64const(-0.0);
                self.b.ins().select(negz, mz, r)
            }
            MathFn::Sign => {
                let zero = self.b.ins().f64const(0.0);
                let one = self.b.ins().f64const(1.0);
                let minus = self.b.ins().f64const(-1.0);
                let pos = self.b.ins().fcmp(FloatCC::GreaterThan, x, zero);
                let neg = self.b.ins().fcmp(FloatCC::LessThan, x, zero);
                let r = self.b.ins().select(neg, minus, x);
                self.b.ins().select(pos, one, r)
            }
            // IEEE minimum / maximum: NaN if either is, -0 below +0, as the builtins' loops.
            MathFn::Min => self.b.ins().fmin(x, xs[1]),
            MathFn::Max => self.b.ins().fmax(x, xs[1]),
            MathFn::Sin => self.call_fn(self.fns.sin, &[F64], Some(F64), &[x]).unwrap(),
            MathFn::Cos => self.call_fn(self.fns.cos, &[F64], Some(F64), &[x]).unwrap(),
            MathFn::Imul => unreachable!("an int32's function"),
        }
    }

    /// The double a number value is (an int32 converted), else a jump to `slow`.
    pub(super) fn number_or(&mut self, v: ir::Value, slow: Block) -> ir::Value {
        let (dbl, other, int, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        let res = self.b.append_block_param(join, F64);
        let is_double = self.is_double(v);
        self.b.ins().brif(is_double, dbl, &[], other, &[]);
        self.b.switch_to_block(dbl);
        let f = self.b.ins().bitcast(F64, MemFlagsData::new(), v);
        self.b.ins().jump(join, &[f.into()]);
        self.b.switch_to_block(other);
        let is_int = self.is_int(v);
        self.b.ins().brif(is_int, int, &[], slow, &[]);
        self.b.switch_to_block(int);
        let n = self.b.ins().ireduce(I32, v);
        let f = self.b.ins().fcvt_from_sint(F64, n);
        self.b.ins().jump(join, &[f.into()]);
        self.b.switch_to_block(join);
        res
    }

    /// The bits of the right operand of an arithmetic or compare instruction.
    pub(super) fn rhs_bits(&mut self, i: &Ins, rhs: Rhs, at: usize) -> ir::Value {
        match rhs {
            Rhs::Reg => self.bits(at),
            Rhs::K => self.k64(self.p.k[at].bits()),
            Rhs::Imm => self.k64(Value::int(opcode::sc(i.w)).bits()),
        }
    }

    /// `Add` / `Sub` / `Mul` (and with a constant or an immediate) on any values: two int32s with
    /// no overflow (and, for a product, no -0) as an int32, two numbers as a double
    /// (`numbers.rs`), anything else through the handler (a string, ToPrimitive).
    /// A register compiled code holds as a number, as a double.
    fn typed_f64(&mut self, r: usize) -> ir::Value {
        match self.reps[r] {
            Rep::Int => {
                let n = self.b.use_var(self.vi[r]);
                self.b.ins().fcvt_from_sint(F64, n)
            }
            _ => self.b.use_var(self.vf[r]),
        }
    }

    pub(super) fn arith(&mut self, i: &Ins, op: AOp, rhs: Rhs) {
        // Two numbers held as numbers, the result a double (`plan::arith_float`): one operation.
        let yrep = if rhs == Rhs::Reg { self.reps[i.c()] } else { plan::const_rep(i, rhs, self.p) };
        if plan::arith_float(self.reps[i.b()], yrep, op) {
            let fx = self.typed_f64(i.b());
            let fy = match rhs {
                Rhs::Reg => self.typed_f64(i.c()),
                Rhs::K => self.b.ins().f64const(self.p.k[i.c()].to_f64().unwrap_or(f64::NAN)),
                Rhs::Imm => self.b.ins().f64const(opcode::sc(i.w) as f64),
            };
            let r = match op {
                AOp::Add => self.b.ins().fadd(fx, fy),
                AOp::Sub => self.b.ins().fsub(fx, fy),
                AOp::Mul => self.b.ins().fmul(fx, fy),
                AOp::Div => self.b.ins().fdiv(fx, fy),
            };
            self.set(i.a(), Rep::Float, r);
            return;
        }
        let x = self.bits(i.b());
        let y = self.rhs_bits(i, rhs, i.c());
        let (intb, dbl, slow, fast, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let res = self.b.append_block_param(join, I64);
        let fres = self.b.append_block_param(fast, I64);
        let both = self.b.ins().band(x, y);
        let both = self.is_int(both);
        // A quotient is always a double.
        let both = if op == AOp::Div { self.b.ins().iconst(I8, 0) } else { both };
        self.b.ins().brif(both, intb, &[], dbl, &[]);
        self.b.switch_to_block(intb);
        let (xi, yi) = (self.b.ins().ireduce(I32, x), self.b.ins().ireduce(I32, y));
        let okb = self.b.create_block();
        let (r, bad) = match op {
            AOp::Div => (xi, self.b.ins().iconst(I8, 1)),
            AOp::Add => self.b.ins().sadd_overflow(xi, yi),
            AOp::Sub => self.b.ins().ssub_overflow(xi, yi),
            AOp::Mul => {
                let xl = self.b.ins().sextend(I64, xi);
                let yl = self.b.ins().sextend(I64, yi);
                let p = self.b.ins().imul(xl, yl);
                let r = self.b.ins().ireduce(I32, p);
                let back = self.b.ins().sextend(I64, r);
                let wide = self.b.ins().icmp(IntCC::NotEqual, back, p);
                // A zero product with a negative factor is -0, which is not an int32.
                let zero = self.b.ins().icmp_imm_s(IntCC::Equal, p, 0);
                let or = self.b.ins().bor(xi, yi);
                let neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, or, 0);
                let minus_zero = self.b.ins().band(zero, neg);
                (r, self.b.ins().bor(wide, minus_zero))
            }
        };
        self.b.ins().brif(bad, dbl, &[], okb, &[]);
        self.b.switch_to_block(okb);
        let v = self.box_int(r);
        self.b.ins().jump(fast, &[v.into()]);
        self.b.switch_to_block(dbl);
        let fx = self.number_or(x, slow);
        let fy = self.number_or(y, slow);
        let r = match op {
            AOp::Add => self.b.ins().fadd(fx, fy),
            AOp::Sub => self.b.ins().fsub(fx, fy),
            AOp::Mul => self.b.ins().fmul(fx, fy),
            AOp::Div => self.b.ins().fdiv(fx, fy),
        };
        let v = self.b.ins().bitcast(I64, MemFlagsData::new(), r);
        self.b.ins().jump(fast, &[v.into()]);

        let loaded = self.expect(i).0.rep[i.a()] == Rep::Loaded;
        let before = self.reps.clone();
        self.b.switch_to_block(slow);
        if i.guess {
            // Not two numbers: a sum that joins strings is such in every sum of the function,
            // mostly, so they are given up together; not one the source gave a string operand,
            // which is no guess (`plan::declared_str`).
            let with = if op == AOp::Add {
                self.plan.ins.iter().filter(|j| matches!(j.class, Class::Arith(AOp::Add, _)) && !plan::declared_str(self.p, j.pc)).map(|j| j.pc as u32).collect()
            } else {
                Vec::new()
            };
            self.guess_failed(i.pc, with);
        } else {
            self.step_vm(i);
            let r = self.load_slot(i.a());
            self.b.ins().jump(join, &[r.into()]);
        }
        self.reps = before;

        self.b.switch_to_block(fast);
        if loaded {
            // A sum that could have been a string is the frame's: so is this number.
            self.set_frame(i.a(), fres);
        }
        self.b.ins().jump(join, &[fres.into()]);
        self.b.switch_to_block(join);
        self.set(i.a(), if loaded { Rep::Loaded } else { Rep::Boxed }, res);
    }

    /// `-x` on any value (`op_neg`): an int32 but 0 and the least as an int32, a number as a
    /// double, anything else through the handler.
    pub(super) fn neg(&mut self, i: &Ins) {
        let x = self.bits(i.b());
        let (intb, okb, dbl, slow, join) =
            (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let res = self.b.append_block_param(join, I64);
        let is_int = self.is_int(x);
        self.b.ins().brif(is_int, intb, &[], dbl, &[]);
        self.b.switch_to_block(intb);
        let n = self.b.ins().ireduce(I32, x);
        let zero = self.b.ins().icmp_imm_s(IntCC::Equal, n, 0);
        let min = self.b.ins().icmp_imm_s(IntCC::Equal, n, i32::MIN as i64);
        let bad = self.b.ins().bor(zero, min);
        self.b.ins().brif(bad, dbl, &[], okb, &[]);
        self.b.switch_to_block(okb);
        let m = self.b.ins().ineg(n);
        let v = self.box_int(m);
        // A result that may be a BigInt (`-x` of one) is the frame's: so is a number here.
        let loaded = self.expect(i).0.rep[i.a()] == Rep::Loaded;
        let fast = self.b.create_block();
        let fres = self.b.append_block_param(fast, I64);
        self.b.ins().jump(fast, &[v.into()]);
        self.b.switch_to_block(dbl);
        let f = self.number_or(x, slow);
        let f = self.b.ins().fneg(f);
        let v = self.b.ins().bitcast(I64, MemFlagsData::new(), f);
        self.b.ins().jump(fast, &[v.into()]);
        let before = self.reps.clone();
        self.b.switch_to_block(slow);
        if i.guess {
            self.guess_failed(i.pc, Vec::new());
        } else {
            self.step_vm(i);
            let r = self.load_slot(i.a());
            self.b.ins().jump(join, &[r.into()]);
        }
        self.reps = before;
        self.b.switch_to_block(fast);
        if loaded {
            self.set_frame(i.a(), fres);
        }
        self.b.ins().jump(join, &[fres.into()]);
        self.b.switch_to_block(join);
        self.set(i.a(), if loaded { Rep::Loaded } else { Rep::Boxed }, res);
    }

    /// `JLt` ... `JNGeK` on any values: two int32s or two numbers inline (`lt`, `le`), anything
    /// else through the handler, which jumps itself.
    pub(super) fn cmp(&mut self, i: &Ins, j: Jcc) {
        // Two numbers held as numbers: their compare, with no test of what they are.
        let typed = |r: Rep| matches!(r, Rep::Int | Rep::Float);
        let konst = j.k.then(|| self.p.k[i.b()]);
        let yrep = match konst {
            Some(k) if k.is_int() => Some(Rep::Int),
            Some(k) if k.to_f64().is_some() => Some(Rep::Float),
            Some(_) => None,
            None => Some(self.reps[i.b()]),
        };
        if let Some(yrep) = yrep.filter(|y| typed(*y) && typed(self.reps[i.a()])) {
            let t = if self.reps[i.a()] == Rep::Int && yrep == Rep::Int {
                let x = self.b.use_var(self.vi[i.a()]);
                let y = match konst {
                    Some(k) => self.b.ins().iconst(I32, k.as_int() as i64),
                    None => self.b.use_var(self.vi[i.b()]),
                };
                let (x, y) = if j.swap { (y, x) } else { (x, y) };
                let cc = if j.cc == Cc::Lt { IntCC::SignedLessThan } else { IntCC::SignedLessThanOrEqual };
                self.b.ins().icmp(cc, x, y)
            } else {
                let x = self.typed_f64(i.a());
                let y = match konst {
                    Some(k) => self.b.ins().f64const(k.to_f64().unwrap_or(f64::NAN)),
                    None => self.typed_f64(i.b()),
                };
                let (x, y) = if j.swap { (y, x) } else { (x, y) };
                let cc = if j.cc == Cc::Lt { FloatCC::LessThan } else { FloatCC::LessThanOrEqual };
                self.b.ins().fcmp(cc, x, y)
            };
            let t = if j.neg { self.b.ins().bxor_imm_s(t, 1) } else { t };
            self.branch(t, false);
            return;
        }
        let x = self.bits(i.a());
        let y = if j.k { self.k64(self.p.k[i.b()].bits()) } else { self.bits(i.b()) };
        let (x, y) = if j.swap { (y, x) } else { (x, y) };
        let (intb, dbl, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let taken = self.b.append_block_param(join, I8);
        let both = self.b.ins().band(x, y);
        let both = self.is_int(both);
        self.b.ins().brif(both, intb, &[], dbl, &[]);
        self.b.switch_to_block(intb);
        let (xi, yi) = (self.b.ins().ireduce(I32, x), self.b.ins().ireduce(I32, y));
        let cc = if j.cc == Cc::Lt { IntCC::SignedLessThan } else { IntCC::SignedLessThanOrEqual };
        let t = self.b.ins().icmp(cc, xi, yi);
        let t = if j.neg { self.b.ins().bxor_imm_s(t, 1) } else { t };
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(dbl);
        let fx = self.number_or(x, slow);
        let fy = self.number_or(y, slow);
        let cc = if j.cc == Cc::Lt { FloatCC::LessThan } else { FloatCC::LessThanOrEqual };
        let t = self.b.ins().fcmp(cc, fx, fy);
        let t = if j.neg { self.b.ins().bxor_imm_s(t, 1) } else { t };
        self.b.ins().jump(join, &[t.into()]);
        let before = self.reps.clone();
        self.b.switch_to_block(slow);
        if i.guess {
            self.guess_failed(i.pc, Vec::new());
        } else {
            let r = self.step_vm(i);
            let t = self.b.ins().icmp_imm_u(IntCC::Equal, r, i.target.unwrap() as i64);
            self.b.ins().jump(join, &[t.into()]);
        }
        self.reps = before;
        self.b.switch_to_block(join);
        self.branch(taken, false);
    }

    /// `MathF`: a function the call as written computes inline (`Plan::intrinsics`) is left to
    /// it; any other is the VM's `math_f` on the arguments as values, whose number R[A] takes
    /// (in the frame) before the jump, anything else the call as written.
    pub(super) fn math_f(&mut self, i: &Ins, edges: &Edges) {
        let (fall, target) = self.succs();
        let (name, args) = tsundere_core::interp::MATH_FNS[i.c()];
        if MathFn::has(name, args as usize) {
            return self.goto(fall);
        }
        let a = i.a();
        let x = self.bits(a + 4);
        let y = if args > 1 { self.bits(a + 5) } else { self.k64(0) };
        let slots = self.k64(self.slots as u64);
        let f = self.b.ins().iconst(I32, i.c() as i64);
        let r = self.call_fn(vmj::math_f as *const () as usize, &[I64, I32, I64, I64], Some(I64), &[slots, f, x, y]).unwrap();
        let miss = self.b.ins().icmp_imm_u(IntCC::Equal, r, vmj::MATH_NONE as i64);
        let (hitb, missb) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(miss, missb, &[], hitb, &[]);
        let before = self.reps.clone();
        self.b.switch_to_block(hitb);
        // A number over what the register held, which is released.
        self.set_frame(a, r);
        self.reps[a] = Rep::Frame;
        self.goto_as(target, edges.1.as_ref().unwrap());
        self.reps = before;
        self.b.switch_to_block(missb);
        self.goto_as(fall, &edges.0);
    }

    /// `MathNF` (`interp/math.rs`): R[A] a double on the jump's edge, the call as written on the
    /// other. A function compiled code computes itself is computed inline under the
    /// interpreter's proof, each word read from the realm's table (`vmj::math_proof`): the
    /// module's `Math` the realm's object, with its shape, its function's slot holding what the
    /// realm put there; then every argument a number. Any other function is the VM's `math_f` on
    /// the arguments as values, whose number is the double. The fuel mode sends every third to
    /// the call as written.
    pub(super) fn math_n(&mut self, i: &Ins, edges: &Edges) {
        let (fall, target) = self.succs();
        let (a, b) = (i.a(), i.b());
        let (name, args) = tsundere_core::interp::MATH_FNS[i.c()];
        let n = args as usize;
        let inline = MathFn::of(name).filter(|f| f.arity() == n && *f != MathFn::Imul).zip(vmj::math_proof(i.c()));
        let missb = self.b.create_block();
        self.b.set_cold_block(missb);
        // The operands first: both edges have them as they are read here.
        let typed = |s: &mut Self, r: usize| match s.reps[r] {
            Rep::Float => Some(s.b.use_var(s.vf[r])),
            Rep::Int => {
                let x = s.b.use_var(s.vi[r]);
                Some(s.b.ins().fcvt_from_sint(F64, x))
            }
            _ => None,
        };
        let r = match inline {
            Some((f, [object, shape, slot, expected, global])) => {
                let ops: Vec<(Option<ir::Value>, ir::Value)> = (b..b + n)
                    .map(|r| match typed(self, r) {
                        Some(x) => (Some(x), x),
                        None => (None, self.bits(r)),
                    })
                    .collect();
                let word = |s: &mut Self, at: usize| {
                    let at = s.k64(at as u64);
                    s.b.ins().load(I64, mem(), at, 0)
                };
                let next = |s: &mut Self, ok: ir::Value| {
                    let then = s.b.create_block();
                    s.b.ins().brif(ok, then, &[], missb, &[]);
                    s.b.switch_to_block(then);
                };
                let math = word(self, unsafe { self.slots.add(global) } as usize);
                let want = word(self, object);
                let same = self.b.ins().icmp(IntCC::Equal, math, want);
                let same = self.guard(same);
                next(self, same);
                let cell = self.ptr(math);
                let has = self.b.ins().load(I64, mem(), cell, layout::SHAPE);
                let want = word(self, shape);
                let same = self.b.ins().icmp(IntCC::Equal, has, want);
                next(self, same);
                let at = word(self, slot);
                let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, at, 0);
                next(self, some);
                let has = self.b.ins().load(I64, mem(), at, 0);
                let want = word(self, expected);
                let same = self.b.ins().icmp(IntCC::Equal, has, want);
                next(self, same);
                let xs: Vec<ir::Value> = ops
                    .into_iter()
                    .map(|(x, v)| match x {
                        Some(x) => x,
                        None => self.number_or(v, missb),
                    })
                    .collect();
                let r = self.math_value(f, &xs);
                self.canonical(r)
            }
            None => {
                let x = self.bits(b);
                let y = if n > 1 { self.bits(b + 1) } else { self.k64(0) };
                let slots = self.k64(self.slots as u64);
                let f = self.b.ins().iconst(I32, i.c() as i64);
                let r = self.call_fn(vmj::math_f as *const () as usize, &[I64, I32, I64, I64], Some(I64), &[slots, f, x, y]).unwrap();
                let hit = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, vmj::MATH_NONE as i64);
                let hit = self.guard(hit);
                let hitb = self.b.create_block();
                self.b.ins().brif(hit, hitb, &[], missb, &[]);
                self.b.switch_to_block(hitb);
                // A number, as `Value::literal` made it: an int32 or a double.
                self.number_or(r, missb)
            }
        };
        let before = self.reps.clone();
        self.set(a, Rep::Float, r);
        self.goto_as(target, edges.1.as_ref().unwrap());
        self.reps = before;
        self.b.switch_to_block(missb);
        self.goto_as(fall, &edges.0);
    }

    /// `StrCodeAt`: the VM's `str_code_at` on the receiver and the index as values; a unit is an
    /// int32 in R[A] and the jump, anything else the call as written.
    pub(super) fn str_code(&mut self, i: &Ins, edges: &Edges) {
        let x = self.bits(i.a() + 3);
        let ix = self.bits(i.a() + 4);
        let r = self.call_fn(vmj::str_code_at as *const () as usize, &[I64, I64], Some(I32), &[x, ix]).unwrap();
        let miss = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, r, 0);
        let (hitb, missb) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(miss, missb, &[], hitb, &[]);
        let (fall, target) = self.succs();
        let before = self.reps.clone();
        self.b.switch_to_block(hitb);
        self.set(i.a(), Rep::Int, r);
        self.goto_as(target, edges.1.as_ref().unwrap());
        self.reps = before;
        self.b.switch_to_block(missb);
        self.goto_as(fall, &edges.0);
    }
}
