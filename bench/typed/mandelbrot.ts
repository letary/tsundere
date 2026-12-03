// bench/mandelbrot.js with declared types: every value in the loops is an f64 or an i32.
function mandelbrot(size: i32, maxIter: i32): f64 {
  let total: f64 = 0;
  for (let py: i32 = 0; py < size; py++) {
    const y0: f64 = (py / size) * 2.0 - 1.0;
    for (let px: i32 = 0; px < size; px++) {
      const x0: f64 = (px / size) * 3.5 - 2.5;
      let x: f64 = 0.0;
      let y: f64 = 0.0;
      let i: i32 = 0;
      while (i < maxIter && x * x + y * y <= 4.0) {
        const xt: f64 = x * x - y * y + x0;
        y = 2.0 * x * y + y0;
        x = xt;
        i++;
      }
      total += i;
    }
  }
  return total;
}

function main() {
  return mandelbrot(400, 200);
}
