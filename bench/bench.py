#!/usr/bin/env python3
"""Tock vs Python 3 benchmark.

This script builds the Tock programs in bench/ to native binaries with
`tock build`, then runs each task with the same algorithm in Tock and in
Python 3. For every task it reports the best wall-clock time over several
runs (best of N is less noisy on shared machines), plus the speedup.

Usage:
    python3 bench/bench.py            # 5 runs per task
    python3 bench/bench.py --runs 7

Requirements:
    - a release build of tock at target/release/tock (the script builds it
      with `cargo build --release` if it is missing)
    - python3 and a C compiler (clang or gcc)
"""
import argparse
import os
import pathlib
import platform
import shutil
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
BENCH = ROOT / "bench"
WORK = BENCH / ".work"
TOCK = ROOT / "target" / "release" / "tock"
EXE = ".exe" if os.name == "nt" else ""


def run(cmd, cwd=None):
    proc = subprocess.run(cmd, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if proc.returncode != 0:
        sys.stderr.write(f"command failed: {' '.join(map(str, cmd))}\n{proc.stderr}\n")
        sys.exit(1)
    return proc.stdout


def ensure_tock():
    if not TOCK.exists():
        print("building tock (cargo build --release)...")
        run(["cargo", "build", "--release"], cwd=ROOT)
    if not TOCK.exists():
        sys.exit(f"tock binary not found at {TOCK}")


def build_tock(name):
    src = BENCH / f"{name}.tk"
    out = WORK / f"{name}{EXE}"
    run([str(TOCK), "build", str(src), "-o", str(out)])
    return out


def best_time(cmd, runs):
    times = []
    for _ in range(runs):
        t0 = time.perf_counter()
        proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        t1 = time.perf_counter()
        if proc.returncode != 0:
            sys.exit(f"command failed: {' '.join(map(str, cmd))}\n{proc.stderr.decode()}")
        times.append(t1 - t0)
    return min(times)


def fmt_ms(seconds):
    return f"{seconds * 1000:,.2f}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=5, help="runs per task (best time is reported)")
    args = ap.parse_args()

    ensure_tock()
    WORK.mkdir(parents=True, exist_ok=True)

    data = WORK / "data.txt"
    run([sys.executable, str(BENCH / "gen_data.py")])

    tasks = [
        ("tight loop (20M iterations)", "tight_loop", []),
        ("string building (50k appends)", "string_build", []),
        ("file reading (20k lines)", "file_read", [str(data)]),
    ]

    print(f"platform: {platform.system()} {platform.machine()}, python {platform.python_version()}")
    print(f"runs per task: {args.runs} (best time shown)\n")

    header = f"{'task':<32} {'tock (ms)':>12} {'python (ms)':>13} {'speedup':>9}"
    print(header)
    print("-" * len(header))
    rows = []
    for label, name, extra in tasks:
        exe = build_tock(name)
        tock_cmd = [str(exe)] + extra
        py_cmd = [sys.executable, str(BENCH / f"{name}.py")] + extra

        tock_out = run(tock_cmd).strip()
        py_out = run(py_cmd).strip()
        if tock_out != py_out:
            sys.exit(f"output mismatch in {name}: tock={tock_out!r} python={py_out!r}")

        t_tock = best_time(tock_cmd, args.runs)
        t_py = best_time(py_cmd, args.runs)
        rows.append((label, t_tock, t_py))
        print(f"{label:<32} {fmt_ms(t_tock):>12} {fmt_ms(t_py):>13} {t_py / t_tock:>8.1f}x")

    # Startup: a built Tock binary vs `python3 -c pass` and the hello script.
    startup_runs = max(args.runs, 10)
    hello_exe = build_tock("hello")
    t_tock_hello = best_time([str(hello_exe)], startup_runs)
    t_py_hello = best_time([sys.executable, str(BENCH / "hello.py")], startup_runs)
    print()
    print(f"{'startup: hello world':<32} {fmt_ms(t_tock_hello):>12} {fmt_ms(t_py_hello):>13} {t_py_hello / t_tock_hello:>8.1f}x")

    # End-to-end `tock run` includes the C compile step.
    t_run = best_time([str(TOCK), "run", str(BENCH / "hello.tk")], max(3, args.runs // 2))
    print(f"\n`tock run hello.tk` (compile + run): {fmt_ms(t_run)} ms")
    print("(`tock build` once, then the binary runs in about a millisecond.)")


if __name__ == "__main__":
    main()
