#!/usr/bin/env python3
"""Mach vs Python 3 benchmark.

This script builds the Mach programs in bench/ to native binaries with
`mach build`, then runs each task with the same algorithm in Mach and in
Python 3. For every task it reports the best wall-clock time over several
runs (best of N is less noisy on shared machines), plus the speedup.

Usage:
    python3 bench/bench.py            # 5 runs per task
    python3 bench/bench.py --runs 7

Requirements:
    - a release build of mach at target/release/mach (the script builds it
      with `cargo build --release` if it is missing)
    - python3 and a C compiler (clang or gcc)
"""
import argparse
import json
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
MACH = ROOT / "target" / "release" / "mach"
EXE = ".exe" if os.name == "nt" else ""

# The job file for the agent tool benchmark. `command` prints two short lines.
AGENT_JOB = {
    "name": "build-report",
    "command": "printf 'build ok\\nline two\\n'",
    "attempts": 0,
    "status": "pending",
}


def run(cmd, cwd=None):
    proc = subprocess.run(cmd, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if proc.returncode != 0:
        sys.stderr.write(f"command failed: {' '.join(map(str, cmd))}\n{proc.stderr}\n")
        sys.exit(1)
    return proc.stdout


def ensure_mach():
    if not MACH.exists():
        print("building mach (cargo build --release)...")
        run(["cargo", "build", "--release"], cwd=ROOT)
    if not MACH.exists():
        sys.exit(f"mach binary not found at {MACH}")


def build_mach(name):
    src = BENCH / f"{name}.mach"
    out = WORK / f"{name}{EXE}"
    run([str(MACH), "build", str(src), "-o", str(out)])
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


def best_agent_time(cmd, job, template, runs):
    """Reset the job file before every run, so each run does the same work."""
    times = []
    out = None
    for _ in range(runs):
        shutil.copyfile(template, job)
        t0 = time.perf_counter()
        proc = subprocess.run(cmd + [str(job)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        t1 = time.perf_counter()
        if proc.returncode != 0:
            sys.exit(f"command failed: {' '.join(map(str, cmd))}\n{proc.stderr.decode()}")
        times.append(t1 - t0)
        out = proc.stdout.decode().strip()
    return min(times), out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=5, help="runs per task (best time is reported)")
    args = ap.parse_args()

    ensure_mach()
    WORK.mkdir(parents=True, exist_ok=True)

    data = WORK / "data.txt"
    run([sys.executable, str(BENCH / "gen_data.py")])

    tasks = [
        ("tight loop (20M iterations)", "tight_loop", []),
        ("string building (50k appends)", "string_build", []),
        ("file reading (20k lines)", "file_read", [str(data)]),
    ]

    rows = []
    for label, name, extra in tasks:
        exe = build_mach(name)
        mach_cmd = [str(exe)] + extra
        py_cmd = [sys.executable, str(BENCH / f"{name}.py")] + extra

        mach_out = run(mach_cmd).strip()
        py_out = run(py_cmd).strip()
        if mach_out != py_out:
            sys.exit(f"output mismatch in {name}: mach={mach_out!r} python={py_out!r}")

        t_mach = best_time(mach_cmd, args.runs)
        t_py = best_time(py_cmd, args.runs)
        rows.append((label, t_mach, t_py))

    # Agent tool: read a JSON job, run the shell command in it, update the
    # fields and write the JSON back. Each run starts from the same job file.
    template = WORK / "agent_job_template.json"
    template.write_text(json.dumps(AGENT_JOB, ensure_ascii=False) + "\n", encoding="utf-8")
    mach_job = WORK / "agent_job_mach.json"
    py_job = WORK / "agent_job_py.json"
    agent_exe = build_mach("agent_tool")
    mach_agent_cmd = [str(agent_exe)]
    py_agent_cmd = [sys.executable, str(BENCH / "agent_tool.py")]
    t_agent_mach, mach_summary = best_agent_time(mach_agent_cmd, mach_job, template, args.runs)
    t_agent_py, py_summary = best_agent_time(py_agent_cmd, py_job, template, args.runs)

    # Check that both versions did the same work: same printed summary, and
    # the two job files hold the same JSON data. (Key order differs: Mach
    # writes hash-table order, Python keeps insertion order.)
    mach_doc = json.loads(mach_job.read_text(encoding="utf-8"))
    py_doc = json.loads(py_job.read_text(encoding="utf-8"))
    expected = dict(AGENT_JOB)
    expected["attempts"] = AGENT_JOB["attempts"] + 1
    expected["status"] = "ok"
    expected["last_exit"] = 0
    expected["last_output"] = "build ok\nline two\n"
    if mach_summary != py_summary or mach_doc != py_doc or mach_doc != expected:
        sys.exit(
            "agent tool mismatch: "
            f"mach summary={mach_summary!r} py summary={py_summary!r}; "
            f"mach file={mach_doc!r} py file={py_doc!r}"
        )
    rows.append(("agent tool (json job + shell)", t_agent_mach, t_agent_py))

    print(f"platform: {platform.system()} {platform.machine()}, python {platform.python_version()}")
    print(f"runs per task: {args.runs} (best time shown)\n")

    header = f"{'task':<36} {'mach (ms)':>12} {'python (ms)':>13} {'speedup':>9}"
    print(header)
    print("-" * len(header))
    for label, t_mach, t_py in rows:
        print(f"{label:<36} {fmt_ms(t_mach):>12} {fmt_ms(t_py):>13} {t_py / t_mach:>8.1f}x")

    # Startup: a built Mach binary vs the hello script in Python.
    startup_runs = max(args.runs, 10)
    hello_exe = build_mach("hello")
    t_mach_hello = best_time([str(hello_exe)], startup_runs)
    t_py_hello = best_time([sys.executable, str(BENCH / "hello.py")], startup_runs)
    print()
    print(f"{'startup: hello world':<36} {fmt_ms(t_mach_hello):>12} {fmt_ms(t_py_hello):>13} {t_py_hello / t_mach_hello:>8.1f}x")

    # How much of the agent tool time is just language startup.
    print()
    print("agent tool: startup share (hello world time / agent tool time)")
    print(
        f"  mach:   {fmt_ms(t_mach_hello)} ms of {fmt_ms(t_agent_mach)} ms"
        f" = {t_mach_hello / t_agent_mach * 100:.0f}%"
    )
    print(
        f"  python: {fmt_ms(t_py_hello)} ms of {fmt_ms(t_agent_py)} ms"
        f" = {t_py_hello / t_agent_py * 100:.0f}%"
    )
    print("  (the rest is the same shell command in both, plus file I/O and JSON work)")

    # End-to-end `mach run` includes the C compile step.
    t_run = best_time([str(MACH), "run", str(BENCH / "hello.mach")], max(3, args.runs // 2))
    print(f"\n`mach run hello.mach` (compile + run): {fmt_ms(t_run)} ms")
    print("(`mach build` once, then the binary runs in about a millisecond.)")


if __name__ == "__main__":
    main()
