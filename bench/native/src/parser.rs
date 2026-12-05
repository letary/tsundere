//! bench/parser.js: a tokenizer and a recursive-descent evaluator over generated expressions, a
//! syntax error a `Result` where the JS throws.
use std::hint::black_box;

struct Token {
    /// 0 a number, 1 an operator or a parenthesis.
    kind: u8,
    text: u8,
    value: f64,
}

struct SyntaxError;

fn tokenize(src: &str) -> Result<Vec<Token>, SyntaxError> {
    let s = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b' ' => i += 1,
            c @ (b'+' | b'-' | b'*' | b'/' | b'(' | b')') => {
                out.push(Token { kind: 1, text: c, value: 0.0 });
                i += 1;
            }
            _ => {
                let mut j = i;
                while j < s.len() && s[j].is_ascii_digit() {
                    j += 1;
                }
                if j == i {
                    return Err(SyntaxError);
                }
                out.push(Token { kind: 0, text: 0, value: src[i..j].parse().unwrap_or(f64::NAN) });
                i = j;
            }
        }
    }
    Ok(out)
}

struct Eval<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl Eval<'_> {
    /// The operator at `pos`, or 0 (a number or the end).
    fn peek(&self) -> u8 {
        self.tokens.get(self.pos).map_or(0, |t| t.text)
    }

    fn atom(&mut self) -> Result<f64, SyntaxError> {
        let t = self.tokens.get(self.pos).ok_or(SyntaxError)?;
        self.pos += 1;
        if t.kind == 0 {
            return Ok(t.value);
        }
        if t.text == b'(' {
            let v = self.sum()?;
            self.pos += 1;
            return Ok(v);
        }
        if t.text == b'-' {
            return Ok(-self.atom()?);
        }
        Err(SyntaxError)
    }

    fn product(&mut self) -> Result<f64, SyntaxError> {
        let mut v = self.atom()?;
        loop {
            match self.peek() {
                b'*' => {
                    self.pos += 1;
                    v *= self.atom()?;
                }
                b'/' => {
                    self.pos += 1;
                    v /= self.atom()?;
                }
                _ => return Ok(v),
            }
        }
    }

    fn sum(&mut self) -> Result<f64, SyntaxError> {
        let mut v = self.product()?;
        loop {
            match self.peek() {
                b'+' => {
                    self.pos += 1;
                    v += self.product()?;
                }
                b'-' => {
                    self.pos += 1;
                    v -= self.product()?;
                }
                _ => return Ok(v),
            }
        }
    }
}

fn evaluate(tokens: &[Token]) -> Result<f64, SyntaxError> {
    Eval { tokens, pos: 0 }.sum()
}

fn make_expr(seed: i64, depth: i32) -> String {
    let n = 1 + seed % 97;
    if depth == 0 {
        return n.to_string();
    }
    let op = ["+", "-", "*", "/"][(seed % 4) as usize];
    let left = make_expr((seed * 31 + 7) % 10007, depth - 1);
    let right = make_expr((seed * 17 + 3) % 10007, depth - 1);
    if seed % 5 == 0 { format!("({left} {op} {right})") } else { format!("{left} {op} {right}") }
}

pub fn main() -> f64 {
    let mut total = 0.0;
    let mut errors = 0;
    for i in 0..black_box(12500i64) {
        let mut src = make_expr(i * 13 + 1, 4);
        if i % 50 == 49 {
            src += " $";
        }
        match tokenize(&src).and_then(|t| evaluate(&t)) {
            Ok(v) => {
                if v.is_finite() {
                    total += v;
                }
            }
            Err(SyntaxError) => errors += 1,
        }
    }
    // Math.round: the nearest integer, halves up.
    (total + 0.5).floor() + errors as f64
}
