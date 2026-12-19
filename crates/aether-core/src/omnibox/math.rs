/// Strips commas ONLY when they form valid thousands-grouped numbers (`\d{1,3}(,\d{3})+`).
/// Rejects malformed comma usages such as `1,2`, `1,23`, `1234,567`, or `,100`.
fn strip_thousands_commas(body: &str) -> Option<String> {
    if !body.contains(',') {
        return Some(body.to_string());
    }
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b',' {
            return None;
        }
        if b.is_ascii_digit() {
            let preceded_by_dot = i > 0 && bytes[i - 1] == b'.';
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b',' {
                if preceded_by_dot || !(1..=3).contains(&(i - start)) {
                    return None;
                }
                out.push_str(&body[start..i]);
                while i < bytes.len() && bytes[i] == b',' {
                    i += 1;
                    let group_end = i.checked_add(3)?;
                    let group = bytes.get(i..group_end)?;
                    if !group.iter().all(u8::is_ascii_digit) {
                        return None;
                    }
                    if bytes.get(group_end).is_some_and(u8::is_ascii_digit) {
                        return None;
                    }
                    out.push_str(&body[i..group_end]);
                    i = group_end;
                }
            } else {
                out.push_str(&body[start..i]);
            }
        } else {
            let ch = body[i..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    Some(out)
}

/// Safe recursive-descent arithmetic evaluator (zero eval / code injection).
/// Supports both `= (128 * 4) / 16` and `(128 * 4) / 16` with exponent overflow protection.
pub fn evaluate_safe_math(expr: &str) -> Option<String> {
    let trimmed = expr.trim();
    let (explicit_eq, body) = if let Some(rest) = trimmed.strip_prefix('=') {
        (true, rest.trim())
    } else {
        (false, trimmed)
    };
    let cleaned = strip_thousands_commas(body)?;
    if cleaned.is_empty() {
        return None;
    }
    if !cleaned.chars().all(|c| {
        c.is_ascii_digit() || matches!(c, '+' | '-' | '*' | '/' | '(' | ')' | '.' | '^' | '%' | ' ')
    }) {
        return None;
    }
    if !explicit_eq
        && !cleaned
            .chars()
            .any(|c| matches!(c, '+' | '-' | '*' | '/' | '^' | '%'))
    {
        return None;
    }

    let tokens = tokenize_math(&cleaned)?;
    if !explicit_eq && tokens.len() < 3 {
        return None;
    }
    if tokens.is_empty() {
        return None;
    }

    let mut pos = 0usize;
    let val = parse_expr(&tokens, &mut pos, 0)?;
    if pos != tokens.len() || !val.is_finite() || val.abs() > 1e15 {
        return None;
    }
    if (val - val.trunc()).abs() < 1e-12 && val.abs() <= (i64::MAX as f64) {
        Some(format!("{}", val.trunc() as i64))
    } else {
        let rounded = (val * 1e8).round() / 1e8;
        Some(format!("{rounded}"))
    }
}

#[derive(Debug, Clone)]
enum MathTok {
    Num(f64),
    Op(char),
}

const MAX_MATH_DEPTH: usize = 64;
const MAX_EXPONENT_ABS: f64 = 1000.0;

fn tokenize_math(s: &str) -> Option<Vec<MathTok>> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || ch == '.' {
            let start = i;
            let mut seen_dot = ch == '.';
            i += 1;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_digit() {
                    i += 1;
                } else if c == '.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let num: f64 = s[start..i].parse().ok()?;
            if !num.is_finite() {
                return None;
            }
            out.push(MathTok::Num(num));
        } else if matches!(ch, '+' | '-' | '*' | '/' | '(' | ')' | '^' | '%') {
            out.push(MathTok::Op(ch));
            i += 1;
        } else {
            return None;
        }
    }
    Some(out)
}

fn parse_expr(toks: &[MathTok], pos: &mut usize, depth: usize) -> Option<f64> {
    if depth > MAX_MATH_DEPTH {
        return None;
    }
    let mut left = parse_term(toks, pos, depth + 1)?;
    while let Some(MathTok::Op(op @ ('+' | '-'))) = toks.get(*pos) {
        let op = *op;
        *pos += 1;
        let right = parse_term(toks, pos, depth + 1)?;
        left = if op == '+' {
            left + right
        } else {
            left - right
        };
        if !left.is_finite() {
            return None;
        }
    }
    Some(left)
}

fn parse_term(toks: &[MathTok], pos: &mut usize, depth: usize) -> Option<f64> {
    if depth > MAX_MATH_DEPTH {
        return None;
    }
    let mut left = parse_power(toks, pos, depth + 1)?;
    while let Some(MathTok::Op(op @ ('*' | '/' | '%'))) = toks.get(*pos) {
        let op = *op;
        *pos += 1;
        let right = parse_power(toks, pos, depth + 1)?;
        match op {
            '*' => left *= right,
            '/' => {
                if right == 0.0 {
                    return None;
                }
                left /= right;
            }
            '%' => {
                if right == 0.0 {
                    return None;
                }
                left %= right;
            }
            _ => unreachable!(),
        }
        if !left.is_finite() {
            return None;
        }
    }
    Some(left)
}

fn parse_power(toks: &[MathTok], pos: &mut usize, depth: usize) -> Option<f64> {
    if depth > MAX_MATH_DEPTH {
        return None;
    }
    let base = parse_unary(toks, pos, depth + 1)?;
    if let Some(MathTok::Op('^')) = toks.get(*pos) {
        *pos += 1;
        let exp = parse_power(toks, pos, depth + 1)?;
        if !exp.is_finite() || exp.abs() > MAX_EXPONENT_ABS {
            return None;
        }
        let val = base.powf(exp);
        if !val.is_finite() || val.abs() > 1e15 {
            return None;
        }
        return Some(val);
    }
    Some(base)
}

fn parse_unary(toks: &[MathTok], pos: &mut usize, depth: usize) -> Option<f64> {
    if depth > MAX_MATH_DEPTH {
        return None;
    }
    match toks.get(*pos) {
        Some(MathTok::Op('-')) => {
            *pos += 1;
            Some(-parse_unary(toks, pos, depth + 1)?)
        }
        Some(MathTok::Op('+')) => {
            *pos += 1;
            parse_unary(toks, pos, depth + 1)
        }
        Some(MathTok::Op('(')) => {
            *pos += 1;
            let v = parse_expr(toks, pos, depth + 1)?;
            if !matches!(toks.get(*pos), Some(MathTok::Op(')'))) {
                return None;
            }
            *pos += 1;
            Some(v)
        }
        Some(MathTok::Num(n)) => {
            *pos += 1;
            Some(*n)
        }
        _ => None,
    }
}
