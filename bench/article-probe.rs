// Included in a temporary copy of core/src/profile.rs by article.py on Windows x64.
static COMPILING: AtomicU64 = AtomicU64::new(0);

pub struct CompileScope;

pub fn article_compile() -> CompileScope {
    COMPILING.fetch_add(1, R);
    CompileScope
}

impl Drop for CompileScope {
    fn drop(&mut self) {
        COMPILING.fetch_sub(1, R);
    }
}

pub fn article_boundary() {
    use std::sync::atomic::AtomicBool;
    static STOP: AtomicBool = AtomicBool::new(false);
    static WORKER: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn OpenThread(access: u32, inherit: i32, id: u32) -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }
    let mut worker = WORKER.lock().unwrap();
    if let Some(handle) = worker.take() {
        STOP.store(true, R);
        handle.join().unwrap();
        return;
    }
    let thread = unsafe { OpenThread(0x0800, 0, GetCurrentThreadId()) };
    assert_ne!(thread, 0);
    let (tx, rx) = std::sync::mpsc::channel();
    *worker = Some(std::thread::spawn(move || {
        let cycles = || {
            let mut n = 0;
            assert_ne!(unsafe { QueryThreadCycleTime(thread, &mut n) }, 0);
            n
        };
        let mut data = HashMap::new();
        let mut seed = cycles() | 1;
        tx.send(()).unwrap();
        let mut prev = cycles();
        while !STOP.load(R) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let until = Instant::now() + Duration::from_nanos(16000 + seed % 18001);
            while Instant::now() < until { std::hint::spin_loop(); }
            if STOP.load(R) { break; }
            let j = JIT.0.load(R);
            let h = JIT_HELP.0.load(R);
            let v = CUR.0.load(R);
            let op = OP.0.load(R);
            let now = cycles();
            let delta = now.saturating_sub(prev);
            prev = now;
            if delta == 0 { continue; }
            let key = if COMPILING.load(R) != 0 { ("compile", "-") }
                else if v & TAG == T_GC { ("gc", "-") }
                else if j & TAG != 0 { ("host", "-") }
                else if j != 0 && h != 0 { ("helper", crate::interp::OP_NAMES[(h & 255) as usize]) }
                else if j != 0 { ("jit", "-") }
                else if v == 0 { ("outside", "-") }
                else if v & TAG != 0 { (kind_name(v), "-") }
                else { ("op", crate::interp::OP_NAMES[(op & 255) as usize]) };
            let e = data.entry(key).or_insert((0u64, 0u64));
            e.0 += delta;
            e.1 += 1;
        }
        unsafe { CloseHandle(thread); }
        for ((kind, op), (n, count)) in data {
            eprintln!("probe {kind}/{op} {n} {count}");
        }
    }));
    rx.recv().unwrap();
}
