#!/usr/bin/env python3
"""Generate the input file for the file_read benchmark.

The file is deterministic (fixed seed) and is written to bench/.work/data.txt,
so the repository does not have to store it.
"""
import pathlib
import random

WORDS = ["tock", "native", "speed", "script", "compile", "fast", "small", "code", "run", "build"]
LINES = 20000
WORDS_PER_LINE = 8


def main() -> None:
    out = pathlib.Path(__file__).resolve().parent / ".work" / "data.txt"
    out.parent.mkdir(parents=True, exist_ok=True)
    rng = random.Random(42)
    with out.open("w", encoding="utf-8", newline="\n") as f:
        for _ in range(LINES):
            f.write(" ".join(rng.choice(WORDS) for _ in range(WORDS_PER_LINE)) + "\n")
    print(f"wrote {out} ({out.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
