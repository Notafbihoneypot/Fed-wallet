//! Type inference, borrow checking and C generation, in one pass.
//!
//! Memory model: every value has exactly one owner. Reading passes a hidden
//! pointer, assigning copies (or moves, when the source is never used again),
//! and the owner frees at the end of its block. There is no garbage collector
//! and no reference counting.
//!
//! `held` lists the variables that generated code currently has pointers into.
//! Changing a held variable is a compile error, which is what rules out
//! dangling pointers.

use crate::lexer::{err, Res};
use crate::parser::*;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

const BUILTINS: &[&str] = &[
    "print",
    "len",
    "push",
    "pop",
    "clear",
    "swap",
    "str",
    "int",
    "float",
    "byte",
    "i32",
    "sqrt",
    "pow",
    "floor",
    "abs",
    "chr",
    "input",
    "read_file",
    "clock",
];

/// Generic functions that keep calling themselves with new types would
/// otherwise never stop compiling.
const MAX_INSTANCES: usize = 5000;
const MAX_INSTANCE_DEPTH: usize = 200;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Own {
    /// This block frees it.
    Owned,
    /// Read-only: a plain parameter or loop variable.
    Read,
    /// A `mut` parameter; changes are seen by the caller.
    Mut,
}

#[derive(Clone)]
struct Var {
    name: String,
    c: String,
    ty: Ty,
    own: Own,
    loop_id: usize,
}

#[derive(Default)]
struct Scope {
    vars: Vec<Var>,
    is_loop: bool,
}

enum Src {
    /// Number, bool or byte, already in a C temporary or literal.
    Scalar,
    /// Points into storage owned by someone else.
    Place { root: Option<String>, movable: bool },
    /// A fresh value held in a C temporary, freed at the end of the statement.
    Temp,
}

struct Val {
    c: String,
    ty: Ty,
    src: Src,
    lit: Option<i64>,
}

#[derive(Clone)]
struct Instance {
    c: String,
    ret: Option<Ty>,
}

/// State for the function being generated.
#[derive(Default)]
struct Ctx {
    out: String,
    scopes: Vec<Scope>,
    temps: Vec<(String, Ty)>,
    held: Vec<(String, bool)>,
    no_move: Vec<String>,
    last_use: HashMap<String, usize>,
    loop_id: usize,
    ret: Option<Ty>,
    key: Option<(String, Vec<Ty>)>,
}

pub struct Compiler<'a> {
    prog: &'a Program,
    funcs: HashMap<&'a str, &'a Func>,
    structs: HashMap<&'a str, &'a Struct>,
    types: BTreeSet<Ty>,
    instances: HashMap<(String, Vec<Ty>), Instance>,
    protos: String,
    bodies: String,
    cx: Ctx,
    n: usize,
    depth: usize,
}

macro_rules! emit {
    ($s:expr, $($a:tt)*) => { writeln!($s.cx.out, $($a)*).unwrap() };
}

fn scalar(t: &Ty) -> bool {
    matches!(t, Ty::Int | Ty::Float | Ty::Bool | Ty::Byte | Ty::I32)
}
fn small(t: &Ty) -> bool {
    matches!(t, Ty::Byte | Ty::I32)
}

pub fn ty_name(t: &Ty) -> String {
    match t {
        Ty::Int => "int".into(),
        Ty::Float => "float".into(),
        Ty::Bool => "bool".into(),
        Ty::Byte => "byte".into(),
        Ty::I32 => "i32".into(),
        Ty::Str => "str".into(),
        Ty::List(t) => format!("[{}]", ty_name(t)),
        Ty::Struct(n) => n.clone(),
        Ty::Nothing => "nothing".into(),
    }
}

/// Name used in C helper functions such as `drop_<id>`.
fn id(t: &Ty) -> String {
    match t {
        Ty::List(t) => format!("L_{}", id(t)),
        Ty::Struct(n) => format!("S_{n}"),
        t => ty_name(t),
    }
}

fn cty(t: &Ty) -> String {
    match t {
        Ty::Int => "tk_int".into(),
        Ty::Float => "double".into(),
        Ty::Byte => "uint8_t".into(),
        Ty::I32 => "int32_t".into(),
        Ty::Str => "tk_str".into(),
        Ty::Nothing => "void".into(),
        t => id(t),
    }
}

fn c_text(b: &[u8]) -> String {
    let mut s = String::from("\"");
    for c in b {
        match c {
            b'"' | b'\\' => {
                s.push('\\');
                s.push(*c as char);
            }
            // '?' is escaped so that C trigraphs can't appear.
            b' '..=b'~' if *c != b'?' => s.push(*c as char),
            // Always three octal digits, so a following digit can't join in.
            _ => write!(s, "\\{c:03o}").unwrap(),
        }
    }
    s + "\""
}

fn walk_expr(e: &Expr, f: &mut impl FnMut(&str, usize)) {
    match &e.kind {
        Kind::Var(n, i) => f(n, *i),
        Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) => {}
        Kind::Text(ps) => {
            for p in ps {
                if let TextPart::Expr(e) = p {
                    walk_expr(e, f);
                }
            }
        }
        Kind::List(es) | Kind::Call(_, es) => es.iter().for_each(|e| walk_expr(e, f)),
        Kind::Neg(a) | Kind::Not(a) | Kind::BitNot(a) | Kind::Field(a, _) => walk_expr(a, f),
        Kind::Bin(_, a, b) | Kind::Index(a, b) => {
            walk_expr(a, f);
            walk_expr(b, f);
        }
        Kind::Slice(a, b, c) => {
            walk_expr(a, f);
            walk_expr(b, f);
            walk_expr(c, f);
        }
    }
}

fn walk(body: &[Stmt], f: &mut impl FnMut(&str, usize)) {
    for s in body {
        match &s.kind {
            StmtKind::Expr(e) | StmtKind::Declare(_, _, e) | StmtKind::Assert(e) => walk_expr(e, f),
            StmtKind::Assign(a, b) | StmtKind::Update(_, a, b) => {
                walk_expr(a, f);
                walk_expr(b, f);
            }
            StmtKind::If(c, a, b) => {
                walk_expr(c, f);
                walk(a, f);
                walk(b, f);
            }
            StmtKind::While(c, b) => {
                walk_expr(c, f);
                walk(b, f);
            }
            StmtKind::ForRange(_, a, b, _, body) => {
                walk_expr(a, f);
                walk_expr(b, f);
                walk(body, f);
            }
            StmtKind::ForEach(_, e, body) => {
                walk_expr(e, f);
                walk(body, f);
            }
            StmtKind::Return(Some(e)) => walk_expr(e, f),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
}

fn any_stmt(body: &[Stmt], into_loops: bool, f: &impl Fn(&StmtKind) -> bool) -> bool {
    body.iter().any(|s| {
        f(&s.kind)
            || match &s.kind {
                StmtKind::If(_, a, b) => any_stmt(a, into_loops, f) || any_stmt(b, into_loops, f),
                StmtKind::While(_, b) | StmtKind::ForRange(.., b) | StmtKind::ForEach(.., b) => {
                    into_loops && any_stmt(b, into_loops, f)
                }
                _ => false,
            }
    })
}

/// True when control can't run off the end of this block.
fn never_falls_through(body: &[Stmt]) -> bool {
    match body.last().map(|s| &s.kind) {
        Some(StmtKind::Return(_)) => true,
        Some(StmtKind::If(_, a, b)) => never_falls_through(a) && never_falls_through(b),
        Some(StmtKind::While(
            Expr {
                kind: Kind::Bool(true),
                ..
            },
            b,
        )) => !any_stmt(b, false, &|s| matches!(s, StmtKind::Break)),
        _ => false,
    }
}

pub fn compile(prog: &Program, file: &str) -> Res<String> {
    let mut c = Compiler {
        prog,
        funcs: HashMap::new(),
        structs: HashMap::new(),
        types: BTreeSet::new(),
        instances: HashMap::new(),
        protos: String::new(),
        bodies: String::new(),
        cx: Ctx::default(),
        n: 0,
        depth: 0,
    };
    c.program(file)
}

impl<'a> Compiler<'a> {
    fn program(&mut self, file: &str) -> Res<String> {
        for s in &self.prog.structs {
            if BUILTINS.contains(&s.name.as_str()) || s.name == "bool" {
                return err(
                    s.line,
                    format!("'{}' is built in; pick another name", s.name),
                );
            }
            if self.structs.insert(&s.name, s).is_some() {
                return err(s.line, format!("struct '{}' is defined twice", s.name));
            }
        }
        for f in &self.prog.funcs {
            if BUILTINS.contains(&f.name.as_str()) {
                return err(
                    f.line,
                    format!("'{}' is built in; pick another name", f.name),
                );
            }
            if self.structs.contains_key(f.name.as_str()) || self.funcs.insert(&f.name, f).is_some()
            {
                return err(f.line, format!("'{}' is defined twice", f.name));
            }
        }
        let mut order = Vec::new();
        for s in &self.prog.structs {
            for (_, t) in &s.fields {
                self.known(t, s.line)?;
            }
            self.types.insert(Ty::Struct(s.name.clone()));
            self.order_struct(s, &mut Vec::new(), &mut order)?;
        }

        // Functions whose types are fully written out are checked even if unused.
        for f in &self.prog.funcs {
            let tys: Option<Vec<Ty>> = f.params.iter().map(|p| p.ty.clone()).collect();
            if let Some(tys) = tys {
                self.instance(f, tys, f.line)?;
            }
        }

        self.cx = Ctx::default();
        self.cx.ret = Some(Ty::Nothing);
        self.body(&self.prog.main, vec![])?;
        let main = std::mem::take(&mut self.cx.out);

        let mut o = String::from(include_str!("runtime.h"));
        let types = std::mem::take(&mut self.types);
        for t in &types {
            let i = id(t);
            writeln!(o, "typedef struct {i} {i};").unwrap();
        }
        for t in &types {
            if let Ty::List(e) = t {
                writeln!(o, "struct {} {{ {} *p; tk_len len, cap; }};", id(t), cty(e)).unwrap();
            }
        }
        for s in &order {
            write!(o, "struct S_{} {{ ", s.name).unwrap();
            for (n, t) in &s.fields {
                write!(o, "{} f_{n}; ", cty(t)).unwrap();
            }
            writeln!(o, "}};").unwrap();
        }
        for t in &types {
            let i = id(t);
            writeln!(
                o,
                "static void drop_{i}({i} *); static {i} copy_{i}(const {i} *); \
                 static bool eq_{i}(const {i} *, const {i} *); \
                 static void show_{i}(tk_str *, const {i} *, bool);"
            )
            .unwrap();
        }
        for t in &types {
            match t {
                Ty::List(e) => writeln!(o, "TK_LIST({}, {}, {})", id(t), cty(e), id(e)).unwrap(),
                Ty::Struct(n) => struct_helpers(&mut o, self.structs[n.as_str()]),
                _ => {}
            }
        }
        o += &self.protos;
        o += &self.bodies;
        write!(
            o,
            "int main(void) {{\ntk_start({});\n{main}\
             if (fflush(stdout) || ferror(stdout)) return 1;\nreturn 0;\n}}\n",
            c_text(file.as_bytes())
        )
        .unwrap();
        Ok(o)
    }

    /// Checks a written type and records the list types it needs.
    fn known(&mut self, t: &Ty, line: usize) -> Res<()> {
        match t {
            Ty::List(e) => {
                self.known(e, line)?;
                self.types.insert(t.clone());
                Ok(())
            }
            Ty::Struct(n) if !self.structs.contains_key(n.as_str()) => {
                err(line, format!("there is no type called '{n}'"))
            }
            _ => Ok(()),
        }
    }

    fn list_of(&mut self, e: &Ty) -> Ty {
        let t = Ty::List(Box::new(e.clone()));
        self.types.insert(t.clone());
        t
    }

    fn order_struct(
        &self,
        s: &'a Struct,
        path: &mut Vec<&'a str>,
        out: &mut Vec<&'a Struct>,
    ) -> Res<()> {
        if out.iter().any(|o| o.name == s.name) {
            return Ok(());
        }
        if path.contains(&s.name.as_str()) {
            return err(
                s.line,
                format!(
                    "'{0}' contains itself, so it would be infinitely large; use a list: [{0}]",
                    s.name
                ),
            );
        }
        path.push(&s.name);
        for (_, t) in &s.fields {
            if let Ty::Struct(n) = t {
                self.order_struct(self.structs[n.as_str()], path, out)?;
            }
        }
        path.pop();
        out.push(s);
        Ok(())
    }

    // ---- functions ----

    fn instance(&mut self, f: &'a Func, tys: Vec<Ty>, line: usize) -> Res<Instance> {
        let key = (f.name.clone(), tys.clone());
        if let Some(i) = self.instances.get(&key) {
            return Ok(i.clone());
        }
        self.depth += 1;
        if self.instances.len() > MAX_INSTANCES || self.depth > MAX_INSTANCE_DEPTH {
            return err(
                line,
                format!("'{}' keeps calling itself with new types", f.name),
            );
        }
        for t in f.params.iter().filter_map(|p| p.ty.as_ref()).chain(&f.ret) {
            self.known(t, f.line)?;
        }
        let returns_value = any_stmt(&f.body, true, &|s| matches!(s, StmtKind::Return(Some(_))));
        let ret = match &f.ret {
            Some(t) => Some(t.clone()),
            None if !returns_value => Some(Ty::Nothing),
            None => None,
        };
        let c = format!("f{}_{}", self.instances.len(), f.name);
        self.instances.insert(
            key.clone(),
            Instance {
                c: c.clone(),
                ret: ret.clone(),
            },
        );

        let saved = std::mem::take(&mut self.cx);
        self.cx.ret = ret;
        self.cx.key = Some(key.clone());
        let mut vars = Vec::new();
        let mut sig = Vec::new();
        for (p, ty) in f.params.iter().zip(&tys) {
            let v = format!("p_{}", p.name);
            let t = cty(ty);
            let (decl, c, own) = if p.is_mut {
                // `mut` arguments are checked to be unaliased, so restrict is sound.
                (format!("{t} *restrict {v}"), format!("(*{v})"), Own::Mut)
            } else if scalar(ty) {
                (format!("{t} {v}"), v, Own::Read)
            } else {
                (format!("const {t} *{v}"), format!("(*{v})"), Own::Read)
            };
            sig.push(decl);
            vars.push(Var {
                name: p.name.clone(),
                c,
                ty: ty.clone(),
                own,
                loop_id: 0,
            });
        }
        self.body(&f.body, vars)?;
        let cx = std::mem::replace(&mut self.cx, saved);
        let ret = cx.ret.unwrap_or(Ty::Nothing);
        if ret != Ty::Nothing && !never_falls_through(&f.body) {
            return err(
                f.line,
                format!(
                    "'{}' returns {} but can reach its end without a 'return'",
                    f.name,
                    ty_name(&ret)
                ),
            );
        }
        let sig = if sig.is_empty() {
            "void".into()
        } else {
            sig.join(", ")
        };
        writeln!(self.protos, "static {} {c}({sig});", cty(&ret)).unwrap();
        writeln!(
            self.bodies,
            "static {} {c}({sig}) {{\n{}}}",
            cty(&ret),
            cx.out
        )
        .unwrap();
        self.depth -= 1;
        let i = Instance { c, ret: Some(ret) };
        self.instances.insert(key, i.clone());
        Ok(i)
    }

    fn body(&mut self, body: &[Stmt], params: Vec<Var>) -> Res<()> {
        let mut last = HashMap::new();
        walk(body, &mut |n, i| {
            let e = last.entry(n.to_string()).or_insert(i);
            *e = i.max(*e);
        });
        self.cx.last_use = last;
        self.cx.scopes.push(Scope {
            vars: params,
            is_loop: false,
        });
        self.block(body, false)?;
        self.cx.scopes.pop();
        Ok(())
    }

    fn block(&mut self, body: &[Stmt], is_loop: bool) -> Res<()> {
        self.cx.scopes.push(Scope {
            vars: vec![],
            is_loop,
        });
        for s in body {
            self.stmt(s)?;
        }
        let ends = matches!(
            body.last().map(|s| &s.kind),
            Some(StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue)
        );
        let scope = self.cx.scopes.pop().unwrap();
        if !ends {
            self.drop_scope(&scope);
        }
        Ok(())
    }

    fn drop_scope(&mut self, s: &Scope) {
        for v in s.vars.iter().rev() {
            if v.own == Own::Owned && !scalar(&v.ty) {
                emit!(self, "drop_{}(&{});", id(&v.ty), v.c);
            }
        }
    }

    // ---- small helpers ----

    fn fresh(&mut self, p: &str) -> String {
        self.n += 1;
        format!("{p}{}", self.n)
    }

    fn find(&self, name: &str) -> Option<&Var> {
        self.cx
            .scopes
            .iter()
            .rev()
            .flat_map(|s| s.vars.iter().rev())
            .find(|v| v.name == name)
    }

    /// Stores a scalar in a C temporary, fixing its evaluation order.
    fn scalar(&mut self, ty: Ty, c: String) -> Val {
        let t = self.fresh("t");
        emit!(self, "{} {t} = {c};", cty(&ty));
        Val {
            c: t,
            ty,
            src: Src::Scalar,
            lit: None,
        }
    }

    /// Stores a freshly made value; the statement frees it unless it is moved out.
    fn fresh_val(&mut self, ty: Ty, c: String) -> Val {
        if scalar(&ty) {
            return self.scalar(ty, c);
        }
        let t = self.fresh("t");
        emit!(self, "{} {t} = {c};", cty(&ty));
        self.cx.temps.push((t.clone(), ty.clone()));
        Val {
            c: t,
            ty,
            src: Src::Temp,
            lit: None,
        }
    }

    fn drop_temps(&mut self) {
        for (c, t) in std::mem::take(&mut self.cx.temps).iter().rev() {
            emit!(self, "drop_{}(&{c});", id(t));
        }
    }

    /// Turns a value into a C expression that the receiver owns.
    fn own(&mut self, v: Val) -> String {
        match v.src {
            Src::Scalar => v.c,
            Src::Temp => {
                self.cx.temps.retain(|(c, _)| *c != v.c);
                v.c
            }
            Src::Place { movable: true, .. } => {
                let t = self.fresh("t");
                let ct = cty(&v.ty);
                emit!(self, "{ct} {t} = {0}; {0} = ({ct}){{0}};", v.c);
                t
            }
            Src::Place { .. } => {
                let t = self.fresh("t");
                emit!(self, "{} {t} = copy_{}(&{});", cty(&v.ty), id(&v.ty), v.c);
                t
            }
        }
    }

    fn can_change(&self, name: &str, line: usize) -> Res<()> {
        if self.cx.held.iter().any(|(n, _)| n == name) {
            return err(
                line,
                format!("can't change '{name}' here: it is still being used by the enclosing loop or call"),
            );
        }
        Ok(())
    }

    /// Marks what `v` points into as in use. Undo with `held.truncate`.
    fn hold(&mut self, v: &Val, line: usize) -> Res<()> {
        if let Src::Place { root: Some(r), .. } = &v.src {
            if self.cx.held.iter().any(|(n, m)| *m && n == r) {
                return err(
                    line,
                    format!("'{r}' is being changed by this same call, so it can't also be read"),
                );
            }
            self.cx.held.push((r.clone(), false));
        }
        Ok(())
    }

    fn coerce(&mut self, v: Val, want: &Ty, line: usize) -> Res<Val> {
        if v.ty == *want {
            return Ok(v);
        }
        if let Some(n) = v.lit {
            let ok = match want {
                Ty::Float => {
                    return Ok(Val {
                        c: format!("{n}.0"),
                        ty: Ty::Float,
                        src: Src::Scalar,
                        lit: None,
                    })
                }
                Ty::Byte => (0..=255).contains(&n),
                Ty::I32 => i32::try_from(n).is_ok(),
                _ => false,
            };
            if ok {
                return Ok(Val {
                    ty: want.clone(),
                    lit: None,
                    ..v
                });
            }
            if small(want) {
                return err(line, format!("{n} doesn't fit in {}", ty_name(want)));
            }
        }
        if small(&v.ty) && *want == Ty::Int {
            return Ok(Val {
                c: format!("(tk_int){}", v.c),
                ty: Ty::Int,
                ..v
            });
        }
        let (a, b) = (ty_name(want), ty_name(&v.ty));
        let hint = match (want, &v.ty) {
            (Ty::Nothing, _) => return err(line, "this function doesn't return a value"),
            (_, Ty::Nothing) => return err(line, "this call doesn't return a value"),
            (w, t)
                if scalar(w)
                    && *w != Ty::Bool
                    && (scalar(t) && *t != Ty::Bool || *t == Ty::Str) =>
            {
                format!("; convert it with {a}(...)")
            }
            (Ty::Str, _) => "; convert it with str(...) or \"{...}\"".into(),
            _ => String::new(),
        };
        err(line, format!("expected {a}, found {b}{hint}"))
    }

    fn expr_as(&mut self, e: &Expr, want: &Ty) -> Res<Val> {
        let v = self.expr(e, Some(want))?;
        self.coerce(v, want, e.line)
    }

    fn int(&mut self, e: &Expr) -> Res<String> {
        Ok(self.expr_as(e, &Ty::Int)?.c)
    }

    // ---- statements ----

    fn declare(&mut self, name: &str, ty: Ty, c: &str) {
        let v = self.fresh(&format!("v_{name}_"));
        emit!(self, "{} {v} = {c};", cty(&ty));
        let loop_id = self.cx.loop_id;
        self.cx.scopes.last_mut().unwrap().vars.push(Var {
            name: name.to_string(),
            c: v,
            ty,
            own: Own::Owned,
            loop_id,
        });
    }

    fn in_loop(&mut self, f: impl FnOnce(&mut Self) -> Res<()>) -> Res<()> {
        self.n += 1;
        let outer = std::mem::replace(&mut self.cx.loop_id, self.n);
        f(self)?;
        self.cx.loop_id = outer;
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt) -> Res<()> {
        let line = s.line;
        match &s.kind {
            StmtKind::Expr(e) => {
                let v = self.expr(e, None)?;
                if !matches!(e.kind, Kind::Call(..)) {
                    return err(
                        line,
                        "this value isn't used; did you mean to assign, return or print it?",
                    );
                }
                let _ = v;
            }
            StmtKind::Declare(name, ty, e) => {
                self.known(ty, line)?;
                if self.find(name).is_some() {
                    return err(
                        line,
                        format!("'{name}' already exists here; drop the ': {}'", ty_name(ty)),
                    );
                }
                let v = self.expr_as(e, ty)?;
                let c = self.own(v);
                self.declare(name, ty.clone(), &c);
            }
            StmtKind::Assign(target, e) => self.assign(target, e, line)?,
            StmtKind::Update(op, target, e) => self.update(op, target, e, line)?,
            StmtKind::If(cond, a, b) => {
                let c = self.expr_as(cond, &Ty::Bool)?.c;
                self.drop_temps();
                emit!(self, "if ({c}) {{");
                self.block(a, false)?;
                if !b.is_empty() {
                    emit!(self, "}} else {{");
                    self.block(b, false)?;
                }
                emit!(self, "}}");
            }
            StmtKind::While(cond, b) => {
                emit!(self, "while (1) {{");
                self.in_loop(|s| {
                    let c = s.expr_as(cond, &Ty::Bool)?.c;
                    s.drop_temps();
                    emit!(s, "if (!{c}) break;");
                    s.block(b, true)
                })?;
                emit!(self, "}}");
            }
            StmtKind::ForRange(name, a, b, step, body) => {
                self.not_taken(name, line)?;
                emit!(self, "{{");
                let from = self.int(a)?;
                let to = self.int(b)?;
                self.drop_temps();
                let i = self.fresh("i");
                let cmp = if *step > 0 { '<' } else { '>' };
                let next = match step {
                    1 => format!("{i}++"),
                    -1 => format!("{i}--"),
                    // Compare distances, so stepping past the end can't overflow.
                    s if *s > 0 => {
                        format!("{i} = (uint64_t){to} - (uint64_t){i} > {s}u ? {i} + {s} : {to}")
                    }
                    s => format!(
                        "{i} = (uint64_t){i} - (uint64_t){to} > {0}u ? {i} - {0} : {to}",
                        s.unsigned_abs()
                    ),
                };
                emit!(self, "for (tk_int {i} = {from}; {i} {cmp} {to}; {next}) {{");
                self.loop_body(name, i, Ty::Int, body)?;
                emit!(self, "}}\n}}");
            }
            StmtKind::ForEach(name, e, body) => {
                self.not_taken(name, line)?;
                emit!(self, "{{");
                self.cx.scopes.push(Scope::default());
                let v = self.expr(e, None)?;
                let elem = match &v.ty {
                    Ty::List(t) => (**t).clone(),
                    Ty::Str => Ty::Byte,
                    Ty::Int => return err(line, "to count, write a range: for i in 0..n"),
                    t => return err(line, format!("can't loop over {}", ty_name(t))),
                };
                let ty = v.ty.clone();
                let held = self.cx.held.len();
                let l = if matches!(v.src, Src::Temp) {
                    let c = self.own(v);
                    self.declare("", ty, &c);
                    self.cx.scopes.last().unwrap().vars[0].c.clone()
                } else {
                    self.hold(&v, line)?;
                    v.c
                };
                self.drop_temps();
                let (p, n, i, x) = (
                    self.fresh("p"),
                    self.fresh("n"),
                    self.fresh("i"),
                    self.fresh("x"),
                );
                let ct = cty(&elem);
                emit!(
                    self,
                    "const {ct} *{p} = (const {ct} *){l}.p; const tk_len {n} = {l}.len;"
                );
                emit!(self, "for (tk_len {i} = 0; {i} < {n}; {i}++) {{");
                let c = if scalar(&elem) {
                    emit!(self, "const {ct} {x} = {p}[{i}];");
                    x
                } else {
                    format!("{p}[{i}]")
                };
                self.loop_body(name, c, elem, body)?;
                emit!(self, "}}");
                self.cx.held.truncate(held);
                let scope = self.cx.scopes.pop().unwrap();
                self.drop_scope(&scope);
                emit!(self, "}}");
            }
            StmtKind::Return(e) => self.ret(e.as_ref(), line)?,
            StmtKind::Break | StmtKind::Continue => {
                let Some(at) = self.cx.scopes.iter().rposition(|s| s.is_loop) else {
                    return err(line, "this only works inside a loop");
                };
                self.drop_from(at);
                emit!(
                    self,
                    "{}",
                    if matches!(s.kind, StmtKind::Break) {
                        "break;"
                    } else {
                        "continue;"
                    }
                );
            }
            StmtKind::Assert(e) => {
                let c = self.expr_as(e, &Ty::Bool)?.c;
                emit!(
                    self,
                    "if (TK_UNLIKELY(!{c})) tk_trap({line}, \"assert failed\");"
                );
            }
        }
        self.drop_temps();
        Ok(())
    }

    fn not_taken(&self, name: &str, line: usize) -> Res<()> {
        if self.find(name).is_some() {
            return err(
                line,
                format!("'{name}' already exists; pick another loop variable"),
            );
        }
        Ok(())
    }

    fn loop_body(&mut self, name: &str, c: String, ty: Ty, body: &[Stmt]) -> Res<()> {
        self.in_loop(|s| {
            let var = Var {
                name: name.to_string(),
                c,
                ty,
                own: Own::Read,
                loop_id: s.cx.loop_id,
            };
            s.cx.scopes.push(Scope {
                vars: vec![var],
                is_loop: false,
            });
            s.block(body, true)?;
            s.cx.scopes.pop();
            Ok(())
        })
    }

    /// Frees everything declared in scope `at` and deeper, without leaving it.
    fn drop_from(&mut self, at: usize) {
        let scopes = std::mem::take(&mut self.cx.scopes);
        for s in scopes[at..].iter().rev() {
            self.drop_scope(s);
        }
        self.cx.scopes = scopes;
    }

    fn ret(&mut self, e: Option<&Expr>, line: usize) -> Res<()> {
        let Some(key) = self.cx.key.clone() else {
            return err(line, "'return' only works inside a function");
        };
        let Some(e) = e else {
            if self.cx.ret != Some(Ty::Nothing) {
                return err(line, "this function returns a value, so 'return' needs one");
            }
            self.drop_from(0);
            emit!(self, "return;");
            return Ok(());
        };
        let want = self.cx.ret.clone();
        let mut v = match &want {
            Some(t) => self.expr_as(e, t)?,
            None => self.expr(e, None)?,
        };
        if v.ty == Ty::Nothing {
            return err(line, "this call doesn't return a value");
        }
        if want.is_none() && self.cx.ret.is_none() {
            self.cx.ret = Some(v.ty.clone());
            self.instances.get_mut(&key).unwrap().ret = Some(v.ty.clone());
        }
        // A returned local is always moved: nothing after this can use it.
        if let (Kind::Var(n, _), Src::Place { movable, .. }) = (&e.kind, &mut v.src) {
            *movable = self.find(n).unwrap().own == Own::Owned;
        }
        let c = self.own(v);
        self.drop_temps();
        self.drop_from(0);
        emit!(self, "return {c};");
        Ok(())
    }

    fn assign(&mut self, target: &Expr, e: &Expr, line: usize) -> Res<()> {
        if let Kind::Var(name, _) = &target.kind {
            if self.find(name).is_none() {
                let v = self.expr(e, None)?;
                if v.ty == Ty::Nothing {
                    return err(line, "this call doesn't return a value");
                }
                let ty = v.ty.clone();
                let c = self.own(v);
                self.declare(name, ty, &c);
                return Ok(());
            }
        } else {
            // The target is written first but read after the right side.
            walk_expr(target, &mut |n, _| self.cx.no_move.push(n.to_string()));
        }
        let want = self.type_of_place(target)?;
        let v = self.expr_as(e, &want)?;
        self.cx.no_move.clear();
        let c = self.own(v);
        let (p, _, root) = self.place(target, true)?;
        if let Some(r) = root {
            self.can_change(&r, line)?;
        }
        if !scalar(&want) {
            emit!(self, "drop_{}(&{p});", id(&want));
        }
        emit!(self, "{p} = {c};");
        Ok(())
    }

    fn update(&mut self, op: &'static str, target: &Expr, e: &Expr, line: usize) -> Res<()> {
        walk_expr(target, &mut |n, _| self.cx.no_move.push(n.to_string()));
        let ty = self.type_of_place(target)?;
        let list = matches!(ty, Ty::Str | Ty::List(_));
        let mut v = self.expr(e, Some(&ty))?;
        self.cx.no_move.clear();
        if list {
            v = self.coerce(v, &ty, line)?;
        }
        let (p, _, root) = self.place(target, true)?;
        if let Some(r) = &root {
            self.can_change(r, line)?;
        }
        if list {
            if op != "+" {
                return err(line, format!("'{op}=' doesn't work on {}", ty_name(&ty)));
            }
            // `s += s` would otherwise read from memory that is being resized.
            if matches!(&v.src, Src::Place { root: r, .. } if *r == root) {
                let c = self.own(v);
                self.cx.temps.push((c.clone(), ty.clone()));
                v = Val {
                    c,
                    ty: ty.clone(),
                    src: Src::Temp,
                    lit: None,
                };
            }
            self.append(&p, &v);
            return Ok(());
        }
        let cur = self.scalar(ty.clone(), p.clone());
        let r = self.arith(op, cur, v, line)?;
        // Small numbers are computed as int, then checked on the way back.
        let c = match (&ty, &r.ty) {
            (Ty::Byte, Ty::Int) => format!("tk_to_byte({}, {line})", r.c),
            (Ty::I32, Ty::Int) => format!("tk_to_i32({}, {line})", r.c),
            _ => self.coerce(r, &ty, line)?.c,
        };
        emit!(self, "{p} = {c};");
        Ok(())
    }

    fn append(&mut self, to: &str, v: &Val) {
        match &v.ty {
            Ty::Str => emit!(self, "tk_append(&{to}, {0}.p, {0}.len);", v.c),
            t => emit!(self, "append_{}(&{to}, {1}.p, {1}.len);", id(t), v.c),
        }
    }

    // ---- places ----

    fn unknown(&self, name: &str, line: usize) -> Res<Ty> {
        if self.funcs.contains_key(name) || BUILTINS.contains(&name) {
            return err(
                line,
                format!("'{name}' is a function; call it with '{name}(...)'"),
            );
        }
        let mut top = false;
        walk(&self.prog.main, &mut |n, _| top |= n == name);
        if self.cx.key.is_some() && top {
            return err(
                line,
                format!("functions can't see '{name}' from outside; pass it in as a parameter"),
            );
        }
        err(
            line,
            format!("'{name}' doesn't exist here (names made inside a block end with that block)"),
        )
    }

    fn type_of_place(&self, e: &Expr) -> Res<Ty> {
        match &e.kind {
            Kind::Var(n, _) => match self.find(n) {
                Some(v) => Ok(v.ty.clone()),
                None => self.unknown(n, e.line),
            },
            Kind::Field(b, f) => {
                let t = self.type_of_place(b)?;
                self.field(&t, f, e.line)
            }
            Kind::Index(b, _) => match self.type_of_place(b)? {
                Ty::List(t) => Ok(*t),
                Ty::Str => err(e.line, "text can't be changed in place; build a new one"),
                t => err(e.line, format!("can't index {}", ty_name(&t))),
            },
            _ => err(
                e.line,
                "this can't be changed; use a variable, a field or a list item",
            ),
        }
    }

    fn field(&self, t: &Ty, f: &str, line: usize) -> Res<Ty> {
        let Ty::Struct(n) = t else {
            let hint = if f == "len" { "; write .len()" } else { "" };
            return err(line, format!("{} has no field '{f}'{hint}", ty_name(t)));
        };
        match self.structs[n.as_str()].fields.iter().find(|(n, _)| n == f) {
            Some((_, t)) => Ok(t.clone()),
            None => err(line, format!("{n} has no field '{f}'")),
        }
    }

    /// Returns a C lvalue, its type and the variable that owns it.
    fn place(&mut self, e: &Expr, change: bool) -> Res<(String, Ty, Option<String>)> {
        match &e.kind {
            Kind::Var(n, _) => {
                let Some(v) = self.find(n).cloned() else {
                    self.unknown(n, e.line)?;
                    unreachable!()
                };
                if change && v.own == Own::Read {
                    return err(
                        e.line,
                        format!("'{n}' is read-only here; copy it to a new name, or declare the parameter as 'mut {n}'"),
                    );
                }
                Ok((v.c, v.ty, Some(v.name)))
            }
            Kind::Field(b, f) => {
                let (c, t, r) = self.place(b, change)?;
                Ok((format!("{c}.f_{f}"), self.field(&t, f, e.line)?, r))
            }
            Kind::Index(b, i) => {
                let (c, t, r) = self.place(b, change)?;
                let elem = match &t {
                    Ty::List(t) => (**t).clone(),
                    Ty::Str if !change => Ty::Byte,
                    Ty::Str => {
                        return err(e.line, "text can't be changed in place; build a new one")
                    }
                    t => return err(e.line, format!("can't index {}", ty_name(t))),
                };
                let held = self.cx.held.len();
                if let Some(r) = &r {
                    self.cx.held.push((r.clone(), false));
                }
                let i = self.int(i)?;
                self.cx.held.truncate(held);
                emit!(
                    self,
                    "if (TK_UNLIKELY((uint64_t){i} >= (uint64_t){c}.len)) tk_oob({}, {i}, {c}.len);",
                    e.line
                );
                Ok((format!("{c}.p[{i}]"), elem, r))
            }
            _ if change => err(
                e.line,
                "this can't be changed; use a variable, a field or a list item",
            ),
            _ => {
                let v = self.expr(e, None)?;
                let root = match v.src {
                    Src::Place { root, .. } => root,
                    _ => None,
                };
                Ok((v.c, v.ty, root))
            }
        }
    }

    // ---- expressions ----

    fn expr(&mut self, e: &Expr, want: Option<&Ty>) -> Res<Val> {
        let line = e.line;
        match &e.kind {
            Kind::Int(n) => Ok(Val {
                c: format!("{n}L"),
                ty: Ty::Int,
                src: Src::Scalar,
                lit: Some(*n),
            }),
            Kind::Float(f) => Ok(Val {
                c: format!("{f:?}"),
                ty: Ty::Float,
                src: Src::Scalar,
                lit: None,
            }),
            Kind::Bool(b) => Ok(Val {
                c: b.to_string(),
                ty: Ty::Bool,
                src: Src::Scalar,
                lit: None,
            }),
            Kind::Text(parts) => self.text(parts),
            Kind::List(items) => self.list(items, want, line),
            Kind::Var(n, i) => {
                let (c, ty, root) = self.place(e, false)?;
                if scalar(&ty) {
                    return Ok(self.scalar(ty, c));
                }
                let v = self.find(n).unwrap();
                let movable = v.own == Own::Owned
                    && v.loop_id == self.cx.loop_id
                    && self.cx.last_use.get(n) == Some(i)
                    && !self.cx.no_move.contains(n)
                    && !self.cx.held.iter().any(|(h, _)| h == n);
                Ok(Val {
                    c,
                    ty,
                    src: Src::Place { root, movable },
                    lit: None,
                })
            }
            Kind::Field(..) | Kind::Index(..) => {
                let (c, ty, root) = self.place(e, false)?;
                if scalar(&ty) {
                    let c = if ty == Ty::Byte {
                        format!("(uint8_t){c}")
                    } else {
                        c
                    };
                    return Ok(self.scalar(ty, c));
                }
                Ok(Val {
                    c,
                    ty,
                    src: Src::Place {
                        root,
                        movable: false,
                    },
                    lit: None,
                })
            }
            Kind::Slice(b, from, to) => {
                let v = self.expr(b, None)?;
                let held = self.cx.held.len();
                self.hold(&v, line)?;
                let from = self.int(from)?;
                let to = self.int(to)?;
                self.cx.held.truncate(held);
                let f = match &v.ty {
                    Ty::Str => "tk_slice_str".to_string(),
                    Ty::List(_) => format!("slice_{}", id(&v.ty)),
                    t => return err(line, format!("can't slice {}", ty_name(t))),
                };
                Ok(self.fresh_val(v.ty, format!("{f}(&{}, {from}, {to}, {line})", v.c)))
            }
            Kind::Neg(a) => {
                let v = self.expr(a, None)?;
                match v.ty {
                    Ty::Float => Ok(self.scalar(Ty::Float, format!("-{}", v.c))),
                    Ty::Int | Ty::Byte | Ty::I32 => {
                        Ok(self.scalar(Ty::Int, format!("tk_sub(0, {}, {line})", v.c)))
                    }
                    t => err(line, format!("can't negate {}", ty_name(&t))),
                }
            }
            Kind::BitNot(a) => {
                let c = self.int(a)?;
                Ok(self.scalar(Ty::Int, format!("~{c}")))
            }
            Kind::Not(a) => {
                let c = self.expr_as(a, &Ty::Bool)?.c;
                Ok(self.scalar(Ty::Bool, format!("!{c}")))
            }
            Kind::Bin(op @ ("and" | "or"), a, b) => {
                let l = self.expr_as(a, &Ty::Bool)?.c;
                let r = self.scalar(Ty::Bool, l);
                emit!(
                    self,
                    "if ({}{}) {{",
                    if *op == "and" { "" } else { "!" },
                    r.c
                );
                // Temporaries of the right side only exist if it runs.
                let outer = std::mem::take(&mut self.cx.temps);
                let c = self.expr_as(b, &Ty::Bool)?.c;
                emit!(self, "{} = {c};", r.c);
                self.drop_temps();
                self.cx.temps = outer;
                emit!(self, "}}");
                Ok(r)
            }
            Kind::Bin(op, a, b) => {
                let want = want.filter(|t| !scalar(t));
                let l = self.expr(a, want)?;
                let held = self.cx.held.len();
                self.hold(&l, line)?;
                let r = self.expr(
                    b,
                    if matches!(l.ty, Ty::List(_)) {
                        Some(&l.ty)
                    } else {
                        None
                    },
                )?;
                self.hold(&r, line)?;
                self.cx.held.truncate(held);
                self.binary(op, l, r, line)
            }
            Kind::Call(name, args) => self.call(name, args, line),
        }
    }

    fn text(&mut self, parts: &[TextPart]) -> Res<Val> {
        if let [TextPart::Lit(b)] = parts {
            // Static text: copying it is free.
            let t = self.fresh("t");
            emit!(self, "const tk_str {t} = TK_LIT({});", c_text(b));
            return Ok(Val {
                c: t,
                ty: Ty::Str,
                src: Src::Place {
                    root: None,
                    movable: false,
                },
                lit: None,
            });
        }
        let out = self.fresh_val(Ty::Str, "{0}".into());
        for p in parts {
            match p {
                TextPart::Lit(b) => {
                    emit!(self, "tk_append(&{}, {}, {});", out.c, c_text(b), b.len())
                }
                TextPart::Expr(e) => {
                    let v = self.expr(e, None)?;
                    self.show(&out.c, v, e.line)?;
                }
            }
        }
        Ok(out)
    }

    fn show(&mut self, to: &str, v: Val, line: usize) -> Res<()> {
        if v.ty == Ty::Nothing {
            return err(line, "this call doesn't return a value");
        }
        // A literal has no address, so give it one.
        let c = if scalar(&v.ty) {
            format!("({}){{{}}}", cty(&v.ty), v.c)
        } else {
            v.c
        };
        emit!(self, "show_{}(&{to}, &{c}, false);", id(&v.ty));
        Ok(())
    }

    fn list(&mut self, items: &[Expr], want: Option<&Ty>, line: usize) -> Res<Val> {
        let mut elem = match want {
            Some(Ty::List(t)) => Some((**t).clone()),
            _ => None,
        };
        let Some(first) = items.first() else {
            let Some(t) = elem else {
                return err(
                    line,
                    "say what this empty list holds, for example: xs: [int] = []",
                );
            };
            let t = self.list_of(&t);
            return Ok(self.fresh_val(t, "{0}".into()));
        };
        let mut vals = Vec::new();
        for e in std::iter::once(first).chain(&items[1..]) {
            let v = match &elem {
                Some(t) => self.expr_as(e, &t.clone())?,
                None => self.expr(e, None)?,
            };
            if v.ty == Ty::Nothing {
                return err(e.line, "this call doesn't return a value");
            }
            elem.get_or_insert(v.ty.clone());
            let ty = v.ty.clone();
            let c = self.own(v);
            if !scalar(&ty) {
                self.cx.temps.push((c.clone(), ty));
            }
            vals.push(c);
        }
        let t = self.list_of(&elem.unwrap());
        let out = self.fresh_val(t.clone(), "{0}".into());
        emit!(self, "reserve_{}(&{}, {});", id(&t), out.c, vals.len());
        for c in vals {
            self.cx.temps.retain(|(n, _)| *n != c);
            emit!(self, "push_{}(&{}, {c});", id(&t), out.c);
        }
        Ok(out)
    }

    fn binary(&mut self, op: &'static str, l: Val, r: Val, line: usize) -> Res<Val> {
        match op {
            "==" | "!=" | "<" | ">" | "<=" | ">=" => {
                let (l, r) = self.unify(l, r, line)?;
                let (a, b) = (&l.c, &r.c);
                let c = if scalar(&l.ty) {
                    if l.ty == Ty::Bool && !matches!(op, "==" | "!=") {
                        return err(line, "bools have no order; use == or !=");
                    }
                    format!("{a} {op} {b}")
                } else if matches!(op, "==" | "!=") {
                    format!(
                        "{}eq_{}(&{a}, &{b})",
                        if op == "==" { "" } else { "!" },
                        id(&l.ty)
                    )
                } else if l.ty == Ty::Str {
                    format!("cmp_str(&{a}, &{b}) {op} 0")
                } else {
                    return err(
                        line,
                        format!("{} has no order; only == and != work", ty_name(&l.ty)),
                    );
                };
                Ok(self.scalar(Ty::Bool, c))
            }
            "+" if matches!(l.ty, Ty::Str | Ty::List(_)) => {
                let r = self.coerce(r, &l.ty, line)?;
                let ty = l.ty.clone();
                let c = self.own(l);
                let out = self.fresh_val(ty, c);
                self.append(&out.c, &r);
                Ok(out)
            }
            "*" if matches!(l.ty, Ty::Str | Ty::List(_)) => {
                let n = self.coerce(r, &Ty::Int, line)?.c;
                let f = if l.ty == Ty::Str {
                    "tk_repeat_str".into()
                } else {
                    format!("repeat_{}", id(&l.ty))
                };
                Ok(self.fresh_val(l.ty, format!("{f}(&{}, {n}, {line})", l.c)))
            }
            _ => self.arith(op, l, r, line),
        }
    }

    /// Gives both sides one type: literals adapt, small ints widen.
    fn unify(&mut self, l: Val, r: Val, line: usize) -> Res<(Val, Val)> {
        if l.ty == r.ty {
            return Ok((l, r));
        }
        if small(&l.ty) && small(&r.ty)
            || small(&l.ty) && r.ty == Ty::Int
            || l.ty == Ty::Int && small(&r.ty)
        {
            return Ok((
                self.coerce(l, &Ty::Int, line)?,
                self.coerce(r, &Ty::Int, line)?,
            ));
        }
        if l.lit.is_some() && r.ty == Ty::Float {
            return Ok((self.coerce(l, &Ty::Float, line)?, r));
        }
        let t = l.ty.clone();
        Ok((l, self.coerce(r, &t, line)?))
    }

    fn arith(&mut self, op: &'static str, l: Val, r: Val, line: usize) -> Res<Val> {
        if [&l, &r].iter().any(|v| !scalar(&v.ty) || v.ty == Ty::Bool) {
            return err(
                line,
                format!(
                    "'{op}' doesn't work on {} and {}",
                    ty_name(&l.ty),
                    ty_name(&r.ty)
                ),
            );
        }
        let (l, r) = self.unify(l, r, line)?;
        if l.ty == Ty::Float {
            return match op {
                "+" | "-" | "*" | "/" => {
                    Ok(self.scalar(Ty::Float, format!("{} {op} {}", l.c, r.c)))
                }
                "%" => Ok(self.scalar(Ty::Float, format!("fmod({}, {})", l.c, r.c))),
                _ => err(line, format!("'{op}' only works on whole numbers")),
            };
        }
        let (a, b) = (l.c, r.c);
        let f = match op {
            "+" => "add",
            "-" => "sub",
            "*" => "mul",
            "/" => "div",
            "%" => "rem",
            "<<" => "shl",
            ">>" => "shr",
            _ => return Ok(self.scalar(Ty::Int, format!("(tk_int){a} {op} (tk_int){b}"))),
        };
        Ok(self.scalar(Ty::Int, format!("tk_{f}({a}, {b}, {line})")))
    }

    // ---- calls ----

    fn call(&mut self, name: &str, args: &[Expr], line: usize) -> Res<Val> {
        if let Some(s) = self.structs.get(name).copied() {
            return self.construct(s, args, line);
        }
        let Some(f) = self.funcs.get(name).copied() else {
            return self.builtin(name, args, line);
        };
        if args.len() != f.params.len() {
            return err(
                line,
                format!(
                    "'{name}' takes {} value(s), but got {}",
                    f.params.len(),
                    args.len()
                ),
            );
        }
        let held = self.cx.held.len();
        let mut tys = Vec::new();
        let mut cs = Vec::new();
        for (p, a) in f.params.iter().zip(args) {
            if p.is_mut {
                let (c, t, root) = self.place(a, true)?;
                if p.ty.as_ref().is_some_and(|w| *w != t) {
                    return err(
                        a.line,
                        format!(
                            "expected {}, found {}",
                            ty_name(p.ty.as_ref().unwrap()),
                            ty_name(&t)
                        ),
                    );
                }
                if let Some(r) = root {
                    self.can_change(&r, a.line)?;
                    self.cx.held.push((r, true));
                }
                tys.push(t);
                cs.push(format!("&{c}"));
                continue;
            }
            let v = match &p.ty {
                Some(t) => self.expr_as(a, t)?,
                None => self.expr(a, None)?,
            };
            if v.ty == Ty::Nothing {
                return err(a.line, "this call doesn't return a value");
            }
            self.hold(&v, a.line)?;
            cs.push(if scalar(&v.ty) {
                v.c
            } else {
                format!("&{}", v.c)
            });
            tys.push(v.ty);
        }
        self.cx.held.truncate(held);
        let i = self.instance(f, tys, line)?;
        let Some(ret) = i.ret else {
            return err(
                line,
                format!(
                    "can't tell what '{name}' returns yet; write it down: fn {name}(...) -> int"
                ),
            );
        };
        let call = format!("{}({})", i.c, cs.join(", "));
        if ret == Ty::Nothing {
            emit!(self, "{call};");
            return Ok(Val {
                c: String::new(),
                ty: ret,
                src: Src::Scalar,
                lit: None,
            });
        }
        Ok(self.fresh_val(ret, call))
    }

    fn construct(&mut self, s: &'a Struct, args: &[Expr], line: usize) -> Res<Val> {
        if args.len() != s.fields.len() {
            let names: Vec<_> = s.fields.iter().map(|f| f.0.as_str()).collect();
            return err(
                line,
                format!(
                    "{} needs {} value(s): {}",
                    s.name,
                    names.len(),
                    names.join(", ")
                ),
            );
        }
        let mut vals = Vec::new();
        for ((_, t), a) in s.fields.iter().zip(args) {
            let v = self.expr_as(a, t)?;
            let c = self.own(v);
            if !scalar(t) {
                self.cx.temps.push((c.clone(), t.clone()));
            }
            vals.push(c);
        }
        self.cx.temps.retain(|(n, _)| !vals.contains(n));
        Ok(self.fresh_val(
            Ty::Struct(s.name.clone()),
            format!("{{{}}}", vals.join(", ")),
        ))
    }

    fn builtin(&mut self, name: &str, args: &[Expr], line: usize) -> Res<Val> {
        let n = match name {
            "print" => args.len(),
            "input" | "clock" => 0,
            "push" | "pow" => 2,
            "swap" => 3,
            _ if BUILTINS.contains(&name) => 1,
            _ => return err(line, format!("there is no function called '{name}'")),
        };
        if args.len() != n {
            return err(
                line,
                format!("'{name}' takes {n} value(s), but got {}", args.len()),
            );
        }
        let nothing = Val {
            c: String::new(),
            ty: Ty::Nothing,
            src: Src::Scalar,
            lit: None,
        };
        match name {
            "print" => {
                let out = self.fresh_val(Ty::Str, "{0}".into());
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        emit!(self, "tk_append(&{}, \" \", 1);", out.c);
                    }
                    let v = self.expr(a, None)?;
                    self.show(&out.c, v, a.line)?;
                }
                emit!(
                    self,
                    "tk_append(&{0}, \"\\n\", 1);\nfwrite({0}.p, 1, {0}.len, stdout);",
                    out.c
                );
                Ok(nothing)
            }
            "input" => Ok(self.fresh_val(Ty::Str, "tk_input()".into())),
            "clock" => Ok(self.scalar(Ty::Float, "tk_clock()".into())),
            "push" | "pop" | "clear" | "swap" => {
                let (l, t, root) = self.place(&args[0], true)?;
                let Ty::List(elem) = &t else {
                    let hint = if t == Ty::Str {
                        "; use += to add to text"
                    } else {
                        ""
                    };
                    return err(
                        line,
                        format!("'{name}' works on lists, not {}{hint}", ty_name(&t)),
                    );
                };
                if let Some(r) = &root {
                    self.can_change(r, line)?;
                }
                let held = self.cx.held.len();
                self.cx.held.extend(root.map(|r| (r, true)));
                let lt = id(&t);
                let out = match name {
                    "push" => {
                        let v = self.expr_as(&args[1], elem)?;
                        let c = self.own(v);
                        emit!(self, "push_{lt}(&{l}, {c});");
                        nothing
                    }
                    "pop" => self.fresh_val((**elem).clone(), format!("pop_{lt}(&{l}, {line})")),
                    "clear" => {
                        emit!(self, "clear_{lt}(&{l});");
                        nothing
                    }
                    _ => {
                        let i = self.int(&args[1])?;
                        let j = self.int(&args[2])?;
                        for k in [&i, &j] {
                            emit!(self, "if (TK_UNLIKELY((uint64_t){k} >= (uint64_t){l}.len)) tk_oob({line}, {k}, {l}.len);");
                        }
                        let t = self.fresh("t");
                        emit!(
                            self,
                            "{} {t} = {l}.p[{i}]; {l}.p[{i}] = {l}.p[{j}]; {l}.p[{j}] = {t};",
                            cty(elem)
                        );
                        nothing
                    }
                };
                self.cx.held.truncate(held);
                Ok(out)
            }
            "sqrt" | "floor" => {
                let c = self.expr_as(&args[0], &Ty::Float)?.c;
                Ok(self.scalar(Ty::Float, format!("{name}({c})")))
            }
            "pow" => {
                let a = self.expr_as(&args[0], &Ty::Float)?.c;
                let b = self.expr_as(&args[1], &Ty::Float)?.c;
                Ok(self.scalar(Ty::Float, format!("pow({a}, {b})")))
            }
            "chr" => {
                let v = self.expr_as(&args[0], &Ty::Byte)?;
                Ok(self.fresh_val(Ty::Str, format!("tk_chr({})", v.c)))
            }
            "read_file" => {
                let v = self.expr_as(&args[0], &Ty::Str)?;
                Ok(self.fresh_val(Ty::Str, format!("tk_read_file(&{}, {line})", v.c)))
            }
            _ => {
                let v = self.expr(&args[0], None)?;
                let c = &v.c;
                let whole = matches!(v.ty, Ty::Int | Ty::Byte | Ty::I32);
                let (ty, c) = match (name, &v.ty) {
                    ("len", Ty::Str | Ty::List(_)) => (Ty::Int, format!("{c}.len")),
                    ("str", t) if *t != Ty::Nothing => {
                        let out = self.fresh_val(Ty::Str, "{0}".into());
                        self.show(&out.c, v, line)?;
                        return Ok(out);
                    }
                    ("abs", Ty::Float) => (Ty::Float, format!("fabs({c})")),
                    ("abs", _) if whole => {
                        (Ty::Int, format!("{c} < 0 ? tk_sub(0, {c}, {line}) : {c}"))
                    }
                    ("int", _) if whole => (Ty::Int, c.clone()),
                    ("int", Ty::Bool) => (Ty::Int, c.clone()),
                    ("int", Ty::Float) => (Ty::Int, format!("tk_f2i({c}, {line})")),
                    ("int", Ty::Str) => (Ty::Int, format!("tk_parse_int(&{c}, {line})")),
                    ("float", _) if whole => (Ty::Float, format!("(double){c}")),
                    ("float", Ty::Float) => (Ty::Float, c.clone()),
                    ("float", Ty::Str) => (Ty::Float, format!("tk_parse_float(&{c}, {line})")),
                    ("byte", _) if whole => (Ty::Byte, format!("tk_to_byte({c}, {line})")),
                    ("i32", _) if whole => (Ty::I32, format!("tk_to_i32({c}, {line})")),
                    (_, t) => return err(line, format!("'{name}' doesn't work on {}", ty_name(t))),
                };
                Ok(self.scalar(ty, c))
            }
        }
    }
}

fn struct_helpers(o: &mut String, s: &Struct) {
    let n = format!("S_{}", s.name);
    let (mut drop, mut copy, mut eq, mut show) =
        (String::new(), String::new(), String::new(), String::new());
    for (i, (f, t)) in s.fields.iter().enumerate() {
        let t = id(t);
        write!(drop, "drop_{t}(&v->f_{f}); ").unwrap();
        write!(copy, "copy_{t}(&v->f_{f}), ").unwrap();
        write!(eq, " && eq_{t}(&a->f_{f}, &b->f_{f})").unwrap();
        let label = format!("{}{f}: ", if i > 0 { ", " } else { "" });
        write!(
            show,
            "tk_append(o, \"{label}\", {}); show_{t}(o, &v->f_{f}, true); ",
            label.len()
        )
        .unwrap();
    }
    writeln!(
        o,
        "static void drop_{n}({n} *v) {{ {drop}}}\n\
         static {n} copy_{n}(const {n} *v) {{ return ({n}){{{copy}}}; }}\n\
         static bool eq_{n}(const {n} *a, const {n} *b) {{ return true{eq}; }}\n\
         static void show_{n}(tk_str *o, const {n} *v, bool q) {{ \
         tk_append(o, \"{0}(\", {1}); {show}tk_append(o, \")\", 1); }}",
        s.name,
        s.name.len() + 1
    )
    .unwrap();
}
