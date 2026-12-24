//! Source text -> tokens. Indentation becomes Indent/Dedent tokens.

#[derive(Debug)]
pub struct Error {
    pub line: usize,
    pub msg: String,
}

pub type Res<T> = Result<T, Error>;

pub fn err<T>(line: usize, msg: impl Into<String>) -> Res<T> {
    Err(Error {
        line,
        msg: msg.into(),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Lit(Vec<u8>),
    Expr(Vec<Token>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(i64),
    Float(f64),
    Str(Vec<Part>),
    Name(String),
    Key(&'static str),
    Op(&'static str),
    Newline,
    Indent,
    Dedent,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
}

const KEYS: &[&str] = &[
    "fn", "struct", "if", "elif", "else", "while", "for", "in", "by", "return", "break",
    "continue", "and", "or", "not", "true", "false", "mut", "assert",
];

// Longest first, so that `<<=` style prefixes never split.
const OPS: &[&str] = &[
    "->", "==", "!=", "<=", ">=", "<<", ">>", "+=", "-=", "*=", "/=", "%=", "..", "+", "-", "*",
    "/", "%", "<", ">", "=", "(", ")", "[", "]", ",", ".", ":", "&", "|", "^", "~",
];

pub fn lex(src: &str) -> Res<Vec<Token>> {
    let mut out: Vec<Token> = Vec::new();
    let mut indents = vec![0usize];
    let mut depth = 0i32;
    let mut indent_char: Option<u8> = None;
    let mut last_line = 1;
    for (n, text) in src.lines().enumerate() {
        let line = n + 1;
        last_line = line;
        let bytes = text.as_bytes();
        let width = bytes
            .iter()
            .take_while(|c| **c == b' ' || **c == b'\t')
            .count();
        if width == bytes.len() || bytes[width] == b'#' {
            continue;
        }
        if depth == 0 {
            for c in &bytes[..width] {
                if *indent_char.get_or_insert(*c) != *c {
                    return err(
                        line,
                        "this file mixes tabs and spaces for indentation; pick one",
                    );
                }
            }
            if width > *indents.last().unwrap() {
                indents.push(width);
                out.push(Token {
                    tok: Tok::Indent,
                    line,
                });
            }
            while width < *indents.last().unwrap() {
                indents.pop();
                out.push(Token {
                    tok: Tok::Dedent,
                    line,
                });
            }
            if width != *indents.last().unwrap() {
                return err(
                    line,
                    "this indentation doesn't line up with any block above it",
                );
            }
        }
        lex_line(&text[width..], line, &mut depth, &mut out)?;
        if depth == 0 {
            out.push(Token {
                tok: Tok::Newline,
                line,
            });
        }
    }
    if depth > 0 {
        return err(last_line, "a '(' or '[' is never closed");
    }
    for _ in 1..indents.len() {
        out.push(Token {
            tok: Tok::Dedent,
            line: last_line,
        });
    }
    out.push(Token {
        tok: Tok::Eof,
        line: last_line,
    });
    Ok(out)
}

fn lex_line(text: &str, line: usize, depth: &mut i32, out: &mut Vec<Token>) -> Res<()> {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b' ' || c == b'\t' || c == b'\r' {
            i += 1;
            continue;
        }
        if c == b'#' {
            break;
        }
        let start = i;
        let tok = if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let word = &text[start..i];
            match KEYS.iter().find(|k| **k == word) {
                Some(k) => Tok::Key(k),
                None => Tok::Name(word.to_string()),
            }
        } else if c.is_ascii_digit() {
            number(text, &mut i, line)?
        } else if c == b'"' {
            string(text, &mut i, line)?
        } else {
            let Some(op) = OPS.iter().find(|op| b[i..].starts_with(op.as_bytes())) else {
                let ch = text[i..].chars().next().unwrap();
                return err(
                    line,
                    match ch {
                        '\'' => "use double quotes for text: \"like this\"".to_string(),
                        '!' => "use 'not' instead of '!'".to_string(),
                        '{' | '}' => "blocks use indentation, not braces".to_string(),
                        _ => format!("unexpected character '{ch}'"),
                    },
                );
            };
            i += op.len();
            match *op {
                "(" | "[" => *depth += 1,
                ")" | "]" => {
                    *depth -= 1;
                    if *depth < 0 {
                        return err(line, format!("'{op}' has no matching opening bracket"));
                    }
                }
                _ => {}
            }
            Tok::Op(op)
        };
        out.push(Token { tok, line });
    }
    Ok(())
}

fn number(text: &str, i: &mut usize, line: usize) -> Res<Tok> {
    let b = text.as_bytes();
    let start = *i;
    let digit = |i: usize| i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_');
    if b[start..].starts_with(b"0x") {
        *i += 2;
        let from = *i;
        while *i < b.len() && (b[*i].is_ascii_hexdigit() || b[*i] == b'_') {
            *i += 1;
        }
        return match i64::from_str_radix(&text[from..*i].replace('_', ""), 16) {
            Ok(v) => Ok(Tok::Int(v)),
            Err(_) => err(line, "this hex number is empty or doesn't fit in an int"),
        };
    }
    while digit(*i) {
        *i += 1;
    }
    let mut float = false;
    if *i + 1 < b.len() && b[*i] == b'.' && b[*i + 1].is_ascii_digit() {
        float = true;
        *i += 1;
        while digit(*i) {
            *i += 1;
        }
    }
    if *i < b.len() && (b[*i] == b'e' || b[*i] == b'E') {
        let mut j = *i + 1;
        if j < b.len() && (b[j] == b'-' || b[j] == b'+') {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_digit() {
            float = true;
            *i = j;
            while digit(*i) {
                *i += 1;
            }
        }
    }
    if *i < b.len() && (b[*i].is_ascii_alphabetic() || b[*i] == b'_') {
        return err(line, "a name can't start with a digit");
    }
    let s = text[start..*i].replace('_', "");
    if float {
        match s.parse::<f64>() {
            Ok(v) if v.is_finite() => Ok(Tok::Float(v)),
            _ => err(line, "this number is too large for a float"),
        }
    } else {
        match s.parse() {
            Ok(v) => Ok(Tok::Int(v)),
            Err(_) => err(
                line,
                "this number is too large for an int (max 9223372036854775807)",
            ),
        }
    }
}

fn string(text: &str, i: &mut usize, line: usize) -> Res<Tok> {
    let b = text.as_bytes();
    let mut parts = Vec::new();
    let mut lit = Vec::new();
    *i += 1;
    loop {
        let Some(&c) = b.get(*i) else {
            return err(line, "this text is missing its closing quote");
        };
        *i += 1;
        match c {
            b'"' => break,
            b'\\' => {
                lit.push(match b.get(*i) {
                    Some(b'n') => b'\n',
                    Some(b't') => b'\t',
                    Some(b'r') => b'\r',
                    Some(b'0') => 0,
                    Some(c @ (b'\\' | b'"' | b'{' | b'}')) => *c,
                    _ => {
                        return err(
                            line,
                            "unknown escape; use \\n \\t \\r \\0 \\\\ \\\" \\{ or \\}",
                        )
                    }
                });
                *i += 1;
            }
            b'}' => return err(line, "write \\} for a literal '}' in text"),
            b'{' => {
                // Find the matching '}', stepping over any nested text.
                let start = *i;
                let mut quoted = false;
                loop {
                    match b.get(*i) {
                        None => {
                            return err(
                                line,
                                "'{' in text is never closed (write \\{ for a literal one)",
                            )
                        }
                        Some(b'\\') if quoted => *i += 1,
                        Some(b'"') => quoted = !quoted,
                        Some(b'}') if !quoted => break,
                        Some(b'{') if !quoted => return err(line, "'{' can't be nested here"),
                        _ => {}
                    }
                    *i += 1;
                }
                if !lit.is_empty() {
                    parts.push(Part::Lit(std::mem::take(&mut lit)));
                }
                let mut toks = Vec::new();
                let mut depth = 0;
                lex_line(&text[start..*i], line, &mut depth, &mut toks)?;
                if toks.is_empty() || depth != 0 {
                    return err(line, "'{...}' in text needs one complete expression");
                }
                toks.push(Token {
                    tok: Tok::Eof,
                    line,
                });
                parts.push(Part::Expr(toks));
                *i += 1;
            }
            _ => lit.push(c),
        }
    }
    if !lit.is_empty() || parts.is_empty() {
        parts.push(Part::Lit(lit));
    }
    Ok(Tok::Str(parts))
}
