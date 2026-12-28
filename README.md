# Mach

**Easy like a Python script, fast like C.**

Mach is a small scripting language that compiles to native code. One `.mach` file, no build step you have to think about, and a real binary underneath.

```mach
fn fib(n: int) -> int {
    if n < 2 { return n }
    return fib(n - 1) + fib(n - 2)
}

print("fib(30) =", fib(30))
```

```
$ mach run examples/fib.mach
0 0
1 1
...
fib(30) = 832040
```

Mach is written in Rust. The compiler has a lexer, a parser, a static type checker and a C code generator. It emits C and calls the system C compiler (`clang`, or `gcc` when `clang` is missing) with `-O3`.

**Status: v0.2.** The surface is still deliberately small. This round added exactly three things on top of v0.1: script basics (list `push`, index assignment, `split`/`join`, `break`/`continue`), maps, and agent I/O (`json_parse`, `json_write`, `run_cmd`).

v0.2 builds on the v0.1 pull request (#1). Until #1 is merged, the v0.2 work lives on its own branch and pull request, based on `v0.1`.

CI: [![CI](https://github.com/Nom-nom-hub/mach/actions/workflows/ci.yml/badge.svg)](https://github.com/Nom-nom-hub/mach/actions/workflows/ci.yml)

---

## Quickstart

Requirements:

- Rust (stable) and Cargo
- A C compiler: `clang` or `gcc` (set `CC` to choose a different one)

```sh
git clone https://github.com/Nom-nom-hub/mach.git
cd mach
cargo build --release

./target/release/mach run examples/hello.mach
./target/release/mach run examples/fib.mach
./target/release/mach run examples/tour.mach
./target/release/mach run examples/word_count.mach examples/data/words.txt
```

Put the binary on your `PATH` if you like:

```sh
export PATH="$PWD/target/release:$PATH"
mach run examples/fizzbuzz.mach
```

Build a native binary that stays on disk:

```sh
mach build examples/hello.mach            # writes ./hello
mach build examples/hello.mach -o greet   # writes ./greet
./hello
```

CLI:

| Command | What it does |
| --- | --- |
| `mach run <file.mach> [args...]` | Compile to a temp binary, run it, delete the temp files. `args()` inside the program gets `[args...]`. |
| `mach build <file.mach> [-o name]` | Compile and leave a native binary. Default name is the file stem in the current directory. |
| `mach version` | Print the version. |
| `mach help` | Print usage. |

Environment variables:

| Variable | Effect |
| --- | --- |
| `CC` | C compiler to call (default: `clang`, then `gcc`, then `cc`). |
| `MACH_CFLAGS` | Extra flags added to the C compiler command line. |

Compile errors name the file and line:

```
$ mach run bad.mach
mach: bad.mach:line 1: operator `+` cannot be used on int and bool
```

Runtime errors print to stderr and exit with code 1:

```
runtime error: division by zero (line 3)
```

---

## Speed, measured

The claim is not a slogan here. Run it yourself:

```sh
python3 bench/bench.py --runs 5
```

The script generates the input file, builds each Mach program with `mach build`, checks that Mach and Python give the same result, and reports the best wall-clock time over 5 runs for each task. Both languages run the **same algorithm** on the same input. The Mach side is the compiled native binary; the Python side is `python3 script.py`. For the agent tool task it also checks that both versions print the same summary and write the same JSON data to the job file.

**These numbers come from one small shared cloud VM (2 vCPU).** Treat them as a rough guide, not a promise, and rerun the script on your own machine before you quote them.

Measured on December 28, 2026, on that Linux x86_64 cloud VM (2 vCPU), Rust 1.101.0, gcc 13.3.0, Python 3.12.3:

| Task | Mach | Python 3 | Speedup |
| --- | ---: | ---: | ---: |
| **Tight loop**: 20,000,000 iterations of `total += (i * 3) % 7` | 16.68 ms | 2,038.61 ms | **122.2x** |
| **String building**: 50,000 appends of `i` and `"\n"` into one string | 2.88 ms | 164.22 ms | **56.9x** |
| **File reading**: read a 20,000-line, 944 KB file, scan every byte, count lines/words/bytes | 6.30 ms | 149.17 ms | **23.7x** |
| **Agent tool**: read a JSON job file, run the shell command in it, update `attempts`/`status`/`last_exit`/`last_output`, write the JSON back | 0.94 ms | 86.32 ms | **91.6x** |
| **Startup**: hello world | 0.44 ms | 11.92 ms | 27.3x |

Other numbers from the same machine:

| Measurement | Time |
| --- | ---: |
| `mach run hello.mach` (Rust compile, C compile, run, cleanup) | 35.05 ms |
| `mach build hello.mach` (mostly the C compiler) | ~30 ms |
| Size of the built `hello` binary | 16,048 bytes |

Where the agent tool time goes (same run, best of 5):

| Part | Mach | Python 3 |
| --- | ---: | ---: |
| Total | 0.94 ms | 86.32 ms |
| Language startup (hello world) | 0.44 ms (46%) | 11.92 ms (14%) |
| Everything else (imports, JSON, file I/O, the shell command) | 0.50 ms | 74.40 ms |

- Both versions run the same shell command (`printf 'build ok\nline two\n'`) through the shell, so that cost is in both totals. It is small: `/bin/sh -c true` alone is about 0.45 ms on this machine.
- On this VM, `python3 -c pass` takes about 11.9 ms, but `python3 -c "import json, subprocess"` takes about 85 ms. So most of Python's time in the agent tool is importing `json` and `subprocess`, not doing the task. The Python script uses only the standard library and the plain `subprocess.run(..., shell=True, stdout=PIPE)` call; nothing in it was written to be slow. On a machine with a faster or warmer disk the Python number will be lower, so check the import cost before you quote 91.6x.
- Python wins one thing here, not time: its JSON output keeps insertion order, while Mach writes hash-table order. Both versions write the same JSON data (the script compares the parsed JSON, not the bytes), but the key order in the two files differs.
- On time, Python does not win any part of the agent tool task on this machine. Its startup share (14%) is lower than Mach's (46%) only because its total is much larger.
- The Mach agent tool time is under 1 ms, close to the noise of this VM (repeat runs gave 0.94 to 1.03 ms). Read the agent tool speedup as "about 80-90x", not as an exact figure.

How to read these numbers:

- `bench/tight_loop.*` is the pure compute case: integer arithmetic in a `while` loop. Mach's static types let the C compiler keep everything in registers, so the loop compiles to simple integer instructions.
- `bench/string_build.*` does one append per iteration. Mach grows the string in place when it is the only owner, the same idea as CPython's `+=` fast path, but without interpreter overhead.
- `bench/file_read.*` is a byte-by-byte scan written the same way in both languages. Python's C-level helpers (`str.split()`, `bytes.count()`) would close most of this gap; a Python program that uses those helpers is still usually several times slower than Mach, but the benchmark measures the loop, not the library call.
- `bench/agent_tool.*` is the small-tool case that v0.2 was built for, in the shape of `examples/agent_run.mach`: read a JSON job file, run the command stored in it with `run_cmd` / `subprocess.run(shell=True)`, change four fields, write the JSON back. The program does almost no compute, so this benchmark is mostly about language startup and library cost, not loop speed.
- Numbers depend on the machine, the compiler and the Python version, and the runs above vary by 10-20% with VM load. Rerun the script on your own box before you quote them.

The honest summary, from this one small test VM: on these tasks Mach v0.2 is **about 23x to 120x faster than Python 3**. A built Mach program starts in **under half a millisecond**, and `mach build` takes about 30 ms once. The tight loop, string building and file reading benchmarks are the same programs as in v0.1; the agent tool benchmark is new in v0.2 and uses `json_parse`, `json_write` and `run_cmd`. The agent tool result says as much about Python's module import cost on this VM as about Mach, so read the notes above before you rely on it.

---

## Examples

| File | What it shows | Run it |
| --- | --- | --- |
| `examples/hello.mach` | The smallest program. | `mach run examples/hello.mach` |
| `examples/fib.mach` | Recursion and functions. | `mach run examples/fib.mach` |
| `examples/fizzbuzz.mach` | `while`, `if`/`elif`/`else`, `%`. | `mach run examples/fizzbuzz.mach` |
| `examples/word_count.mach` | Read a file, scan characters, return a list. Like `wc`. | `mach run examples/word_count.mach examples/data/words.txt` |
| `examples/csv_total.mach` | Parse a CSV file by hand and sum one column. | `mach run examples/csv_total.mach examples/data/sales.csv 2` |
| `examples/bulk_render.mach` | Template replace over many files, writes `<file>.out`. | `mach run examples/bulk_render.mach examples/data/template.txt` |
| `examples/tour.mach` | A short tour of every v0.2 feature: `push`, index assignment, `split`/`join`, `break`/`continue`, maps with `in`/`keys`/`values`. | `mach run examples/tour.mach` |
| `examples/agent_run.mach` | **Agent tool**: read a JSON job file, run its shell command with `run_cmd`, change fields (`attempts`, `status`, `last_exit`, `last_output`), write the JSON back. | `mach run examples/agent_run.mach examples/data/job.json` |

`examples/data/job.json` is the job file for `agent_run.mach`:

```json
{
  "name": "build-report",
  "command": "printf 'build ok'",
  "attempts": 0,
  "status": "pending"
}
```

After one run it looks like this (key order follows the hash table, so the order can differ):

```json
{"command":"printf 'build ok'","last_exit":0,"status":"ok","name":"build-report","attempts":1,"last_output":"build ok"}
```

`agent_run.mach` is the whole tool: read a file, parse JSON, run a command, set fields, serialize, write the file back, print a one-line summary. Run it twice and `attempts` becomes 2. Point it at a file whose `command` is `exit 3` and the status becomes `failed` with `last_exit` 3.

About the "rename files" idea from the v0.1 wish list: there is still no `list_dir`, `rename` or `remove` builtin. In v0.2 a script can call those tools through `run_cmd` (for example `run_cmd("mv a.txt b.txt")`) and check the `code` field. A builtin directory listing is still a good candidate for a later round.

---

## Language reference (v0.2)

### A program

A `.mach` file is a list of top-level statements plus zero or more `fn` definitions. Top-level statements run in order as the body of `main`. Functions can only be defined at top level.

Comments start with `#` and run to the end of the line. Newlines and indentation do not matter; blocks use `{ }`. Statements are separated by newlines or by `{ }` blocks; a `;` is not a token.

### Types

Mach is statically typed, so the compiler can emit plain C types.

| Type | Meaning |
| --- | --- |
| `int` | 64-bit signed integer (`int64_t`) |
| `float` | 64-bit IEEE double (`double`) |
| `bool` | `true` or `false` |
| `str` | Byte string (UTF-8 text). `len` counts bytes. |
| `[T]` | List whose elements all have type `T`, for example `[int]` or `[str]` |
| `{str: T}` | Map from `str` keys to values of type `T`, for example `{str: int}` |
| `json` | A parsed or built JSON value (object, array, string, number, bool or null) |
| `void` | No value (only for function return types) |

`int` values convert to `float` automatically where a `float` is expected (function arguments, `return`, annotated `let`). There is no other implicit conversion.

`json` is the one dynamic type. Anything JSON-compatible (`int`, `float`, `bool`, `str`, `[T]`, `{str: V}`, `json`, and lists/maps built from those) converts to `json` automatically, and a `json` value converts to a concrete type where the concrete type is expected (annotated `let`, assignment, function argument, `return`). The conversion is checked at run time and stops with a runtime error on a mismatch:

```mach
let j = json_parse("{\"a\": 1, \"b\": \"two\"}")
let n: int = j["a"]        # ok
let s: str = j["a"]        # runtime error: expected a json string, found number
```

A `json` value has no static type inside, so arithmetic and comparisons on it are compile errors. Assign it to a typed variable first:

```mach
let prev: int = job["attempts"]
let next: int = prev + 1
```

### Bindings and assignment

```mach
let count = 10               # type inferred: int
let name = "Mach"            # str
let ratio = 1.5              # float
let empty: [int] = []        # annotation needed for an empty list
let mixed = [1, 2.5, 3]      # [float]: ints promote to float
let counts: {str: int} = {}  # annotation needed for an empty map
let flags = {"on": true}     # {str: bool}
let cfg = {"a": 1, "b": "x"} # error: map values must all have the same type
# let any: json = {"a": 1, "b": "x"}  # in a json context, mixed values are fine

count = count + 1            # assignment to an existing variable
```

- `let name = expr` creates a variable in the current block. A type annotation `let name: type = expr` is optional.
- A variable can be assigned again only with the same type (or an `int` into a `float` variable).
- A name cannot be declared twice in the same block. An inner block may shadow an outer name.
- Top-level variables are local to `main`. Functions cannot see them; use parameters instead.
- A map literal `{"k": v, ...}` builds a `{str: K}` map. All keys must be `str` and all values must have the same type. An empty map needs a type from context (`let m: {str: int} = {}`, a parameter, a return type, or a `json` context).
- In a `json` context (an annotated `let`, `return`, argument, or `json_write`), a list or map literal is a `json` value, so its elements may have mixed types: `let j: json = {"n": 1, "s": "x"}` and `let arr: json = [1, "two", true]`.

### Literals

- Integers: `0`, `42`, `1000000` (no underscores, no hex)
- Floats: `1.5`, `0.25`, `1.5e-3` (must have a decimal point)
- Booleans: `true`, `false`
- Strings: `"double quoted"` or `'single quoted'`. Escapes: `\n`, `\t`, `\r`, `\\`, `\"`, `\'`, `\0`.
- Lists: `[1, 2, 3]`, `["a", "b"]`, `[[1, 2], [3]]`. An empty list needs a type from context.
- Maps: `{"a": 1, "b": 2}`, `{"xs": [1, 2]}`. An empty map needs a type from context.
- There is no `null` literal in Mach. `null` exists only inside `json` values.

### Operators

From lowest to highest precedence:

| Operators | Types | Notes |
| --- | --- | --- |
| `or` | `bool`, `bool` → `bool` | Short-circuit. The right side runs only when needed. |
| `and` | `bool`, `bool` → `bool` | Short-circuit. |
| `not` | `bool` → `bool` | `not a == b` means `not (a == b)`. |
| `==` `!=` | same type on both sides | Numbers compare across `int`/`float`. Strings compare by bytes. Lists and maps cannot be compared. |
| `in` | `str` in `{str: T}` or `str` in `json` → `bool` | Key membership. At the same level as `==`. |
| `<` `<=` `>` `>=` | numbers, or `str` with `str` → `bool` | String order is byte order. |
| `+` `-` | `int`+`int`→`int`, mixed numbers→`float` | `+` with a `str` on either side joins strings (see below). `-` is numbers only. |
| `*` `/` `%` | numbers; `%` is `int` only | `int / int` is an `int` rounded toward zero. Use a float (`7 / 2.0`) for a fractional result. |
| unary `-` | `int` or `float` | |

Details worth knowing:

- **String join and conversion.** `+` joins when either side is a `str`. The other side is converted automatically:
  `"n=" + 5` → `"n=5"`, `"ok=" + true` → `"ok=true"`, `1.5 + "s"` → `"1.5s"`.
  Floats print with up to 15 significant digits (`%.15g`).
- **Integer division and modulo by zero** stop the program with a runtime error.
- **Float division by zero** follows C: it gives `inf` or `nan`, no error.
- `%` works on `int` only, and takes the sign of the left side (`-7 % 3 == -1`).
- Comparisons do not chain; write `a < b and b < c`.
- Conditions in `if`, `while` and `not` must be `bool`. There is no truthiness.
- `json` values take part in no operator except `in` (right side), `[]` and `len`. Assign to a typed variable first.

### Strings

```mach
let s = "hello"
print(len(s))        # 5
print(s[0])          # h      (a one-character string)
print(s[4])          # o
print(s + "!" + 3)   # hello!3
print(s < "help")    # true
```

- Indexing returns a new one-character `str`; the index must be an `int`.
- Negative indexes and out-of-range indexes are runtime errors.
- Strings are immutable values. `a = a + b` is the way to build one, and it is fast: when Mach knows the left string has no other owner, it appends in place.
- Characters are bytes. Indexing a non-ASCII string gives one byte, not one Unicode code point.
- `split(s, sep)` returns `[str]`. `join(list, sep)` joins a `[str]` with `sep`. Both are in the builtins table below.

### Lists

```mach
let xs = [10, 20, 30]
print(len(xs), xs[0], xs[2])   # 3 10 30

push(xs, 40)                   # xs is now [10, 20, 30, 40]
xs[1] = 99                     # xs is now [10, 99, 30, 40]
print(len(xs), xs[1], xs[3])   # 4 99 40

let total = 0
for x in xs {
    total = total + x
}
print(total)                   # 179
```

- `xs[i]` reads element `i`; `xs[i] = v` writes it. `i` must be an `int`, and `v` must have the element type. Out-of-range and negative indexes are runtime errors (for reads and writes).
- `push(xs, v)` adds `v` to the end. It returns nothing (a `push` call cannot be used as a value or printed). `v` must have the element type.
- Lists can hold `int`, `float`, `bool`, `str`, other lists, maps or `json`. `[1, 2.5]` is a `[float]`.
- **Lists are reference values.** `let alias = xs` makes a second name for the same list: `push(alias, 5)` or `alias[0] = 1` changes `xs` too. The same holds for a list passed to a function, and for nested lists: `let row = grid[0]; row[0] = 9` changes `grid[0][0]`.
- Lists cannot be printed with `print` (`print([1, 2])` is a compile error). Print elements or a summary instead.
- There is no `pop` or remove in v0.2.

### Maps

```mach
let counts: {str: int} = {}
for w in split("a b a c a b", " ") {
    if w in counts {
        counts[w] = counts[w] + 1
    } else {
        counts[w] = 1
    }
}
print(len(counts), counts["a"], counts["b"], counts["c"])  # 3 3 2 1
print("a" in counts, "z" in counts)                        # true false

let keys_ = keys(counts)      # [str], one key per entry
let vals = values(counts)     # [int], one value per entry
print(len(keys_), len(vals))  # 3 3

let total = 0
for k in keys(counts) {
    total = total + counts[k]
}
print(total)                  # 6
```

- Type: `{str: T}`. Keys are `str`, values are all `T`. A literal `{"a": 1, "b": 2}` infers `{str: int}`.
- `m[k]` reads, `m[k] = v` writes (adds the key if it is new). Reading a key that is not there is a runtime error: `runtime error: key not found: z (line 2)`. Test with `k in m` first, or write the key.
- `k in m` tests key membership and never errors.
- `len(m)` is the number of entries.
- `keys(m)` returns a new `[str]` list of keys; `values(m)` returns a new `[T]` list of values. The order of both lists matches each other, but it is the hash table order, not insertion order and not sorted; do not depend on it.
- There is no direct `for k in m`; the compiler says: for a map use `for k in keys(m)` or `for v in values(m)`.
- **Maps are reference values**, like lists: `let alias = m; alias["x"] = 1` changes `m`, and a map passed to a function can be changed by that function.
- No `remove`/`delete` in v0.2.
- One index level at a time: `j["a"]["b"] = 1` is a compile error (nested index assignment is not supported). Do `let inner = j["a"]; inner["b"] = 1`. Reading `j["a"]["b"]` is fine.
- Maps cannot be printed with `print` (`print(m)` is a compile error; the message suggests `json_write`). They cannot be compared with `==`.

### JSON

`json_parse(text)` turns JSON text into a `json` value; `json_write(value)` turns a JSON-compatible Mach value into compact JSON text.

```mach
let cfg = json_parse("{\"name\": \"mach\", \"tags\": [\"fast\", \"small\"], \"nothing\": null}")

let name: str = cfg["name"]          # mach
let tags = cfg["tags"]               # json array
print(len(tags), tags[0])            # 2 "fast"   (print shows null and strings as JSON)
print(cfg["nothing"])                # null

cfg["version"] = 2                   # add a field
tags[1] = "tiny"                     # json array index assignment
print(json_write(cfg["name"]))       # "mach"
let text = json_write(cfg)           # compact JSON text
let again = json_parse(text)         # a fresh, independent copy
```

What a `json` value supports:

| Operation | Notes |
| --- | --- |
| `j["key"]` | Object field. Runtime error if `j` is not an object, or if the key is missing. |
| `j[i]` | Array element; `i` is an `int`. Runtime error if `j` is not an array or `i` is out of range/negative. |
| `j["key"] = v`, `j[i] = v` | Set a field or element. `v` is any JSON-compatible value and is converted to `json` (copied). |
| `j[k]` where `k` is `str` | On an array this is a runtime error (`expected a json object, found array`). `j[int]` on an object is a compile error. |
| `"key" in j` | `true` if `j` is an object with that key. `false` for a non-object `j` (no error). |
| `len(j)` | Bytes of a string, elements of an array, or fields of an object. Runtime error for a number, bool or null. |
| `keys(j)` | `[str]` of object keys. Runtime error on a non-object. |
| `values(j)` | `json` array of the object values. Runtime error on a non-object. |
| `for x in j` | Walks an array; `x` is a `json` element. Runtime error on a non-array. |
| `print(j)` | Prints the JSON text of the value. |
| `json_write(j)` | Returns the JSON text as a `str`. |
| `let n: int = j`, `let s: str = j`, `let xs: [int] = j`, `let m: {str: str} = j` | Converts to a concrete type; runtime error if the shape does not match (`expected a json integer, found string`). |

Rules and limits:

- Parsed values are copied when converted to a concrete type, and when written to a `json` slot (`cfg["config"] = cfg["tags"]` stores a copy, not an alias). `let same = cfg` is the same value (aliasing works on `json` variables), and `let arr = cfg["tags"]; arr[0] = "x"` changes `cfg["tags"][0]`.
- Parsed JSON is strict: no comments, no trailing commas, no single quotes, no leading `+`, no unquoted keys. Strings accept `\" \\ \/ \b \f \n \r \t \uXXXX` including surrogate pairs. Numbers outside the `int` range become floats. Duplicate object keys: the last one wins. Nesting deeper than 256 levels is a runtime error.
- `json_write` output is compact (no spaces, no newlines). Object key order follows the hash table, not insertion order. Floats print with up to 15 significant digits; `inf` and `nan` are runtime errors. `json_write` accepts any JSON-compatible value, not only `json`: `json_write(42)`, `json_write([1, "two", true])`, `json_write({"a": 1})` all work (a list or map given directly to `json_write` is treated as `json`, so its elements may be mixed).
- There is no `null` literal. A missing field is a runtime error, not `null`; a field that is `null` converts to nothing concrete, so only read it as `json`.

### Shell commands: `run_cmd`

```mach
let r = run_cmd("printf 'hello'")
let code: int = r["code"]      # 0
let out: str = r["out"]        # hello
print(code, len(out))          # 0 5
```

- `run_cmd(cmd: str) -> {str: json}` runs `cmd` with the system shell (`/bin/sh -c` on POSIX, `cmd /C` on Windows).
- The result map has exactly two keys: `"code"` (an `int`: the exit code; on POSIX a command killed by a signal gives 128 + signal number) and `"out"` (a `str`: everything the command wrote to standard output, as-is, including trailing newlines). An empty output is `""`.
- Standard error is **not** captured; it goes to the program's own stderr. Only stdout is in `"out"`.
- If the shell itself cannot be started, the program stops with a runtime error.
- The result is a JSON map, so read the fields as typed values first (`let code: int = r["code"]`). `json_write(r)` gives `{"code":0,"out":"hello"}`.
- There is no timeout, no working-directory argument and no way to pass stdin. Use shell syntax inside `cmd` for those (`cd dir && ...`, `... < file`).

### Control flow

```mach
if n < 0 {
    print("negative")
} elif n == 0 {
    print("zero")
} else {
    print("positive")
}

let i = 0
while i < 10 {
    i = i + 1
    if i % 2 == 0 { continue }
    if i > 7 { break }
}

for word in ["a", "b"] {
    print(word)
}
```

- `if` / `elif` / `else`, `while`, and `for name in list`.
- `for` works on lists and on `json` arrays. It does not work on strings or maps.
- `break` leaves the innermost enclosing `while` or `for`; `continue` starts its next round. Both are compile errors outside a loop. They work inside nested loops and inside `if` blocks in a loop; for a `for` loop over a list, `break`/`continue` release the loop's own references correctly.
- In v0.2 there is still no `for i in 0..n` range syntax.

### Functions

```mach
fn add(a: int, b: int) -> int {
    return a + b
}

fn greet(name: str) {
    print("hello", name)      # no `->` means void
}

fn total(xs: [int]) -> int {
    let sum = 0
    for x in xs {
        sum = sum + x
    }
    return sum
}

fn bump(m: {str: int}) {
    m["n"] = m["n"] + 1      # changes the caller's map
}
```

- Parameter types and the return type are required (the return type may be omitted for a void function).
- Functions may be defined in any order and may call themselves or each other.
- A non-void function must return a value on every path; the checker verifies this.
- `return` with no value is allowed only in a void function.
- `int`, `float`, `bool` and `str` are passed by value. Lists, maps and `json` values are reference-counted handles, so passing them is cheap and changes made through the handle are visible to the caller. Strings stay immutable: `s + "!"` inside a function does not change the caller's string.
- There are no globals or closures in v0.2.

### Builtins (the whole std)

| Builtin | Signature | Notes |
| --- | --- | --- |
| `print` | `print(values...)` | Prints each value separated by one space, then a newline. Works for `int`, `float`, `bool`, `str` and `json` (as JSON text). `print()` prints a blank line. Lists and maps are rejected at compile time. |
| `len` | `len(x) -> int` | Bytes in a `str`, elements in a list or `json` array, fields in a map or `json` object. |
| `read_file` | `read_file(path: str) -> str` | Reads the whole file as bytes. Runtime error if it cannot be opened. |
| `write_file` | `write_file(path: str, content: str) -> int` | Writes the whole string to the file (overwrites). Returns the number of bytes written. Runtime error on failure. |
| `args` | `args() -> [str]` | The program arguments after the script/binary name. For `mach run prog.mach a b`, `args()` is `["a", "b"]`. |
| `push` | `push(list: [T], value: T)` | Appends `value` to the list. No return value. |
| `split` | `split(text: str, sep: str) -> [str]` | Splits `text` on every occurrence of the non-empty `sep`. `split("", ",")` is `[""]`; a leading, trailing or doubled separator gives an empty string element. Empty `sep` is a runtime error. No regex, no max-split argument. |
| `join` | `join(parts: [str], sep: str) -> str` | Joins a `[str]` with `sep`. `join([], ",")` is `""`. |
| `keys` | `keys(map: {str: T}) -> [str]`, `keys(j: json) -> [str]` | New list of keys. Order is hash-table order. On `json`, a non-object is a runtime error. |
| `values` | `values(map: {str: T}) -> [T]`, `values(j: json) -> json` | New list of values, in the same order as `keys`. On `json`, gives a JSON array; a non-object is a runtime error. |
| `json_parse` | `json_parse(text: str) -> json` | Parses strict JSON. Runtime error on bad syntax or nesting over 256. |
| `json_write` | `json_write(value) -> str` | Compact JSON text of any JSON-compatible value (or a `json` value). |
| `run_cmd` | `run_cmd(cmd: str) -> {str: json}` | Runs `cmd` with the shell. Result keys: `"code"` (`int`) and `"out"` (`str`, stdout). stderr is inherited. |

That is all of them: 13 builtins. Builtin names cannot be redefined. There is no `env`, no number parser, no `sort`, no `pop`, no `remove`, no regex, no network builtin.

### Memory model

No tracing garbage collector, no manual `free`.

- Strings, lists, maps and `json` values are heap objects with a reference count. They are freed as soon as the last reference goes away, including on `break`/`continue`, on `return`, and on block exit.
- Loading a variable adds a reference; assignment and block exit drop the old reference. `let alias = xs` adds a second reference to the same list, map or `json` value; the object lives until both names are gone.
- String concatenation reuses the left buffer in place when its reference count is 1, which is why building a string in a loop is fast. Aliased strings are copied instead, so `let b = a; a = a + "!"` leaves `b` unchanged.
- A map owns its keys and its values. `m[k] = v` releases the old value and retains the new one. Growing the hash table rehashes entries without copying keys or values. `keys(m)` and `values(m)` build fresh lists that own fresh references.
- A `json` value is a tree that owns its children; a `json` array or object element that is fetched stays owned by the tree and is returned as a new reference to the same node, so `let arr = cfg["tags"]; arr[0] = "x"` changes the parent. Conversion between `json` and concrete types copies.
- A value cannot contain itself in v0.2: list, map and `json` types are finite and acyclic, and conversion into a `json` slot copies, so reference cycles cannot form and simple reference counting reclaims everything. (If a future round adds `json` slots that alias, this needs a cycle collector or a rule against cycles.)
- String literals live for the whole program.
- `run_cmd` captures the child's output in a temporary buffer and copies it into a fresh Mach string.

---

## Not in v0.2

Kept out on purpose so the round stays small:

- No `remove`/`delete`/`pop` on maps or lists, no `sort`, no `find`/`replace` on strings, no regex, no number parsing from text.
- No direct `for k in map`; use `keys(m)` or `values(m)`. No `for i in 0..n`.
- No `null` literal in Mach, no `json` arithmetic or comparison operators, no nested index assignment (`a["b"]["c"] = v`).
- No `env`, `exit`, `clock`/time, random, or directory listing / rename / delete builtins. `run_cmd` can call the shell for those.
- No closures, globals, modules, or imports.
- No sockets or HTTP client.
- No Windows CI job: the code has Windows path and process support, but GitHub's Windows runners do not ship `clang`/`gcc`, and the compiler driver only knows those two. The tests that run shell commands are skipped on Windows.

---

## How it works

```
source .mach
   │  src/lexer.rs      tokens
   │  src/parser.rs     AST (src/ast.rs)
   │  src/checker.rs    static types filled into the AST
   │  src/codegen.rs    C source, with src/runtime.c embedded
   ▼
/tmp/mach-*/mach_prog.c
   │  clang / gcc  -O3 -std=c11
   ▼
native binary  (temp binary for `run`, kept file for `build`)
```

- `src/runtime.c` is `include_str!`-ed into the compiler and written into every generated C file. It holds the reference-counted string, list, map and JSON code, printing, file I/O, argument handling and `run_cmd`.
- Generated C uses plain native types (`int64_t`, `double`, `bool`, `TkStr*`, `TkList*`, `TkMap*`, `TkJson*`) because the checker already knows every type. There is no boxed value representation, so arithmetic loops compile to the same instructions a C programmer would get.
- `TkMap` is a small open-addressing hash table (FNV-1a hash, grows at 70% load, keys and values reference counted).
- A `json` value is `TkJson`, a tagged tree node: null, bool, int, float (number), string, array or object. Array and object nodes reuse the `TkMap`/list storage. `json_parse` is a small hand-written recursive-descent parser; `json_write` is a small recursive writer with string escaping.
- `json` ↔ concrete conversion is driven by generated `TkTypeDesc` descriptors (one static struct per distinct type used in a conversion), so the runtime walks the value and the C compiler optimizes the descriptor access away.
- `mach run` compiles into a fresh temp directory and removes it after the program exits. `mach build` removes only its temp C file.

Project layout:

```
src/           compiler (Rust) + runtime.c
examples/      sample programs and small data files
tests/lang.rs  end-to-end tests (compile and run with the real binary)
tests/cases/   NAME.mach -> expected output NAME.out
bench/         benchmark scripts (Mach and Python versions) and bench.py
.github/       CI workflow (Linux and macOS)
```

---

## Tests

```sh
cargo test --release
```

The suite has 25 end-to-end tests that run the real `mach` binary:

- 8 language cases in `tests/cases/` (arithmetic, strings, lists, control flow, functions, scope, empty program, comments only) compared against expected output; unchanged from v0.1
- builtins and `args`, including file write/read round trips and arguments with spaces and UTF-8
- string aliasing and a stress program that builds thousands of strings, lists and nested lists inside functions and loops
- 93 compile-error cases: the 51 v0.1 cases plus 42 v0.2 cases (bad map keys and value types, list/map/json index types, `break`/`continue` outside a loop, wrong arity and argument types for the new builtins, `for` on a map, `print` on a map, `in` misuse, json operators, nested index assignment)
- runtime errors (division by zero, modulo by zero, list and string bounds, missing files, bad write paths) plus 19 v0.2 cases (missing map/json key, bad json syntax, json type mismatches, json index bounds, `len` on a scalar json, empty `split` separator, list index assignment bounds) with exit code 1 and line numbers
- v0.2 behavior tests: `v02_lists_strings_control`, `v02_maps`, `v02_json`, `v02_run_cmd` (skipped on Windows)
- CLI behavior (`version`, `help`, usage errors, `build` default and `-o` output names, compile error exit codes)
- every example in `examples/` with its expected output, including `tour.mach` and `agent_run.mach` (the job runner is run on a temp copy of `job.json`: success, a second run that increments `attempts`, a failing command, and the usage message)

During development the v0.2 feature stress program was also compiled with `-fsanitize=address,undefined` and run with leak detection on: no memory errors and no leaks. The generated C for the new examples compiles with no warnings under gcc `-Wall -Wextra`.

CI (`.github/workflows/ci.yml`) has two jobs:

- `Test (ubuntu-latest)` runs `cargo build --release`, `cargo test --release`, one example, and the benchmark smoke test (`python3 bench/bench.py --runs 1`, which includes the agent tool). **This job gates pull requests.**
- `Test (macos-latest, manual)` runs the build, the tests and the example on macOS, but only when started by hand (Actions -> CI -> Run workflow). The hosted macOS runner was not available for the v0.1 run on `ee82f08`: that job sat in the queue for 15 minutes, never got a runner, and was cancelled, which failed the whole run even though the Ubuntu job passed. So macOS does not gate pull requests.

---

## License

MIT. See [LICENSE](LICENSE).
