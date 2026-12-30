//! GloFy test suite (host-side tests for the temporary bootstrap
//! toolchain; the language, library and self-hosting parts under
//! test are written in GloFy itself).

use glofy::{
    analyze, fmt_value, load_program, native_build, parse, resolve_imports,
    runtime_glofy_chunks, transpile, windows_asm, windows_build, Decimal, Simulator, Value,
};
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn load_example(name: &str) -> glofy::Program {
    load_program(&root().join("examples").join(name)).expect("load example")
}

fn load_selfhost(name: &str) -> glofy::Program {
    load_program(&root().join("selfhost").join(name)).expect("load selfhost")
}

fn run_example(name: &str) -> Vec<String> {
    Simulator::new(load_example(name)).run_main().expect("run example")
}

fn num(v: i64) -> Value {
    Value::Number(Decimal::from_i64(v))
}

fn text(v: &str) -> Value {
    Value::Str(v.to_string())
}

#[test]
fn contas_main_output() {
    let out = run_example("contas.glofy");
    assert!(out.contains(&"bob balance: 250".to_string()), "{out:?}");
    assert!(out.contains(&"alice after transfer: 750".to_string()));
    assert!(out.contains(&"alice balance after fund: 1250".to_string()));
    assert!(out.contains(&"receipt: 1250".to_string()));
}

#[test]
fn transfer_fund_receipt_and_parcel_cannot_spend_twice() {
    let mut sim = Simulator::new(load_example("contas.glofy"));
    let alice = sim.instantiate("Conta", vec![text("saldo"), num(1000)]).unwrap();
    let bob = sim.instantiate("Conta", vec![text("saldo"), num(0)]).unwrap();
    let parcel = sim.call_method(&alice, "withdraw", vec![num(400)]).unwrap();
    assert_eq!(fmt_value(&parcel), "Parcel(400 saldo)");
    sim.call_method(&bob, "deposit", vec![parcel.clone()]).unwrap();
    assert_eq!(fmt_value(&parcel), "Parcel(0 saldo)");
    assert_eq!(sim.call_method(&bob, "balance", vec![]).unwrap().as_decimal(), Some(Decimal::from_i64(400)));
    assert_eq!(sim.call_method(&alice, "balance", vec![]).unwrap().as_decimal(), Some(Decimal::from_i64(600)));
    sim.call_method(&alice, "fund", vec![num(50)]).unwrap();
    assert_eq!(sim.call_method(&alice, "total_now", vec![]).unwrap().as_decimal(), Some(Decimal::from_i64(1050)));
    let receipt = sim.call_method(&alice, "receipt", vec![]).unwrap();
    assert_eq!(fmt_value(&receipt), "Receipt(650 saldo)");
}

#[test]
fn only_owner_and_insufficient_balance() {
    let mut sim = Simulator::new(load_example("contas.glofy"));
    let conta = sim.instantiate("Conta", vec![text("saldo"), num(10)]).unwrap();
    sim.caller_name = "mallory".to_string();
    assert!(sim.call_method(&conta, "fund", vec![num(1)]).is_err());
    sim.caller_name = "alice".to_string();
    assert!(sim.call_method(&conta, "withdraw", vec![num(11)]).is_err());
    assert!(sim.call_method(&conta, "withdraw", vec![num(0)]).is_err());
}

#[test]
fn general_program_functions_loops_lists() {
    let out = run_example("sistema.glofy");
    assert!(out.contains(&"fibonacci 10: 55".to_string()));
    assert!(out.contains(&"soma ate 100: 5050".to_string()));
    assert!(out.contains(&"ola ana".to_string()));
}

#[test]
fn exact_decimal_math() {
    let program = parse("main { print(0.1 + 0.2); print(1.5 * 2); }").unwrap();
    let out = Simulator::new(program).run_main().unwrap();
    assert_eq!(out, vec!["0.3".to_string(), "3".to_string()]);
}

#[test]
fn import_only_own_library() {
    let err = parse("use outra::biblioteca;\nmain { print(1); }").unwrap_err();
    assert!(err.contains("biblioteca própria"), "{err}");
    let program = load_example("biblioteca.glofy");
    let names: Vec<&str> = program.components.iter().map(|c| c.name.as_str()).collect();
    for expected in [
        "GloFyStdTable", "GloFyStdFiles", "GloFyStdServer", "GloFyStdTasks",
        "GloFyStdEventLog", "GloFyStdRegistry", "GloFyStdMath",
        "GloFyStdAccess", "GloFyStdAccount", "GloFyStdInventory",
        "GloFyStdScience", "GloFyStdPhysics", "GloFyStdQubit", "GloFyStdBellPair",
        "GloFyStdInvestigation", "GloFyStdDevice",
    ] {
        assert!(names.contains(&expected), "{expected} missing in {names:?}");
    }
}

#[test]
fn stdlib_modules_exist_from_scratch() {
    for module in ["data", "collections", "math", "access", "events", "files", "network", "tasks", "resource", "science", "physics", "quantum", "security", "hardware"] {
        assert!(root().join("std").join(format!("{module}.glofy")).exists(), "{module}");
    }
    assert!(root().join("lib/glofy_std/src/lib.rs").exists());
    for module in ["token".to_string(), ["nf", "t"].concat(), "vault".to_string()] {
        assert!(!root().join("std").join(format!("{module}.glofy")).exists(), "{module}");
    }
}

#[test]
fn biblioteca_example() {
    let mut sim = Simulator::new(load_example("biblioteca.glofy"));
    let out = sim.run_main().unwrap();
    for expected in [
        "data total: 350",
        "file content: GloFy e linguagem geral",
        "GET /status: online",
        "tasks ran: 2",
        "last event: backup concluido",
        "registry total: 42",
        "item taken ids: [7]",
        "science sqrt: 12",
        "science mean: 5",
        "rocket delta-v: 2039.9",
        "qubit probability: 0.5",
        "audit chain intact: true",
        "device register: 40",
    ] {
        assert!(out.contains(&expected.to_string()), "{expected} in {out:?}");
    }
    assert!(sim.events.iter().any(|(name, values)| {
        name == "ItemTaken" && values.len() == 1 && values[0].as_decimal() == Some(Decimal::from_i64(7))
    }));
}

#[test]
fn heavy_areas_library_examples() {
    // Science/statistics, physics/engineering (projectile, orbit,
    // rocket, structures), simulated quantum, defensive
    // investigation and simulated hardware — own GloFy modules.
    let ciencia = run_example("ciencia.glofy");
    for expected in [
        "raiz de 144: 12", "ln de e: 1", "media: 5", "variancia: 4",
        "desvio padrao: 2", "mediana: 4.5", "inclinacao: 2",
        "correlacao: 1", "norma do vetor: 5",
    ] {
        assert!(ciencia.contains(&expected.to_string()), "{expected} in {ciencia:?}");
    }
    let engenharia = run_example("engenharia.glofy");
    for expected in [
        "peso de 10 kg: 98.1", "alcance do projetil: 40.77",
        "velocidade orbital: 7.673", "delta-v do foguete: 2039.9",
        "tensao na estrutura: 1000000", "fator de seguranca: 4",
        "resistencia em paralelo: 2",
    ] {
        assert!(engenharia.contains(&expected.to_string()), "{expected} in {engenharia:?}");
    }
    let quantica = run_example("quantica.glofy");
    for expected in [
        "probabilidade 0: 0.5", "probabilidade 1: 0.5",
        "medicao do qubit: 1", "probabilidade 00: 0.5",
        "probabilidade 11: 0.5", "emaranhado: true", "medicao do par: 11",
    ] {
        assert!(quantica.contains(&expected.to_string()), "{expected} in {quantica:?}");
    }
    let investigacao = run_example("investigacao.glofy");
    for expected in [
        "confere: true", "adulterado confere: false",
        "cadeia integra: true", "bloqueado: true", "anomalias na serie: 1",
    ] {
        assert!(investigacao.contains(&expected.to_string()), "{expected} in {investigacao:?}");
    }
    let hardware = run_example("hardware.glofy");
    for expected in [
        "pino LED: 1", "pwm do motor: 75", "registrador: 40",
        "bit 3 ligado: true", "registrador apos limpar: 32",
        "media do sensor: 22", "watchdog estourado: false",
    ] {
        assert!(hardware.contains(&expected.to_string()), "{expected} in {hardware:?}");
    }
}

#[test]
fn safety_limits_bilingual_errors_and_compiler_checks() {
    let mut sim = Simulator::new(load_example("biblioteca.glofy"));
    let conta = sim.instantiate("GloFyStdAccount", vec![text("saldo"), num(100000)]).unwrap();
    let err = sim.call_method(&conta, "withdraw", vec![num(20000)]).unwrap_err();
    assert!(err.contains("limite de segurança"), "{err}");
    assert!(sim.call_method(&conta, "fund", vec![num(20000000)]).is_err());

    let conta = sim.instantiate("GloFyStdAccount", vec![text("saldo"), num(100)]).unwrap();
    sim.caller_name = "mallory".to_string();
    let err = sim.call_method(&conta, "fund", vec![num(1)]).unwrap_err();
    assert!(err.contains("acesso negado") && err.contains("access denied"), "{err}");
    let math = sim.instantiate("GloFyStdMath", vec![]).unwrap();
    assert!(sim.call_method(&math, "div", vec![num(1), num(0)]).is_err());

    let bad = parse(
        "component Bad {\n\
             state { store: Store, total: Decimal, owner: String }\n\
             init() -> Component {\n\
                 return instantiate(Self { store: Store::empty(), total: 0, owner: caller() });\n\
             }\n\
             method sneaky(amount: Decimal) {\n\
                 self.store.increase(amount);\n\
                 self.total = self.total + amount;\n\
             }\n\
         }",
    )
    .unwrap();
    let (errors, _) = analyze(&bad);
    assert!(errors.iter().any(|e| e.contains("aumentar/diminuir")), "{errors:?}");
}

#[test]
fn high_level_apps_in_few_lines() {
    assert!(run_example("banco-curto.glofy").contains(&"bank balance after deposit: 1000000".to_string()));
    assert!(run_example("loja-curta.glofy").contains(&"shop revenue: 50".to_string()));
    let jogo = run_example("jogo-curto.glofy");
    assert!(jogo.contains(&"level: 2".to_string()));
    assert!(jogo.contains(&"prize pool left: 975".to_string()));
    assert!(run_example("servidor-curto.glofy").contains(&"GET /sobre: GloFy: linguagem geral".to_string()));
    assert!(run_example("automacao-curta.glofy").contains(&"done: 2".to_string()));
    assert!(run_example("dados-curto.glofy").contains(&"alice rows: 2".to_string()));
    for name in ["banco-curto.glofy", "loja-curta.glofy", "jogo-curto.glofy", "servidor-curto.glofy", "automacao-curta.glofy", "dados-curto.glofy"] {
        let source = std::fs::read_to_string(root().join("examples").join(name)).unwrap();
        let lines = source
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.trim().starts_with("//"))
            .count();
        assert!(lines <= 17, "{name} has {lines} lines");
    }
}

#[test]
fn votacao_duplicate_winner_and_close() {
    let mut sim = Simulator::new(load_example("votacao.glofy"));
    sim.caller_name = "alice".to_string();
    let eleicao = sim.instantiate("Eleicao", vec![]).unwrap();
    for nome in ["Ana", "Bruno", "Carla"] {
        sim.call_method(&eleicao, "adicionar_candidato", vec![text(nome)]).unwrap();
    }
    let votar = |sim: &mut Simulator, eleitor: &str, candidato: &str| {
        sim.caller_name = eleitor.to_string();
        sim.call_method(&eleicao, "votar", vec![text(candidato)])
    };
    votar(&mut sim, "bob", "Ana").unwrap();
    let err = votar(&mut sim, "bob", "Bruno").unwrap_err();
    assert!(err.contains("eleitor ja votou"), "{err}");
    assert_eq!(sim.call_method(&eleicao, "apuracao", vec![text("Ana")]).unwrap().as_decimal(), Some(Decimal::from_i64(1)));
    assert_eq!(sim.call_method(&eleicao, "apuracao", vec![text("Bruno")]).unwrap().as_decimal(), Some(Decimal::from_i64(0)));
    votar(&mut sim, "cid", "Bruno").unwrap();
    votar(&mut sim, "duda", "Ana").unwrap();
    votar(&mut sim, "eve", "Carla").unwrap();
    votar(&mut sim, "fred", "Ana").unwrap();
    assert_eq!(sim.call_method(&eleicao, "vencedor", vec![]).unwrap().as_str(), Some("Ana"));
    assert_eq!(sim.call_method(&eleicao, "total_votos", vec![]).unwrap().as_decimal(), Some(Decimal::from_i64(5)));
    sim.caller_name = "bob".to_string();
    assert!(sim.call_method(&eleicao, "encerrar", vec![]).is_err());
    sim.caller_name = "alice".to_string();
    sim.call_method(&eleicao, "encerrar", vec![]).unwrap();
    assert!(sim.events.iter().any(|(name, values)| {
        name == "EleicaoEncerrada"
            && values[0].as_str() == Some("Ana")
            && values[1].as_decimal() == Some(Decimal::from_i64(3))
    }));
    let err = votar(&mut sim, "gina", "Bruno").unwrap_err();
    assert!(err.contains("votacao encerrada"), "{err}");

    let out = run_example("votacao.glofy");
    for expected in ["Ana: 3", "Bruno: 1", "Carla: 1", "total de votos: 5", "vencedor: Ana"] {
        assert!(out.contains(&expected.to_string()), "{expected} in {out:?}");
    }
}

#[test]
fn selfhosting_written_in_glofy() {
    let out = Simulator::new(load_selfhost("lexer.glofy")).run_main().unwrap();
    assert!(out.contains(&"lexemes: 21".to_string()), "{out:?}");
    assert!(out.contains(&"ident:component".to_string()));
    assert!(out.contains(&"symbol:->".to_string()));
    assert!(out.contains(&"number:42".to_string()));

    let mut sim = Simulator::new(load_selfhost("lexer.glofy"));
    let lexemes = sim
        .builtin("lex", vec![text("let total = 10 + 5; // soma\nprint(\"oi\");")], None)
        .unwrap();
    assert_eq!(
        fmt_value(&lexemes),
        "[ident:let, ident:total, symbol:=, number:10, symbol:+, number:5, symbol:;, ident:print, symbol:(, string:oi, symbol:), symbol:;]"
    );

    let out = Simulator::new(load_selfhost("parser.glofy")).run_main().unwrap();
    for expected in ["2 + 3 * 4 = 14", "(2 + 3) * 4 = 20", "100 / 4 - 5 = 20", "-3 + 10 = 7"] {
        assert!(out.contains(&expected.to_string()), "{expected} in {out:?}");
    }
    let mut sim = Simulator::new(load_selfhost("parser.glofy"));
    let value = sim.builtin("evaluate", vec![text("(1 + 2) * (3 + 4)")], None).unwrap();
    assert_eq!(value.as_decimal(), Some(Decimal::from_i64(21)));

    let out = Simulator::new(load_selfhost("checker.glofy")).run_main().unwrap();
    for expected in ["components: 1", "methods: 2", "functions: 1", "balanced: true"] {
        assert!(out.contains(&expected.to_string()), "{expected} in {out:?}");
    }

    // The standard library the user imports is written in .glofy.
    let mut std_files: Vec<_> = std::fs::read_dir(root().join("std"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "glofy").unwrap_or(false))
        .collect();
    std_files.sort();
    assert!(std_files.len() >= 9);
    for path in std_files {
        let program = parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(!program.components.is_empty(), "{}", path.display());
    }
}

fn run_via_compiler(source: &str, mode: &str) -> Result<Vec<String>, String> {
    // The host only hands the text over and executes
    // selfhost/compiler.glofy; parsing, checking, simulating and
    // backend generation for the target are done by GloFy code.
    let source = source.to_string();
    let mode = mode.to_string();
    std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || {
            let mut sim = Simulator::new(load_selfhost("compiler.glofy"));
            sim.input_text = source;
            sim.input_mode = mode;
            sim.std_dir = Some(root().join("std"));
            sim.run_main()
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn compiler_written_in_glofy_runs_every_example_identically() {
    let mut examples: Vec<_> = std::fs::read_dir(root().join("examples"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "glofy").unwrap_or(false))
        .collect();
    examples.sort();
    assert!(examples.len() >= 10);
    for path in examples {
        let source = std::fs::read_to_string(&path).unwrap();
        let mut host = Simulator::new(load_program(&path).unwrap());
        let mut expected = host.run_main().unwrap();
        for (name, values) in &host.events {
            let joined: Vec<String> = values.iter().map(fmt_value).collect();
            expected.push(format!("event {name}: {}", joined.join(", ")));
        }
        let got = run_via_compiler(&source, "run")
            .unwrap_or_else(|e| panic!("compiler.glofy failed on {}: {e}", path.display()));
        assert_eq!(got, expected, "{}", path.display());
    }
}

#[test]
fn compiler_written_in_glofy_checks_and_builds() {
    let votacao = std::fs::read_to_string(root().join("examples/votacao.glofy")).unwrap();
    let out = run_via_compiler(&votacao, "check").unwrap();
    assert_eq!(out, vec!["OK: Eleicao (1 component(s), 0 function(s))".to_string()]);

    // The safety check itself is GloFy code: increasing a resource
    // without #[only(...)] is an error there too.
    let bad = "component C { state { store: Store, total: Decimal, owner: String } \
        init() -> Component { let p = resource(\"saldo\", 10); \
        return instantiate(Self { store: Store::from(p), total: 10, owner: caller() }); } \
        method fund(amount: Decimal) { self.store.increase(amount); \
        self.total = self.total + amount; } } main { print(1); }";
    let err = run_via_compiler(bad, "check").unwrap_err();
    assert!(err.contains("aumentar/diminuir recurso sem"), "{err}");

    let out = run_via_compiler(&votacao, "build").unwrap();
    let backend = out.join("\n");
    for needle in [
        "Generated by the GloFy compiler written in GloFy",
        "use glofy_std::prelude::*;",
        "pub struct Eleicao",
        "pub fn votar(&mut self, candidato: String)",
    ] {
        assert!(backend.contains(needle), "{needle} missing");
    }
    assert_eq!(backend.matches('{').count(), backend.matches('}').count());
}

#[test]
fn compiler_written_in_glofy_parses_and_checks_itself() {
    let out = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(|| Simulator::new(load_selfhost("compiler.glofy")).run_main())
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
    for expected in [
        "vencedor: Ana",
        "backend has Eleicao: true",
        "self components: 3",
        "self functions: 77",
        "self check errors: 0",
    ] {
        assert!(out.contains(&expected.to_string()), "{expected} in {out:?}");
    }
}

// Full nesting: the compiler in GloFy interpreting the compiler in
// GloFy, which runs the voting demo, generates its backend, parses
// its own 90+ KB source and checks itself. Proved in release
// (~70 s); ignored by default so the normal suite stays fast.
// Run with: cargo test --release -- --ignored
#[test]
#[ignore]
fn compiler_written_in_glofy_interprets_itself() {
    let source = std::fs::read_to_string(root().join("selfhost/compiler.glofy")).unwrap();
    let out = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || run_via_compiler(&source, "run"))
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
    for expected in [
        "vencedor: Ana",
        "backend has Eleicao: true",
        "self components: 3",
        "self functions: 75",
        "self check errors: 0",
    ] {
        assert!(out.contains(&expected.to_string()), "{expected} in {out:?}");
    }
}

#[test]
fn transpiler_on_own_library() {
    let generated = transpile(&load_example("contas.glofy"));
    for needle in [
        "use glofy_std::prelude::*;",
        "pub mod conta {",
        "struct Conta",
        "store: Store",
        "glofy_std::Resource::create",
        "Store::from_parcel(parcel)",
        "glofy_std::globalize",
        "pub fn withdraw(&mut self, amount: Decimal) -> Parcel",
        "self.store.take(amount)",
        "assert!((amount > 0)",
    ] {
        assert!(generated.contains(needle), "{needle} missing");
    }
    assert_eq!(generated.matches('{').count(), generated.matches('}').count());

    let generated = transpile(&load_example("biblioteca.glofy"));
    for needle in [
        "use glofy_std::prelude::*;",
        "glofy_std::Table::new()",
        "glofy_std::Files::new()",
        "glofy_std::Network::new()",
        "glofy_std::Tasks::new()",
        "MAX_TRANSFER",
    ] {
        assert!(generated.contains(needle), "{needle} missing");
    }
    assert_eq!(generated.matches('{').count(), generated.matches('}').count());
}

#[test]
fn cli_check_run_build() {
    let bin = env!("CARGO_BIN_EXE_glofy");
    let contas = root().join("examples/contas.glofy");
    let out = Command::new(bin).arg("check").arg(&contas).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("OK: Conta"));
    let out = Command::new(bin).arg("run").arg(&contas).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("bob balance: 250"));
    let votacao = root().join("examples/votacao.glofy");
    let out = Command::new(bin).arg("run").arg(&votacao).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("vencedor: Ana"));
    let out = Command::new(bin).arg("build").arg(&contas).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("use glofy_std::prelude::*;"));
    // Same program, compiled and executed by the compiler written
    // in GloFy itself.
    let out = Command::new(bin).arg("self").arg(&votacao).output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("vencedor: Ana"), "{stdout}");
    assert!(stdout.contains("event EleicaoEncerrada: Ana, 3"), "{stdout}");
    let out = Command::new(bin).arg("self-check").arg(&votacao).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("OK: Eleicao"));
    let out = Command::new(bin).arg("self-build").arg(&votacao).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("pub struct Eleicao"));
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().map(|n| n == "target" || n == ".git").unwrap_or(false) {
                continue;
            }
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn no_foreign_host_language_in_project() {
    // The removed host language must not appear anywhere: no source
    // files, no bytecode, no mention in docs or code.
    let banned = ["py", "thon"].concat();
    let mut files = Vec::new();
    walk(&root(), &mut files);
    assert!(files.len() > 20);
    for path in &files {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        assert_ne!(ext, "py", "{}", path.display());
        assert_ne!(ext, "pyc", "{}", path.display());
        if ["rs", "glofy", "md", "toml"].contains(&ext) {
            let text = std::fs::read_to_string(path).unwrap().to_lowercase();
            assert!(!text.contains(&banned), "{} mentions {banned}", path.display());
        }
    }
}

#[test]
fn identity_is_general_and_independent() {
    let banned: Vec<String> = [
        ["mi", "nt"].concat(),
        ["bu", "rn"].concat(),
        ["nf", "t"].concat(),
        ["cripto", "moeda"].concat(),
        ["crypto", "currency"].concat(),
        ["smart ", "contract"].concat(),
        ["anti-", "baleia"].concat(),
        ["sup", "ply"].concat(),
        ["wal", "let"].concat(),
        ["scri", "pto"].concat(),
        ["rad", "ix"].concat(),
        ["based on ", "rust"].concat(),
        ["inspired by ", "rust"].concat(),
        ["baseada em ", "rust"].concat(),
        ["inspirada em ", "rust"].concat(),
        ["sintaxe de ", "rust"].concat(),
        ["rust ", "syntax"].concat(),
    ]
    .to_vec();
    let mut files = Vec::new();
    walk(&root(), &mut files);
    let mut checked = 0;
    for path in &files {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ["rs", "glofy", "md", "toml"].contains(&ext) {
            checked += 1;
            let text = std::fs::read_to_string(path).unwrap().to_lowercase();
            let cleaned = text
                .replace("sem criptomoeda", "")
                .replace("nada de criptomoeda", "")
                .replace("not a cryptocurrency", "")
                .replace("no cryptocurrency", "")
                .replace("não é baseada em nenhuma outra linguagem", "")
                .replace("not based on any other language", "");
            for word in &banned {
                assert!(!cleaned.contains(word.as_str()), "{word} em {}", path.display());
            }
        }
    }
    assert!(checked > 20);
}

#[test]
fn imports_resolve_from_own_stdlib() {
    let mut program = parse("use glofy::math;\nmain { print(1); }").unwrap();
    resolve_imports(&mut program, &root().join("std")).unwrap();
    assert!(program.components.iter().any(|c| c.name == "GloFyStdMath"));
}


// ---------- native backend ----------

fn native_temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glofy-native-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_native_binary(path: &Path, args: &[&str]) -> (bool, String, String) {
    let out = Command::new(path).args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn expected_output(path: &Path) -> String {
    let mut host = Simulator::new(load_program(path).unwrap());
    let mut lines = host.run_main().unwrap();
    for (name, values) in &host.events {
        let joined: Vec<String> = values.iter().map(fmt_value).collect();
        lines.push(format!("event {name}: {}", joined.join(", ")));
    }
    lines.join("\n") + "\n"
}

#[test]
fn native_examples_match_simulator() {
    // Every example compiled to a real ELF executable (own emitter
    // + system as/ld) prints exactly what the simulator prints,
    // events included.
    let mut examples: Vec<_> = std::fs::read_dir(root().join("examples"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "glofy").unwrap_or(false))
        .collect();
    examples.sort();
    assert!(examples.len() >= 10);
    for path in examples {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let exe = native_temp(&name).join(&name);
        native_build(&load_program(&path).unwrap(), &exe).unwrap();
        let (ok, stdout, stderr) = run_native_binary(&exe, &[]);
        assert!(ok, "{name} native failed: {stderr}");
        assert_eq!(stdout, expected_output(&path), "{name}");
    }
}

#[test]
fn native_exact_decimal_utf8_and_failures() {
    let dir = native_temp("probe");
    let src = dir.join("probe.glofy");
    std::fs::write(
        &src,
        "main { print(0.1 + 0.2); print(1 / 3); print(\"ação\".len()); \
         print(\"ação\".split(\"\")); print(\"ação\".char_at(1)); }",
    )
    .unwrap();
    let exe = dir.join("probe");
    native_build(&load_program(&src).unwrap(), &exe).unwrap();
    let (ok, stdout, stderr) = run_native_binary(&exe, &[]);
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "0.3\n0.333333333333\n4\n[a, ç, ã, o]\nç\n");

    // require failure exits nonzero with the bilingual message.
    std::fs::write(
        &src,
        "main { require(1 > 2, \"falhou | failed\"); print(\"nunca\"); }",
    )
    .unwrap();
    native_build(&load_program(&src).unwrap(), &exe).unwrap();
    let (ok, stdout, stderr) = run_native_binary(&exe, &[]);
    assert!(!ok);
    assert!(!stdout.contains("nunca"));
    assert!(stderr.contains("falhou | failed"), "{stderr}");
}

#[test]
fn native_optimization_layer_numeric_unboxed() {
    // Optimization layer: numeric functions/loops compile unboxed
    // (mantissa+scale in registers, magic remainder, cached
    // literals) with semantics identical to the simulator.
    let dir = native_temp("opt");
    let src = dir.join("opt.glofy");
    std::fs::write(
        &src,
        "fn fib(n: Decimal) -> Decimal { if (n < 2) { return n; } \
         return fib(n - 1) + fib(n - 2); } \
         fn media(a: Decimal, b: Decimal) -> Decimal { return (a + b) / 2; } \
         main { let total = 0; let i = 0; \
         while (i < 100000) { total = total + i % 7; i = i + 1; } \
         print(total); print(fib(20)); print(media(0.1, 0.2)); \
         print(10 % 3); print((0 - 10) % 3); print(10.5 % 3); \
         print(1 / 3); print(2.5 * 4); let s = 0; \
         for k in range(1, 101) { s = s + k; } print(s); \
         print(123456789 + 1); print(\"lit\", \"lit\"); }",
    )
    .unwrap();
    let exe = dir.join("opt");
    native_build(&load_program(&src).unwrap(), &exe).unwrap();
    let (ok, stdout, stderr) = run_native_binary(&exe, &[]);
    assert!(ok, "{stderr}");
    assert_eq!(stdout, expected_output(&src));
    assert!(stdout.contains("299995"), "{stdout}");
    assert!(stdout.contains("6765"), "{stdout}");

    // division by zero in unboxed code keeps the bilingual error
    std::fs::write(
        &src,
        "fn f(x: Decimal) -> Decimal { return x / (x - x); } \
         main { print(f(3)); }",
    )
    .unwrap();
    native_build(&load_program(&src).unwrap(), &exe).unwrap();
    let (ok, _stdout, stderr) = run_native_binary(&exe, &[]);
    assert!(!ok);
    assert!(stderr.contains("division by zero"), "{stderr}");
}

#[test]
fn native_compiler_binary_runs_voting_without_host() {
    // The compiler written in GloFy, compiled natively, runs the
    // voting example by itself (input_text/input_mode/library_text
    // are native runtime services).
    let dir = native_temp("compiler");
    let exe = dir.join("glofy-compiler");
    native_build(&load_selfhost("compiler.glofy"), &exe).unwrap();
    let votacao = root().join("examples/votacao.glofy");
    let (ok, stdout, stderr) = run_native_binary(
        &exe,
        &[votacao.to_str().unwrap(), "run"],
    );
    assert!(ok, "{stderr}");
    assert_eq!(stdout, expected_output(&votacao));
}

#[test]
fn native_runtime_chunks_in_compiler_are_current() {
    // The runtime assembly embedded in compiler.glofy must be the
    // current own runtime; regenerate with emit-runtime-glofy.
    let compiler = std::fs::read_to_string(root().join("selfhost/compiler.glofy")).unwrap();
    let start = compiler.find("// BEGIN native runtime").unwrap();
    let end_marker = "// END native runtime assembly\n";
    let end = compiler.find(end_marker).unwrap() + end_marker.len();
    assert_eq!(&compiler[start..end], runtime_glofy_chunks());
}

#[test]
#[ignore]
fn native_compiler_emits_itself_fixed_point() {
    // Full bootstrap, proved manually in release: the native
    // compiler binary emits assembly for compiler.glofy, that
    // assembly assembles/links into a second compiler, and the
    // second compiler emits byte-identical assembly for the same
    // source. Ignored by default (self-emission takes seconds and
    // gigabytes of bump heap); run with --ignored.
    let dir = native_temp("bootstrap");
    let gen0 = dir.join("glofy-compiler-gen0");
    native_build(&load_selfhost("compiler.glofy"), &gen0).unwrap();
    let compiler_src = root().join("selfhost/compiler.glofy");
    let (ok, asm1, stderr) = run_native_binary(
        &gen0,
        &[compiler_src.to_str().unwrap(), "native"],
    );
    assert!(ok, "{stderr}");
    let asm_path = dir.join("compiler-gen1.s");
    std::fs::write(&asm_path, &asm1).unwrap();
    let obj_path = dir.join("compiler-gen1.o");
    assert!(Command::new("as")
        .args(["--64", "-o"])
        .arg(&obj_path)
        .arg(&asm_path)
        .status()
        .unwrap()
        .success());
    let gen1 = dir.join("glofy-compiler-gen1");
    assert!(Command::new("ld")
        .arg("-o")
        .arg(&gen1)
        .arg(&obj_path)
        .status()
        .unwrap()
        .success());
    let (ok, asm2, stderr) = run_native_binary(
        &gen1,
        &[compiler_src.to_str().unwrap(), "native"],
    );
    assert!(ok, "{stderr}");
    assert_eq!(asm1, asm2);
}

#[test]
fn windows_backend_asm_and_pe() {
    // Windows x86-64 backend: same emitter/runtime, Win32 OS layer.
    // The assembly must carry the Windows entry and kernel32 calls
    // and no Linux syscall instruction.
    let program = load_example("votacao.glofy");
    let asm = windows_asm(&program).unwrap();
    assert!(asm.contains("mainCRTStartup"), "windows entry");
    assert!(asm.contains("__imp_WriteFile"), "kernel32 WriteFile");
    assert!(asm.contains("__imp_VirtualAlloc"), "kernel32 VirtualAlloc");
    assert!(!asm.contains("\tsyscall\n"), "no Linux syscall left");
    // PE structure when clang+lld are available for the final step
    // (skipped, not failed, on machines without LLVM tools; the
    // .exe itself is exercised under Wine in manual verification).
    let exe = native_temp("windows").join("votacao.exe");
    match windows_build(&program, &exe) {
        Ok(_) => {
            let bytes = std::fs::read(&exe).unwrap();
            assert_eq!(&bytes[0..2], b"MZ", "DOS header");
            let pe_off = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
            assert_eq!(&bytes[pe_off..pe_off + 4], b"PE\0\0", "PE signature");
            let machine = u16::from_le_bytes(bytes[pe_off + 4..pe_off + 6].try_into().unwrap());
            assert_eq!(machine, 0x8664, "x86-64 machine");
            let magic = u16::from_le_bytes(bytes[pe_off + 24..pe_off + 26].try_into().unwrap());
            assert_eq!(magic, 0x20b, "PE32+ optional header");
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("kernel32.dll"), "imports kernel32 only");
        }
        Err(e) if e.contains("not found") => {}
        Err(e) => panic!("windows_build failed: {e}"),
    }
}
