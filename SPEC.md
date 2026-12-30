# GloFy Language Specification (v0.6)

**Criada pelo Desenvolvedor Josué Flores.**

GloFy is a **general-purpose, long-scale programming language**
with its **own independent identity**: own syntax, own semantics
and **own standard library written from scratch** (`std/` in GloFy
itself + `lib/glofy_std` native). It is not based on any other
language, and it is not a cryptocurrency language. It serves
applications and systems of any kind: account systems, shops,
games, servers, automation, data, files, network services, voting,
tasks — and is built to grow toward larger systems.

The language builds itself: the library and the full compiler —
lexer, parser, safety checks, simulator, backend generator and
native code emitter — are written in GloFy (`std/`,
`selfhost/compiler.glofy`). Compiled natively, the compiler runs
without a host and emits complete native assembly for GloFy
programs, including itself to a byte-identical fixed point. The
toolchain host in `toolchain/` is a temporary internal bootstrap
stage only, documented as such in
[selfhost/README.md](selfhost/README.md); it is never the base or
identity of the language.

User code imports only `glofy::...`; any other import is a compiler
error with a bilingual message.

## File format

- Extension: `.glofy`
- Comments: `// ...`
- A program declares `component`s, free `fn` functions, high-level
  `app` declarations and optionally a `main` block (local simulator
  driver). The standard entry point is the `main` block:

```glofy
main {
    print("Ola, GloFy!");
}
```

## Components and functions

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

    method balance() -> Decimal {
        return self.store.amount();
    }
}

fn dobro(n: Decimal) -> Decimal {
    return n * 2;
}
```

- `component Name { ... }` — a system piece with state and methods.
- `state { field: Type, ... }` — types: `Decimal`, `String`, `Bool`,
  `Int`, `List<T>`, `Map<K>`, `Store`, `Parcel`, `Receipt`, `Table`,
  `Files`, `Network`, `Tasks`, `EventLog`, `Component`.
- `init(...) -> Component` — constructor; must return
  `instantiate(Self { ... })` with every declared state field.
- `method name(params) -> Type { ... }` — method on the component.
- `#[only(owner)]` / `#[role(admin)]` before a method restricts it to
  the caller stored in the named state field; `#[public]` marks an
  intentionally open method. The simulator enforces access.
- `fn name(params) -> Type { ... }` — free function; recursion is
  normal programming (parsers, trees, mathematics).
- Instantiate with `Conta::instantiate("saldo", 1000)`.

## Resource safety (general concept)

A resource is any named quantity or set of unique items in a system:
account balance as plain data, stock, seats, quota, points,
inventory items. A quantity resource is identified by name (its
unit), so every account in `"saldo"` holds the same unit and parcels
move between accounts of the same system.

| GloFy | Meaning |
|---|---|
| `resource(name, amount)` | create a quantity, returns an owned `Parcel` |
| `unique_items(name, count)` / `unique_item(name, id)` | unique inventory items with ids |
| `Store::from(parcel)` | hold a parcel inside component state |
| `Store::empty()` | empty store, adopts the first deposited resource |
| `store.put(parcel)` | deposit |
| `store.take(amount)` | withdraw an owned `Parcel` |
| `store.take_item(id)` | take one unique item |
| `store.amount()` | current quantity |
| `store.increase(amount)` / `store.decrease(amount)` | grow/shrink the total (guard with `#[only(...)]`) |
| `store.receipt()` | read-only `Receipt` view |
| `parcel.amount()` / `parcel.take(amount)` / `parcel.put(other)` / `parcel.destroy()` | inspect, split, merge, destroy |

Rules enforced by the simulator: amounts are positive where required;
a store/parcel cannot give more than it holds; a store only accepts
its own resource; a parcel deposited once is empty afterwards, so
the same quantity cannot be spent twice; `require(cond, "message")`
aborts the call when false.

Safety limits in a component:

```glofy
limits {
    max_transfer: 10000,
    max_total: 10000000,
    max_share_percent: 50
}
```

plus per-method `#[max_transfer(1000)]`. Enforced by the simulator
with bilingual errors.

## Statements and expressions

- `let name = expr;`, assignment `self.field = expr;` / `name = expr;`
  / `items[0] = expr;`
- `return expr;`, `if (cond) { ... } else if (...) { ... } else { ... }`,
  `while (cond) { ... }`, `for item in list { ... }`
- Operators: `+ - * / %`, `== != < > <= >=`, `&& || !`; `+` also
  concatenates text.
- Literals: exact decimal numbers (`1000`, `1.5`), strings, `true` /
  `false`, lists (`[1, 2]`). Numbers are exact decimals, never floats.
- Builtins: `print(...)`, `caller()`, `set_caller("alice")`
  (simulator), `require(cond, msg)`, `resource(...)`,
  `unique_items(...)`, `map()`, `table()`, `files()`, `network()`,
  `task_queue()`, `event_log()`, `range(n)`, `len(x)`, `text(x)`,
  `number(text)`, `instantiate(Self {...})`.
- List methods: `push/pop/len/get/sum/contains/remove`; map methods:
  `put/get/has/len/keys`; text methods:
  `len/upper/lower/trim/contains/starts_with/char_at/substring/split/replace`.
- Events: `event Transfer(amount: Decimal);` + `emit Transfer(amount);`
  Recorded by the simulator, printed by `run`, generated as backend
  structs by `build`.

## Standard library (own, written in GloFy)

`use glofy::data;` (tables), `glofy::collections` (list/map
registry), `glofy::math` (safe math), `glofy::access` (declarative
access), `glofy::events` (event log), `glofy::files` (named text
files), `glofy::network` (routes/responses server), `glofy::tasks`
(task queue automation), `glofy::resource` (account + inventory with
resource safety), and the heavy-area modules `glofy::science`
(numeric math + statistics + regression), `glofy::physics`
(mechanics, projectile, orbit, rocket delta-v, structures,
electricity), `glofy::quantum` (simulated qubit + Bell pair),
`glofy::security` (defensive investigation: fingerprint, hash-chained
audit diary, login lockout, anomaly detection) and `glofy::hardware`
(simulated embedded device: pins, PWM, bit register, watchdog,
sensors). Heavy-area numeric precision is 6 decimal places, computed
with own long division in GloFy so results are identical in the
simulator, the self-hosted compiler and the native executable.
Modeling/simulation only: no certified rocket/structure, no real
quantum hardware, no physical GPIO. In the simulator, files/network/tasks run on
in-memory runtime services; the native `glofy_std` carries the same
models with its own tests.

## High-level apps

`app bank Name { currency: "BRL"; reserve: N; }` (account system,
balance as plain data), `app shop Name { price: N; stock: N; }`,
`app game Name { prize: N; }`, `app server Name { port: N; }`,
`app automation Name { }`, `app database Name { }` — each expands to
a complete component with state, access, limits and events.

## Toolchain

```bash
cargo run -p glofy -- check examples/contas.glofy   # parse + validate
cargo run -p glofy -- run   examples/contas.glofy   # execute main in simulator
cargo run -p glofy -- run   examples/votacao.glofy  # voting program
cargo run -p glofy -- build examples/contas.glofy -o generated/contas.rs
cargo run -p glofy -- self       examples/votacao.glofy # via compiler in GloFy
cargo run -p glofy -- self-check examples/votacao.glofy
cargo run -p glofy -- self-build examples/votacao.glofy
cargo run -p glofy -- self       selfhost/compiler.glofy # compiler interpreting itself
cargo run -p glofy -- native examples/votacao.glofy -o votacao  # real ELF executable
cargo run -p glofy -- native-asm examples/votacao.glofy         # own assembly
cargo run -p glofy -- self-native examples/votacao.glofy        # assembly emitted by GloFy
cargo run -p glofy -- windows examples/votacao.glofy -o votacao.exe  # real PE executable
cargo run -p glofy -- windows-asm examples/votacao.glofy    # own Windows assembly
cargo run -p glofy -- self-windows examples/votacao.glofy   # Windows assembly emitted by GloFy
cargo run -p glofy -- native selfhost/compiler.glofy -o glofy-compiler
./glofy-compiler examples/votacao.glofy run   # native compiler, no host
./glofy-compiler examples/votacao.glofy native > votacao.s
cargo test
```

`build` transpiles to backend code on the own `glofy_std` library.
`native` compiles to a real ELF executable for Linux x86-64 with
the own emitter and own runtime (syscalls only, no libc; the final
assembly/link step is the system `as`/`ld`); `native-asm` prints
that assembly. `windows` compiles the same program to a real PE
executable for Windows x86-64: same emitter and runtime, with the
operating-system layer (process entry, heap reserve/commit,
console UTF-8 output, file reading, exit code) on the Windows API
(kernel32 only, no libc); the final COFF/PE step is clang + lld
with an import library generated from the own kernel32 definition.
`windows-asm` prints that assembly and `self-windows` has the
compiler written in GloFy emit it. The Windows executables were
verified under Wine 10.0 — all 15 examples print exactly what the
simulator prints, and the compiler itself runs as a `.exe` and
emits Windows assembly that assembles and runs — but have not yet
been run on a real Windows machine. The `self*` commands hand the program text to
`selfhost/compiler.glofy`: parsing, checking, simulating, backend
generation and native emission for the target are done by GloFy
code. Own language resources for building programs in GloFy:
`input_text()`, `input_mode()` (`"run"`, `"check"`, `"build"`, `"native"` or
`"native-windows"`), `program_text()` (the running program's own source),
`library_text(name)` (an own library module's source) and
`kind_of(value)`. In a native executable these read the file named
by the first argument, the mode from the second, the embedded
program text and `std/<name>.glofy` beside the working directory.
The host that runs the `self*` commands is a temporary internal
bootstrap stage (see Self-hosting); the language identity, syntax,
semantics and library are GloFy's own.

Optimization layer (native backend): functions and loops that
only touch `Decimal` values compile unboxed — mantissa and scale
travel in registers/stack slots with no cell allocation, integer
locals live in registers, comparisons become direct jumps,
remainder by a constant becomes magic multiplication instead of
the slow division instruction, constants fold at compile time and
immutable literals are built once and reused. The dynamic runtime
shares single cells for small integers (-64..8192) and
`true`/`false`/`none`, and integer operations skip decimal
alignment. Measured in `benchmarks/` (20M loop + recursive
`fib(28)`, best of 5): before the layer the program ran out of
memory allocating a cell per operation; after it, 0.081s, and
0.0179s with integer specialization and counted-loop unrolling
(best of 21 interleaved runs), against Rust -O at 0.0314s, C -O2
at 0.0316s and 2.860s for the interpreted reference on that
program — about 1.75x faster than Rust/C there, stated plainly
as one benchmark program, not a general law. The standard
library has 1,320 modules, 4,684 components and 24,113 methods. Honest Java comparison: about 4,495 public classes/interfaces counted in JDK 21 (roughly 5,000 estimated), so components (4,684) pass the JDK 21 class count (common estimates near 5,000 remain above); methods (24,113) pass that class count and modules (1,320) pass Java's roughly 177 packages — different metrics, not the same thing. The full unboxed code generation lives in the host
backend today; the compiler written in GloFy already emits the
optimized runtime and literal cache, and mirroring the full
unboxed generation there is the declared next step. Semantics are
unchanged and tested against the simulator (exact decimal,
division scale 12, remainder sign, bilingual division-by-zero).

Compiler checks (`check`, also on `run`/`build`): increasing or
decreasing a resource without `#[only(...)]` is an error; public
withdrawal without access or `require`, missing balance `require`,
total inconsistency and undefined names are warnings.

## Self-hosting

The language builds itself. Stages 1–5 are real today: the
standard library and the full compiler (lexer, parser, checks,
simulator, backend generator, native emitter with the own runtime
embedded) are written in `.glofy` (`std/`,
`selfhost/compiler.glofy`). All ten examples run through the
GloFy-written compiler with output and events identical to the
host, and compiled natively they match the simulator exactly. The
compiler parses and checks its own source with zero errors,
interprets itself end to end, and — compiled natively — emits
native assembly for itself that assembles into a second compiler
emitting byte-identical assembly (fixed point, proven in release;
test `native_compiler_emits_itself_fixed_point`, ignored by
default because self-emission takes seconds). The temporary host
is therefore retired as a requirement: it remains only as the
bootstrap/reference stage. The honest road is in
[selfhost/README.md](selfhost/README.md).

## Limits of v0.6 (honest)

- The simulator is the reference semantics; it is local only.
- Native target is Linux x86-64 ELF only, assembled/linked with
  the system `as`/`ld`; there is no operating-system target and no
  other architecture yet. Native values are dynamic cells; native
  exact decimals use an i64 mantissa + scale (wider in the
  simulator); native text is UTF-8 by character, with ASCII-only
  case conversion. The native heap is a bump allocator without
  garbage collection.
- Files, network and tasks are in-memory runtime services locally
  and natively; there is no disk/network operating-system
  integration yet beyond reading the input/library text files.
- Generated structural backend code on `glofy_std` remains a
  reference (the library itself compiles and passes cargo tests).
  Interpreting the compiler inside itself is slow; the native
  compiler runs normal programs in well under a second and emits
  its own assembly in seconds.
- `app bank/shop/game/server/automation/database` templates cover
  common shapes, not every system.
