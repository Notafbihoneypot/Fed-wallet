use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Every program is built with the C sanitizers on, so a memory error or leak
/// in generated code fails the test even when the output looks right.
fn tack(cmd: &str, file: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tack"))
        .args([cmd, file.to_str().unwrap()])
        .env(
            "TACK_CFLAGS",
            "-fsanitize=address,undefined -fno-sanitize-recover=all",
        )
        .output()
        .unwrap()
}

fn source(name: &str, src: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.tk"));
    std::fs::write(&p, src).unwrap();
    p
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn features() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let o = tack("run", &dir.join("tests/ok/features.tk"));
    assert_eq!(
        text(&o.stdout),
        std::fs::read_to_string(dir.join("tests/ok/features.out")).unwrap()
    );
    assert!(o.status.success(), "{}", text(&o.stderr));
}

#[test]
fn examples_run() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    for f in std::fs::read_dir(dir).unwrap() {
        let o = tack("run", &f.unwrap().path());
        assert!(o.status.success(), "{}", text(&o.stderr));
    }
}

/// Programs that must run without a memory error, and what they print.
#[test]
fn ownership() {
    let cases = [
        ("self_assign", "a = [\"x\" + \"y\"]\na = a\na[0] = a[0]\nprint(a)", "[\"xy\"]"),
        ("self_index", "a = [[1], [2]]\na[0] = a[1]\na[a[0][0] - 1] = [9]\nprint(a)", "[[2], [9]]"),
        ("push_self_item", "a = [\"x\" + \"y\"]\nfor i in 0..20\n    a.push(a[0])\nprint(len(a), a[20])", "21 xy"),
        ("append_self", "a = [\"p\" + \"q\"]\na += a\na += a\nprint(a)", "[\"pq\", \"pq\", \"pq\", \"pq\"]"),
        ("target_after_value", "struct B\n    v: [int]\na = [B([1])]\na[0] = B([len(a)])\nprint(a)", "[B(v: [1])]"),
        ("borrow_then_move", "struct B\n    v: [str]\nfn f(x, y) = \"{x}{y}\"\na = [\"m\" + \"n\"]\nprint(f(a[0], B(a)))", "mnB(v: [\"mn\"])"),
        ("move_in_branch", "a = [1]\nif len(a) == 1\n    b = a\n    print(b)", "[1]"),
        ("move_in_loop", "a = [1]\nfor i in 0..2\n    b = a\n    b.push(i)\n    print(b)", "[1, 0]\n[1, 1]"),
        ("return_loop_source", "fn f()\n    a = [\"k\" + \"l\"]\n    for x in a\n        return a\n    return a\nprint(f())", "[\"kl\"]"),
        ("return_element", "fn f()\n    a = [\"k\" + \"l\"]\n    for x in a\n        return x\n    return \"\"\nprint(f())", "kl"),
        ("break_drops", "for i in 0..3\n    s = \"a{i}\"\n    for c in s + \"b\"\n        t = \"q{c}\"\n        if i == 1 break\n    if i == 1 continue\n    print(s)", "a0\na2"),
        ("lazy_right_side", "fn t(s) = len(s) > 1\nprint(t(\"a{1}\") or t(\"b{2}\"), t(\"\") and t(\"b{2}\"))", "true false"),
        ("mut_order", "fn next(mut n)\n    n += 1\n    return n\nn = 0\nprint(n + next(n) * 10 + next(n) * 100, n)", "210 2"),
        ("while_temps", "s = \"\"\nwhile s + \"x\" != \"aaax\"\n    s += \"a\"\nprint(s)", "aaa"),
        ("empty", "a: [str] = []\na.clear()\nb = a + a\nprint(b, a * 5, a[0..0], \"\"[0..0])", "[] [] [] "),
    ];
    for (name, src, want) in cases {
        let o = tack("run", &source(name, src));
        assert_eq!(
            (
                text(&o.stdout).trim_end_matches('\n'),
                text(&o.stderr).as_str()
            ),
            (want, ""),
            "{name}"
        );
    }
}

/// Programs the compiler must refuse, and part of the reason it gives.
#[test]
fn rejected() {
    let cases = [
        (
            "change_while_looping",
            "a = [1]\nfor x in a\n    a.push(x)",
            "still being used",
        ),
        (
            "assign_while_looping",
            "a = [1]\nfor x in a\n    a = [2]",
            "still being used",
        ),
        (
            "mut_call_while_looping",
            "fn f(mut a)\n    a.clear()\na = [\"x\"]\nfor x in a\n    f(a)",
            "still being used",
        ),
        (
            "two_muts",
            "fn f(mut a, mut b)\n    a.push(b[0])\na = [1]\nf(a, a)",
            "still being used",
        ),
        (
            "mut_and_read",
            "fn f(mut a, b)\n    a += b\na = [1]\nf(a, a)",
            "being changed by this same call",
        ),
        (
            "read_and_mut",
            "fn f(b, mut a)\n    a += b\na = [1]\nf(a, a)",
            "still being used",
        ),
        (
            "read_then_pop",
            "fn f(s, t) = s + t\na = [\"x\", \"y\"]\nprint(f(a[0], a.pop()))",
            "still being used",
        ),
        (
            "concat_then_pop",
            "a = [\"x\", \"y\"]\nprint(a[0] + a.pop())",
            "still being used",
        ),
        (
            "index_pop",
            "a = [1, 2]\na[a.pop()] = 1",
            "still being used",
        ),
        (
            "change_param",
            "fn f(a)\n    a.push(1)\nf([1])",
            "read-only",
        ),
        (
            "change_loop_item",
            "a = [[1]]\nfor x in a\n    x.push(1)",
            "read-only",
        ),
        (
            "not_all_paths",
            "fn f(a: int) -> int\n    if a > 0 return 1",
            "without a 'return'",
        ),
        ("types", "a = 1\na = \"x\"", "expected int, found str"),
        ("mixed", "a = 1\nprint(a + 1.5)", "convert it"),
        ("missing", "print(nope)", "doesn't exist"),
        (
            "block_scope",
            "if true\n    a = 1\nprint(a)",
            "doesn't exist here",
        ),
        ("outside", "a = 1\nfn f() = a\nf()", "pass it in"),
        ("infinite_struct", "struct A\n    a: A", "contains itself"),
        ("infinite_types", "fn f(a)\n    f([a])\nf(1)", "new types"),
        ("empty_list", "a = []", "say what this empty list holds"),
        ("unused_checked", "fn f(a: int) -> str = a", "expected str"),
        ("byte_literal", "a: byte = 300", "doesn't fit"),
        ("deep", &"(".repeat(100_000), "never closed"),
        (
            "deep_closed",
            &format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000)),
            "nested too deeply",
        ),
        ("colon", "if true:\n    print(1)", "don't need a ':'"),
        (
            "text_item",
            "s = \"abc\"\ns[0] = 1",
            "can't be changed in place",
        ),
    ];
    for (name, src, want) in cases {
        let o = tack("check", &source(name, src));
        let e = text(&o.stderr);
        assert!(
            o.status.code() == Some(2) && e.contains(want),
            "{name}: wanted '{want}', got '{e}'"
        );
    }
}

/// Programs that must stop with a clear message instead of misbehaving.
#[test]
fn stopped() {
    let cases = [
        (
            "index",
            "a = [1]\nprint(a[len(a)])",
            "index 1 is outside 0..1",
        ),
        ("negative_index", "a = [1]\ni = -1\na[i] = 2", "index -1"),
        (
            "overflow_add",
            "a = 9223372036854775807\na += 1",
            "int overflow",
        ),
        (
            "overflow_mul",
            "a = 9223372036854775807\nprint(a * 2)",
            "int overflow",
        ),
        (
            "overflow_neg",
            "a = -9223372036854775807 - 1\nprint(-a)",
            "int overflow",
        ),
        (
            "overflow_div",
            "a = -9223372036854775807 - 1\nprint(a / -1)",
            "int overflow",
        ),
        ("zero", "a = 0\nprint(1 / a)", "division by zero"),
        ("zero_rem", "a = 0\nprint(1 % a)", "division by zero"),
        ("shift", "a = 64\nprint(1 << a)", "shift must be"),
        ("empty_pop", "a: [int] = []\na.pop()", "empty list"),
        ("byte", "a = 256\nprint(byte(a))", "doesn't fit in a byte"),
        (
            "byte_update",
            "a = byte(255)\na += 1",
            "doesn't fit in a byte",
        ),
        ("float_int", "print(int(1e300))", "doesn't fit in an int"),
        ("parse", "print(int(\"12x\"))", "isn't a whole number"),
        ("slice", "print(\"abc\"[2..1])", "slice is outside"),
        ("huge", "a = [0] * 9000000000000000000", "out of memory"),
        ("assert", "assert 1 == 2", "assert failed"),
    ];
    for (name, src, want) in cases {
        let o = tack("run", &source(name, src));
        let e = text(&o.stderr);
        assert!(
            o.status.code() == Some(1) && e.contains(want),
            "{name}: wanted '{want}', got '{e}'"
        );
    }
}
