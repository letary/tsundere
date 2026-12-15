class Base { tag = 'b'; live = false; order: i32 = 0 }
class Wide extends Base {
  p0: f64 = 0
  p1: f64 = 1
  p2: f64 = 2
  p3: f64 = 3
  p4: f64 = 4
  p5: f64 = 5
  p6: f64 = 6
  p7: f64 = 7
  p8: f64 = 8
  p9: f64 = 9
  p10: f64 = 10
  p11: f64 = 11
  p12: f64 = 12
  p13: f64 = 13
  p14: f64 = 14
  p15: f64 = 15
  p16: f64 = 16
  p17: f64 = 17
  p18: f64 = 18
  p19: f64 = 19
  p20: f64 = 20
  p21: f64 = 21
  p22: f64 = 22
  p23: f64 = 23
  p24: f64 = 24
  p25: f64 = 25
  p26: f64 = 26
  p27: f64 = 27
  p28: f64 = 28
  p29: f64 = 29
  p30: f64 = 30
  p31: f64 = 31
  p32: f64 = 32
  p33: f64 = 33
  p34: f64 = 34
  p35: f64 = 35
  p36: f64 = 36
  p37: f64 = 37
  p38: f64 = 38
  p39: f64 = 39
  p40: f64 = 40
  p41: f64 = 41
  p42: f64 = 42
  p43: f64 = 43
  p44: f64 = 44
  p45: f64 = 45
  p46: f64 = 46
  p47: f64 = 47
  p48: f64 = 48
  p49: f64 = 49
  p50: f64 = 50
  p51: f64 = 51
  p52: f64 = 52
  p53: f64 = 53
  p54: f64 = 54
  p55: f64 = 55
  p56: f64 = 56
  p57: f64 = 57
  p58: f64 = 58
  p59: f64 = 59
  p60: f64 = 60
  p61: f64 = 61
  p62: f64 = 62
  p63: f64 = 63
  p64: f64 = 64
  p65: f64 = 65
  p66: f64 = 66
  p67: f64 = 67
  p68: f64 = 68
  p69: f64 = 69
  step(dt: f64): f64 { this.p0 += this.p69 * dt; this.p35 += this.p0; this.order += 1; return this.p35 }
}
const all: Wide[] = []
for (let i = 0; i < 300; i++) { const w = new Wide(); w.p69 = i; all.push(w) }
let s = 0
for (let k = 0; k < 50; k++) for (let i = 0; i < all.length; i++) s += all[i].step(0.5)
console.log(s, all[7].order, all[7].tag, Object.keys(all[7]).length)
// Dropped and made again: the cells are past the size classes.
all.length = 0
let t = 0
for (let i = 0; i < 2000; i++) { const w = new Wide(); w.p1 = i; t += w.p1 + w.p68 }
console.log(t)
const w = new Wide() as any
w.extra = 1; w.p3 = 'text'
console.log(w.p3, w.extra, w.p4, w.step(1))
