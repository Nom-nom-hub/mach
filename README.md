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

Mach is written in Rust. The compiler has a lexer, a parser, a static type checker and a C code generator. It emits C and calls the system C compiler (`clang`, or `gcc` when `clang` is missing) with `-O3`. That is how v0.1 gets C speed without hand-written machine code.

**Status: v0.1.** The surface is deliberately small. Three new features per round, not thirty.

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

The script generates the input file, builds each Mach program with `mach build`, checks that Mach and Python print the same result, and reports the best wall-clock time over 5 runs for each task. Both languages run the **same algorithm** on the same input. The Mach side is the compiled native binary; the Python side is `python3 script.py`.

Measured on December 28, 2026, on a Linux x86_64 cloud VM (2 vCPU), Rust 1.101.0, gcc 13.3.0, Python 3.12.3:

| Task | Mach | Python 3 | Speedup |
| --- | ---: | ---: | ---: |
| **Tight loop**: 20,000,000 iterations of `total += (i * 3) % 7` | 16.60 ms | 2,235.90 ms | **134.7x** |
| **String building**: 50,000 appends of `i` and `"\n"` into one string | 3.91 ms | 188.74 ms | **48.3x** |
| **File reading**: read a 20,000-line, 944 KB file, scan every byte, count lines/words/bytes | 6.78 ms | 179.09 ms | **26.4x** |
| **Startup**: hello world | 0.29 ms | 10.95 ms | 38.4x |

Other numbers from the same machine:

| Measurement | Time |
| --- | ---: |
| `mach run bench/hello.mach` (Rust compile, C compile, run, cleanup) | 26.90 ms |
| `mach build bench/hello.mach` (mostly the C compiler) | ~30 ms |
| Size of the built `hello` binary | 16,048 bytes |

How to read these numbers:

- `bench/tight_loop.*` is the pure compute case: integer arithmetic in a `while` loop. Mach's static types let the C compiler keep everything in registers, so the loop compiles to simple integer instructions.
- `bench/string_build.*` does one append per iteration. Mach grows the string in place when it is the only owner, the same idea as CPython's `+=` fast path, but without interpreter overhead. This is 48x, not 135x, because CPython's `+=` is already well optimized.
- `bench/file_read.*` is a byte-by-byte scan written the same way in both languages. Python's C-level helpers (`str.split()`, `bytes.count()`) would close most of this gap; a Python program that uses those helpers is still usually several times slower than Mach, but the benchmark measures the loop, not the library call.
- Numbers depend on the machine, the compiler and the Python version. Rerun the script on your own box before you quote them.

The honest summary: on these tasks Mach v0.1 is **26x to 135x faster than Python 3**, starts in **about a third of a millisecond**, and `mach build` takes about 30 ms once.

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

About the two example ideas that were on the wish list:

- **Rename files** does not fit in v0.1. The std has no directory listing and no rename or delete builtin, so a program cannot discover files or move them. `bulk_render.mach` covers the "batch process files" shape that does fit (read, transform, write), and a shell loop can call a `mach build` binary on each file.
- **Tiny HTTP GET** does not fit in v0.1 either. There is no socket or network builtin, and `read_file` only opens local files.

Both are good candidates for a later round, as long as the std stays small.

---

## Language reference (v0.1)

### A program

A `.mach` file is a list of top-level statements plus zero or more `fn` definitions. Top-level statements run in order as the body of `main`. Functions can only be defined at top level.

Comments start with `#` and run to the end of the line. Newlines and indentation do not matter; blocks use `{ }`.

### Types

Mach is statically typed, so the compiler can emit plain C types.

| Type | Meaning |
| --- | --- |
| `int` | 64-bit signed integer (`int64_t`) |
| `float` | 64-bit IEEE double (`double`) |
| `bool` | `true` or `false` |
| `str` | Byte string (UTF-8 text). `len` counts bytes. |
| `[T]` | List whose elements all have type `T`, for example `[int]` or `[str]` |
| `void` | No value (only for function return types) |

`int` values convert to `float` automatically where a `float` is expected (function arguments, `return`, annotated `let`). There is no other implicit conversion.

### Bindings and assignment

```mach
let count = 10               # type inferred: int
let name = "Mach"            # str
let ratio = 1.5              # float
let empty: [int] = []        # annotation needed for an empty list
let mixed = [1, 2.5, 3]      # [float]: ints promote to float

count = count + 1            # assignment to an existing variable
```

- `let name = expr` creates a variable in the current block. A type annotation `let name: type = expr` is optional.
- A variable can be assigned again only with the same type (or an `int` into a `float` variable).
- A name cannot be declared twice in the same block. An inner block may shadow an outer name.
- Top-level variables are local to `main`. Functions cannot see them; use parameters instead.

### Literals

- Integers: `0`, `42`, `1000000` (no underscores, no hex in v0.1)
- Floats: `1.5`, `0.25`, `1.5e-3` (must have a decimal point)
- Booleans: `true`, `false`
- Strings: `"double quoted"` or `'single quoted'`. Escapes: `\n`, `\t`, `\r`, `\\`, `\"`, `\'`, `\0`.
- Lists: `[1, 2, 3]`, `["a", "b"]`, `[[1, 2], [3]]`. An empty list needs a type from context (`let xs: [int] = []`, a function parameter, or a return type).

### Operators

From lowest to highest precedence:

| Operators | Types | Notes |
| --- | --- | --- |
| `or` | `bool`, `bool` → `bool` | Short-circuit. The right side runs only when needed. |
| `and` | `bool`, `bool` → `bool` | Short-circuit. |
| `not` | `bool` → `bool` | `not a == b` means `not (a == b)`. |
| `==` `!=` | same type on both sides | Numbers compare across `int`/`float`. Strings compare by bytes. Lists cannot be compared. |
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
- Conditions in `if` and `while` must be `bool`. There is no truthiness.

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

### Lists

```mach
let xs = [10, 20, 30]
print(len(xs), xs[0], xs[2])   # 3 10 30

let total = 0
for x in xs {
    total = total + x
}
print(total)                   # 60
```

- `xs[i]` reads element `i`; out-of-range is a runtime error. Negative indexes are errors too.
- Lists can hold `int`, `float`, `bool`, `str` or other lists. `[1, 2.5]` is a `[float]`.
- Lists cannot be printed in v0.1 (`print([1, 2])` is a compile error). Print elements or summaries instead.
- Lists have fixed length in v0.1: there is no `push`, and `xs[i] = v` is not supported yet.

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
}

for word in ["a", "b"] {
    print(word)
}
```

- `if` / `elif` / `else`, `while`, and `for name in list`.
- `for` works on lists only (not on strings).
- There is no `break` or `continue` in v0.1. Use a flag or restructure the loop.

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
```

- Parameter types and the return type are required (the return type may be omitted for a void function).
- Functions may be defined in any order and may call themselves or each other.
- A non-void function must return a value on every path; the checker verifies this.
- `return` with no value is allowed only in a void function.
- Arguments are passed by value. Strings and lists are reference counted internally, so passing them is cheap; there are no globals or closures in v0.1.

### Builtins (the whole std)

| Builtin | Signature | Notes |
| --- | --- | --- |
| `print` | `print(values...)` | Prints each value separated by one space, then a newline. Works for `int`, `float`, `bool`, `str`. `print()` prints a blank line. Lists are rejected at compile time. |
| `len` | `len(x: str) -> int` or `len(x: [T]) -> int` | Number of bytes in a string, or elements in a list. |
| `read_file` | `read_file(path: str) -> str` | Reads the whole file as bytes. Runtime error if it cannot be opened. |
| `write_file` | `write_file(path: str, content: str) -> int` | Writes the whole string to the file (overwrites). Returns the number of bytes written. Runtime error on failure. |
| `args` | `args() -> [str]` | The program arguments after the script/binary name. For `mach run prog.mach a b`, `args()` is `["a", "b"]`. |

That is all of them. Builtin names cannot be redefined.

### Memory model

No tracing garbage collector, no manual `free`.

- Strings and lists are heap objects with a reference count. They are freed as soon as the last reference goes away.
- Loading a string/list variable adds a reference; assignment and block exit drop the old reference.
- String concatenation reuses the left buffer in place when its reference count is 1, which is why building a string in a loop is fast. Aliased strings are copied instead, so `let b = a; a = a + "!"` leaves `b` unchanged.
- String literals live for the whole program.
- In v0.1 there is no way to mutate a list after creation, so reference cycles cannot form and simple reference counting reclaims everything.

---

## Not in v0.1

Kept out on purpose so the first round stays small and works:

- No `dict`/hash maps, sets, tuples, or structs.
- No `break`/`continue`, no `for i in 0..n` range syntax.
- No list mutation (`push`, `pop`, `xs[i] = v`), no `split`/`join`/`find`, no string-to-number builtin.
- No closures, globals, modules, or imports.
- No file rename/delete/list-directory builtin, no sockets.
- No Windows CI job: the code has Windows path support, but GitHub's Windows runners do not ship `clang`/`gcc`, and the compiler driver only knows those two.

The obvious next round, in rough order of usefulness: `break`/`continue`, list `push` and index assignment, `split`/`join`, a number parser, and `list_dir`/`rename`/`remove` for file scripts.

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

- `src/runtime.c` is `include_str!`-ed into the compiler and written into every generated C file. It holds the reference-counted string and list code, printing, file I/O and argument handling.
- Generated C uses plain native types (`int64_t`, `double`, `bool`, `TkStr*`, `TkList*`) because the checker already knows every type. There is no boxed value representation, so arithmetic loops compile to the same instructions a C programmer would get.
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

The suite has 17 end-to-end tests that run the real `mach` binary:

- 8 language cases in `tests/cases/` (arithmetic, strings, lists, control flow, functions, scope, empty program, comments only) compared against expected output
- builtins and `args`, including file write/read round trips and arguments with spaces and UTF-8
- string aliasing and a stress program that builds thousands of strings, lists and nested lists inside functions and loops
- 51 compile-error cases (type errors, syntax errors, lexer errors, bad arity, missing returns, misuse of builtins)
- runtime errors (division by zero, modulo by zero, list and string bounds, missing files, bad write paths) with exit code 1 and line numbers
- CLI behavior (`version`, `help`, usage errors, `build` default and `-o` output names, compile error exit codes)
- every example in `examples/` with its expected output

During development the stress program was also compiled with `-fsanitize=address,undefined` and run with leak detection on: no memory errors and no leaks. The generated C also compiles with no warnings under gcc `-Wall -Wextra`.

CI runs `cargo build --release`, `cargo test --release`, one example, and a one-run benchmark smoke test on Ubuntu and macOS (`.github/workflows/ci.yml`).

---

## License

MIT. See [LICENSE](LICENSE).
