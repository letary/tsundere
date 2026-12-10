//! The dispatcher of x86-64 and AArch64: one function per opcode, each ending in a guaranteed tail
//! call (`become`) to the next instruction's, with the state in argument registers (the
//! preserve-none convention). Compiled only under the `tail_dispatch` cfg (build.rs: those two
//! targets, without the `loop-dispatch` feature), with the two nightly features it needs.

use super::{Ctl, Op, St};
use crate::value::Value;
use crate::vm::{Vm, internal_error};

type Handler = extern "rust-preserve-none" fn(*const u32, *mut Value, *const Value, *mut Vm, u32) -> u64;

macro_rules! tail_dispatch {
    ($($name:ident($len:literal, $form:expr) => $($path:ident)::+,)*) => {
        $(
            #[allow(non_snake_case)]
            extern "rust-preserve-none" fn $name(pc: *const u32, base: *mut Value, k: *const Value, vm: *mut Vm, i: u32) -> u64 {
                #[cfg(feature = "profile-ops")]
                crate::profile::on_op(Op::$name as usize);
                let mut s = St { pc, base, k, vm };
                match unsafe { super::$($path)::+(&mut s, i) } {
                    Ctl::Next => {
                        let i = unsafe { *s.pc };
                        become TABLE[i as u8 as usize](s.pc, s.base, s.k, s.vm, i)
                    }
                    Ctl::Exit(v) => v,
                }
            }
        )*

        static TABLE: [Handler; 256] = {
            let mut t = [bad as Handler; 256];
            $( t[Op::$name as usize] = $name; )*
            t
        };
    };
}

for_each_op!(tail_dispatch);

/// A byte that names no opcode, which the verifier refuses and the compiler never writes.
extern "rust-preserve-none" fn bad(_: *const u32, _: *mut Value, _: *const Value, _: *mut Vm, _: u32) -> u64 {
    internal_error("internal error: an invalid opcode")
}

/// Runs until `Halt`; returns the bits of the value it leaves.
pub(crate) fn run(s: St) -> u64 {
    let i = unsafe { *s.pc };
    TABLE[i as u8 as usize](s.pc, s.base, s.k, s.vm, i)
}
