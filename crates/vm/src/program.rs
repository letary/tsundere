//! A verified bytecode file: [`Program`].

use std::sync::Arc;

use crate::{Error, shared};

/// A program: a bytecode file this engine has verified ([`Program::from_bytes`], or
/// [`compile`](crate::compile)'s), ready to run in any context of an engine, any number of times
/// ([`Context::run`](crate::Context::run)).
///
/// Verified once, when it is made: nothing in a file is trusted (it may come from anywhere), and
/// the verifier proves what the interpreter assumes of it. A program is its bytes, which never
/// change: it can be kept, cloned (cheaply) and sent to another thread.
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tsundere_vm::{Engine, Program};
/// let program = tsundere_vm::compile("// name: demo\n\n6 * 7;\n", "app.js")?;
/// let saved: Vec<u8> = program.to_bytes(); // what a build writes to a file
///
/// let program = Program::from_bytes(&saved)?; // what a host reads back, verified
/// assert_eq!(program.preamble(), Some("// name: demo\n\n"));
/// let engine = Engine::new()?;
/// let ctx = engine.context();
/// ctx.run(&program)?;
/// assert!(Program::from_bytes(&saved[..saved.len() - 1]).is_err()); // a damaged file
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Program {
    bytes: Arc<[u8]>,
}

impl Program {
    /// The program of a bytecode file, read and verified: [`Error::Load`] when the bytes are
    /// not a file this engine runs (another version of the engine, a damaged or unsound file,
    /// anything else).
    ///
    /// Reading takes the engine's process-wide runtime lock: while an [`Engine`](crate::Engine)
    /// lives on another thread, this waits for it to be dropped (on the engine's own thread it
    /// does not); once the shared engine exists ([`Engine::shared`](crate::Engine::shared)), it
    /// waits for a turn of it.
    pub fn from_bytes(bytes: &[u8]) -> Result<Program, Error<'static>> {
        // What the read made is dropped while the runtime is held: dropped after a turn is given
        // back, it would wait for the runtime for good.
        crate::shared_engine::with_runtime(|| shared::read(bytes).map(drop)).map_err(Error::Load)?;
        Ok(Program { bytes: bytes.into() })
    }

    /// A compiler's file, verified as any other.
    #[cfg(feature = "compiler")]
    pub(crate) fn verified(bytes: Vec<u8>) -> Result<Program, Error<'static>> {
        shared::read(&bytes).map_err(Error::Load)?;
        Ok(Program { bytes: bytes.into() })
    }

    /// The file's bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The file's bytes, copied: what a build writes.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.bytes.to_vec()
    }

    /// The file's preamble: the line comments its script started with (a bundle's header),
    /// which a host reads before it runs anything ([`file::preamble`](crate::file::preamble)).
    pub fn preamble(&self) -> Option<&str> {
        crate::file::preamble(&self.bytes)
    }

    /// What the program imports from its host ([`Imports`](crate::Imports)): the bridges it needs
    /// with their levels, the functions with their declared signatures.
    pub fn imports(&self) -> crate::Imports {
        shared::imports(&self.bytes).expect("a verified program's imports")
    }
}

impl core::fmt::Debug for Program {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Program").field("bytes", &self.bytes.len()).field("preamble", &self.preamble()).finish()
    }
}
