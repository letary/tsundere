"""Build the instrumented VM and collect in-memory CPU profiles for figures.py."""
from pathlib import Path
import base64, json, os, shutil, subprocess, math

bench = Path(__file__).resolve().parent
root = bench.parent
src = root/'target/article-src'
ROUNDS = 7

def build():
    src.mkdir(exist_ok=True, parents=True)
    for f in ['Cargo.toml', 'Cargo.lock']:
        shutil.copy(root/f, src)
    # Preserve Cargo's cache between the two chart commands.
    patched = {"core/src/profile.rs", "jit/src/lib.rs", "builtins/src/global.rs", "dev/Cargo.toml"}
    def copy_source(source, dest):
        if Path(source).relative_to(root/'crates').as_posix() not in patched:
            shutil.copy2(source, dest)
    shutil.copytree(root/'crates', src/'crates', dirs_exist_ok=True, copy_function=copy_source)
    def write(name, contents):
        f = src/'crates'/name
        if not f.exists() or f.read_text('utf8') != contents:
            f.write_text(contents, 'utf8')
    def edit(name, needle, replacement):
        s = (root/'crates'/name).read_text('utf8')
        assert s.count(needle) == 1
        write(name, s.replace(needle, replacement))
    profile = 'core/src/profile.rs'
    write(profile, (root/'crates'/profile).read_text('utf8')+'\n'+(bench/'article-probe.rs').read_text('utf8')+'\n')
    entry = 'unsafe fn compile_in(p: *mut Proto, record: bool) -> Report {'
    edit('jit/src/lib.rs', entry, entry + '\n    let _scope = tsundere_core::profile::article_compile();')
    edit('builtins/src/global.rs', 'static START: OnceLock<Instant>', 'tsundere_core::profile::article_boundary();\n    static START: OnceLock<Instant>')
    edit('dev/Cargo.toml', '[features]', '[[bin]]\nname = "article-profile"\npath = "src/main.rs"\n\n[features]')
    subprocess.run(['cargo','build','--manifest-path',str(src/'Cargo.toml'),'--target-dir','target','--locked','--release','-p','tsun-dev','--bin','article-profile','--features','dere,tsundere-core/profile-ops'],cwd=root,check=True)

def bundle(exe, source):
    key = '/main'+source.suffix
    request = dict(files={key:source.read_text('utf8')},entry=key,fuse=True,bytecode=True)
    result = subprocess.run([exe],input=json.dumps(request).encode(),capture_output=True)
    r = json.loads(result.stdout)
    if result.returncode or not r.get('bytecode') or r.get('diagnostics'):
        raise RuntimeError((source,r.get('error'),r.get('diagnostics')))
    file = source.with_suffix(source.suffix+'.tsb')
    file.write_bytes(base64.b64decode(r['bytecode'],validate=True))
    file.with_suffix('.bundle.js').write_text(r['code'],'utf8')
    return file

def measure(chisel=None):
    """Yield the cycle counts for each run. Only the selected pipeline is executed."""
    if chisel and chisel.is_dir():
        chisel = chisel/'crates/chisel-tsundere/target/release/chisel.exe'
    if chisel and not chisel.is_file():
        raise FileNotFoundError(chisel)
    build()
    env = {k:v for k,v in os.environ.items() if not k.startswith(('TSUN_', 'CHISEL_'))}
    driver = (bench/'driver.js').read_bytes()
    for ts in sorted((bench/'typed').glob('*.ts')):
        files = {}
        for mode, source in [('plain', bench/ts.with_suffix('.js').name), ('typed', ts)]:
            file = src/source.name
            file.write_bytes(source.read_bytes()+b'\n'+driver)
            files[mode] = bundle(chisel, file) if chisel else file
        files['jit'] = files['typed']
        expected = None
        for _ in range(ROUNDS):
            for mode, file in files.items():
                p = subprocess.run([root/'target/release/article-profile.exe', 'run', file],
                                   env=dict(env, TSUN_DERE=str(int(mode == 'jit'))),
                                   capture_output=True, text=True, timeout=60)
                if p.returncode:
                    raise RuntimeError(p.stderr)
                checksum = float(p.stdout.splitlines()[0])
                if expected is None:
                    expected = checksum
                if not math.isclose(checksum, expected, rel_tol=1e-9, abs_tol=1e-9):
                    raise ValueError((ts.stem, mode, checksum, expected))
                marks = {line.split()[1]:int(line.split()[2]) for line in p.stderr.splitlines()
                         if line.startswith('probe ')}
                if not marks or ('compile/-' in marks) != (mode == 'jit'):
                    raise ValueError(f'Invalid profile for {ts.stem} ({mode})')
                yield ts.stem, mode, marks
        print(ts.stem, flush=True)
