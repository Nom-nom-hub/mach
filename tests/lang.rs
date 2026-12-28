//! End-to-end tests: compile and run Mach programs with the real `mach` binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn mach() -> &'static str {
    env!("CARGO_BIN_EXE_mach")
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn exe_suffix() -> &'static str {
    if cfg!(windows) {
        ".exe"
    } else {
        ""
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "mach-it-{}-{}-{}",
        std::process::id(),
        tag,
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_prog(dir: &Path, name: &str, src: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, src).unwrap();
    p
}

/// Compile and run `src` with `mach run`, in a fresh temporary directory.
fn run_src(tag: &str, src: &str, args: &[&str]) -> Output {
    let dir = temp_dir(tag);
    let path = write_prog(&dir, "prog.mach", src);
    let out = Command::new(mach())
        .arg("run")
        .arg(&path)
        .args(args)
        .output()
        .expect("failed to start mach");
    let _ = fs::remove_dir_all(&dir);
    out
}

fn stdout_of(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn stderr_of(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

fn assert_ok(out: &Output, what: &str) {
    assert!(
        out.status.success(),
        "{} failed with status {:?}\nstdout:\n{}\nstderr:\n{}",
        what,
        out.status.code(),
        stdout_of(out),
        stderr_of(out)
    );
}

fn expect_compile_error(src: &str, needle: &str) {
    let out = run_src("compile-err", src, &[]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "expected compile error {:?} for:\n{}\nstdout:\n{}",
        needle,
        src,
        stdout_of(&out)
    );
    let err = stderr_of(&out);
    assert!(
        err.contains(needle),
        "expected error containing {:?}, got:\n{}",
        needle,
        err
    );
    assert!(
        err.contains("prog.mach:line "),
        "error should name the file and line, got:\n{}",
        err
    );
    assert_eq!(stdout_of(&out), "", "a program with a compile error must not run");
}

fn expect_runtime_error(src: &str, needle: &str) -> Output {
    let out = run_src("runtime-err", src, &[]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "expected runtime error {:?} for:\n{}\nstderr:\n{}",
        needle,
        src,
        stderr_of(&out)
    );
    let err = stderr_of(&out);
    assert!(
        err.contains("runtime error:") && err.contains(needle),
        "expected runtime error containing {:?}, got:\n{}",
        needle,
        err
    );
    out
}

// ---------------------------------------------------------------------------
// Language cases: tests/cases/NAME.mach must print tests/cases/NAME.out.
// ---------------------------------------------------------------------------

#[test]
fn language_cases() {
    let dir = repo().join("tests").join("cases");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".mach"))
        .collect();
    names.sort();
    assert!(names.len() >= 5, "expected several test cases");
    for name in names {
        let src = fs::read_to_string(dir.join(&name)).unwrap();
        let expected = fs::read_to_string(dir.join(name.replace(".mach", ".out"))).unwrap();
        let out = run_src("case", &src, &[]);
        assert_ok(&out, &name);
        assert_eq!(stdout_of(&out), expected, "wrong output for {}", name);
        assert_eq!(stderr_of(&out), "", "unexpected stderr for {}", name);
    }
}

// ---------------------------------------------------------------------------
// Builtins and command-line arguments
// ---------------------------------------------------------------------------

#[test]
fn builtins_args_read_write() {
    let dir = temp_dir("builtins");
    let path = dir.join("out.txt");
    let path_str = path.to_str().unwrap();
    let src = r#"
let a = args()
print(len(a), a[0], a[1])
let n = write_file(a[2], "hello " + a[1] + "\n")
let back = read_file(a[2])
print(n, len(back), back == "hello " + a[1] + "\n")
print(back[6], back[7], len(back) == 10)
"#;
    let out = run_src("builtins", src, &["one", "two", path_str]);
    assert_ok(&out, "builtins");
    assert_eq!(stdout_of(&out), "3 one two\n10 10 true\nt w true\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), "hello two\n");

    let out = run_src("noargs", "print(len(args()))\n", &[]);
    assert_ok(&out, "noargs");
    assert_eq!(stdout_of(&out), "0\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn args_with_spaces_and_unicode() {
    let out = run_src(
        "args",
        "let a = args()\nprint(a[0], a[1], len(a[1]))\nfor x in a { print(x) }\n",
        &["hello world", "héllo"],
    );
    assert_ok(&out, "args");
    // "héllo" is 6 bytes in UTF-8 and 5 characters. len() counts bytes, like C.
    assert_eq!(stdout_of(&out), "hello world héllo 6\nhello world\nhéllo\n");
}

#[test]
fn string_append_keeps_aliases_intact() {
    let src = r#"
let a = "hi"
let b = a
a = a + "!"
print(a, b)
let c = "x"
c = c + c
print(c)
let d = "ab"
d = d + d + d
print(d, len(d))
let e = "hello"
e = "y" + e
print(e)
"#;
    let out = run_src("alias", src, &[]);
    assert_ok(&out, "alias");
    assert_eq!(stdout_of(&out), "hi! hi\nxx\nababab 6\nyhello\n");
}

#[test]
fn deep_recursion_and_strings_do_not_corrupt_memory() {
    let src = r#"
fn rep(s: str, n: int) -> str {
    let out = ""
    let i = 0
    while i < n {
        out = out + s
        i = i + 1
    }
    return out
}
fn build(n: int) -> str {
    let s = ""
    let i = 0
    while i < n {
        s = s + i + ","
        if i % 3 == 0 {
            s = s + "abc" + [1, 2, 3][1]
        }
        i = i + 1
    }
    return s
}
let a = build(100)
let total = 0
let i = 0
while i < 200 {
    let t = build(10)
    total = total + len(t)
    i = i + 1
}
print(len(a), total, len(rep("xy", 500)), len(rep("", 100)))
"#;
    let out = run_src("stress", src, &[]);
    assert_ok(&out, "stress");
    assert_eq!(stdout_of(&out), "426 7200 1000 0\n");
}

// ---------------------------------------------------------------------------
// Compile errors
// ---------------------------------------------------------------------------

#[test]
fn compile_errors() {
    let cases: &[(&str, &str)] = &[
        ("let x = 1 + true", "operator `+` cannot be used on int and bool"),
        ("print(y)", "undefined variable `y`"),
        ("x = 1", "undefined variable `x` (define it with `let` first)"),
        ("let x = 1\nx = \"s\"", "cannot assign a value of type str to `x` of type int"),
        ("let x = 1\nlet x = 2", "variable `x` is already defined in this scope"),
        ("fn f() { }\nfn f() { }", "function `f` is already defined"),
        ("fn print(x: int) { }", "`print` is a builtin function and cannot be redefined"),
        ("foo(1)", "unknown function `foo`"),
        ("fn f(a: int) -> int { return a }\nf(1, 2)", "function `f` expects 1 argument(s), found 2"),
        ("fn f(a: int) -> int { return a }\nf(\"x\")", "argument 1 of `f` has type str, expected int"),
        ("fn f(a: int) -> int { return a }\nf(1.5)", "argument 1 of `f` has type float, expected int"),
        ("len(5)", "`len` needs a str or a list, found int"),
        ("len()", "`len` expects 1 argument(s), found 0"),
        ("args(1)", "`args` expects 0 argument(s), found 1"),
        ("write_file(\"a\")", "`write_file` expects 2 argument(s), found 1"),
        ("read_file(1)", "argument 1 of `read_file` has type int, expected str"),
        ("if 1 { print(\"x\") }", "`if` condition must be bool, found int"),
        ("while \"y\" { }", "`while` condition must be bool, found str"),
        ("for x in 5 { print(x) }", "`for` needs a list, found int"),
        ("fn f() -> int { print(1) }", "must return a value of type int on every path"),
        ("fn f() -> int { if true { return 1 } }", "must return a value of type int on every path"),
        ("fn f() -> int { return \"x\" }", "cannot return a value of type str from a function returning int"),
        ("fn f() -> int { return }", "this function must return a value of type int"),
        ("return 1", "`return` can only be used inside a function"),
        ("fn f() { return 1 }", "cannot return a value from a function that returns void"),
        ("let xs = []", "cannot infer the type of an empty list"),
        ("let xs = [1, \"a\"]", "list elements must all have the same type"),
        ("print([1, 2])", "cannot print a list in v0.1"),
        ("let x = \"abc\"\nprint(x[1.5])", "index must be int, found float"),
        ("let x = 5\nprint(x[0])", "cannot index a value of type int"),
        ("let x = print(1)", "this expression has no value"),
        ("fn f() -> void { return }\nlet x = f()", "this expression has no value"),
        ("not 1", "operator `not` needs a bool, found int"),
        ("let x = -true", "operator `-` needs a number, found bool"),
        ("let x = 1 and 2", "operator `and` needs two bools, found int and int"),
        ("let x = 1 % 2.0", "operator `%` needs two ints, found int and float"),
        ("let xs = [1]\nprint(xs == xs)", "operator `==` cannot compare [int] and [int]"),
        ("let xs = [1]\nlet x = xs + 1", "operator `+` cannot be used on [int] and int"),
    ];
    for (src, needle) in cases {
        expect_compile_error(src, needle);
    }
}

#[test]
fn syntax_and_lex_errors() {
    let cases: &[(&str, &str)] = &[
        ("let x = \"abc", "unterminated string literal"),
        ("let x = \"a\\q\"", "unknown escape sequence `\\q`"),
        ("let x = 1 @ 2", "unexpected character `@`"),
        ("let x = 99999999999999999999", "integer literal `99999999999999999999` is too large"),
        ("let x = (1 + 2", "expected `)` to close `(`, found end of file"),
        ("if true { print(1)", "expected `}` to close block, found end of file"),
        ("let x = 1\nx[0] = 2", "expected an expression, found `=`"),
        ("let 5 = 1", "expected variable name, found integer `5`"),
        ("fn f(a int) { }", "expected `:` after parameter name, found keyword `int`"),
        ("fn f(a: void) { }", "parameter cannot have type void"),
        ("let x = !true", "unexpected character `!`"),
        ("let x =", "expected an expression, found end of file"),
        ("fn f() { print(1) ", "expected `}` to close block, found end of file"),
    ];
    for (src, needle) in cases {
        expect_compile_error(src, needle);
    }
}

// ---------------------------------------------------------------------------
// Runtime errors
// ---------------------------------------------------------------------------

#[test]
fn runtime_errors() {
    let out = expect_runtime_error("print(1 / 0)", "division by zero (line 1)");
    assert_eq!(stdout_of(&out), "");

    expect_runtime_error("print(1 % 0)", "modulo by zero (line 1)");
    expect_runtime_error("let xs = [1, 2]\nprint(xs[2])", "list index out of range (line 2)");
    expect_runtime_error("let xs = [1, 2]\nprint(xs[-1])", "list index out of range (line 2)");
    expect_runtime_error("let s = \"abc\"\nprint(s[3])", "string index out of range (line 2)");
    expect_runtime_error("let s = \"abc\"\nprint(s[-1])", "string index out of range (line 2)");
    expect_runtime_error(
        "print(read_file(\"/nonexistent-mach-file-xyz\"))",
        "cannot read file: /nonexistent-mach-file-xyz (line 1)",
    );
    expect_runtime_error(
        "write_file(\"/nonexistent-mach-dir-xyz/out.txt\", \"x\")",
        "cannot write file:",
    );

    // Output printed before the error is flushed.
    let out = expect_runtime_error("print(\"before\")\nprint(1 / 0)", "division by zero (line 2)");
    assert_eq!(stdout_of(&out), "before\n");
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[test]
fn cli_version_and_help() {
    let out = Command::new(mach()).arg("version").output().unwrap();
    assert_ok(&out, "version");
    assert_eq!(stdout_of(&out), format!("mach {}\n", env!("CARGO_PKG_VERSION")));

    for flag in ["--version", "-V"] {
        let out = Command::new(mach()).arg(flag).output().unwrap();
        assert_ok(&out, flag);
        assert!(stdout_of(&out).starts_with("mach "));
    }

    for flag in ["help", "--help", "-h"] {
        let out = Command::new(mach()).arg(flag).output().unwrap();
        assert_ok(&out, flag);
        let text = stdout_of(&out);
        assert!(text.contains("mach run <file.mach>"));
        assert!(text.contains("mach build <file.mach>"));
    }
}

#[test]
fn cli_usage_errors() {
    let out = Command::new(mach()).output().unwrap();
    assert_eq!(out.status.code(), Some(2));

    let out = Command::new(mach()).arg("frobnicate").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr_of(&out).contains("unknown command `frobnicate`"));

    let out = Command::new(mach()).arg("run").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr_of(&out).contains("usage: mach run <file.mach> [args...]"));

    let out = Command::new(mach()).arg("build").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr_of(&out).contains("usage: mach build <file.mach> [-o name]"));

    let out = Command::new(mach()).args(["build", "x.mach", "-z"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr_of(&out).contains("unknown option `-z`"));

    let out = Command::new(mach()).args(["build", "x.mach", "-o"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr_of(&out).contains("`-o` needs an output name"));

    let out = Command::new(mach()).args(["build", "a.mach", "b.mach"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr_of(&out).contains("unexpected argument `b.mach`"));

    let out = Command::new(mach())
        .args(["run", "/nonexistent-mach-dir/missing.mach"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr_of(&out).contains("cannot read `/nonexistent-mach-dir/missing.mach`"));
}

#[test]
fn cli_build_default_name_and_custom_output() {
    let dir = temp_dir("build");
    let src_path = write_prog(
        &dir,
        "hello_build.mach",
        "print(\"built\", 20 + 22, args()[0])\n",
    );

    // Default output name: the file stem, in the current directory.
    let out = Command::new(mach())
        .arg("build")
        .arg(&src_path)
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_ok(&out, "build default");
    assert_eq!(stdout_of(&out), "");
    let bin = dir.join(format!("hello_build{}", exe_suffix()));
    assert!(bin.exists(), "expected binary at {}", bin.display());
    let run = Command::new(&bin).arg("ok").output().unwrap();
    assert_ok(&run, "run built binary");
    assert_eq!(stdout_of(&run), "built 42 ok\n");

    // Custom output name with -o.
    let custom = dir.join(format!("custom_bin{}", exe_suffix()));
    let out = Command::new(mach())
        .args(["build"])
        .arg(&src_path)
        .arg("-o")
        .arg(&custom)
        .output()
        .unwrap();
    assert_ok(&out, "build -o");
    assert!(custom.exists());
    let run = Command::new(&custom).arg("yes").output().unwrap();
    assert_ok(&run, "run custom binary");
    assert_eq!(stdout_of(&run), "built 42 yes\n");

    // A compile error in `build` exits 1 and names the file and line.
    let bad = write_prog(&dir, "bad.mach", "let x = 1 +");
    let out = Command::new(mach())
        .arg("build")
        .arg(&bad)
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr_of(&out).contains("bad.mach:line 1:"));
    assert!(!dir.join(format!("bad{}", exe_suffix())).exists());

    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Examples
// ---------------------------------------------------------------------------

fn run_example(name: &str, args: &[&str]) -> Output {
    let path = repo().join("examples").join(name);
    Command::new(mach())
        .arg("run")
        .arg(&path)
        .args(args)
        .output()
        .expect("failed to start mach")
}

#[test]
fn example_hello() {
    let out = run_example("hello.mach", &[]);
    assert_ok(&out, "hello.mach");
    assert_eq!(stdout_of(&out), "Hello from Mach!\n");
}

#[test]
fn example_fizzbuzz() {
    let out = run_example("fizzbuzz.mach", &[]);
    assert_ok(&out, "fizzbuzz.mach");
    assert_eq!(
        stdout_of(&out),
        "1\n2\nFizz\n4\nBuzz\nFizz\n7\n8\nFizz\nBuzz\n11\nFizz\n13\n14\nFizzBuzz\n16\n17\nFizz\n19\nBuzz\n"
    );
}

#[test]
fn example_fib() {
    let out = run_example("fib.mach", &[]);
    assert_ok(&out, "fib.mach");
    let text = stdout_of(&out);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 17);
    assert_eq!(lines[0], "0 0");
    assert_eq!(lines[10], "10 55");
    assert_eq!(lines[15], "15 610");
    assert_eq!(lines[16], "fib(30) = 832040");
}

#[test]
fn example_word_count() {
    let data = repo().join("examples").join("data").join("words.txt");
    let data_str = data.to_str().unwrap();
    let out = run_example("word_count.mach", &[data_str]);
    assert_ok(&out, "word_count.mach");
    assert_eq!(stdout_of(&out), format!("5 27 152 {}\n", data_str));

    let out = run_example("word_count.mach", &[]);
    assert_ok(&out, "word_count.mach usage");
    assert_eq!(stdout_of(&out), "usage: word_count <file>\n");
}

#[test]
fn example_csv_total() {
    let data = repo().join("examples").join("data").join("sales.csv");
    let data_str = data.to_str().unwrap();

    let out = run_example("csv_total.mach", &[data_str, "2"]);
    assert_ok(&out, "csv_total.mach col 2");
    assert_eq!(stdout_of(&out), "total 185\n");

    let out = run_example("csv_total.mach", &[data_str, "1"]);
    assert_ok(&out, "csv_total.mach col 1");
    assert_eq!(stdout_of(&out), "total 174\n");

    let out = run_example("csv_total.mach", &[data_str, "0"]);
    assert_ok(&out, "csv_total.mach text column");
    assert_eq!(stdout_of(&out), "total 0\n");

    let out = run_example("csv_total.mach", &[]);
    assert_ok(&out, "csv_total.mach usage");
    assert_eq!(stdout_of(&out), "usage: csv_total <file.csv> <column>\n");
}

#[test]
fn example_bulk_render() {
    let dir = temp_dir("render");
    let template = fs::read_to_string(repo().join("examples/data/template.txt")).unwrap();
    let f1 = dir.join("a.txt");
    let f2 = dir.join("b.txt");
    fs::write(&f1, &template).unwrap();
    fs::write(&f2, &template).unwrap();
    let p1 = f1.to_str().unwrap();
    let p2 = f2.to_str().unwrap();

    let out = run_example("bulk_render.mach", &[p1, p2]);
    assert_ok(&out, "bulk_render.mach");

    let expected = template.replace("{{NAME}}", "Mach");
    let out1 = fs::read_to_string(dir.join("a.txt.out")).unwrap();
    let out2 = fs::read_to_string(dir.join("b.txt.out")).unwrap();
    assert_eq!(out1, expected);
    assert_eq!(out2, expected);
    assert_eq!(
        stdout_of(&out),
        format!(
            "wrote {}.out {} bytes\nwrote {}.out {} bytes\nrendered 2 file(s)\n",
            p1,
            expected.len(),
            p2,
            expected.len()
        )
    );

    let out = run_example("bulk_render.mach", &[]);
    assert_ok(&out, "bulk_render.mach usage");
    assert_eq!(stdout_of(&out), "usage: bulk_render <file> [file...]\n");

    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// v0.2: lists, strings and loop control
// ---------------------------------------------------------------------------

#[test]
fn v02_lists_strings_control() {
    let src = r#"
let xs = [1, 2, 3]
push(xs, 4)
push(xs, 5)
print(len(xs), xs[0], xs[4])
xs[2] = 30
xs[0] = xs[0] + 10
print(xs[0], xs[2])
let alias = xs
push(alias, 6)
alias[1] = 20
print(len(xs), xs[1], xs[5])
let names = ["a", "b", "c"]
names[1] = "B"
push(names, "d")
print(join(names, "-"))
let parts = split("one,two,,four", ",")
print(len(parts), parts[0], parts[2], parts[3])
push(parts, "five")
print(join(parts, "|"))
print(join([], ","), len(split("", ",")), split("abc", "b")[0], split("abc", "b")[1])
let f: [float] = [1, 2.5]
push(f, 3)
f[0] = 0.5
print(f[0], f[1], f[2])
let sv = [true, false]
sv[1] = true
push(sv, false)
print(sv[0], sv[1], len(sv))
let grid = [[1, 2], [3]]
push(grid, [4, 5])
let row = grid[0]
row[0] = 9
print(grid[0][0], len(grid), grid[2][1])
let i = 0
let evens = 0
while i < 10 {
    i = i + 1
    if i % 2 == 1 { continue }
    evens = evens + i
}
print(evens)
let total = 0
let k = 0
while true {
    k = k + 1
    if k > 5 { break }
    total = total + k
}
print(total, k)
let found = ""
for w in ["red", "green", "blue", "stop", "later"] {
    if w == "stop" { break }
    found = found + w + " "
}
print(found)
let skip = ""
for n in [1, 2, 3, 4, 5] {
    if n % 2 == 0 { continue }
    skip = skip + n + ":"
}
print(skip)
let pairs = ""
for x in [1, 2] {
    for y in ["a", "b"] {
        if x == 1 and y == "b" { continue }
        if x == 2 and y == "b" { break }
        pairs = pairs + x + y + " "
    }
}
print(pairs)
let released = ""
for w in ["x", "y", "z"] {
    let copy = w + "!"
    if w == "y" { continue }
    released = released + copy + " "
}
print(released)
"#;
    let out = run_src("v02-lists", src, &[]);
    assert_ok(&out, "v02-lists");
    assert_eq!(
        stdout_of(&out),
        "5 1 5\n11 30\n6 20 6\na-B-c-d\n4 one  four\none|two||four|five\n 1 a c\n0.5 2.5 3\ntrue true 3\n9 3 5\n30\n15 6\nred green blue \n1:3:5:\n1a 2a \nx! z! \n"
    );
    assert_eq!(stderr_of(&out), "");
}

// ---------------------------------------------------------------------------
// v0.2: maps
// ---------------------------------------------------------------------------

#[test]
fn v02_maps() {
    let src = r#"
let m = {"a": 1, "b": 2}
print(len(m), m["a"], "a" in m, "z" in m)
m["c"] = 3
m["a"] = m["a"] + 10
print(len(m), m["a"], m["c"], "c" in m)
let alias = m
alias["d"] = 4
alias["b"] = 20
print(m["b"], len(m), m["d"])
let counts: {str: int} = {}
for w in ["a", "b", "a", "c", "a", "b"] {
    if w in counts {
        counts[w] = counts[w] + 1
    } else {
        counts[w] = 1
    }
}
print(len(counts), counts["a"], counts["b"], counts["c"], "d" in counts)
let names = keys(counts)
print(len(names))
let seen_a = false
let seen_b = false
let seen_c = false
let total = 0
for k in names {
    let v = counts[k]
    if k == "a" { seen_a = true }
    if k == "b" { seen_b = true }
    if k == "c" { seen_c = true }
    total = total + v
}
print(seen_a, seen_b, seen_c, total)
let vals = values(counts)
let vtotal = 0
for v in vals { vtotal = vtotal + v }
print(len(vals), vtotal)
let nested: {str: {str: int}} = {"inner": {"x": 1}}
let inner = nested["inner"]
inner["x"] = 5
inner["y"] = 6
print(nested["inner"]["x"], len(nested["inner"]))
let grid: {str: [int]} = {"xs": [1, 2]}
let g = grid["xs"]
push(g, 3)
print(len(grid["xs"]), grid["xs"][2])
let floats = {"pi": 3, "half": 0.5}
print(floats["pi"], floats["half"], len(floats))
let flags = {"on": true, "off": false}
flags["off"] = true
print(flags["on"], flags["off"], "on" in flags)
let words = {"k1": "v1", "k2": "v2"}
print(len(keys(words)), len(values(words)))
let empty: {str: str} = {}
print(len(empty), "x" in empty)
let big: {str: int} = {}
let bi = 0
while bi < 30 {
    big["key" + bi] = bi * 2
    bi = bi + 1
}
print(len(big), big["key0"], big["key29"], "key15" in big, "key30" in big)
"#;
    let out = run_src("v02-maps", src, &[]);
    assert_ok(&out, "v02-maps");
    assert_eq!(
        stdout_of(&out),
        "2 1 true false\n3 11 3 true\n20 4 4\n3 3 2 1 false\n3\ntrue true true 6\n3 6\n5 2\n3 3\n3 0.5 2\ntrue true true\n2 2\n0 false\n30 0 58 true false\n"
    );
    assert_eq!(stderr_of(&out), "");
}

// ---------------------------------------------------------------------------
// v0.2: json
// ---------------------------------------------------------------------------

#[test]
fn v02_json() {
    let src = r#"
let cfg = json_parse("{\"name\": \"mach\", \"version\": 2, \"enabled\": true, \"ratio\": 1.5, \"tags\": [\"fast\", \"small\"], \"nested\": {\"a\": [1, 2]}, \"nothing\": null}")
let name: str = cfg["name"]
let version: int = cfg["version"]
let enabled: bool = cfg["enabled"]
let ratio: float = cfg["ratio"]
print(name, version, enabled, ratio, len(cfg), "tags" in cfg, "missing" in cfg)
print(len(cfg["tags"]), cfg["tags"][0], cfg["tags"][1], json_write(cfg["nested"]))
print(cfg["nothing"], json_write(cfg["nothing"]))
let first: str = cfg["tags"][0]
let second = cfg["tags"][1]
print(first, second)
cfg["version"] = 3
cfg["extra"] = [true, false, "x"]
cfg["tags"] = ["fast", "simple"]
cfg["config"] = {"retries": 2, "quiet": false}
let tags = cfg["tags"]
tags[1] = "tiny"
let extra = cfg["extra"]
extra[0] = 1
extra[1] = "two"
let config = cfg["config"]
config["retries"] = 5
config["new"] = true
let text = json_write(cfg)
let again = json_parse(text)
let name2: str = again["name"]
let version2: int = again["version"]
let enabled2: bool = again["enabled"]
let tags2 = again["tags"]
let t0: str = tags2[0]
let t1: str = tags2[1]
let extra2 = again["extra"]
let e0: int = extra2[0]
let e1: str = extra2[1]
let retries2: int = again["config"]["retries"]
let quiet2: bool = again["config"]["quiet"]
let new2: bool = again["config"]["new"]
print(name2, version2, enabled2, t0, t1, e0, e1, retries2, quiet2, new2, len(again["tags"]), len(again["extra"]))
let typed: {str: int} = json_parse("{\"a\": 1, \"b\": 2}")
print(typed["a"] + typed["b"], len(typed))
let typed2: [str] = json_parse("[\"x\", \"y\"]")
print(join(typed2, "+"))
let typed3: {str: [int]} = json_parse("{\"xs\": [1, 2, 3], \"ys\": []}")
print(len(typed3["xs"]), typed3["xs"][2], len(typed3["ys"]))
let mapped: {str: {str: json}} = json_parse("{\"p\": {\"q\": \"r\", \"n\": 1}}")
let q: str = mapped["p"]["q"]
print(q)
let jm: {str: json} = cfg
print(len(jm), "name" in jm)
let jl: [json] = cfg["tags"]
print(len(jl), jl[0])
print(json_write({"a": 1}), json_write([1, 2.5]), json_write([1, "two", true]))
print(json_write(42), json_write(2.5), json_write(true), json_write(false))
print(json_write("hi"), json_write([]), json_write({}))
let mixed: json = {"a": 1, "b": "x", "c": [1, "y"], "d": {"e": []}}
let mb = json_parse(json_write(mixed))
let b: str = mb["b"]
let c0: int = mb["c"][0]
let c1: str = mb["c"][1]
let dl: int = len(mb["d"]["e"])
print(b, c0, c1, dl, len(mb))
let arr = json_parse("[10, 20, 30, 40, 50]")
let sum = 0
for x in arr {
    let n: int = x
    if n == 20 { continue }
    if n == 50 { break }
    sum = sum + n
}
print(sum)
let obj = json_parse("{\"one\": 1, \"two\": 2, \"three\": 3}")
print(len(obj), len(keys(obj)), len(values(obj)))
let vs = values(obj)
let vt = 0
for v in vs {
    let n: int = v
    vt = vt + n
}
print(vt)
print(len(json_parse("\"hello\"")))
let esc = json_parse("\"a\\nb\\t\\\"q\\\" \\u00e9 \\ud83d\\ude00\"")
let es: str = esc
print(len(es))
print(json_write(esc))
let nums = json_parse("[0, -1, 42, 3.5, 1e2, -2.5e-1]")
print(len(nums), json_write(nums))
let nf: float = json_parse("3")
print(nf)
let dup = json_parse("{\"a\": 1, \"a\": 2}")
let da: int = dup["a"]
print(da)
let j = json_parse("{\"a\": {\"b\": 1}}")
let inner = j["a"]
inner["b"] = 99
inner["c"] = "new"
print(inner["b"], j["a"]["c"], len(j["a"]))
let rec: {str: json} = {"name": "x"}
rec["count"] = 1
rec["flag"] = true
let rcj = json_parse(json_write(rec))
let rname: str = rcj["name"]
let rcount: int = rcj["count"]
let rflag: bool = rcj["flag"]
print(rname, rcount, rflag, len(rec))
"#;
    let out = run_src("v02-json", src, &[]);
    assert_ok(&out, "v02-json");
    assert_eq!(
        stdout_of(&out),
        concat!(
            "mach 2 true 1.5 7 true false\n",
            "2 \"fast\" \"small\" {\"a\":[1,2]}\n",
            "null null\n",
            "fast \"small\"\n",
            "mach 3 true fast tiny 1 two 5 false true 2 3\n",
            "3 2\n",
            "x+y\n",
            "3 3 0\n",
            "r\n",
            "9 true\n",
            "2 \"fast\"\n",
            "{\"a\":1} [1,2.5] [1,\"two\",true]\n",
            "42 2.5 true false\n",
            "\"hi\" [] {}\n",
            "x 1 y 0 4\n",
            "80\n",
            "3 3 3\n",
            "6\n",
            "5\n",
            "15\n",
            "\"a\\nb\\t\\\"q\\\" é 😀\"\n",
            "6 [0,-1,42,3.5,100,-0.25]\n",
            "3\n",
            "2\n",
            "99 \"new\" 2\n",
            "x 1 true 3\n",
        )
    );
    assert_eq!(stderr_of(&out), "");
}

// ---------------------------------------------------------------------------
// v0.2: run_cmd
// ---------------------------------------------------------------------------

#[cfg(not(windows))]
#[test]
fn v02_run_cmd() {
    let src = r#"
let r = run_cmd("printf 'hello shell'")
let code: int = r["code"]
let out: str = r["out"]
print(code, out, len(out), "code" in r, "out" in r, len(r))
let r2 = run_cmd("echo one; echo two; exit 7")
let c2: int = r2["code"]
let o2: str = r2["out"]
print(c2, len(o2), o2[0], o2[4])
let r3 = run_cmd("printf 'a b c' | wc -w | tr -d ' '")
let c3: int = r3["code"]
let o3: str = r3["out"]
print(c3, len(o3), o3[0])
let r4 = run_cmd("printf '%s' \"quoted\"")
let o4: str = r4["out"]
print(o4)
let r5 = run_cmd("true")
let c5: int = r5["code"]
let o5: str = r5["out"]
print(c5, len(o5), r["code"])
let rr = json_parse(json_write(r))
let rc: int = rr["code"]
let ro: str = rr["out"]
print(rc, ro)
"#;
    let out = run_src("v02-run-cmd", src, &[]);
    assert_ok(&out, "v02-run-cmd");
    assert_eq!(
        stdout_of(&out),
        "0 hello shell 11 true true 2\n7 8 o t\n0 2 3\nquoted\n0 0 0\n0 hello shell\n"
    );
    assert_eq!(stderr_of(&out), "");
}

// ---------------------------------------------------------------------------
// v0.2: runtime errors
// ---------------------------------------------------------------------------

#[test]
fn v02_runtime_errors() {
    let out = expect_runtime_error(
        "let m = {\"a\": 1}\nprint(m[\"z\"])",
        "key not found: z (line 2)",
    );
    assert_eq!(stdout_of(&out), "");
    expect_runtime_error(
        "let j = json_parse(\"{\\\"a\\\": 1}\")\nprint(j[\"z\"])",
        "key not found: z (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"{\\\"a\\\": }\")",
        "invalid json: unexpected character (line 1)",
    );
    expect_runtime_error(
        "let j = json_parse(\"[1] x\")",
        "invalid json: trailing characters after value (line 1)",
    );
    expect_runtime_error(
        "let j = json_parse(\"\")",
        "invalid json: unexpected end of input (line 1)",
    );
    expect_runtime_error(
        "let j = json_parse(\"\\\"\\\\q\\\"\")",
        "invalid json: unknown string escape (line 1)",
    );
    expect_runtime_error(
        "let j = json_parse(\"{\\\"a\\\": \\\"x\\\"}\")\nlet n: int = j[\"a\"]\nprint(n)",
        "expected a json integer, found string (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"2.5\")\nlet n: int = j\nprint(n)",
        "expected a json integer, found number (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"[1]\")\nlet s: str = j\nprint(s)",
        "expected a json string, found array (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"null\")\nlet s: str = j\nprint(s)",
        "expected a json string, found null (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"[1]\")\nprint(j[\"a\"])",
        "expected a json object, found array (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"{}\")\nfor x in j { print(x) }",
        "expected a json array, found object (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"[1]\")\nj[5] = 2",
        "json array index out of range (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"[1]\")\nprint(j[5])",
        "json array index out of range (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"{\\\"a\\\": 1}\")\nprint(len(j[\"a\"]))",
        "json value has no length (line 2)",
    );
    expect_runtime_error(
        "let j = json_parse(\"{\\\"a\\\": 1}\")\nlet m: {str: str} = j\nprint(len(m))",
        "expected a json string, found number (line 2)",
    );
    expect_runtime_error(
        "let xs: [int] = json_parse(\"[1, \\\"x\\\"]\")\nprint(len(xs))",
        "expected a json integer, found string (line 1)",
    );
    expect_runtime_error(
        "let xs = split(\"abc\", \"\")\nprint(len(xs))",
        "split separator cannot be empty (line 1)",
    );
    expect_runtime_error(
        "let xs = [1, 2]\nxs[5] = 1",
        "list index out of range (line 2)",
    );
    expect_runtime_error(
        "let xs = [1, 2]\nxs[-1] = 1",
        "list index out of range (line 2)",
    );
}

// ---------------------------------------------------------------------------
// v0.2: compile errors
// ---------------------------------------------------------------------------

#[test]
fn v02_compile_errors() {
    let cases: &[(&str, &str)] = &[
        ("break", "`break` can only be used inside a loop"),
        ("fn f() { continue }", "`continue` can only be used inside a loop"),
        ("let m = {\"a\": 1}\nprint(m[1])", "map key must be str, found int"),
        ("let m = {1: \"x\"}", "map key must be str, found int"),
        ("let m = {\"a\": 1, \"b\": \"x\"}", "map values must all have the same type (found int and str)"),
        ("let m: {str: int} = {\"a\": \"x\"}", "map value has type str, expected int"),
        ("let m = {}", "cannot infer the type of an empty map"),
        ("let m = {\"a\": 1}\nm[\"a\"] = \"x\"", "cannot assign a value of type str to a map value of type int"),
        ("let xs = [1]\nxs[0] = \"a\"", "cannot assign a value of type str to a list element of type int"),
        ("let xs = [1]\nxs[\"a\"] = 1", "index must be int, found str"),
        ("let m = {\"a\": 1}\npush(m, 1)", "`push` needs a list, found {str: int}"),
        ("let xs = [1]\npush(xs, \"x\")", "argument 2 of `push` has type str, expected int"),
        ("push(5, 1)", "`push` needs a list, found int"),
        ("let x = join([\"a\"], 1)", "argument 2 of `join` has type int, expected str"),
        ("let x = join([1], \",\")", "list element has type int, expected str"),
        ("let x = split(1, \",\")", "argument 1 of `split` has type int, expected str"),
        ("let x = split(\"a\")", "`split` expects 2 argument(s), found 1"),
        ("print(keys(5))", "`keys` needs a map or json, found int"),
        ("print(values(5))", "`values` needs a map or json, found int"),
        ("let m = {\"a\": 1}\nfor k in m { print(k) }", "`for` needs a list; for a map use `for k in keys(m)` or `for v in values(m)`"),
        ("let m = {\"a\": 1}\nprint(m)", "cannot print a map; use json_write"),
        ("print(1 in \"x\")", "operator `in` needs a str key on the left, found int"),
        ("print(\"a\" in 5)", "operator `in` needs a map or json on the right, found int"),
        ("let x = \"a\" in [\"a\"]", "operator `in` needs a map or json on the right, found [str]"),
        ("let j = json_parse(\"{}\")\nprint(j[true])", "json index must be str or int, found bool"),
        ("let j = json_parse(\"{}\")\nj[true] = 1", "json index must be str or int, found bool"),
        ("let j = json_parse(\"{}\")\nprint(j[\"a\"] + 1)", "operator `+` cannot be used on json; assign the json value to a typed variable first"),
        ("let j = json_parse(\"{}\")\nprint(j[\"a\"] == 1)", "operator `==` cannot be used on json; assign the json value to a typed variable first"),
        ("let j = json_parse(\"{}\")\nfor x in j { print(x + 1) }", "operator `+` cannot be used on json; assign the json value to a typed variable first"),
        ("json_parse(5)", "argument 1 of `json_parse` has type int, expected str"),
        ("json_write()", "`json_write` expects 1 argument(s), found 0"),
        ("json_write(1, 2)", "`json_write` expects 1 argument(s), found 2"),
        ("run_cmd(1)", "argument 1 of `run_cmd` has type int, expected str"),
        ("let j = json_parse(\"{}\")\nj[\"a\"][\"b\"] = 1", "nested index assignment is not supported"),
        ("let m = {\"a\": 1}\nm = 5", "cannot assign a value of type int to `m` of type {str: int}"),
        ("let m: {int: str} = {}", "map keys must be str"),
        ("let xs = [1]\nlet x = xs[\"a\"]", "index must be int, found str"),
        ("let m = {\"a\": 1}\nprint(m[true])", "map key must be str, found bool"),
        ("let m = {\"a\": 1}\nlet x = m + 1", "operator `+` cannot be used on {str: int} and int"),
        ("let x = \"a\" + {\"a\": 1}", "operator `+` cannot join str and {str: int}"),
        ("print(values())", "`values` expects 1 argument(s), found 0"),
        ("print(keys(\"x\"))", "`keys` needs a map or json, found str"),
    ];
    for (src, needle) in cases {
        expect_compile_error(src, needle);
    }
}

// ---------------------------------------------------------------------------
// v0.2: examples
// ---------------------------------------------------------------------------

#[test]
fn example_tour() {
    let out = run_example("tour.mach", &[]);
    assert_ok(&out, "tour.mach");
    assert_eq!(
        stdout_of(&out),
        "evens: 3 4 6 total: 12\nwords: 6 a-b-c\ncounts: 3 3 2 1 false\nsum: 6 keys: 3\nmarks: 0.5 1 2\ngrid: 20 5 3\nhits: 3 6 \n"
    );
    assert_eq!(stderr_of(&out), "");
}

#[cfg(not(windows))]
#[test]
fn example_agent_run() {
    let dir = temp_dir("agent");
    let job = dir.join("job.json");
    let template = fs::read_to_string(repo().join("examples/data/job.json")).unwrap();
    fs::write(&job, &template).unwrap();
    let job_str = job.to_str().unwrap();

    let out = run_example("agent_run.mach", &[job_str]);
    assert_ok(&out, "agent_run.mach");
    assert_eq!(
        stdout_of(&out),
        "job build-report attempt 1 status ok exit 0 output lines 1\noutput: build ok\n"
    );
    let text = fs::read_to_string(&job).unwrap();
    assert!(text.contains("\"attempts\":1"), "file: {}", text);
    assert!(text.contains("\"status\":\"ok\""), "file: {}", text);
    assert!(text.contains("\"last_exit\":0"), "file: {}", text);
    assert!(text.contains("\"last_output\":\"build ok\""), "file: {}", text);
    assert!(text.contains("\"name\":\"build-report\""), "file: {}", text);
    assert!(text.ends_with("\n"), "file: {}", text);
    let reparsed = json_ok(&text);
    assert!(reparsed, "written file is not valid json: {}", text);

    // A second run reads the file back and increments the attempt count.
    let out = run_example("agent_run.mach", &[job_str]);
    assert_ok(&out, "agent_run.mach second run");
    assert_eq!(
        stdout_of(&out),
        "job build-report attempt 2 status ok exit 0 output lines 1\noutput: build ok\n"
    );
    let text = fs::read_to_string(&job).unwrap();
    assert!(text.contains("\"attempts\":2"), "file: {}", text);

    // A failing command is recorded with status failed and its exit code.
    let bad = dir.join("bad.json");
    fs::write(
        &bad,
        "{\"name\": \"bad\", \"command\": \"exit 3\", \"attempts\": 0, \"status\": \"pending\"}\n",
    )
    .unwrap();
    let out = run_example("agent_run.mach", &[bad.to_str().unwrap()]);
    assert_ok(&out, "agent_run.mach failing job");
    assert_eq!(
        stdout_of(&out),
        "job bad attempt 1 status failed exit 3 output lines 1\noutput: \n"
    );
    let text = fs::read_to_string(&bad).unwrap();
    assert!(text.contains("\"status\":\"failed\""), "file: {}", text);
    assert!(text.contains("\"last_exit\":3"), "file: {}", text);
    assert!(text.contains("\"last_output\":\"\""), "file: {}", text);

    let out = run_example("agent_run.mach", &[]);
    assert_ok(&out, "agent_run.mach usage");
    assert_eq!(stdout_of(&out), "usage: agent_run <job.json>\n");

    let _ = fs::remove_dir_all(&dir);
}

/// Parse `text` with a tiny Mach program to check that it is valid json.
#[cfg(not(windows))]
fn json_ok(text: &str) -> bool {
    let dir = temp_dir("json-ok");
    let path = dir.join("data.json");
    fs::write(&path, text).unwrap();
    let src = "let j = json_parse(read_file(args()[0]))\nprint(len(json_write(j)) > 0)\n";
    let prog = write_prog(&dir, "check.mach", src);
    let out = Command::new(mach())
        .arg("run")
        .arg(&prog)
        .arg(&path)
        .output()
        .expect("failed to start mach");
    let ok = out.status.success() && stdout_of(&out).trim() == "true";
    let _ = fs::remove_dir_all(&dir);
    ok
}
