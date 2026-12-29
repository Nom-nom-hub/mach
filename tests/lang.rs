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
