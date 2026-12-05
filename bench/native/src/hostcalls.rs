//! The host-call benchmark's floor (bench/hostcalls): the host's two functions, as tsun-dev's
//! `TSUN_HOST=bench`, bench/qjs_host.c and the node addon define them, called directly from Rust,
//! each a real call (`#[inline(never)]`): what a call costs with no engine between.
use std::hint::black_box;

const N: i32 = 10_000_000;

struct Host {
    pos: [[f32; 3]; 1024],
    mats: Vec<[f32; 16]>,
}

impl Host {
    fn new() -> Host {
        Host { pos: [[0.0; 3]; 1024], mats: (0..64).map(|k| std::array::from_fn(|j| (k * 16 + j) as f32 * 0.5)).collect() }
    }
    fn sum(&self) -> f64 {
        self.pos.iter().map(|[x, y, z]| *x as f64 + *y as f64 + *z as f64).sum()
    }
}

#[inline(never)]
fn set4(host: &mut Host, id: u32, x: f32, y: f32, z: f32) {
    host.pos[(id & 1023) as usize] = [x, y, z];
}

#[inline(never)]
fn get_matrix(host: &Host, id: u32, out: &mut [f32]) {
    if let Some(out) = out.get_mut(..16) {
        out.copy_from_slice(&host.mats[(id & 63) as usize]);
    }
}

/// The loop with no call: an int32 sum, as the JS programs' `empty`.
pub fn empty() -> f64 {
    let mut s: i32 = 0;
    for i in 0..black_box(N) {
        s = s.wrapping_add(i);
    }
    s as f64
}

pub fn set4_loop() -> f64 {
    let mut host = Host::new();
    for i in 0..black_box(N) {
        set4(&mut host, i as u32, (i as f64 * 0.5) as f32, 1.5, 2.5);
    }
    host.sum()
}

pub fn matrix() -> f64 {
    let host = Host::new();
    let mut out = [0.0f32; 16];
    for i in 0..black_box(N) {
        get_matrix(&host, i as u32, &mut out);
    }
    out.iter().map(|x| *x as f64).sum()
}
