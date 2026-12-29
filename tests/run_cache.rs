//! End-to-end test for the `mach run` binary cache.
//!
//! The test runs the real `mach` binary with `MACH_CACHE_DIR` pointing at a
//! temporary folder, so it never touches the user's real cache folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn mach() -> &'static str {
    env!("CARGO_BIN_EXE_mach")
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

fn run_with_cache(path: &Path, cache_dir: &Path, args: &[&str]) -> Output {
    Command::new(mach())
        .arg("run")
        .arg(path)
        .args(args)
        .env("MACH_CACHE_DIR", cache_dir)
        .output()
        .expect("failed to start mach")
}

#[test]
fn run_uses_the_binary_cache() {
    let dir = temp_dir("run-cache");
    let cache = dir.join("cache");
    let src_path = write_prog(&dir, "cached.mach", "print(\"version one\")\n");

    // First run: nothing cached yet, so it compiles and fills the cache.
    let out = run_with_cache(&src_path, &cache, &[]);
    assert_ok(&out, "first run");
    assert_eq!(stdout_of(&out), "version one\n");
    let entries: Vec<PathBuf> = fs::read_dir(&cache)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(
        entries.len(),
        1,
        "expected one cached binary, got {:?}",
        entries
    );
    let cached_bin = entries[0].clone();

    // Second run: same file, so it uses the cache and prints the same
    // output. The cached binary keeps its modified time (no rebuild), and
    // no new file appears in the cache folder.
    let before = fs::metadata(&cached_bin).unwrap().modified().unwrap();
    let out = run_with_cache(&src_path, &cache, &[]);
    assert_ok(&out, "second run");
    assert_eq!(stdout_of(&out), "version one\n");
    let after = fs::metadata(&cached_bin).unwrap().modified().unwrap();
    assert_eq!(before, after, "the cached binary should not be rebuilt");
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);

    // Proof that the second run executes the cached binary: build a
    // different program straight into the cache entry, then run the
    // original file again. The output comes from the cached binary, so the
    // compiler was not called.
    let other = write_prog(&dir, "other.mach", "print(\"from the cache\")\n");
    let out = Command::new(mach())
        .arg("build")
        .arg(&other)
        .arg("-o")
        .arg(&cached_bin)
        .output()
        .unwrap();
    assert_ok(&out, "build a different program into the cache entry");
    let out = run_with_cache(&src_path, &cache, &[]);
    assert_ok(&out, "run with the cache entry replaced");
    assert_eq!(stdout_of(&out), "from the cache\n");

    // Change the source text: the key changes, so it compiles again and
    // runs the new program.
    fs::write(&src_path, "print(\"version two\")\n").unwrap();
    let out = run_with_cache(&src_path, &cache, &[]);
    assert_ok(&out, "run after the source changed");
    assert_eq!(stdout_of(&out), "version two\n");
    let count = fs::read_dir(&cache).unwrap().count();
    assert!(
        count >= 2,
        "expected a new cache entry for the new source, got {}",
        count
    );

    // A cache folder that cannot be used (here: a file, not a folder) does
    // not stop the program: `mach run` compiles in a temp folder instead.
    let blocker = dir.join("not-a-folder");
    fs::write(&blocker, "x").unwrap();
    let out = run_with_cache(&src_path, &blocker, &[]);
    assert_ok(&out, "run with an unusable cache folder");
    assert_eq!(stdout_of(&out), "version two\n");

    // Exit codes, stderr and arguments still come from the program itself,
    // cached or not: run a program that takes an argument and can fail, twice.
    let code_src = "if args()[0] == \"fail\" {\n    let z = 0\n    print(10 / z)\n}\nprint(\"ok\", args()[0])\n";
    let code_path = write_prog(&dir, "args.mach", code_src);
    for _ in 0..2 {
        let out = run_with_cache(&code_path, &cache, &["fail"]);
        assert_eq!(out.status.code(), Some(1), "runtime error exit code");
        assert!(stderr_of(&out).contains("runtime error: division by zero"));
        let out = run_with_cache(&code_path, &cache, &["ok"]);
        assert_ok(&out, "cached run with args");
        assert_eq!(stdout_of(&out), "ok ok\n");
    }

    let _ = fs::remove_dir_all(&dir);
}
