//! `glofy` command — temporary internal bootstrap host binary.
//! The language itself is independent: own syntax, own semantics,
//! own library in `std/` written in GloFy. This host only runs the
//! toolchain while the compiler written in GloFy grows to replace it.
//!
//! `glofy self <file>` goes one step further: the host only hands
//! the file text to the compiler written in GloFy itself
//! (`selfhost/compiler.glofy`) and runs it. Parsing, checking,
//! simulating, generating backend code and emitting native
//! assembly for `<file>` are then done by GloFy code, not by this
//! host. `glofy native` compiles a real ELF executable directly;
//! the compiler compiled that way needs no host at all.

use glofy::{
    analyze, find_std_dir, fmt_value, load_program, native_asm, native_build, parse,
    runtime_glofy_chunks, transpile, windows_asm, windows_build, Simulator,
};
use std::path::PathBuf;
use std::process::ExitCode;

fn run_self(mode: &str, file: &str) -> Result<(), String> {
    let target = PathBuf::from(file);
    let input = std::fs::read_to_string(&target)
        .map_err(|e| format!("cannot read {}: {e}", target.display()))?;
    let std_dir = find_std_dir(Some(&target));
    let compiler_path = std_dir
        .parent()
        .map(|p| p.join("selfhost").join("compiler.glofy"))
        .ok_or("selfhost/compiler.glofy not found")?;
    let compiler_source = std::fs::read_to_string(&compiler_path)
        .map_err(|e| format!("cannot read {}: {e}", compiler_path.display()))?;
    let program = parse(&compiler_source)?;
    let mut sim = Simulator::new(program);
    sim.input_text = input;
    sim.input_mode = mode.to_string();
    sim.std_dir = Some(std_dir);
    let result = sim.run_main();
    for line in &sim.output {
        println!("{line}");
    }
    result?;
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: glofy <check|run|build|native|native-asm|windows|windows-asm|self|self-check|self-build|self-native|self-windows> <file.glofy> [-o output]";
    let command = args.first().ok_or(usage)?;
    if command == "emit-runtime-glofy" {
        print!("{}", runtime_glofy_chunks());
        return Ok(());
    }
    let file = args.get(1).ok_or(usage)?;
    match command.as_str() {
        "self" => return run_self("run", file),
        "self-check" => return run_self("check", file),
        "self-build" => return run_self("build", file),
        "self-native" => return run_self("native", file),
        "self-windows" => return run_self("native-windows", file),
        _ => {}
    }
    let path = PathBuf::from(file);
    let program = load_program(&path)?;
    let (errors, warnings) = analyze(&program);
    for warning in &warnings {
        eprintln!("glofy: warning: {warning}");
    }
    if !errors.is_empty() {
        for error in &errors {
            eprintln!("glofy: error: {error}");
        }
        return Err(String::new());
    }
    match command.as_str() {
        "check" => {
            let names = program
                .components
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            println!(
                "OK: {names} ({} component(s), {} function(s))",
                program.components.len(),
                program.functions.len()
            );
        }
        "run" => {
            let mut sim = Simulator::new(program);
            for line in sim.run_main()? {
                println!("{line}");
            }
            for (name, values) in &sim.events {
                println!(
                    "event {name}: {}",
                    values.iter().map(fmt_value).collect::<Vec<_>>().join(", ")
                );
            }
        }
        "build" => {
            let output = args
                .iter()
                .position(|a| a == "-o" || a == "--output")
                .and_then(|i| args.get(i + 1));
            let generated = transpile(&program);
            match output {
                Some(out) => {
                    std::fs::write(out, generated)
                        .map_err(|e| format!("cannot write {out}: {e}"))?;
                    println!("wrote {out}");
                }
                None => print!("{generated}"),
            }
        }
        "native" => {
            let output = args
                .iter()
                .position(|a| a == "-o" || a == "--output")
                .and_then(|i| args.get(i + 1))
                .cloned()
                .unwrap_or_else(|| {
                    path.file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "program".to_string())
                });
            native_build(&program, std::path::Path::new(&output))?;
            println!("wrote native executable {output}");
        }
        "native-asm" => {
            let output = args
                .iter()
                .position(|a| a == "-o" || a == "--output")
                .and_then(|i| args.get(i + 1));
            let asm = native_asm(&program)?;
            match output {
                Some(out) => {
                    std::fs::write(out, asm)
                        .map_err(|e| format!("cannot write {out}: {e}"))?;
                    println!("wrote {out}");
                }
                None => print!("{asm}"),
            }
        }
        "windows" => {
            let output = args
                .iter()
                .position(|a| a == "-o" || a == "--output")
                .and_then(|i| args.get(i + 1))
                .cloned()
                .unwrap_or_else(|| {
                    path.file_stem()
                        .map(|s| format!("{}.exe", s.to_string_lossy()))
                        .unwrap_or_else(|| "program.exe".to_string())
                });
            windows_build(&program, std::path::Path::new(&output))?;
            println!("wrote Windows executable {output}");
        }
        "windows-asm" => {
            let output = args
                .iter()
                .position(|a| a == "-o" || a == "--output")
                .and_then(|i| args.get(i + 1));
            let asm = windows_asm(&program)?;
            match output {
                Some(out) => {
                    std::fs::write(out, asm)
                        .map_err(|e| format!("cannot write {out}: {e}"))?;
                    println!("wrote {out}");
                }
                None => print!("{asm}"),
            }
        }
        _ => return Err(usage.to_string()),
    }
    Ok(())
}

fn main() -> ExitCode {
    // The compiler written in GloFy interpreting itself nests many
    // calls; give the host thread a large stack for that.
    let child = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(run)
        .expect("spawn host thread");
    match child.join().unwrap_or_else(|_| Err("host thread panicked".to_string())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            if !message.is_empty() {
                eprintln!("glofy: error: {message}");
            }
            ExitCode::FAILURE
        }
    }
}
