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
  mach run <file.mach> [args...]     compile to a temp binary and run it
  mach build <file.mach> [-o name]   compile to a native binary
  mach version                     print the version
  mach help                        show this help

environment:
  CC            C compiler to use (default: `clang`, then `gcc`)
  MACH_CFLAGS   extra flags passed to the C compiler",
        VERSION
    );
}

/// Compile a Mach source file all the way to C source text.
fn compile_to_c(path: &str) -> Result<String, String> {
    let src = fs::read_to_string(path).map_err(|e| format!("cannot read `{}`: {}", path, e))?;
    let tokens = lexer::lex(&src).map_err(|e| format!("{}:{}", path, e))?;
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
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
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

/// Write `c_src` to a C file in `dir` and compile it to `out`.
fn compile_c(c_src: &str, dir: &Path, out: &Path) -> Result<(), String> {
    let c_path = dir.join("mach_prog.c");
    fs::write(&c_path, c_src)
        .map_err(|e| format!("cannot write `{}`: {}", c_path.display(), e))?;
    let (cc, base_args) = find_cc()?;
    let mut cmd = Command::new(&cc);
    cmd.args(&base_args);
    cmd.arg("-O3")
        .arg("-std=c11")
        .arg("-w")
        .arg("-o")
        .arg(out)
        .arg(&c_path);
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

fn cmd_run(file: &str, prog_args: &[String]) -> ExitCode {
    let c_src = match compile_to_c(file) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("mach: {}", e);
            return ExitCode::from(1);
        }
    };
    let dir = match TempDir::new() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("mach: {}", e);
            return ExitCode::from(1);
        }
    };
    let bin = dir.path.join(format!("mach_prog{}", EXE_SUFFIX));
    if let Err(e) = compile_c(&c_src, &dir.path, &bin) {
        eprintln!("mach: {}", e);
        return ExitCode::from(1);
    }
    match Command::new(&bin).args(prog_args).status() {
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
    if let Err(e) = compile_c(&c_src, &dir.path, &out_path) {
        eprintln!("mach: {}", e);
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
