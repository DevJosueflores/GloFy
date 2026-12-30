# GloFy Language

![GloFy](assets/glofy-logo.jpg)

**Criada pelo Desenvolvedor Josué Flores.**

## ⚡ Speed — measured, same program, same machine

Reference program: 20-million loop + recursive `fib(28)`, identical output
(`loop: 59999997 | fib: 317811`), best of 21 interleaved rounds.
Full method and sources in [`benchmarks/RESULTADOS.md`](benchmarks/RESULTADOS.md).

| Language | Time |
| --- | ---: |
| **GloFy** | **17.1 ms** |
| Rust `-O` | 31.4 ms |
| C `-O2` | 31.6 ms |
| Java (Temurin 17) | 101.2 ms |
| Python | 2,860 ms |

In this program GloFy is about **1.8× faster than Rust/C** and **5.9× faster
than Java** (Java time includes JVM startup + JIT warm-up). The native GloFy
binary is ~31 KiB. This is one reference program, not a claim about every
workload — run the benchmark yourself from `benchmarks/`.

## 📚 A giant own standard library — written in GloFy itself

- **1,320 modules** in [`std/`](std/) — every one written in `.glofy`
- **4,684 components**
- **24,113 methods**
- From CPF validation to rocket delta-v, perceptrons, graphs, finance,
  science, physics, simulated quantum/hardware and defensive security —
  without depending on anyone else's library
- More modules than Python's ~192 public top-level modules and Java's
  ~177 packages; more components than the ~4,495 public classes/interfaces
  counted in JDK 21 (common estimates say ~5,000 Java classes)

## 🎓 Learn it here

- **200 lessons with exercises**, zero to advanced, in the site
  ([`site/index.html`](site/index.html) — open it, or use the full-screen
  **GloFy IDE** inside it with plugins, debugger, terminal, live preview
  and Linux/Windows compilation)
- Runnable programs in [`examples/`](examples/) — voting with duplicate-vote
  blocking, bank, shop, game, server, automation, science, engineering…
- **GloFy VM**, our own virtual machine written in GloFy, in [`vm/`](vm/)
- The compiler itself is written in GloFy:
  [`selfhost/compiler.glofy`](selfhost/compiler.glofy), native Linux ELF and
  Windows PE `.exe` backends, byte-identical fixed-point self-compilation

```glofy
main {
    print("Ola, GloFy!");
}
```


**GloFy** is a general-purpose, long-scale programming language
with its **own independent identity**: own syntax, own semantics
and own standard library written from scratch. It is not based on
any other language, and it is not a cryptocurrency language: it is
for applications and systems of any kind — account systems, shops,
games, servers, automation, data, files, network services, voting
and tasks — in a few lines, built to grow toward larger systems.

The language builds **itself**: the standard library is written
in GloFy (`std/`), and the whole compiler — lexer, full parser,
safety checks, simulator, backend generator and **native code
emitter** — is written in GloFy in `selfhost/compiler.glofy`.
Compiled natively, that compiler runs without any host, emits
complete x86-64 assembly (with the own runtime embedded) for
any GloFy program — including itself, to a byte-identical fixed
point — for Linux (ELF, via the system `as`/`ld`) and for
Windows (PE `.exe`, via clang/lld as the final COFF/PE step). The toolchain host in
`toolchain/` remains only as a temporary internal bootstrap
stage, documented as such, never the base or identity of the
language (see [selfhost/README.md](selfhost/README.md)).

It ships with a working toolchain:

- **Parser** for `.glofy` source files: components, free functions,
  `for`/`while`/`if`, lists, maps, text, exact decimal numbers
- **Simulator** that executes programs locally (accounts and
  transfers between them, shop, game, server routes, task queues,
  data tables, files, events, inventory of unique items, voting)
- **Own stdlib written in GloFy itself** in `std/` (`glofy::data`,
  `glofy::collections`, `glofy::math`, `glofy::access`,
  `glofy::events`, `glofy::files`, `glofy::network`, `glofy::tasks`,
  `glofy::resource`, and the heavy-area modules `glofy::science`,
  `glofy::physics`, `glofy::quantum`, `glofy::security`,
  `glofy::hardware`) plus the native library `lib/glofy_std` —
  user code only imports `glofy::...`; any other import is an error
- **Self-hosting**: the full compiler written in `.glofy` in
  `selfhost/compiler.glofy` — lexer, parser, checks, simulator,
  backend generator, native emitter — plus own resources
  `input_text()`, `input_mode()`, `program_text()`,
  `library_text(name)` and `kind_of(value)` so GloFy programs can
  build GloFy programs (see [selfhost/README.md](selfhost/README.md))
- **Native backend**: own x86-64 assembly emitter + own runtime
  (no libc, dynamic values, exact decimals, UTF-8 text) producing
  real executables for **Linux x86-64 (ELF)** and **Windows
  x86-64 (PE `.exe`, kernel32 only)**; every example compiled
  natively prints exactly what the simulator prints, events
  included, and the compiler compiled natively emits itself to a
  byte-identical fixed point. The Windows `.exe` files were
  exercised under Wine 10.0 (all 15 examples identical to the
  simulator, the compiler itself running as `.exe` and emitting
  Windows assembly that assembled and ran); they have not yet
  been run on a real Windows machine
- **Transpiler** that generates backend code on `glofy_std`
- **High-level apps**: `app bank/shop/game/server/automation/database`
  expands to a complete system in a few lines
- **Native safety**: declarative access `#[only(owner)]`, safety
  `limits { max_transfer, max_total, max_share_percent }`, events,
  safe math, bilingual PT/EN errors, compiler checks (access,
  balance, totals, undefined names)

Resource safety is a general concept here: a `Store` holds a
quantity (stock, seats, quota, points, account balance as plain
data), a `Parcel` is an owned amount taken from a store that cannot
be duplicated or spent twice, and a `Receipt` is a read-only view.

## Heavy areas (modeling and simulation)

The own library also covers heavy areas, all written in GloFy with
6-decimal numeric precision, identical in the simulator, in the
compiler written in GloFy and in the native executable:

- `glofy::science` — numeric math (sqrt by Newton iteration, ln/exp/
  sin/cos by series), statistics (mean, variance, stddev, median),
  vectors and linear regression
- `glofy::physics` — mechanics, projectile, circular orbit, rocket
  delta-v (Tsiolkovsky), structures (stress, safety factor), torque,
  electricity and gears
- `glofy::quantum` — simulated quantum computing: one qubit and an
  entangled Bell pair, X/Z/H/CNOT gates, probabilities and
  measurement with a caller-supplied roll
- `glofy::security` — defensive investigation: text fingerprint,
  hash-chained audit diary, failed-login lockout and statistical
  anomaly detection
- `glofy::hardware` — simulated embedded device: digital pins, PWM,
  bit register, tick clock, watchdog and sensor readings

Honest scope: this is modeling and simulation proved by running
examples and tests. It does not certify real rockets or structures,
is not real quantum hardware, does not access physical GPIO, and
the security module is defensive (protect/investigate own systems),
not an intrusion tool.

## Quick start

```bash
cargo run -p glofy -- check examples/contas.glofy
cargo run -p glofy -- run   examples/contas.glofy      # account system
cargo run -p glofy -- run   examples/votacao.glofy     # voting program
cargo run -p glofy -- run   examples/banco-curto.glofy # bank in a few lines
cargo run -p glofy -- run   examples/servidor-curto.glofy
cargo run -p glofy -- run   examples/biblioteca.glofy  # whole stdlib
cargo run -p glofy -- run   examples/ciencia.glofy     # science/statistics
cargo run -p glofy -- run   examples/engenharia.glofy  # physics/engineering/rocket
cargo run -p glofy -- run   examples/quantica.glofy    # simulated quantum
cargo run -p glofy -- run   examples/investigacao.glofy # defensive investigation
cargo run -p glofy -- run   examples/hardware.glofy    # simulated embedded device
cargo run -p glofy -- self       examples/votacao.glofy # compiled+run by GloFy itself
cargo run -p glofy -- self-check examples/votacao.glofy
cargo run -p glofy -- self-build examples/votacao.glofy
cargo run -p glofy -- run        selfhost/compiler.glofy # compiler demo + self-parse
cargo run -p glofy -- self       selfhost/compiler.glofy # compiler interpreting itself
cargo run -p glofy -- build examples/contas.glofy -o generated/contas.rs
cargo run -p glofy -- native examples/votacao.glofy -o votacao   # real ELF executable
./votacao
cargo run -p glofy -- windows examples/votacao.glofy -o votacao.exe  # real PE executable
cargo run -p glofy -- self-windows examples/votacao.glofy  # Windows assembly emitted by GloFy
cargo run -p glofy -- native selfhost/compiler.glofy -o glofy-compiler
./glofy-compiler examples/votacao.glofy run        # compiler in GloFy, native, no host
./glofy-compiler examples/votacao.glofy native > votacao.s   # assembly emitted by GloFy
as --64 -o votacao.o votacao.s && ld -o votacao votacao.o && ./votacao
cargo test
```

Running the voting example prints:

```text
Ana: 3
Bruno: 1
Carla: 1
total de votos: 5
vencedor: Ana
```

## A taste of GloFy

Every program starts from the `main` block:

```glofy
main {
    print("Ola, GloFy!");
}
```

Components carry state, access rules and events:

```glofy
component Conta {
    state {
        store: Store,
        total: Decimal,
        owner: String,
    }

    init(name: String, amount: Decimal) -> Component {
        let parcel = resource(name, amount);
        return instantiate(Self {
            store: Store::from(parcel),
            total: amount,
            owner: caller(),
        });
    }

    #[only(owner)]
    method fund(amount: Decimal) {
        require(amount > 0, "amount must be positive");
        self.store.increase(amount);
        self.total = self.total + amount;
    }

    method withdraw(amount: Decimal) -> Parcel {
        require(amount > 0, "amount must be positive");
        require(amount <= self.store.amount(), "insufficient balance");
        return self.store.take(amount);
    }
}
```

And a whole bank account system in a few lines:

```glofy
app bank MeuBanco {
    currency: "BRL";
    reserve: 1000000;
}
```

That declaration expands to state, store, owner-only withdrawal,
safety limits and events. Shop, game, server, automation and
database work the same way; see `examples/`.

See [SPEC.md](SPEC.md) for the full language specification.

## Optimization layer

Numeric functions and loops compile unboxed (mantissa + scale in
registers, no cell allocation), with register locals, direct
comparison jumps, magic-multiplication remainder, constant
folding and cached immutable literals; the runtime shares single
cells for small integers and `true`/`false`/`none`. Measured in
[benchmarks/RESULTADOS.md](benchmarks/RESULTADOS.md): a 20M loop
plus recursive `fib(28)` went from running out of memory to
0.081s, then 0.0179s with integer specialization and counted-loop
unrolling (best of 21 interleaved runs; Rust -O 0.0314s, C -O2
0.0316s, interpreted reference 2.860s, same machine and output).
The standard library now has 1,320 modules, 4,684 components and
24,113 methods, all written in GloFy. Against Java honestly: the
JDK 21 counts about 4,495 public classes/interfaces (roughly
5,000 in common estimates), so GloFy now passes Java in
component/class count too (4,684 vs about 4,495 counted in JDK 21; common estimates near 5,000 remain above); it also passes
that class count in methods (24,113) and passes Java's roughly
177 packages in modules (1,320). Different metrics, stated as such.

## Comparison with 50 languages (honest)

GloFy today: **1,320 modules, 4,684 components and 24,113 methods**;
measured speed on the reference program (20M loop + recursive
`fib(28)`, same machine, best of 21 interleaved runs): **GloFy
17.9 ms**. Library counts are only compared where we already have
a known number (Python, Go, Java, Node.js and Rust's lean core);
speed is only claimed where we measured it (Rust, C, Python and Java).
Everywhere else the table says **not measured** — expectations
from the execution model are not proof and do not enter the count.
**Honest summary:** in measured speed GloFy passes **4 of 4**
measured languages; in library counts we know, it passes Python,
Go, Node.js and Rust in modules, and Java too (passes
packages, methods and components/classes vs the JDK 21 count); the other 45 have no
comparable count in our sources, so we claim neither passing nor
losing there without measuring/counting one by one. Sources:
`benchmarks/RESULTADOS.md` (speed) and the library section of the
site (Python/Go/Java/Node/Rust counts). One reference program is
not a general law for all code.

| # | Language | Model | Library vs GloFy (1,320 modules) | Speed vs GloFy (17.9 ms) |
| ---: | --- | --- | --- | --- |
| 1 | C | native compiled | no comparable count in our sources | measured: 31.6 ms — GloFy passes (17.9 ms) |
| 2 | C++ | native compiled | no comparable count | not measured |
| 3 | Rust | native compiled | lean core — GloFy passes in modules | measured: 31.4 ms — GloFy passes (17.9 ms) |
| 4 | Go | native compiled | ~200 packages — GloFy passes (1,320 modules) | not measured |
| 5 | Zig | native compiled | no comparable count | not measured |
| 6 | D | native compiled | no comparable count | not measured |
| 7 | Nim | native compiled | no comparable count | not measured |
| 8 | Crystal | native compiled | no comparable count | not measured |
| 9 | Swift | native compiled | no comparable count | not measured |
| 10 | Objective-C | native compiled | no comparable count | not measured |
| 11 | Fortran | native compiled | no comparable count | not measured |
| 12 | Ada | native compiled | no comparable count | not measured |
| 13 | Pascal | native compiled | no comparable count | not measured |
| 14 | V | native compiled | no comparable count | not measured |
| 15 | Odin | native compiled | no comparable count | not measured |
| 16 | Haskell | compiled (GHC) | no comparable count | not measured |
| 17 | OCaml | native compiled | no comparable count | not measured |
| 18 | Julia | JIT | no comparable count | not measured |
| 19 | Dart | JIT/AOT | no comparable count | not measured |
| 20 | Java | VM/JIT | GloFy passes packages (~177), methods (24,113) and components vs JDK 21 classes (~4,495 vs 4,684 components) | measured: 101.2 ms best / 107.5 ms median (Temurin 17, whole process incl. JVM startup; GloFy 17.1/17.5 ms in the same session) — GloFy passes |
| 21 | C# | VM/JIT | no comparable count | not measured |
| 22 | Kotlin | VM/JIT | no comparable count | not measured |
| 23 | Scala | VM/JIT | no comparable count | not measured |
| 24 | Groovy | VM/JIT | no comparable count | not measured |
| 25 | Clojure | VM/JIT | no comparable count | not measured |
| 26 | F# | VM/JIT | no comparable count | not measured |
| 27 | Erlang | VM | no comparable count | not measured |
| 28 | Elixir | VM | no comparable count | not measured |
| 29 | JavaScript (Node.js) | JIT | ~40 core modules — GloFy passes in modules | not measured |
| 30 | TypeScript | via JavaScript/JIT | no comparable count | not measured |
| 31 | Python | interpreted | ~192 top-level modules / 296 names — GloFy passes (1,320) | measured: 2,860 ms — GloFy passes (17.9 ms) |
| 32 | Ruby | interpreted | no comparable count | not measured |
| 33 | PHP | interpreted/JIT | no comparable count | not measured |
| 34 | Perl | interpreted | no comparable count | not measured |
| 35 | Lua | interpreted/JIT | no comparable count | not measured |
| 36 | R | interpreted | no comparable count | not measured |
| 37 | MATLAB | interpreted/JIT | no comparable count | not measured |
| 38 | Bash | interpreted (shell) | no comparable count | not measured |
| 39 | PowerShell | interpreted | no comparable count | not measured |
| 40 | Tcl | interpreted | no comparable count | not measured |
| 41 | Scheme | interpreted/compiled | no comparable count | not measured |
| 42 | Common Lisp | compiled/interpreted | no comparable count | not measured |
| 43 | Prolog | interpreted/compiled | no comparable count | not measured |
| 44 | Smalltalk | VM/JIT | no comparable count | not measured |
| 45 | APL | interpreted | no comparable count | not measured |
| 46 | COBOL | native compiled | no comparable count | not measured |
| 47 | Assembly x86-64 | manual, no standard library | no comparable standard library | not measured (hand-optimized code tends to be the ceiling) |
| 48 | Solidity | EVM (not directly comparable) | no comparable count | not comparable on this program |
| 49 | Move | blockchain VM (not directly comparable) | no comparable count | not comparable on this program |
| 50 | SQL | declarative (database) | no comparable count | not comparable on this program |

## Status and limits (honest)

Version 0.6. The simulator runs for real, locally, with tests, and
`lib/glofy_std` compiles and passes its own cargo tests. The
native backend is real: own emitter + own runtime produce ELF
executables for Linux x86-64 (final assembly/link step is the
system `as`/`ld`) and PE executables for Windows x86-64 (final
COFF/PE step is clang + lld, import library generated from the
own kernel32 definition; the `.exe` imports kernel32 only and
was verified under Wine, not yet on real Windows), all examples
match the simulator exactly
when compiled natively, and the compiler written in GloFy —
compiled natively — runs programs, emits native assembly for
them, and emits itself to a byte-identical fixed point, so the
temporary host is no longer needed to build or run GloFy
programs; it remains in the tree only as the bootstrap/reference
stage. Honest limits: native targets are Linux and Windows
x86-64 (no operating-system target yet, no other architectures,
Windows verified under Wine only so far); native
decimals use an i64 mantissa + scale (the simulator's is wider);
files, network and tasks are in-memory runtime services, not
disk/network OS integration; the native heap is a bump allocator
without garbage collection, so very large compilations use
gigabytes of virtual memory. Nothing here has been published.

## License

GloFy is open source, licensed under the
[Apache License, Version 2.0](LICENSE) — including its express
grant of patent rights. Copyright 2026 Josué Flores.
