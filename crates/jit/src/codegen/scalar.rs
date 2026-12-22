//! Instances not made (`plan/scalar.rs`; docs/jit.md, "Objects made for a body").
//!
//! A `NewStruct` the plan removed (`Plan::removed`) makes every test it makes (its callee, its
//! numbers, its class's cached layout under the epoch, the prototype) and no cell: what the slots
//! would hold is in variables (`Virtual`), and the instance holds the count on its prototype that
//! an instance holds from the moment it is made to the moment it is freed. One the VM made
//! (the class's cache to fill, every third pass in the fuel mode) is taken apart the same way:
//! its slots read, its shape and prototype kept, its cell freed. Nothing saw it.
//!
//! The register that would hold it holds undefined, in the frame and in its variable: nothing
//! reads it (the plan proved it) but the call after it, whose site gives each body the instance
//! in its parameter (`inline.rs`), and whose other ways make it first (`materialize`): the call
//! as written (another callee, the fuel), an exit before the call (the fuel). In a body every
//! read of the parameter is an access of a field (`virtual_access`), a read of a variable or a
//! write of one; where the body hands its frame to the interpreter, the instance is made into its
//! slot first (`inline.rs`, `handover`), with what its fields hold there; where the body returns,
//! or leaves with an exception the interpreter unwinds, the instance goes, and so does its count
//! on the prototype (`drop_virtual`).

use super::*;
use crate::plan::Access;
use cranelift_frontend::Variable;

/// An instance not made: its class's fields' kinds, and the variables that hold what it would
/// hold: each slot's bits (a double's, a boxed int32's, as `NewStruct` stores them), its shape,
/// and its prototype (a value it holds a count on, as an instance does).
#[derive(Clone)]
pub(super) struct Virtual {
    pub class: *const Proto,
    pub kinds: Vec<Ty>,
    pub fields: Vec<Variable>,
    pub shape: Variable,
    pub proto: Variable,
    /// A parameter of the body being made, which the body's way out to the interpreter makes
    /// (`handover`); else an instance the frame's `NewStruct` left for the call after it, which an
    /// exit before that call makes (`exit`).
    pub param: bool,
}

impl<'a> Gen<'a> {
    /// The variables of an instance of `class` not made.
    pub(super) fn new_virtual(&mut self, class: *const Proto, param: bool) -> Virtual {
        // SAFETY: a function of the module, which lives as long as the code.
        let kinds: Vec<Ty> = unsafe { (*class).layout_fields.iter().map(|f| f.1).collect() };
        let fields = kinds.iter().map(|_| self.b.declare_var(I64)).collect();
        let (shape, proto) = (self.b.declare_var(I64), self.b.declare_var(I64));
        Virtual { class, kinds, fields, shape, proto, param }
    }

    /// The instance made now, as `NewStruct` makes it (`alloc::new_struct`): a cell off its
    /// class's free list (while the class's cached layout is still the one it was made with),
    /// else the VM's (`vmj::struct_alloc`); the header, the shape, its slots. Its count is 1, the
    /// prototype's it holds already. Releases nothing, runs no code.
    pub(super) fn materialize(&mut self, v: &Virtual) -> ir::Value {
        let shape = self.b.use_var(v.shape);
        let (pop, fast, slow, join) = (self.b.create_block(), self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(slow);
        let cell = self.b.append_block_param(join, I64);
        let q = self.k64(v.class as u64);
        let inst = self.b.ins().load(I64, mem(), q, layout::PROTO_INST_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, inst, shape);
        let free = self.b.ins().load(I64, mem(), q, layout::PROTO_INST_FREE);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, free, 0);
        let both = self.b.ins().band(same, some);
        self.b.ins().brif(both, pop, &[], slow, &[]);
        self.b.switch_to_block(pop);
        let c = self.b.ins().load(I64, mem(), free, 0);
        let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, c, 0);
        self.b.ins().brif(some, fast, &[], slow, &[]);
        self.b.switch_to_block(fast);
        let link = self.b.ins().load(I64, mem(), c, layout::FREE_NEXT);
        self.b.ins().store(mem(), link, free, 0);
        if let Some(cnt) = vmj::alloc_counter() {
            let at = self.k64(cnt as u64);
            let x = self.b.ins().load(I64, mem(), at, 0);
            let x = self.b.ins().iadd_imm_s(x, 1);
            self.b.ins().store(mem(), x, at, 0);
        }
        let hdr = self.k64(vmj::header_word(kinds::OBJECT, 0, 0, 0));
        self.b.ins().store(mem(), hdr, c, 0);
        self.b.ins().store(mem(), shape, c, layout::SHAPE);
        let zero = self.k64(0);
        self.b.ins().store(mem(), zero, c, layout::EXTRA);
        self.b.ins().jump(join, &[c.into()]);
        self.b.switch_to_block(slow);
        self.count("instance not made, made through the VM", self.plan.ins[self.at].pc);
        let o = self.call_fn(vmj::struct_alloc as *const () as usize, &[I64], Some(I64), &[shape]).unwrap();
        let c = self.ptr(o);
        self.b.ins().jump(join, &[c.into()]);
        self.b.switch_to_block(join);
        for (j, f) in v.fields.iter().enumerate() {
            let x = self.b.use_var(*f);
            self.b.ins().store(mem(), x, cell, layout::INLINE + 8 * j as i32);
        }
        self.object_value(cell)
    }

    /// The instance not made goes (its frame returned, or was unwound): the count on its prototype
    /// given back, as its free gives it.
    pub(super) fn drop_virtual(&mut self, v: &Virtual) {
        let p = self.b.use_var(v.proto);
        self.decref_inline(p);
    }

    /// The instance made into R[`r`], whose slot holds undefined: an exit before the call that
    /// takes it (`exit`), the call as written (`inline.rs`).
    pub(super) fn materialize_into(&mut self, r: usize, v: &Virtual) {
        let o = self.materialize(v);
        self.b.ins().store(mem(), o, self.base, (8 * r) as i32);
        self.b.def_var(self.vb[r], o);
    }

    /// At an exit of the frame being made (`exit`): each instance its `NewStruct` left for the
    /// call after it made into its register, or (an exception no handler of the function takes,
    /// which the interpreter unwinds) gone. A body's parameter is its handover's (`inline.rs`).
    pub(super) fn virtual_exit(&mut self, pc: usize, throw: bool) {
        let left: Vec<(usize, Virtual)> = self.virt.iter().filter(|(_, v)| !v.param).cloned().collect();
        for (r, v) in left {
            if throw && !self.handled(pc) {
                self.drop_virtual(&v);
            } else {
                self.materialize_into(r, &v);
            }
        }
    }

    /// An access of a field of an instance not made (`plan::access`), when `i` is one: its
    /// variable read as the access reads its slot, or written as the access writes it. False for
    /// any other instruction.
    pub(super) fn virtual_access(&mut self, i: &Ins, edges: &Edges) -> bool {
        let Some((v, acc)) = self.virt.iter().find_map(|(r, v)| plan::access(i, self.p, *r, v.class).map(|a| (v.clone(), a))) else {
            return false;
        };
        match acc {
            Access::Read(j) => {
                let bits = self.b.use_var(v.fields[j]);
                let int = v.kinds[j] == Ty::I32;
                let a = i.a();
                let as_double = |s: &mut Self| {
                    if int {
                        let n = s.b.ins().ireduce(I32, bits);
                        s.b.ins().fcvt_from_sint(F64, n)
                    } else {
                        s.b.ins().bitcast(F64, MemFlagsData::new(), bits)
                    }
                };
                match i.class {
                    Class::GetField(kind) => {
                        let x = match kind {
                            Kind::F => self.b.ins().bitcast(F64, MemFlagsData::new(), bits),
                            Kind::W => self.b.ins().ireduce(I32, bits),
                            Kind::V => {
                                self.write_through(a, bits, true);
                                bits
                            }
                        };
                        self.hit(i, kind, x, edges);
                    }
                    Class::GetFieldNum { .. } | Class::GetPropNum => {
                        let f = as_double(self);
                        self.set(a, Rep::Float, f);
                    }
                    // As the plan has it: a number of its kind where the read keeps uncounted
                    // values (`plan::step`), else the value.
                    _ => match edges.0.rep[a] {
                        Rep::Float => {
                            let f = as_double(self);
                            self.set(a, Rep::Float, f);
                        }
                        Rep::Int => {
                            let n = self.b.ins().ireduce(I32, bits);
                            self.set(a, Rep::Int, n);
                        }
                        Rep::Borrowed => self.set(a, Rep::Borrowed, bits),
                        // A number: no count to take.
                        _ => self.write_through(a, bits, true),
                    },
                }
            }
            Access::Write(j) => {
                let x = match i.class {
                    Class::SetField(Kind::F) => {
                        let f = self.f(i.b());
                        self.b.ins().bitcast(I64, MemFlagsData::new(), f)
                    }
                    _ => {
                        let n = self.w(i.b());
                        self.box_int(n)
                    }
                };
                self.b.def_var(v.fields[j], x);
                let (fall, _) = self.succs();
                self.goto(fall);
            }
        }
        true
    }
}
