//! The library's promise (`tsundere_vm::compile`, `tsundere_vm::bundler::bytecode_tree`): a program
//! becomes a file, an error names its place.

use std::collections::HashMap;
use std::sync::Mutex;
use tsundere_vm::bundler::swc_common::sync::Lrc;
use tsundere_vm::bundler::swc_common::{BytePos, SourceMap};
use tsundere_vm::bundler::swc_ecma_ast::{ClassMember, Decl, Module, ModuleItem, Stmt};

// The compiler and the VM share the runtime's process-wide state, which is not thread-safe.
static LOCK: Mutex<()> = Mutex::new(());

#[test]
fn a_program_becomes_a_file_and_an_error_names_its_place() {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let file = tsundere_vm::compile("const a = { b: 1 }; print(a.b)", "app.js").unwrap().to_bytes();
    assert!(tsundere_vm::file::is_bytecode(&file));
    assert!(!tsundere_vm::file::is_bytecode(b"print(1)"));
    assert_eq!(tsundere_vm::compile("let x = ;", "app.js").unwrap_err().to_string(), "app.js:1:9: Expression expected");
}

/// A script's leading comments are the file's preamble: read back as text, replaced without a
/// compile, and counted by the lines of an error either way.
#[test]
fn the_header_of_a_script_is_the_preamble_of_its_file() {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let head = "// sdk: 2.0.0\n// name: demo\n\n";
    let body = "function f() {\n  throw new Error('x')\n}\nf()\n";
    let whole = tsundere_vm::compile(&format!("{head}{body}"), "app.js").unwrap().to_bytes();
    assert_eq!(tsundere_vm::file::preamble(&whole), Some(head));
    // The body alone, then the header put in: the same file.
    let bare = tsundere_vm::compile(body, "app.js").unwrap().to_bytes();
    assert_eq!(tsundere_vm::file::preamble(&bare), Some(""));
    assert_eq!(tsundere_vm::file::with_preamble(&bare, head).unwrap(), whole);
    assert_eq!(tsundere_vm::file::with_preamble(&whole, "").unwrap(), bare);
    // Not a preamble: a comment after code, a block comment, an empty line first.
    for src in ["f()\n// a\n", "/* a */\nf()\n", "\n// a\nf()\n"] {
        assert_eq!(tsundere_vm::compile(&format!("function f() {{}}\n{src}"), "app.js").unwrap().preamble(), Some(""));
    }
    assert_eq!(tsundere_vm::file::preamble(b"// sdk: 2.0.0\n"), None);
    // A compile error names the line of the whole script.
    assert_eq!(tsundere_vm::compile("// a\n// b\n\nlet x = ;", "app.js").unwrap_err().to_string(), "app.js:4:9: Expression expected");
}

/// Files as a bundler hands them over: one tree of their statements, in order, whose spans are
/// in one source map.
fn bundle(files: &[(&str, &str)]) -> (Module, Lrc<SourceMap>) {
    let cm: Lrc<SourceMap> = Default::default();
    let mut module = Module { span: Default::default(), body: Vec::new(), shebang: None };
    for (name, src) in files {
        module.body.extend(tsundere_compiler::parse(&cm, src, name).unwrap_or_else(|e| panic!("{e}")).body);
    }
    (module, cm)
}

/// The real names a minifier's renames hide: each function declaration's and class method's
/// node, by where it starts, to the name `real` gives it.
fn real_names(module: &Module, real: impl Fn(&str) -> String) -> HashMap<BytePos, String> {
    let mut names = HashMap::new();
    for item in &module.body {
        match item {
            ModuleItem::Stmt(Stmt::Decl(Decl::Fn(f))) => {
                names.insert(f.function.span.lo, real(&f.ident.sym));
            }
            ModuleItem::Stmt(Stmt::Decl(Decl::Class(c))) => {
                for m in &c.class.body {
                    if let ClassMember::Method(m) = m {
                        let key = m.key.as_ident().map(|k| k.sym.to_string()).unwrap();
                        names.insert(m.function.span.lo, format!("{}.{}", c.ident.sym, real(&key)));
                    }
                }
            }
            _ => {}
        }
    }
    names
}

/// What a program that throws its error's stack as a string says, run from `bytes`.
fn stack_of(bytes: &[u8]) -> String {
    let globals = tsundere_builtins::REALM.global_names();
    let module = tsundere_core::bytecode::read(bytes, &globals).unwrap_or_else(|e| panic!("{e}"));
    let mut vm = tsundere_core::Vm::new(&tsundere_builtins::REALM);
    vm.run_module(module).unwrap_err()
}

/// A bundler's tree becomes a file whose stacks name the source files, their lines and the
/// functions' real names; without the debug section a stack names each function by its place;
/// a header put in moves nothing; a compile error names the file it is in.
#[test]
fn a_tree_becomes_a_file_whose_stacks_name_the_sources() {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // `c` stands for `check`, `u` for `update`: names a minifier gave them.
    let util = "function c(v: number) {\n  if (v > 2) {\n    throw new Error(\"too big: \" + v);\n  }\n  return v;\n}\n";
    let player = "class Player {\n  u(n: number) {\n    const m = n + 1;\n    return c(m) * 2;\n  }\n}\ntry { new Player().u(5); } catch (e) { throw e.stack; }\n";
    let (tree, cm) = bundle(&[("/src/util.ts", util), ("/src/player.ts", player)]);
    let names = real_names(&tree, |n| if n == "c" { "check".into() } else { "update".into() });
    assert_eq!(names.len(), 2);
    let file = tsundere_vm::bundler::bytecode_tree(&tree, &cm, &names, &Default::default(), &tsundere_vm::bundler::Options::default()).unwrap().0;
    assert_eq!(tsundere_vm::file::preamble(&file), Some(""));
    let stack = "    at check (/src/util.ts:3:5)\n    at Player.update (/src/player.ts:4:5)\n    at /src/player.ts:7:7";
    assert_eq!(stack_of(&file), stack);
    // The header a host reads is no line of these files.
    assert_eq!(stack_of(&tsundere_vm::file::with_preamble(&file, "// sdk: 2.0.0\n// name: demo\n\n").unwrap()), stack);
    // The same program without its debug section: each frame by its function and instruction.
    let bare = tsundere_vm::bundler::bytecode_tree(&tree, &cm, &names, &Default::default(), &tsundere_vm::bundler::Options { debug: false, ..Default::default() }).unwrap().0;
    assert!(bare.len() < file.len() && file.starts_with(&bare));
    let lines: Vec<String> = stack_of(&bare).lines().map(|l| l.trim().to_string()).collect();
    let frame = |l: &str, name: &str| l.strip_prefix(&format!("at {name} (#")).and_then(|r| r.strip_suffix(')')).is_some_and(|r| r.split_once('+').is_some_and(|(f, i)| f.parse::<u32>().is_ok() && i.parse::<u32>().is_ok()));
    assert!(frame(&lines[0], "c") && frame(&lines[1], "u") && lines[2].starts_with("at #"), "{lines:?}");
    // The run-time name is the tree's: only a stack shows the real one.
    let (tree, cm) = bundle(&[("/src/util.ts", util), ("/src/main.ts", "try { c(9); } catch (e) { throw c.name + ' ' + e.stack.split('\\n')[0].trim(); }\n")]);
    let names = real_names(&tree, |_| "check".into());
    let file = tsundere_vm::bundler::bytecode_tree(&tree, &cm, &names, &Default::default(), &tsundere_vm::bundler::Options::default()).unwrap().0;
    assert_eq!(stack_of(&file), "c at check (/src/util.ts:3:5)");
    // An error in the second file names it.
    let (tree, cm) = bundle(&[("/src/util.ts", util), ("/src/b.ts", "const k = 1;\nk = 2;\n")]);
    let e = tsundere_vm::bundler::bytecode_tree(&tree, &cm, &HashMap::new(), &Default::default(), &tsundere_vm::bundler::Options::default()).unwrap_err().to_string();
    assert!(e.starts_with("/src/b.ts:2:1: "), "{e}");
}
