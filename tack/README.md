# Tack

A small language that reads like Python, compiles to a native program, and
stops memory mistakes before they happen. "Tack" is a working name.

```
struct Task
    title: str
    done: bool

fn finish(mut tasks, title)
    for i in 0..len(tasks)
        if tasks[i].title == title
            tasks[i].done = true

tasks = [Task("make tea", false)]
tasks.finish("make tea")
print("{tasks}")
```

This folder is standalone. It shares nothing with the wallet in this repository.

## Try it

Needs Rust to build Tack, a C compiler to use it, and 64-bit Linux or macOS
(only Linux has been tested).

```
cargo build --release
./target/release/tack run examples/hello.tk
./target/release/tack build examples/words.tk -o words
```

## The language

| | |
|---|---|
| Variables | `x = 5`. The type is worked out and then fixed. `xs: [int] = []` when it can't be. |
| Types | `int` `float` `bool` `str`, small `byte` and `i32`, lists `[int]`, structs |
| Functions | `fn add(a, b) = a + b`, or an indented body with `return`. Types are optional. |
| Changing an argument | Mark it in the function: `fn add(mut list, item)` |
| Dot calls | `a.f(b)` always means `f(a, b)`, for your functions too |
| Text | `"Hi {name}, {1 + 2}"` |
| Loops | `for x in xs`, `for i in 0..10`, `for i in 10..0 by -1`, `while` |
| Conditions | `if` / `elif` / `else`, `and` `or` `not`; `if x return y` on one line |
| Built in | `print len push pop clear swap str int float byte i32 sqrt pow floor abs chr input read_file clock` |

`/` on ints rounds toward zero. Names made inside a block end with that block.
Functions can't see variables outside them.

## How it stays safe without a garbage collector

Every value has one owner and is freed when its block ends. `b = a` gives you a
separate copy, or moves the value when `a` is never used again. Function
arguments are read through hidden pointers, so passing a big list is free.

There are no references in the language, so there are no lifetimes to write.
The compiler tracks the hidden pointers and refuses code that would break one:

```
for x in items
    items.push(x)     # can't change 'items' here: it is still being used
```

What can't be checked early stops the program with a line number: bad indexes,
int overflow, division by zero, bad conversions, stack overflow.

## Compared with C and Rust

Best of 3 on one cloud machine; `python3 bench/run.py` repeats it. C (gcc) and
Tack use the same compiler and flags.

| seconds | C | Rust | Rust, overflow checks on | Tack |
|---|---|---|---|---|
| collatz (int maths) | 0.56 | 0.45 | 0.64 | 0.71 |
| sieve (100M flags) | 0.54 | 0.54 | 0.55 | 0.54 |
| matrix (1000x1000) | 0.29 | 0.69 | 0.69 | 0.63 |
| nbody (float maths) | 0.78 | 0.62 | 0.62 | 0.86 |

Peak memory is the same as C and Rust to within 1 MB in all four.

`fib` is in the benchmark folder but not this table. gcc removes most of its
repeated calls in Tack's version, so its 0.002 s says nothing about speed.
Without that (`-O2`), Tack took 1.0 s against 0.34 s for C.

**Versus Rust on safety.** Tack always checks int overflow, which Rust release
builds skip by default, and it has no `unsafe`. But Rust's compiler is far
better proven, and Rust also covers threads, which Tack doesn't have.

**Where Tack costs you.** Safety checks can block the C compiler's best
optimizations (see matrix). `b = a` on a big list you still need is a real copy.

## Not there yet

Dictionaries, optional values and error handling, enums, imports, writing
files, threads, and a Windows build.

## Layout

`src/lexer.rs` → `src/parser.rs` → `src/compiler.rs` (types, borrow checks, C
output) with `src/runtime.h` pasted into every program. `cargo test` builds
every test program with the address and undefined-behaviour sanitizers on.
