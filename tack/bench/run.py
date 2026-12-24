"""Best of 3 runs: time and peak memory for the same program in each language.

C uses the same compiler and flags as Tack. Rust is shown twice: as normally
released, and with overflow checks on, which is the safety Tack always has.
--python adds one Python run of the programs that have one (about 2 minutes).
"""
import os, subprocess, sys, tempfile

here = os.path.dirname(os.path.abspath(__file__))
tack = os.path.join(here, "../target/release/tack")

def measure(launch, cmd, runs=3):
    got = []
    for _ in range(runs):
        p = subprocess.run([launch, *cmd], capture_output=True, text=True, check=True)
        got.append([float(x) for x in p.stderr.split()])
    return min(g[0] for g in got), max(g[1] for g in got), p.stdout.strip()

with tempfile.TemporaryDirectory() as d:
    launch = os.path.join(d, "launch")
    subprocess.check_call(["cc", "-O1", os.path.join(here, "launch.c"), "-o", launch])
    print(f"{'':8} {'language':14} {'seconds':>8} {'MB':>7} {'file KB':>8}  output")
    for name in ["collatz", "sieve", "matrix", "nbody", "fib"]:
        src = os.path.join(here, name)
        exe = lambda k: os.path.join(d, f"{name}-{k}")
        rust = ["rustc", "-Awarnings", "-Copt-level=3", "-Cstrip=symbols", src + ".rs", "-o"]
        # Build in parallel, then measure one at a time.
        for p in [subprocess.Popen(c) for c in (
            ["cc", "-O3", "-fno-math-errno", "-s", src + ".c", "-o", exe("C"), "-lm"],
            rust + [exe("Rust")],
            rust + [exe("Rust checked"), "-Coverflow-checks=on"],
            [tack, "build", src + ".tk", "-o", exe("Tack")],
        )]:
            assert p.wait() == 0
        for k in ["C", "Rust", "Rust checked", "Tack"]:
            t, m, out = measure(launch, [exe(k)])
            print(f"{name:8} {k:14} {t:8.3f} {m:7.1f} {os.path.getsize(exe(k)) / 1024:8.0f}  {out}", flush=True)
        if "--python" in sys.argv and os.path.exists(src + ".py"):
            t, m, out = measure(launch, [sys.executable, src + ".py"], 1)
            print(f"{name:8} {'Python':14} {t:8.3f} {m:7.1f} {'':8}  {out}", flush=True)
