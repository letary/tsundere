//! bench/mandelbrot.js.
use std::hint::black_box;

fn mandelbrot(size: i32, max_iter: i32) -> f64 {
    let mut total = 0.0;
    for py in 0..size {
        let y0 = (py as f64 / size as f64) * 2.0 - 1.0;
        for px in 0..size {
            let x0 = (px as f64 / size as f64) * 3.5 - 2.5;
            let (mut x, mut y) = (0.0f64, 0.0f64);
            let mut i = 0;
            while i < max_iter && x * x + y * y <= 4.0 {
                let xt = x * x - y * y + x0;
                y = 2.0 * x * y + y0;
                x = xt;
                i += 1;
            }
            total += i as f64;
        }
    }
    total
}

pub fn main() -> f64 {
    mandelbrot(black_box(400), black_box(200))
}
