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
import tempfile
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


def warm_up(cmd, cache_dir, prepare=None):
    """One untimed `mach run` with cache_dir, so the next runs hit the cache."""
    env = dict(os.environ)
    env["MACH_CACHE_DIR"] = str(cache_dir)
    if prepare is not None:
        prepare()
    proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
    if proc.returncode != 0:
        sys.exit(f"command failed: {' '.join(map(str, cmd))}\n{proc.stderr.decode()}")


def best_mach_run(cmd, runs, cold, cache_dir, prepare=None):
    """Best time for `mach run`.

    cold=True: use a fresh, empty cache folder for every run, so the C
    compiler runs every time. cold=False: reuse cache_dir, which is already
    warm, so `mach run` just starts the cached binary.
    """
    times = []
    out = None
    for _ in range(runs):
        env = dict(os.environ)
        tmp = None
        if cold:
            tmp = tempfile.mkdtemp(prefix="mach-bench-cache-")
            env["MACH_CACHE_DIR"] = tmp
        else:
            env["MACH_CACHE_DIR"] = str(cache_dir)
        if prepare is not None:
            prepare()
        t0 = time.perf_counter()
        proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
        t1 = time.perf_counter()
        if tmp is not None:
            shutil.rmtree(tmp, ignore_errors=True)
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

    # End-to-end `mach run`: first run with no cache (it calls the C compiler)
    # and second run with a warm cache (it just runs the cached binary), next
    # to the same work in Python.
    run_cache = WORK / "run-cache"
    shutil.rmtree(run_cache, ignore_errors=True)
    run_rows = []

    hello_path = BENCH / "hello.mach"
    hello_run_cmd = [str(MACH), "run", str(hello_path)]
    t_hello_cold, hello_cold_out = best_mach_run(hello_run_cmd, max(3, args.runs), True, run_cache)
    warm_up(hello_run_cmd, run_cache)
    t_hello_warm, hello_warm_out = best_mach_run(hello_run_cmd, startup_runs, False, run_cache)
    if hello_cold_out != "Hello from Mach!" or hello_warm_out != "Hello from Mach!":
        sys.exit(f"unexpected `mach run` hello output: {hello_warm_out!r}")
    run_rows.append(("hello.mach", t_hello_cold, t_hello_warm, t_py_hello))

    agent_path = BENCH / "agent_tool.mach"
    reset_job = lambda: shutil.copyfile(template, mach_job)
    t_agent_cold, agent_cold_out = best_mach_run(
        [str(MACH), "run", str(agent_path), str(mach_job)], max(3, args.runs), True, run_cache, reset_job
    )
    warm_up([str(MACH), "run", str(agent_path), str(mach_job)], run_cache, reset_job)
    t_agent_warm, agent_warm_out = best_mach_run(
        [str(MACH), "run", str(agent_path), str(mach_job)], args.runs, False, run_cache, reset_job
    )
    # The job file from the last warm run must hold the same data as before.
    if (
        agent_cold_out != py_summary
        or agent_warm_out != py_summary
        or json.loads(mach_job.read_text(encoding="utf-8")) != expected
    ):
        sys.exit(
            f"unexpected `mach run` agent output: cold={agent_cold_out!r} "
            f"warm={agent_warm_out!r} expected={py_summary!r}"
        )
    run_rows.append(("agent tool + job", t_agent_cold, t_agent_warm, t_agent_py))

    print()
    print("`mach run`: no cache = compiles first, warm cache = runs the cached binary")
    print(f"{'script':<28} {'mach run, no cache':>20} {'mach run, warm':>16} {'python3':>12}")
    for label, t_cold, t_warm, t_py in run_rows:
        print(
            f"{label:<28} {fmt_ms(t_cold):>17} ms {fmt_ms(t_warm):>13} ms {fmt_ms(t_py):>9} ms"
        )
    print("  (cold = a fresh empty cache folder for every run; warm = the same file run again)")
    print("(`mach build` once, then the binary runs in about a millisecond.)")


if __name__ == "__main__":
    main()
