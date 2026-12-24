mod compiler;
mod lexer;
mod parser;

use std::path::{Path, PathBuf};
use std::process::{exit, Command};

const USAGE: &str = "\
tack run   file.tk            compile and run
tack build file.tk [-o out]   make a native program
tack check file.tk            only look for mistakes
tack c     file.tk            show the generated C";

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("{msg}");
    exit(2)
}

fn to_c(path: &str) -> String {
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
    let out = lexer::lex(&src)
        .and_then(|t| parser::parse(&t))
        .and_then(|p| compiler::compile(&p, path));
    out.unwrap_or_else(|e| {
        let text = src.lines().nth(e.line - 1).unwrap_or("").trim();
        fail(format!("{path}:{}: {}\n    {text}", e.line, e.msg))
    })
}

fn build(path: &str, out: &Path) {
    let c = to_c(path);
    let c_file = out.with_extension("tack.c");
    std::fs::write(&c_file, c).unwrap_or_else(|e| fail(format!("{}: {e}", c_file.display())));
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let mut cmd = Command::new(&cc);
    cmd.args([
        "-std=gnu11",
        "-O3",
        "-fno-math-errno",
        "-fstack-clash-protection",
        "-w",
        "-s",
    ]);
    // Extra C flags, for example TACK_CFLAGS="-fsanitize=address".
    if let Ok(extra) = std::env::var("TACK_CFLAGS") {
        cmd.args(extra.split_whitespace());
    }
    let done = cmd.arg("-o").arg(out).arg(&c_file).arg("-lm").status();
    let _ = std::fs::remove_file(&c_file);
    match done {
        Ok(s) if s.success() => {}
        Ok(_) => fail("the C compiler rejected Tack's output; this is a bug in Tack"),
        Err(e) => fail(format!("can't run the C compiler '{cc}': {e}")),
    }
}

fn run(path: &str) -> ! {
    let dir = std::env::temp_dir().join(format!("tack-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap_or_else(|e| fail(format!("{}: {e}", dir.display())));
    let exe = dir.join("program");
    build(path, &exe);
    let status = Command::new(&exe).status();
    let _ = std::fs::remove_dir_all(&dir);
    match status {
        Ok(s) => exit(s.code().unwrap_or(1)),
        Err(e) => fail(e),
    }
}

fn real_main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["run", f] => run(f),
        ["check", f] => drop(to_c(f)),
        ["c", f] => print!("{}", to_c(f)),
        ["build", f] => {
            let out = PathBuf::from(f).with_extension("");
            if out == Path::new(f) {
                fail("source files should end in .tk");
            }
            build(f, &out)
        }
        ["build", f, "-o", out] => build(f, Path::new(out)),
        _ => fail(USAGE),
    }
}

fn main() {
    // Deeply nested source needs more stack than the default thread has.
    let t = std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(real_main);
    if t.expect("can't start").join().is_err() {
        exit(101);
    }
}
