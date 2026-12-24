//! Tokens -> syntax tree.

use crate::lexer::{err, Part, Res, Tok, Token};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Byte,
    I32,
    Str,
    List(Box<Ty>),
    Struct(String),
    Nothing,
}

#[derive(Debug)]
pub struct Expr {
    pub line: usize,
    pub kind: Kind,
}

#[derive(Debug)]
pub enum Kind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(Vec<TextPart>),
    List(Vec<Expr>),
    /// The number grows in source order; it is how "last use" is decided.
    Var(String, usize),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    BitNot(Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    /// `a.f(b)` is parsed to the same thing as `f(a, b)`.
    Call(String, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Slice(Box<Expr>, Box<Expr>, Box<Expr>),
    Field(Box<Expr>, String),
}

#[derive(Debug)]
pub enum TextPart {
    Lit(Vec<u8>),
    Expr(Expr),
}

#[derive(Debug)]
pub struct Stmt {
    pub line: usize,
    pub kind: StmtKind,
}

#[derive(Debug)]
pub enum StmtKind {
    Expr(Expr),
    Declare(String, Ty, Expr),
    Assign(Expr, Expr),
    Update(&'static str, Expr, Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    ForRange(String, Expr, Expr, i64, Vec<Stmt>),
    ForEach(String, Expr, Vec<Stmt>),
    Return(Option<Expr>),
    Break,
    Continue,
    Assert(Expr),
}

#[derive(Debug)]
pub struct Param {
    pub name: String,
    pub ty: Option<Ty>,
    pub is_mut: bool,
}

#[derive(Debug)]
pub struct Func {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Option<Ty>,
    pub body: Vec<Stmt>,
    pub line: usize,
}

#[derive(Debug)]
pub struct Struct {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
    pub line: usize,
}

#[derive(Debug, Default)]
pub struct Program {
    pub structs: Vec<Struct>,
    pub funcs: Vec<Func>,
    pub main: Vec<Stmt>,
}

/// Nesting limit, so hostile input gives an error instead of a compiler crash.
const MAX_DEPTH: usize = 200;

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
    next_var: usize,
    depth: usize,
}

pub fn parse(toks: &[Token]) -> Res<Program> {
    let mut p = Parser {
        toks,
        pos: 0,
        next_var: 0,
        depth: 0,
    };
    let mut prog = Program::default();
    while *p.peek() != Tok::Eof {
        match p.peek() {
            Tok::Key("fn") => prog.funcs.push(p.func()?),
            Tok::Key("struct") => prog.structs.push(p.structure()?),
            _ => prog.main.push(p.stmt()?),
        }
    }
    Ok(prog)
}

fn show(t: &Tok) -> String {
    match t {
        Tok::Int(v) => format!("'{v}'"),
        Tok::Float(v) => format!("'{v}'"),
        Tok::Str(_) => "text".into(),
        Tok::Name(n) => format!("'{n}'"),
        Tok::Key(k) | Tok::Op(k) => format!("'{k}'"),
        Tok::Newline => "end of line".into(),
        Tok::Indent => "an indented block".into(),
        Tok::Dedent => "end of block".into(),
        Tok::Eof => "end of input".into(),
    }
}

fn level(op: &str) -> u8 {
    match op {
        "or" => 1,
        "and" => 2,
        "==" | "!=" | "<" | ">" | "<=" | ">=" => 3,
        "|" => 4,
        "^" => 5,
        "&" => 6,
        "<<" | ">>" => 7,
        "+" | "-" => 8,
        "*" | "/" | "%" => 9,
        _ => 0,
    }
}

impl Parser<'_> {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }
    fn line(&self) -> usize {
        self.toks[self.pos].line
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.pos].tok.clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }
    fn eat(&mut self, t: &Tok) -> bool {
        let hit = self.peek() == t;
        if hit {
            self.next();
        }
        hit
    }
    fn op(&mut self, o: &'static str) -> bool {
        self.eat(&Tok::Op(o))
    }
    fn want(&mut self, t: Tok) -> Res<()> {
        if self.eat(&t) {
            return Ok(());
        }
        err(
            self.line(),
            format!("expected {}, found {}", show(&t), show(self.peek())),
        )
    }
    fn name(&mut self, what: &str) -> Res<String> {
        let line = self.line();
        match self.next() {
            Tok::Name(n) => Ok(n),
            t => err(line, format!("expected {what}, found {}", show(&t))),
        }
    }
    fn enter(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return err(self.line(), "this code is nested too deeply");
        }
        Ok(())
    }

    fn ty(&mut self) -> Res<Ty> {
        self.enter()?;
        let t = if self.op("[") {
            let t = self.ty()?;
            self.want(Tok::Op("]"))?;
            Ty::List(Box::new(t))
        } else {
            match self.name("a type")?.as_str() {
                "int" => Ty::Int,
                "float" => Ty::Float,
                "bool" => Ty::Bool,
                "byte" => Ty::Byte,
                "i32" => Ty::I32,
                "str" => Ty::Str,
                other => Ty::Struct(other.to_string()),
            }
        };
        self.depth -= 1;
        Ok(t)
    }

    fn end_line(&mut self) -> Res<()> {
        if self.eat(&Tok::Newline) || *self.peek() == Tok::Eof {
            return Ok(());
        }
        err(
            self.line(),
            format!("didn't expect {} here", show(self.peek())),
        )
    }

    fn open_block(&mut self) -> Res<()> {
        if *self.peek() == Tok::Op(":") {
            return err(
                self.line(),
                "Tack blocks don't need a ':', just indent the next line",
            );
        }
        self.end_line()?;
        if !self.eat(&Tok::Indent) {
            return err(self.line(), "expected an indented block here");
        }
        Ok(())
    }

    fn block(&mut self) -> Res<Vec<Stmt>> {
        // `if x return y` fits on one line.
        if matches!(self.peek(), Tok::Key("return" | "break" | "continue")) {
            return Ok(vec![self.stmt()?]);
        }
        self.open_block()?;
        self.enter()?;
        let mut out = Vec::new();
        while !self.eat(&Tok::Dedent) {
            out.push(self.stmt()?);
        }
        self.depth -= 1;
        Ok(out)
    }

    fn structure(&mut self) -> Res<Struct> {
        let line = self.line();
        self.next();
        let name = self.name("a struct name")?;
        self.open_block()?;
        let mut fields: Vec<(String, Ty)> = Vec::new();
        while !self.eat(&Tok::Dedent) {
            let line = self.line();
            let f = self.name("a field name")?;
            self.want(Tok::Op(":"))?;
            if fields.iter().any(|(n, _)| *n == f) {
                return err(line, format!("field '{f}' is listed twice"));
            }
            fields.push((f, self.ty()?));
            self.end_line()?;
        }
        Ok(Struct { name, fields, line })
    }

    fn func(&mut self) -> Res<Func> {
        let line = self.line();
        self.next();
        let name = self.name("a function name")?;
        self.want(Tok::Op("("))?;
        let mut params: Vec<Param> = Vec::new();
        while !self.op(")") {
            let line = self.line();
            let is_mut = self.eat(&Tok::Key("mut"));
            let name = self.name("a parameter name")?;
            if params.iter().any(|p| p.name == name) {
                return err(line, format!("parameter '{name}' is listed twice"));
            }
            let ty = if self.op(":") { Some(self.ty()?) } else { None };
            params.push(Param { name, ty, is_mut });
            if !self.op(",") {
                self.want(Tok::Op(")"))?;
                break;
            }
        }
        let ret = if self.op("->") {
            Some(self.ty()?)
        } else {
            None
        };
        let body = if self.op("=") {
            let line = self.line();
            let e = self.expr()?;
            self.end_line()?;
            vec![Stmt {
                line,
                kind: StmtKind::Return(Some(e)),
            }]
        } else {
            self.block()?
        };
        Ok(Func {
            name,
            params,
            ret,
            body,
            line,
        })
    }

    fn if_rest(&mut self) -> Res<StmtKind> {
        self.enter()?;
        let cond = self.expr()?;
        let then = self.block()?;
        let line = self.line();
        let other = if self.eat(&Tok::Key("elif")) {
            vec![Stmt {
                line,
                kind: self.if_rest()?,
            }]
        } else if self.eat(&Tok::Key("else")) {
            if self.eat(&Tok::Key("if")) {
                vec![Stmt {
                    line,
                    kind: self.if_rest()?,
                }]
            } else {
                self.block()?
            }
        } else {
            vec![]
        };
        self.depth -= 1;
        Ok(StmtKind::If(cond, then, other))
    }

    fn stmt(&mut self) -> Res<Stmt> {
        let line = self.line();
        let kind = match self.peek().clone() {
            Tok::Key("if") => {
                self.next();
                self.if_rest()?
            }
            Tok::Key("while") => {
                self.next();
                StmtKind::While(self.expr()?, self.block()?)
            }
            Tok::Key("for") => {
                self.next();
                let v = self.name("a loop variable")?;
                self.want(Tok::Key("in"))?;
                let a = self.expr()?;
                if self.op("..") {
                    let b = self.expr()?;
                    let mut step = 1;
                    if self.eat(&Tok::Key("by")) {
                        let neg = self.op("-");
                        match self.next() {
                            Tok::Int(n) if n != 0 => step = if neg { -n } else { n },
                            _ => return err(line, "'by' needs a whole number other than 0"),
                        }
                    }
                    StmtKind::ForRange(v, a, b, step, self.block()?)
                } else {
                    StmtKind::ForEach(v, a, self.block()?)
                }
            }
            Tok::Key("return") => {
                self.next();
                let e = match self.peek() {
                    Tok::Newline | Tok::Eof => None,
                    _ => Some(self.expr()?),
                };
                self.end_line()?;
                StmtKind::Return(e)
            }
            Tok::Key(k @ ("break" | "continue")) => {
                self.next();
                self.end_line()?;
                if k == "break" {
                    StmtKind::Break
                } else {
                    StmtKind::Continue
                }
            }
            Tok::Key("assert") => {
                self.next();
                let e = self.expr()?;
                self.end_line()?;
                StmtKind::Assert(e)
            }
            Tok::Key("fn" | "struct") => {
                return err(
                    line,
                    "functions and structs must be at the top level, not inside a block",
                )
            }
            Tok::Key(k @ ("elif" | "else")) => {
                return err(
                    line,
                    format!("'{k}' has no matching 'if' at this indentation"),
                )
            }
            Tok::Indent => return err(line, "unexpected indentation"),
            _ => {
                let e = self.expr()?;
                let kind = match self.peek().clone() {
                    Tok::Op(":") => {
                        self.next();
                        let Kind::Var(name, _) = e.kind else {
                            return err(line, "only a plain name can be given a type");
                        };
                        let t = self.ty()?;
                        self.want(Tok::Op("="))?;
                        StmtKind::Declare(name, t, self.expr()?)
                    }
                    Tok::Op("=") => {
                        self.next();
                        StmtKind::Assign(e, self.expr()?)
                    }
                    Tok::Op(o @ ("+=" | "-=" | "*=" | "/=" | "%=")) => {
                        self.next();
                        let op = match o {
                            "+=" => "+",
                            "-=" => "-",
                            "*=" => "*",
                            "/=" => "/",
                            _ => "%",
                        };
                        StmtKind::Update(op, e, self.expr()?)
                    }
                    _ => StmtKind::Expr(e),
                };
                self.end_line()?;
                kind
            }
        };
        Ok(Stmt { line, kind })
    }

    pub fn expr(&mut self) -> Res<Expr> {
        self.enter()?;
        let e = self.binary(1)?;
        self.depth -= 1;
        Ok(e)
    }

    fn binary(&mut self, min: u8) -> Res<Expr> {
        let mut left = self.unary()?;
        let mut chain = 0;
        loop {
            let op = match self.peek() {
                Tok::Op(o) | Tok::Key(o) => *o,
                _ => return Ok(left),
            };
            let lv = level(op);
            if lv == 0 || lv < min {
                return Ok(left);
            }
            chain += 1;
            if chain > 1000 {
                return err(self.line(), "this expression is too long; split it up");
            }
            let line = self.line();
            self.next();
            let right = self.binary(lv + 1)?;
            if lv == 3 && matches!(self.peek(), Tok::Op(o) if level(o) == 3) {
                return err(line, "comparisons can't be chained; join them with 'and'");
            }
            left = Expr {
                line,
                kind: Kind::Bin(op, Box::new(left), Box::new(right)),
            };
        }
    }

    fn unary(&mut self) -> Res<Expr> {
        let line = self.line();
        let which = match self.peek() {
            Tok::Op(o @ ("-" | "~")) => *o,
            Tok::Key("not") => "not",
            _ => return self.postfix(),
        };
        self.next();
        self.enter()?;
        let kind = match which {
            // `not` is looser than comparisons: `not a == b` is `not (a == b)`.
            "not" => Kind::Not(Box::new(self.binary(3)?)),
            "-" => match self.unary()? {
                Expr {
                    kind: Kind::Int(v), ..
                } => Kind::Int(-v),
                Expr {
                    kind: Kind::Float(v),
                    ..
                } => Kind::Float(-v),
                e => Kind::Neg(Box::new(e)),
            },
            _ => Kind::BitNot(Box::new(self.unary()?)),
        };
        self.depth -= 1;
        Ok(Expr { line, kind })
    }

    fn args(&mut self, end: &'static str) -> Res<Vec<Expr>> {
        let mut out = Vec::new();
        while !self.op(end) {
            out.push(self.expr()?);
            if !self.op(",") {
                self.want(Tok::Op(end))?;
                break;
            }
        }
        Ok(out)
    }

    fn postfix(&mut self) -> Res<Expr> {
        let mut e = self.atom()?;
        let mut chain = 0;
        loop {
            let line = self.line();
            chain += 1;
            if chain > MAX_DEPTH {
                return err(line, "this expression is too long; split it up");
            }
            let kind = if self.op("[") {
                let i = self.expr()?;
                if self.op("..") {
                    let to = self.expr()?;
                    self.want(Tok::Op("]"))?;
                    Kind::Slice(Box::new(e), Box::new(i), Box::new(to))
                } else {
                    self.want(Tok::Op("]"))?;
                    Kind::Index(Box::new(e), Box::new(i))
                }
            } else if self.op(".") {
                let name = self.name("a field or function name")?;
                if self.op("(") {
                    let mut args = vec![e];
                    args.extend(self.args(")")?);
                    Kind::Call(name, args)
                } else {
                    Kind::Field(Box::new(e), name)
                }
            } else {
                return Ok(e);
            };
            e = Expr { line, kind };
        }
    }

    fn atom(&mut self) -> Res<Expr> {
        let line = self.line();
        let kind = match self.next() {
            Tok::Int(v) => Kind::Int(v),
            Tok::Float(v) => Kind::Float(v),
            Tok::Key("true") => Kind::Bool(true),
            Tok::Key("false") => Kind::Bool(false),
            Tok::Str(parts) => {
                let mut out = Vec::new();
                for p in parts {
                    out.push(match p {
                        Part::Lit(b) => TextPart::Lit(b),
                        Part::Expr(toks) => {
                            let mut sub = Parser {
                                toks: &toks,
                                pos: 0,
                                next_var: self.next_var,
                                depth: self.depth,
                            };
                            let e = sub.expr()?;
                            if *sub.peek() != Tok::Eof {
                                return err(
                                    line,
                                    format!("didn't expect {} inside '{{...}}'", show(sub.peek())),
                                );
                            }
                            self.next_var = sub.next_var;
                            TextPart::Expr(e)
                        }
                    });
                }
                Kind::Text(out)
            }
            Tok::Op("(") => {
                let e = self.expr()?;
                self.want(Tok::Op(")"))?;
                return Ok(e);
            }
            Tok::Op("[") => Kind::List(self.args("]")?),
            Tok::Name(n) => {
                if self.op("(") {
                    Kind::Call(n, self.args(")")?)
                } else {
                    self.next_var += 1;
                    Kind::Var(n, self.next_var)
                }
            }
            t => return err(line, format!("expected a value, found {}", show(&t))),
        };
        Ok(Expr { line, kind })
    }
}
