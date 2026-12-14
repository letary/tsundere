"""python bench/article-series.py path/to/chisel   (print the release timing table)"""
import sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parent))
from article import bench, bundle, src
import math, os, shutil, subprocess

chisel = Path(sys.argv[1])/'crates/chisel-tsundere/target/release/chisel.exe'
tsun = Path('target/release/tsun-dev.exe')
dere = Path('target/jit/release/tsun-dev.exe')
native = Path('target/native/release/bench-native.exe')
qjs, hermes = [bench/'engines'/(e+'.exe') for e in ('qjs','hermes')]
node = Path(shutil.which('node'))
env = {k:v for k,v in os.environ.items() if not k.startswith(('TSUN_', 'CHISEL_'))}
src.mkdir(exist_ok=True,parents=True)
driver = (bench/'driver.js').read_bytes()
jobs = {}
for ts in sorted((bench/'typed').glob('*.ts')):
    n=ts.stem
    js=bench/(n+'.js')
    a,b=src/js.name,src/ts.name
    for source,file in [(js,a),(ts,b)]:
        file.write_bytes(source.read_bytes()+b'\n'+driver)
    bj=bundle(chisel,b)
    def prelude(tag,file,timer='performance.now()'):
        dest=src/(n+'.'+tag+'.js')
        casts = 'const i32=x=>x|0, f64=x=>+x;' if tag=='node-chisel' else ''
        dest.write_bytes((casts+'const now = () => '+timer+'; const print = console.log;\n').encode()+file.read_bytes())
        return dest.resolve()
    jobs[n]={
        'plain':[tsun,'run',a], 'typed':[tsun,'run',b], 'jit':[dere,'run',b],
        'typed_chisel':[tsun,'run',bj], 'jit_chisel':[dere,'run',bj],
        'qjs':[qjs,a], 'hermes':[hermes.resolve(),'-O','-w',prelude('hermes',a,'Date.now()')],
        'v8':[node,prelude('node',a)], 'v8_chisel':[node,prelude('node-chisel',bj.with_suffix('.bundle.js'))],
        'rust':[native,n],
    }
data={n:{k:[] for k in group} for n,group in jobs.items()}
for i in range(7):
    for n,group in jobs.items():
        keys=list(group)
        if i%2: keys.reverse()
        for k in keys:
            p=subprocess.run(group[k],env=env,
                             capture_output=True,text=True,timeout=30)
            if p.returncode: raise RuntimeError((n,k,p.stderr))
            checksum,ms=p.stdout.strip().splitlines()
            expected=float(data[n]['plain'][0]['checksum']) if data[n]['plain'] else float(checksum)
            if not math.isclose(float(checksum),expected,rel_tol=1e-9,abs_tol=1e-9):
                raise ValueError((n,k,checksum,expected))
            row=dict(checksum=checksum,ms=float(ms))
            assert row['ms']>0
            data[n][k].append(row)
columns = list(next(iter(jobs.values())))
print('| Program | ' + ' | '.join(columns) + ' |')
print('| --- |' + ' ---: |'*len(columns))
for n, group in data.items():
    print('| '+n+' | '+' | '.join(f"{min(row['ms'] for row in group[k]):.2f}" for k in columns)+' |')
