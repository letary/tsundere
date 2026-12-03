// Doubles in nested loops, nothing on the heap.
function mandelbrot(size, maxIter) {
  let total = 0;
  for (let py = 0; py < size; py++) {
    const y0 = (py / size) * 2.0 - 1.0;
    for (let px = 0; px < size; px++) {
      const x0 = (px / size) * 3.5 - 2.5;
      let x = 0.0;
      let y = 0.0;
      let i = 0;
      while (i < maxIter && x * x + y * y <= 4.0) {
        const xt = x * x - y * y + x0;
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
