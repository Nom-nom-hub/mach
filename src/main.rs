mod ast;
mod checker;
mod codegen;
mod error;
mod lexer;
mod parser;

use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Bump this to throw away every cached `mach run` binary after a change to
/// the cache layout or the compile rules.
const CACHE_FORMAT: &str = "mach-run-cache-1";

#[cfg(windows)]
const EXE_SUFFIX: &str = ".exe";
#[cfg(not(windows))]
const EXE_SUFFIX: &str = "";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_help();
        return ExitCode::from(2);
    }
    match args[0].as_str() {
        "run" => {
            if args.len() < 2 {
                eprintln!("usage: mach run <file.mach> [args...]");
                return ExitCode::from(2);
            }
            cmd_run(&args[1], &args[2..])
        }
        "build" => cmd_build(&args[1..]),
        "version" | "--version" | "-V" => {
            println!("mach {}", VERSION);
            ExitCode::SUCCESS
        }
        "help" | "--help" | "-h" => {
            print_help();
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("mach: unknown command `{}`\n", other);
            print_help();
            ExitCode::from(2)
        }
    }
}

fn print_help() {
    println!(
        "Mach {} - a small scripting language that compiles to native code

usage:
  mach run <file.mach> [args...]     compile (with a binary cache) and run it
  mach build <file.mach> [-o name]   compile to a native binary
  mach version                     print the version
  mach help                        show this help

environment:
  CC              C compiler to use (default: clang, then gcc)
  MACH_CFLAGS     extra flags passed to the C compiler
  MACH_CACHE_DIR  folder for the `mach run` binary cache
                  (default: mach-cache-<user> in the temp folder)",
        VERSION
    );
}

/// Compile a Mach source file all the way to C source text.
fn compile_to_c(path: &str) -> Result<String, String> {
    let src = fs::read_to_string(path).map_err(|e| format!("cannot read `{}`: {}", path, e))?;
    compile_src_to_c(path, &src)
}

/// Compile already-read Mach source text to C source text.
fn compile_src_to_c(path: &str, src: &str) -> Result<String, String> {
    let tokens = lexer::lex(src).map_err(|e| format!("{}:{}", path, e))?;
    let mut program = parser::parse(tokens).map_err(|e| format!("{}:{}", path, e))?;
    let sigs = checker::check(&mut program).map_err(|e| format!("{}:{}", path, e))?;
    Ok(codegen::generate(&program, &sigs))
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Result<TempDir, String> {
        let base = env::temp_dir();
        let nanos = nanos_now();
        for attempt in 0..100u32 {
            let dir = base.join(format!(
                "mach-{}-{}-{}",
                std::process::id(),
                nanos,
                attempt
            ));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(TempDir { path: dir }),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(format!(
                        "cannot create temp directory `{}`: {}",
                        dir.display(),
                        e
                    ))
                }
            }
        }
        Err("cannot create temp directory".to_string())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn nanos_now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// `mach run` binary cache
//
// The cache key is a 64-bit FNV-1a hash of everything that can change the
// built binary: the cache format, the mach version, the OS and CPU arch, the
// CC and MACH_CFLAGS variables, and the source text. A cache entry is one
// executable file named after that hash. Compilation goes to a unique temp
// name in the cache folder and is renamed into place, so two runs at the same
// time cannot see a half-written binary.
// ---------------------------------------------------------------------------

fn fnv1a64(h: &mut u64, data: &[u8]) {
    for &b in data {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
    // Separator, so ("ab", "c") and ("a", "bc") hash differently.
    *h ^= 0xff;
    *h = h.wrapping_mul(0x100000001b3);
}

fn cache_key(src: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for part in [
        CACHE_FORMAT,
        VERSION,
        env::consts::OS,
        env::consts::ARCH,
        &env::var("CC").unwrap_or_default(),
        &env::var("MACH_CFLAGS").unwrap_or_default(),
        src,
    ] {
        fnv1a64(&mut h, part.as_bytes());
    }
    h
}

/// The folder that holds cached binaries, or `None` when it cannot be used.
fn cache_dir() -> Option<PathBuf> {
    let dir = match env::var_os("MACH_CACHE_DIR") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => {
            let raw = env::var("USER")
                .or_else(|_| env::var("USERNAME"))
                .or_else(|_| env::var("LOGNAME"))
                .unwrap_or_else(|_| "user".to_string());
            let user: String = raw
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            env::temp_dir().join(format!("mach-cache-{}", user))
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        // Create it readable and writable only by this user.
        let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
    }
    #[cfg(not(unix))]
    {
        if fs::create_dir_all(&dir).is_err() {
            return None;
        }
    }
    if dir.is_dir() {
        Some(dir)
    } else {
        None
    }
}

fn find_cc() -> Result<(String, Vec<String>), String> {
    if let Ok(cc) = env::var("CC") {
        let mut parts = cc.split_whitespace();
        if let Some(prog) = parts.next() {
            return Ok((prog.to_string(), parts.map(|s| s.to_string()).collect()));
        }
    }
    for cand in ["clang", "gcc", "cc"] {
        let ok = Command::new(cand)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Ok((cand.to_string(), Vec::new()));
        }
    }
    Err("no C compiler found: install clang or gcc, or set the CC variable".to_string())
}

/// Write `c_src` to `c_path` and compile it to `out`.
fn compile_c(c_src: &str, c_path: &Path, out: &Path) -> Result<(), String> {
    fs::write(c_path, c_src)
        .map_err(|e| format!("cannot write `{}`: {}", c_path.display(), e))?;
    let (cc, base_args) = find_cc()?;
    let mut cmd = Command::new(&cc);
    cmd.args(&base_args);
    cmd.arg("-O3")
        .arg("-std=c11")
        .arg("-w")
        .arg("-o")
        .arg(out)
        .arg(c_path);
    if let Ok(extra) = env::var("MACH_CFLAGS") {
        for f in extra.split_whitespace() {
            cmd.arg(f);
        }
    }
    let output = cmd
        .output()
        .map_err(|e| format!("cannot run C compiler `{}`: {}", cc, e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("C compiler failed:\n{}", stderr.trim_end()));
    }
    Ok(())
}

fn run_binary(bin: &Path, prog_args: &[String]) -> ExitCode {
    match Command::new(bin).args(prog_args).status() {
        Ok(status) => {
            let code = status.code().unwrap_or(1);
            ExitCode::from((code & 0xff) as u8)
        }
        Err(e) => {
            eprintln!("mach: cannot run built program: {}", e);
            ExitCode::from(1)
        }
    }
}

fn cmd_run(file: &str, prog_args: &[String]) -> ExitCode {
    let src = match fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("mach: cannot read `{}`: {}", file, e);
            return ExitCode::from(1);
        }
    };

    // Cache hit: run the cached binary and skip the compiler.
    let cache = cache_dir();
    let key = cache_key(&src);
    if let Some(dir) = &cache {
        let bin = dir.join(format!("{:016x}{}", key, EXE_SUFFIX));
        if bin.is_file() {
            return run_binary(&bin, prog_args);
        }
    }

    let c_src = match compile_src_to_c(file, &src) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("mach: {}", e);
            return ExitCode::from(1);
        }
    };

    // Cache miss: compile, then keep the binary in the cache folder.
    if let Some(dir) = &cache {
        let stem = format!(".tmp-{}-{}-{}", std::process::id(), nanos_now(), key);
        let c_path = dir.join(format!("{}.c", stem));
        let tmp_bin = dir.join(format!("{}{}", stem, EXE_SUFFIX));
        let compiled = compile_c(&c_src, &c_path, &tmp_bin);
        let _ = fs::remove_file(&c_path);
        if compiled.is_ok() {
            let bin = dir.join(format!("{:016x}{}", key, EXE_SUFFIX));
            // Atomic on POSIX. On Windows the rename fails if the file is
            // there, so remove the old entry and try once more.
            let moved = match fs::rename(&tmp_bin, &bin) {
                Ok(()) => Ok(()),
                Err(e) => {
                    let _ = fs::remove_file(&bin);
                    fs::rename(&tmp_bin, &bin).map_err(|_| e)
                }
            };
            if moved.is_ok() {
                return run_binary(&bin, prog_args);
            }
            // Could not move it into place: run it under the temp name and
            // clean up. The next run will compile again.
            let code = run_binary(&tmp_bin, prog_args);
            let _ = fs::remove_file(&tmp_bin);
            return code;
        }
        // The cache folder could not be written (or the C compiler failed):
        // fall through and compile in a normal temp directory, which either
        // runs the program or reports the real compiler error.
    }

    let dir = match TempDir::new() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("mach: {}", e);
            return ExitCode::from(1);
        }
    };
    let bin = dir.path.join(format!("mach_prog{}", EXE_SUFFIX));
    if let Err(e) = compile_c(&c_src, &dir.path.join("mach_prog.c"), &bin) {
        eprintln!("mach: {}", e);
        return ExitCode::from(1);
    }
    run_binary(&bin, prog_args)
}

fn cmd_build(args: &[String]) -> ExitCode {
    let mut file: Option<String> = None;
    let mut out: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "-o" {
            if i + 1 >= args.len() {
                eprintln!("mach: `-o` needs an output name");
                return ExitCode::from(2);
            }
            out = Some(args[i + 1].clone());
            i += 2;
        } else if a.starts_with('-') && a.len() > 1 {
            eprintln!("mach: unknown option `{}`", a);
            return ExitCode::from(2);
        } else if file.is_none() {
            file = Some(a.clone());
            i += 1;
        } else {
            eprintln!("mach: unexpected argument `{}`", a);
            return ExitCode::from(2);
        }
    }
    let file = match file {
        Some(f) => f,
        None => {
            eprintln!("usage: mach build <file.mach> [-o name]");
            return ExitCode::from(2);
        }
    };
    let c_src = match compile_to_c(&file) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("mach: {}", e);
            return ExitCode::from(1);
        }
    };
    let out_path = match out {
        Some(o) => PathBuf::from(o),
        None => {
            let stem = Path::new(&file)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("mach_prog");
            PathBuf::from(format!("{}{}", stem, EXE_SUFFIX))
        }
    };
    let dir = match TempDir::new() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("mach: {}", e);
            return ExitCode::from(1);
        }
    };
    if let Err(e) = compile_c(&c_src, &dir.path.join("mach_prog.c"), &out_path) {
        eprintln!("mach: {}", e);
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
