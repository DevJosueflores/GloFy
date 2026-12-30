//! GloFy native backend: own code emitter generating x86-64
//! assembly (Linux) for GloFy programs, assembled and linked
//! into a real ELF executable with the system assembler/linker
//! (`as`/`ld`) as the final machine-code step. The runtime is
//! the own `native_runtime.s` (syscalls only, no libc), emitted
//! together with the generated code. Values are dynamic cells,
//! exact decimals use an i64 mantissa + scale in native code.
//!
//! Scope (honest): the whole surface language used by the
//! examples, the standard library and the compiler itself —
//! components, methods, access annotations, safety limits,
//! events, lists, maps, UTF-8 text, Store/Parcel/Receipt,
//! table/files/network/tasks/eventlog services, free functions,
//! recursion, apps. The same emitter also exists written in
//! GloFy (`NativeGen` in selfhost/compiler.glofy, with this
//! runtime embedded there); compiled natively, that compiler
//! emits this backend without the host, including for itself to
//! a byte-identical fixed point. This host copy remains as the
//! bootstrap/reference stage. Native targets: Linux x86-64 ELF and Windows x86-64 PE.

use crate::{ComponentDef, Expr, Function, GResult, Program, Stmt};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

const RUNTIME: &str = include_str!("native_runtime.s");

fn builtin_method_id(name: &str) -> Option<i64> {
    Some(match name {
        "push" => 1,
        "pop" => 2,
        "len" => 3,
        "get" => 4,
        "sum" => 5,
        "contains" => 6,
        "remove" => 7,
        "put" => 8,
        "has" => 9,
        "keys" => 10,
        "upper" => 11,
        "lower" => 12,
        "trim" => 13,
        "starts_with" => 14,
        "char_at" => 15,
        "substring" => 16,
        "split" => 17,
        "replace" => 18,
        "amount" => 19,
        "name" => 20,
        "take" => 21,
        "take_item" => 22,
        "item_ids" => 23,
        "increase" => 24,
        "decrease" => 25,
        "receipt" => 26,
        "destroy" => 27,
        "insert" => 28,
        "count" => 29,
        "all" => 30,
        "count_where" => 31,
        "find" => 32,
        "write" => 33,
        "read" => 34,
        "exists" => 35,
        "list" => 36,
        "delete" => 37,
        "route" => 38,
        "post" => 39,
        "has_route" => 40,
        "add" => 41,
        "run_next" => 42,
        "pending" => 43,
        "done_count" => 44,
        "peek" => 45,
        "record" => 46,
        "last" => 47,
        _ => return None,
    })
}

struct Codegen<'a> {
    program: &'a Program,
    out: String,
    strings: Vec<String>,
    string_ids: HashMap<String, usize>,
    method_ids: HashMap<String, i64>,
    next_method_id: i64,
    label: usize,
    // current function locals: name -> slot index (1-based below rbp)
    locals: HashMap<String, usize>,
    self_slot: Option<usize>,
    comp: Option<&'a ComponentDef>,
    epilogue: String,
    // optimization layer: numeric (unboxed) functions and locals
    numeric_fns: HashSet<String>,
    // numeric functions whose body is integer-closed (no division,
    // no scaled literals): they also get an integer-specialized
    // version taking mantissas in argument registers, entered when
    // every argument scale is zero (statically or by a runtime
    // check in the unboxed entry), with identical semantics.
    int_fns: HashSet<String>,
    int_mode: bool,
    cur_used_regs: Vec<&'static str>,
    cur_frame: Option<usize>,
    // bytes pushed by enclosing numeric loops (for-range state,
    // remainder register); a return from inside such a loop in a
    // frameless integer function must drop them before the
    // epilogue pops the callee-saved registers
    extra_stack: usize,
    // counted-loop strength reduction: inside a transformed loop,
    // `var % divisor` reads an auxiliary remainder register (plus a
    // compile-time offset for the current unrolled copy) instead of
    // recomputing the remainder each iteration.
    rem_subst: Option<RemSubst>,
    num_locals: HashMap<String, usize>,
    num_regs: HashMap<String, &'static str>,
    num_zero: HashSet<String>,
    num_literals: Vec<(i64, u32)>,
    num_literal_ids: HashMap<(i64, u32), usize>,
}

#[derive(Clone)]
struct RemSubst {
    var: String,
    divisor: i64, // absolute value, >= 2
    reg: &'static str,
    offset: i64, // (copy * step) % divisor for the copy being emitted
}

#[derive(Clone, Copy)]
enum Simple {
    Reg(&'static str),
    Imm(i64),
}

const ARG_REGS: [&str; 6] = ["rdi", "rsi", "rdx", "rcx", "r8", "r9"];
const CALLEE_REGS: [&str; 5] = ["rbx", "r12", "r13", "r14", "r15"];

impl<'a> Codegen<'a> {
    fn new(program: &'a Program) -> Self {
        Codegen {
            program,
            out: String::new(),
            strings: Vec::new(),
            string_ids: HashMap::new(),
            method_ids: HashMap::new(),
            next_method_id: 1000,
            label: 0,
            locals: HashMap::new(),
            self_slot: None,
            comp: None,
            epilogue: String::new(),
            numeric_fns: HashSet::new(),
            int_fns: HashSet::new(),
            int_mode: false,
            cur_used_regs: Vec::new(),
            cur_frame: None,
            extra_stack: 0,
            rem_subst: None,
            num_locals: HashMap::new(),
            num_regs: HashMap::new(),
            num_zero: HashSet::new(),
            num_literals: Vec::new(),
            num_literal_ids: HashMap::new(),
        }
    }

    fn emit(&mut self, s: &str) {
        self.out.push_str(s);
        self.out.push('\n');
    }

    fn fresh(&mut self, hint: &str) -> String {
        self.label += 1;
        format!(".Lg{}_{}", hint, self.label)
    }

    fn string_id(&mut self, s: &str) -> usize {
        if let Some(id) = self.string_ids.get(s) {
            return *id;
        }
        let id = self.strings.len();
        self.strings.push(s.to_string());
        self.string_ids.insert(s.to_string(), id);
        id
    }

    fn method_id(&mut self, name: &str) -> i64 {
        if let Some(id) = builtin_method_id(name) {
            return id;
        }
        if let Some(id) = self.method_ids.get(name) {
            return *id;
        }
        let id = self.next_method_id;
        self.next_method_id += 1;
        self.method_ids.insert(name.to_string(), id);
        id
    }

    /// Load a string literal value into rax. Literals are immutable,
    /// so each one is built once and cached in a static slot.
    fn load_string(&mut self, s: &str) {
        let id = self.string_id(s);
        let len = s.len();
        let done = self.fresh("strlit");
        self.emit(&format!("\tmov rax, [rip+glo_str_cell_{id}]"));
        self.emit("\ttest rax, rax");
        self.emit(&format!("\tjnz {done}"));
        self.emit(&format!("\tlea rdi, [rip+glo_str_{id}]"));
        self.emit(&format!("\tmov rsi, {len}"));
        self.emit("\tcall glo_str");
        self.emit(&format!("\tmov [rip+glo_str_cell_{id}], rax"));
        self.emit(&format!("{done}:"));
    }

    fn collect_locals(stmts: &[Stmt], locals: &mut Vec<String>) {
        for stmt in stmts {
            match stmt {
                Stmt::Let(name, _) => {
                    if !locals.contains(name) {
                        locals.push(name.clone());
                    }
                }
                Stmt::For(name, _, body) => {
                    if !locals.contains(name) {
                        locals.push(name.clone());
                    }
                    Self::collect_locals(body, locals);
                }
                Stmt::If(_, then, otherwise) => {
                    Self::collect_locals(then, locals);
                    Self::collect_locals(otherwise, locals);
                }
                Stmt::While(_, body) => Self::collect_locals(body, locals),
                _ => {}
            }
        }
    }

    fn gen_function(
        &mut self,
        label: &str,
        func: &Function,
        comp: Option<&'a ComponentDef>,
        has_self: bool,
    ) -> GResult<()> {
        let saved_locals = std::mem::take(&mut self.locals);
        let saved_self = self.self_slot.take();
        self.comp = comp;
        let mut names: Vec<String> = Vec::new();
        Self::collect_locals(&func.body, &mut names);
        for (i, name) in names.iter().enumerate() {
            self.locals.insert(name.clone(), i + 1);
        }
        // params get slots too, before sizing the frame, so a function
        // with many params + locals never writes below its own frame
        for param in &func.params {
            if !self.locals.contains_key(&param.name) {
                let slot = self.locals.len() + 1;
                self.locals.insert(param.name.clone(), slot);
            }
        }
        let frame = (self.locals.len() + 2) * 8;
        let frame = (frame + 15) & !15;
        self.epilogue = self.fresh("ret");
        self.emit(&format!("{label}:"));
        self.emit("\tpush rbp");
        self.emit("\tmov rbp, rsp");
        self.emit(&format!("\tsub rsp, {frame}"));
        // params live on the caller stack: [rbp+16+8*i], self first
        let param_base = if has_self { 1 } else { 0 };
        if has_self {
            self.self_slot = Some(0);
        }
        // bind params into locals by copying (params may be reassigned)
        for (i, param) in func.params.iter().enumerate() {
            if !self.locals.contains_key(&param.name) {
                let slot = self.locals.len() + 1;
                self.locals.insert(param.name.clone(), slot);
            }
            let slot = self.locals[&param.name];
            let offset = 16 + 8 * (param_base + i);
            self.emit(&format!("\tmov rax, [rbp+{offset}]"));
            self.emit(&format!("\tmov [rbp-{}], rax", slot * 8));
        }
        // access annotations + safety limits (methods only)
        if has_self {
            if let Some(def) = comp {
                for (ann, aargs) in &func.annotations {
                    if (ann == "only" || ann == "role") && !aargs.is_empty() {
                        self.load_string(&aargs[0]);
                        self.emit("\tpush rax");
                        self.load_string(&func.name);
                        self.emit("\tmov rdx, rax");
                        self.emit("\tpop rsi");
                        self.emit("\tmov rdi, [rbp+16]");
                        self.emit("\tcall glo_check_access");
                    }
                    if ann == "max_transfer" && !aargs.is_empty() {
                        if let Ok(limit) = crate::Decimal::parse(&aargs[0]) {
                            for param in &func.params {
                                let slot = self.locals[&param.name];
                                self.emit(&format!("\tmov rdi, [rbp-{}]", slot * 8));
                                self.emit(&format!("\tmov rsi, {}", limit.m));
                                self.emit(&format!("\tmov rdx, {}", limit.s));
                                self.emit("\tcall glo_check_limit");
                            }
                        }
                    }
                }
                let moves_out = func.return_type.as_deref() == Some("Parcel")
                    || ["withdraw", "transfer", "take"].contains(&func.name.as_str());
                if moves_out {
                    if let Some(amount_param) =
                        func.params.iter().find(|p| p.name == "amount")
                    {
                        let slot = self.locals[&amount_param.name];
                        if let Some(limit) = def.limit("max_transfer") {
                            self.emit(&format!("\tmov rdi, [rbp-{}]", slot * 8));
                            self.emit(&format!("\tmov rsi, {}", limit.m));
                            self.emit(&format!("\tmov rdx, {}", limit.s));
                            self.emit("\tcall glo_check_limit");
                        }
                        if let Some(percent) = def.limit("max_share_percent") {
                            self.emit("\tmov rdi, [rbp+16]");
                            self.emit(&format!("\tmov rsi, [rbp-{}]", slot * 8));
                            self.emit(&format!("\tmov rdx, {}", percent.m));
                            self.emit(&format!("\tmov rcx, {}", percent.s));
                            self.emit("\tcall glo_check_share");
                        }
                    }
                }
            }
        }
        for stmt in &func.body {
            self.gen_stmt(stmt)?;
        }
        self.emit("\tcall glo_none");
        let epi = self.epilogue.clone();
        self.emit(&format!("{epi}:"));
        self.emit("\tmov rsp, rbp");
        self.emit("\tpop rbp");
        self.emit("\tret");
        self.locals = saved_locals;
        self.self_slot = saved_self;
        self.comp = None;
        Ok(())
    }

    fn gen_block(&mut self, stmts: &[Stmt]) -> GResult<()> {
        for stmt in stmts {
            self.gen_stmt(stmt)?;
        }
        Ok(())
    }

    fn gen_stmt(&mut self, stmt: &Stmt) -> GResult<()> {
        match stmt {
            Stmt::Let(name, expr) => {
                self.gen_expr(expr)?;
                let slot = *self
                    .locals
                    .get(name)
                    .ok_or_else(|| format!("native: unknown local {name}"))?;
                self.emit(&format!("\tmov [rbp-{}], rax", slot * 8));
            }
            Stmt::Assign(target, expr) => match target {
                Expr::Ident(name) => {
                    self.gen_expr(expr)?;
                    let slot = *self
                        .locals
                        .get(name)
                        .ok_or_else(|| format!("native: unknown local {name}"))?;
                    self.emit(&format!("\tmov [rbp-{}], rax", slot * 8));
                }
                Expr::Index(obj, idx) => {
                    self.gen_expr(obj)?;
                    self.emit("\tpush rax");
                    self.gen_expr(idx)?;
                    self.emit("\tpush rax");
                    self.gen_expr(expr)?;
                    self.emit("\tmov rdx, rax");
                    self.emit("\tpop rsi");
                    self.emit("\tpop rdi");
                    self.emit("\tcall glo_index_set");
                }
                Expr::Field(obj, name) => {
                    self.gen_expr(obj)?;
                    self.emit("\tpush rax");
                    self.gen_expr(expr)?;
                    self.emit("\tpush rax");
                    self.load_string(name);
                    self.emit("\tmov rsi, rax");
                    self.emit("\tpop rdx");
                    self.emit("\tpop rdi");
                    self.emit("\tcall glo_set_field");
                }
                _ => return Err("native: invalid assignment target".into()),
            },
            Stmt::Return(expr) => {
                match expr {
                    Some(e) => self.gen_expr(e)?,
                    None => self.emit("\tcall glo_none"),
                }
                let epi = self.epilogue.clone();
                self.emit(&format!("\tjmp {epi}"));
            }
            Stmt::If(cond, then, otherwise) => {
                let else_label = self.fresh("else");
                let end_label = self.fresh("endif");
                self.gen_expr(cond)?;
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_truthy");
                self.emit("\ttest rax, rax");
                self.emit(&format!("\tjz {else_label}"));
                self.gen_block(then)?;
                self.emit(&format!("\tjmp {end_label}"));
                self.emit(&format!("{else_label}:"));
                self.gen_block(otherwise)?;
                self.emit(&format!("{end_label}:"));
            }
            Stmt::While(cond, body) => {
                let top = self.fresh("while");
                let end = self.fresh("endwhile");
                self.emit(&format!("{top}:"));
                self.gen_expr(cond)?;
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_truthy");
                self.emit("\ttest rax, rax");
                self.emit(&format!("\tjz {end}"));
                self.gen_block(body)?;
                self.emit(&format!("\tjmp {top}"));
                self.emit(&format!("{end}:"));
            }
            Stmt::For(name, iterable, body) => {
                let top = self.fresh("for");
                let end = self.fresh("endfor");
                self.gen_expr(iterable)?;
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_iter_items");
                // stack: [rsp]=index, [rsp+8]=items
                self.emit("\tpush rax");
                self.emit("\tpush 0");
                self.emit(&format!("{top}:"));
                self.emit("\tmov rdi, [rsp+8]");
                self.emit("\tcall glo_list_len_val");
                self.emit("\tcmp [rsp], rax");
                self.emit(&format!("\tjae {end}"));
                self.emit("\tmov rdi, [rsp+8]");
                self.emit("\tmov rsi, [rsp]");
                self.emit("\tcall glo_list_get_raw");
                let slot = *self
                    .locals
                    .get(name)
                    .ok_or_else(|| format!("native: unknown local {name}"))?;
                self.emit(&format!("\tmov [rbp-{}], rax", slot * 8));
                self.gen_block(body)?;
                self.emit("\tinc qword ptr [rsp]");
                self.emit(&format!("\tjmp {top}"));
                self.emit(&format!("{end}:"));
                self.emit("\tadd rsp, 16");
            }
            Stmt::Emit(name, args) => {
                for arg in args.iter().rev() {
                    self.gen_expr(arg)?;
                    self.emit("\tpush rax");
                }
                self.load_string(name);
                self.emit("\tmov rdi, rax");
                self.emit(&format!("\tmov rsi, {}", args.len()));
                self.emit("\tmov rdx, rsp");
                self.emit("\tcall glo_emit");
                if !args.is_empty() {
                    self.emit(&format!("\tadd rsp, {}", args.len() * 8));
                }
            }
            Stmt::Expr(expr) => {
                self.gen_expr(expr)?;
            }
        }
        Ok(())
    }

    /// Evaluate args, push them (arg0 on top), return count.
    fn push_args(&mut self, args: &[Expr]) -> GResult<usize> {
        for arg in args.iter().rev() {
            self.gen_expr(arg)?;
            self.emit("\tpush rax");
        }
        Ok(args.len())
    }

    fn gen_expr(&mut self, expr: &Expr) -> GResult<()> {
        // constant folding: literal arithmetic/comparison at compile time
        if let Expr::Bin(op, left, right) = expr {
            if let (Expr::Number(a), Expr::Number(b)) = (&**left, &**right) {
                let folded = match op.as_str() {
                    "+" => Some(a.add(*b)),
                    "-" => Some(a.sub(*b)),
                    "*" => Some(a.mul(*b)),
                    "/" if !b.is_zero() => Some(a.div(*b)),
                    "%" if !b.is_zero() => Some(a.rem(*b)),
                    _ => None,
                };
                if let Some(value) = folded {
                    if value.m >= i64::MIN as i128 && value.m <= i64::MAX as i128 {
                        return self.gen_expr(&Expr::Number(value));
                    }
                }
                let cmp = a.cmp_dec(*b);
                let truth = match op.as_str() {
                    "<" => Some(cmp == std::cmp::Ordering::Less),
                    ">" => Some(cmp == std::cmp::Ordering::Greater),
                    "<=" => Some(cmp != std::cmp::Ordering::Greater),
                    ">=" => Some(cmp != std::cmp::Ordering::Less),
                    "==" => Some(cmp == std::cmp::Ordering::Equal),
                    "!=" => Some(cmp != std::cmp::Ordering::Equal),
                    _ => None,
                };
                if let Some(truth) = truth {
                    self.emit(&format!("\tmov rdi, {}", if truth { 1 } else { 0 }));
                    self.emit("\tcall glo_bool");
                    return Ok(());
                }
            }
        }
        if let Expr::Unary(op, inner) = expr {
            if op == "-" {
                if let Expr::Number(n) = &**inner {
                    return self.gen_expr(&Expr::Number(n.neg()));
                }
            }
        }
        match expr {
            Expr::Number(n) => {
                if n.m > i64::MAX as i128 || n.m < i64::MIN as i128 {
                    return Err(format!(
                        "native: number {n} exceeds the native i64 mantissa"
                    ));
                }
                let (m, s) = (n.m as i64, n.s);
                if s == 0 && (-64..=8192).contains(&m) {
                    // runtime small-integer cache
                    self.emit(&format!("\tmov rdi, {m}"));
                    self.emit("\txor rsi, rsi");
                    self.emit("\tcall glo_num");
                } else {
                    // immutable literal: build once, cache the cell
                    let id = match self.num_literal_ids.get(&(m, s)) {
                        Some(id) => *id,
                        None => {
                            let id = self.num_literals.len();
                            self.num_literals.push((m, s));
                            self.num_literal_ids.insert((m, s), id);
                            id
                        }
                    };
                    let done = self.fresh("numlit");
                    self.emit(&format!("\tmov rax, [rip+glo_num_cell_{id}]"));
                    self.emit("\ttest rax, rax");
                    self.emit(&format!("\tjnz {done}"));
                    self.emit(&format!("\tmov rdi, {m}"));
                    self.emit(&format!("\tmov rsi, {s}"));
                    self.emit("\tcall glo_num");
                    self.emit(&format!("\tmov [rip+glo_num_cell_{id}], rax"));
                    self.emit(&format!("{done}:"));
                }
            }
            Expr::Str(s) => self.load_string(s),
            Expr::Bool(b) => {
                self.emit(&format!("\tmov rdi, {}", if *b { 1 } else { 0 }));
                self.emit("\tcall glo_bool");
            }
            Expr::List(items) => {
                self.emit("\tcall glo_list_new");
                self.emit("\tpush rax");
                for item in items {
                    self.gen_expr(item)?;
                    self.emit("\tmov rsi, rax");
                    self.emit("\tmov rdi, [rsp]");
                    self.emit("\tcall glo_list_push");
                }
                self.emit("\tpop rax");
            }
            Expr::Index(obj, idx) => {
                self.gen_expr(obj)?;
                self.emit("\tpush rax");
                self.gen_expr(idx)?;
                self.emit("\tmov rsi, rax");
                self.emit("\tpop rdi");
                self.emit("\tcall glo_index");
            }
            Expr::SelfRef => {
                if self.self_slot.is_none() {
                    return Err("native: self used outside a method".into());
                }
                self.emit("\tmov rax, [rbp+16]");
            }
            Expr::Ident(name) => {
                let slot = *self
                    .locals
                    .get(name)
                    .ok_or_else(|| format!("native: undefined variable {name}"))?;
                self.emit(&format!("\tmov rax, [rbp-{}]", slot * 8));
            }
            Expr::Struct(fields) => {
                let def = self
                    .comp
                    .ok_or_else(|| "native: Self {...} outside a component".to_string())?;
                let def_id = self
                    .program
                    .components
                    .iter()
                    .position(|c| c.name == def.name)
                    .unwrap();
                self.load_string(&def.name.clone());
                self.emit("\tmov rsi, rax");
                self.emit(&format!("\tmov rdi, {def_id}"));
                self.emit("\tcall glo_new_component");
                self.emit("\tpush rax");
                for (name, value) in fields {
                    self.gen_expr(value)?;
                    self.emit("\tpush rax");
                    self.load_string(name);
                    self.emit("\tmov rsi, rax");
                    self.emit("\tpop rdx");
                    self.emit("\tmov rdi, [rsp]");
                    self.emit("\tcall glo_set_field");
                }
                self.emit("\tpop rax");
            }
            Expr::Field(obj, name) => {
                self.gen_expr(obj)?;
                self.emit("\tpush rax");
                self.load_string(name);
                self.emit("\tmov rsi, rax");
                self.emit("\tpop rdi");
                self.emit("\tcall glo_get_field");
            }
            Expr::Unary(op, inner) => {
                self.gen_expr(inner)?;
                self.emit("\tmov rsi, rax");
                self.emit(&format!(
                    "\tmov rdi, {}",
                    if op == "!" { 1 } else { 2 }
                ));
                self.emit("\tcall glo_unary");
            }
            Expr::Bin(op, left, right) => {
                if op == "&&" || op == "||" {
                    let short = self.fresh("short");
                    let end = self.fresh("logicend");
                    self.gen_expr(left)?;
                    self.emit("\tmov rdi, rax");
                    self.emit("\tcall glo_truthy");
                    self.emit("\ttest rax, rax");
                    if op == "&&" {
                        self.emit(&format!("\tjz {short}"));
                    } else {
                        self.emit(&format!("\tjnz {short}"));
                    }
                    self.gen_expr(right)?;
                    self.emit("\tmov rdi, rax");
                    self.emit("\tcall glo_truthy");
                    self.emit("\tmov rdi, rax");
                    self.emit("\tcall glo_bool");
                    self.emit(&format!("\tjmp {end}"));
                    self.emit(&format!("{short}:"));
                    self.emit(&format!(
                        "\tmov rdi, {}",
                        if op == "&&" { 0 } else { 1 }
                    ));
                    self.emit("\tcall glo_bool");
                    self.emit(&format!("{end}:"));
                    return Ok(());
                }
                let op_id = match op.as_str() {
                    "+" => 1,
                    "-" => 2,
                    "*" => 3,
                    "/" => 4,
                    "%" => 5,
                    "<" => 6,
                    ">" => 7,
                    "<=" => 8,
                    ">=" => 9,
                    "==" => 10,
                    "!=" => 11,
                    _ => return Err(format!("native: unknown operator {op}")),
                };
                self.gen_expr(left)?;
                self.emit("\tpush rax");
                self.gen_expr(right)?;
                self.emit("\tmov rdx, rax");
                self.emit("\tpop rsi");
                self.emit(&format!("\tmov rdi, {op_id}"));
                self.emit("\tcall glo_binop");
            }
            Expr::Call(name, args) => self.gen_call(name, args)?,
            Expr::StaticCall(owner, name, args) => {
                let owner_name = match &**owner {
                    Expr::Ident(n) => n.clone(),
                    _ => return Err("native: static call owner must be a name".into()),
                };
                if owner_name == "Store" && name == "from" {
                    self.gen_expr(&args[0])?;
                    self.emit("\tmov rdi, rax");
                    self.emit("\tcall glo_store_from");
                } else if owner_name == "Store" && name == "empty" {
                    self.emit("\tcall glo_store_empty");
                } else if name == "instantiate"
                    && self.program.components.iter().any(|c| c.name == owner_name)
                {
                    let count = self.push_args(args)?;
                    self.emit(&format!("\tcall glo_init_{owner_name}"));
                    if count > 0 {
                        self.emit(&format!("\tadd rsp, {}", count * 8));
                    }
                } else {
                    return Err(format!(
                        "native: unknown static call {owner_name}::{name}"
                    ));
                }
            }
            Expr::MethodCall(obj, name, args) => {
                self.gen_expr(obj)?;
                self.emit("\tpush rax");
                let count = self.push_args(args)?;
                // stack: args..., recv below them
                self.emit(&format!("\tmov rdi, [rsp+{}]", count * 8));
                let id = self.method_id(name);
                self.emit(&format!("\tmov rsi, {id}"));
                self.emit(&format!("\tmov rdx, {count}"));
                self.emit("\tmov rcx, rsp");
                self.emit("\tcall glo_dispatch");
                self.emit(&format!("\tadd rsp, {}", (count + 1) * 8));
            }
        }
        Ok(())
    }

    fn gen_call(&mut self, name: &str, args: &[Expr]) -> GResult<()> {
        match name {
            "print" => {
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        self.emit("\tcall glo_print_space");
                    }
                    self.gen_expr(arg)?;
                    self.emit("\tmov rdi, rax");
                    self.emit("\tcall glo_print_value");
                }
                self.emit("\tcall glo_print_newline");
                self.emit("\tcall glo_none");
            }
            "caller" => self.emit("\tcall glo_caller"),
            "set_caller" => {
                self.gen_expr(&args[0])?;
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_set_caller");
            }
            "require" => {
                self.gen_expr(&args[0])?;
                self.emit("\tpush rax");
                if args.len() > 1 {
                    self.gen_expr(&args[1])?;
                    self.emit("\tmov rsi, rax");
                } else {
                    self.emit("\txor rsi, rsi");
                }
                self.emit("\tpop rdi");
                self.emit("\tcall glo_require");
            }
            "resource" => {
                let (has_max, max_m, max_s) = match self.comp.and_then(|c| c.limit("max_total"))
                {
                    Some(limit) => (1, limit.m, limit.s),
                    None => (0, 0, 0),
                };
                self.gen_expr(&args[0])?;
                self.emit("\tpush rax");
                self.gen_expr(&args[1])?;
                self.emit("\tmov rsi, rax");
                self.emit("\tpop rdi");
                self.emit(&format!("\tmov rdx, {has_max}"));
                self.emit(&format!("\tmov rcx, {max_m}"));
                self.emit(&format!("\tmov r8, {max_s}"));
                self.emit("\tcall glo_resource");
            }
            "unique_item" | "unique_items" => {
                self.gen_expr(&args[0])?;
                self.emit("\tpush rax");
                self.gen_expr(&args[1])?;
                self.emit("\tmov rsi, rax");
                self.emit("\tpop rdi");
                self.emit(&format!(
                    "\tmov rdx, {}",
                    if name == "unique_item" { 1 } else { 0 }
                ));
                self.emit("\tcall glo_unique_items");
            }
            "map" => self.emit("\tcall glo_map_new"),
            "table" => {
                self.emit("\tcall glo_list_new");
                self.emit("\tmov rsi, rax");
                self.emit("\tmov rdi, 10");
                self.emit("\tcall glo_cell");
                self.emit("\tmov [rax+8], rsi");
            }
            "files" => {
                self.emit("\tcall glo_map_new");
                self.emit("\tmov rsi, rax");
                self.emit("\tmov rdi, 11");
                self.emit("\tcall glo_cell");
                self.emit("\tmov [rax+8], rsi");
            }
            "network" => {
                self.emit("\tcall glo_map_new");
                self.emit("\tpush rax");
                self.emit("\tcall glo_list_new");
                self.emit("\tmov rdx, rax");
                self.emit("\tpop rsi");
                self.emit("\tmov rdi, 12");
                self.emit("\tcall glo_cell");
                self.emit("\tmov [rax+8], rsi");
                self.emit("\tmov [rax+16], rdx");
            }
            "task_queue" => {
                self.emit("\tcall glo_list_new");
                self.emit("\tpush rax");
                self.emit("\tcall glo_list_new");
                self.emit("\tmov rdx, rax");
                self.emit("\tpop rsi");
                self.emit("\tmov rdi, 13");
                self.emit("\tcall glo_cell");
                self.emit("\tmov [rax+8], rsi");
                self.emit("\tmov [rax+16], rdx");
            }
            "event_log" => {
                self.emit("\tcall glo_list_new");
                self.emit("\tmov rsi, rax");
                self.emit("\tmov rdi, 14");
                self.emit("\tcall glo_cell");
                self.emit("\tmov [rax+8], rsi");
            }
            "range" => {
                let count = self.push_args(args)?;
                self.emit(&format!("\tmov rdi, {count}"));
                self.emit("\tmov rsi, rsp");
                self.emit("\tcall glo_range");
                if count > 0 {
                    self.emit(&format!("\tadd rsp, {}", count * 8));
                }
            }
            "len" => {
                self.gen_expr(&args[0])?;
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_len");
            }
            "text" => {
                self.gen_expr(&args[0])?;
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_text");
            }
            "number" => {
                self.gen_expr(&args[0])?;
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_number");
            }
            "input_text" => self.emit("\tcall glo_input_text"),
            "input_mode" => self.emit("\tcall glo_input_mode"),
            "program_text" => self.emit("\tcall glo_program_text"),
            "library_text" => {
                self.gen_expr(&args[0])?;
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_library_text");
            }
            "kind_of" => {
                self.gen_expr(&args[0])?;
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_kind_of");
            }
            "instantiate" => {
                self.gen_expr(&args[0])?;
            }
            _ => {
                if self.program.functions.iter().any(|f| f.name == name) {
                    let count = self.push_args(args)?;
                    self.emit(&format!("\tcall glo_fn_{name}"));
                    if count > 0 {
                        self.emit(&format!("\tadd rsp, {}", count * 8));
                    }
                } else {
                    return Err(format!("native: unknown function {name}"));
                }
            }
        }
        Ok(())
    }
}

// ---------- optimization layer: unboxed numeric code ----------
// A function whose params/locals/returns are all Decimal and whose
// body stays inside numeric expressions, comparisons, if/while/for
// over range, print and require compiles to plain i64 mantissa +
// scale pairs in registers/stack slots: no cell allocation, no
// dynamic dispatch, integer fast paths inline, decimal slow paths
// in the runtime helpers above. A boxed wrapper keeps the general
// calling convention for dynamic callers. Semantics (exact
// decimal, division scale 12, remainder sign, div-by-zero message)
// match the boxed runtime.

fn num_expr_ok(
    expr: &Expr,
    numeric: &HashSet<String>,
    locals: &HashSet<String>,
    program: &Program,
) -> bool {
    match expr {
        Expr::Number(n) => n.m >= i64::MIN as i128 && n.m <= i64::MAX as i128,
        Expr::Ident(name) => locals.contains(name),
        Expr::Unary(op, inner) => op == "-" && num_expr_ok(inner, numeric, locals, program),
        Expr::Bin(op, l, r) => {
            ["+", "-", "*", "/", "%"].contains(&op.as_str())
                && num_expr_ok(l, numeric, locals, program)
                && num_expr_ok(r, numeric, locals, program)
        }
        Expr::Call(name, args) => {
            numeric.contains(name)
                && program
                    .functions
                    .iter()
                    .find(|f| &f.name == name)
                    .map(|f| {
                        f.return_type.as_deref() == Some("Decimal")
                            && f.params.len() == args.len()
                    })
                    .unwrap_or(false)
                && args.iter().all(|a| num_expr_ok(a, numeric, locals, program))
        }
        _ => false,
    }
}

fn bool_expr_ok(
    expr: &Expr,
    numeric: &HashSet<String>,
    locals: &HashSet<String>,
    program: &Program,
) -> bool {
    match expr {
        Expr::Bool(_) => true,
        Expr::Unary(op, inner) => op == "!" && bool_expr_ok(inner, numeric, locals, program),
        Expr::Bin(op, l, r) => {
            if ["<", ">", "<=", ">=", "==", "!="].contains(&op.as_str()) {
                num_expr_ok(l, numeric, locals, program)
                    && num_expr_ok(r, numeric, locals, program)
            } else if op == "&&" || op == "||" {
                bool_expr_ok(l, numeric, locals, program)
                    && bool_expr_ok(r, numeric, locals, program)
            } else {
                false
            }
        }
        _ => false,
    }
}

fn num_stmts_ok(
    stmts: &[Stmt],
    numeric: &HashSet<String>,
    locals: &mut HashSet<String>,
    program: &Program,
    returns_decimal: bool,
) -> bool {
    for stmt in stmts {
        let ok = match stmt {
            Stmt::Let(name, expr) => {
                let ok = num_expr_ok(expr, numeric, locals, program);
                locals.insert(name.clone());
                ok
            }
            Stmt::Assign(Expr::Ident(name), expr) => {
                locals.contains(name) && num_expr_ok(expr, numeric, locals, program)
            }
            Stmt::Return(Some(expr)) => {
                returns_decimal && num_expr_ok(expr, numeric, locals, program)
            }
            Stmt::Return(None) => !returns_decimal,
            Stmt::If(cond, then, otherwise) => {
                bool_expr_ok(cond, numeric, locals, program)
                    && num_stmts_ok(then, numeric, &mut locals.clone(), program, returns_decimal)
                    && num_stmts_ok(
                        otherwise,
                        numeric,
                        &mut locals.clone(),
                        program,
                        returns_decimal,
                    )
            }
            Stmt::While(cond, body) => {
                bool_expr_ok(cond, numeric, locals, program)
                    && num_stmts_ok(body, numeric, &mut locals.clone(), program, returns_decimal)
            }
            Stmt::For(name, Expr::Call(call, args), body) if call == "range" => {
                (args.len() == 1 || args.len() == 2)
                    && args
                        .iter()
                        .all(|a| num_expr_ok(a, numeric, locals, program))
                    && {
                        let mut inner = locals.clone();
                        inner.insert(name.clone());
                        num_stmts_ok(body, numeric, &mut inner, program, returns_decimal)
                    }
            }
            Stmt::Expr(Expr::Call(name, args)) if name == "print" => args.iter().all(|a| {
                matches!(a, Expr::Str(_))
                    || num_expr_ok(a, numeric, locals, program)
                    || bool_expr_ok(a, numeric, locals, program)
            }),
            Stmt::Expr(Expr::Call(name, args)) if name == "require" => {
                !args.is_empty()
                    && bool_expr_ok(&args[0], numeric, locals, program)
                    && (args.len() == 1 || matches!(&args[1], Expr::Str(_)))
            }
            Stmt::Expr(expr) => {
                num_expr_ok(expr, numeric, locals, program)
                    || bool_expr_ok(expr, numeric, locals, program)
            }
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

fn numeric_function_ok(func: &Function, numeric: &HashSet<String>, program: &Program) -> bool {
    if func.is_init || !func.annotations.is_empty() {
        return false;
    }
    if !func.params.iter().all(|p| p.type_name == "Decimal") {
        return false;
    }
    let returns_decimal = match func.return_type.as_deref() {
        Some("Decimal") => true,
        None => false,
        _ => return false,
    };
    let mut locals: HashSet<String> = func.params.iter().map(|p| p.name.clone()).collect();
    num_stmts_ok(&func.body, numeric, &mut locals, program, returns_decimal)
}

/// Fixpoint: start optimistic (mutual recursion), drop failures.
fn analyze_numeric(program: &Program) -> HashSet<String> {
    let mut numeric: HashSet<String> = program
        .functions
        .iter()
        .filter(|f| {
            !f.is_init
                && f.annotations.is_empty()
                && f.params.iter().all(|p| p.type_name == "Decimal")
                && matches!(f.return_type.as_deref(), Some("Decimal") | None)
        })
        .map(|f| f.name.clone())
        .collect();
    loop {
        let failing: Vec<String> = program
            .functions
            .iter()
            .filter(|f| numeric.contains(&f.name) && !numeric_function_ok(f, &numeric, program))
            .map(|f| f.name.clone())
            .collect();
        if failing.is_empty() {
            return numeric;
        }
        for name in failing {
            numeric.remove(&name);
        }
    }
}

fn main_numeric_ok(program: &Program, numeric: &HashSet<String>) -> bool {
    match &program.main {
        Some(body) => num_stmts_ok(body, numeric, &mut HashSet::new(), program, false),
        None => false,
    }
}

// ---------- integer specialization ----------
// A numeric function whose body never creates a nonzero scale
// (integer literals only, + - * %, calls to other integer-closed
// functions) computes exactly the same result on plain i64
// mantissas when every argument scale is zero. Such functions get
// a second version with mantissas in argument registers and no
// scale handling at all; the unboxed entry dispatches to it after
// checking the argument scales, and callers that statically know
// zero scales call it directly. Scaled arguments keep the general
// unboxed path, so exact-decimal semantics are unchanged.

fn int_expr_ok(
    expr: &Expr,
    int_fns: &HashSet<String>,
    locals: &HashSet<String>,
    program: &Program,
) -> bool {
    match expr {
        Expr::Number(n) => {
            n.s == 0 && n.m >= i64::MIN as i128 && n.m <= i64::MAX as i128
        }
        Expr::Ident(name) => locals.contains(name),
        Expr::Unary(op, inner) => op == "-" && int_expr_ok(inner, int_fns, locals, program),
        Expr::Bin(op, l, r) => {
            ["+", "-", "*", "%"].contains(&op.as_str())
                && int_expr_ok(l, int_fns, locals, program)
                && int_expr_ok(r, int_fns, locals, program)
        }
        Expr::Call(name, args) => {
            int_fns.contains(name)
                && program
                    .functions
                    .iter()
                    .find(|f| &f.name == name)
                    .map(|f| {
                        f.return_type.as_deref() == Some("Decimal")
                            && f.params.len() == args.len()
                    })
                    .unwrap_or(false)
                && args.iter().all(|a| int_expr_ok(a, int_fns, locals, program))
        }
        _ => false,
    }
}

fn int_bool_ok(
    expr: &Expr,
    int_fns: &HashSet<String>,
    locals: &HashSet<String>,
    program: &Program,
) -> bool {
    match expr {
        Expr::Bool(_) => true,
        Expr::Unary(op, inner) => op == "!" && int_bool_ok(inner, int_fns, locals, program),
        Expr::Bin(op, l, r) => {
            if ["<", ">", "<=", ">=", "==", "!="].contains(&op.as_str()) {
                int_expr_ok(l, int_fns, locals, program)
                    && int_expr_ok(r, int_fns, locals, program)
            } else if op == "&&" || op == "||" {
                int_bool_ok(l, int_fns, locals, program)
                    && int_bool_ok(r, int_fns, locals, program)
            } else {
                false
            }
        }
        _ => false,
    }
}

fn int_stmts_ok(
    stmts: &[Stmt],
    int_fns: &HashSet<String>,
    locals: &mut HashSet<String>,
    program: &Program,
    returns_decimal: bool,
) -> bool {
    for stmt in stmts {
        let ok = match stmt {
            Stmt::Let(name, expr) => {
                let ok = int_expr_ok(expr, int_fns, locals, program);
                locals.insert(name.clone());
                ok
            }
            Stmt::Assign(Expr::Ident(name), expr) => {
                locals.contains(name) && int_expr_ok(expr, int_fns, locals, program)
            }
            Stmt::Return(Some(expr)) => {
                returns_decimal && int_expr_ok(expr, int_fns, locals, program)
            }
            Stmt::Return(None) => !returns_decimal,
            Stmt::If(cond, then, otherwise) => {
                int_bool_ok(cond, int_fns, locals, program)
                    && int_stmts_ok(then, int_fns, &mut locals.clone(), program, returns_decimal)
                    && int_stmts_ok(
                        otherwise,
                        int_fns,
                        &mut locals.clone(),
                        program,
                        returns_decimal,
                    )
            }
            Stmt::While(cond, body) => {
                int_bool_ok(cond, int_fns, locals, program)
                    && int_stmts_ok(body, int_fns, &mut locals.clone(), program, returns_decimal)
            }
            Stmt::For(name, Expr::Call(call, args), body) if call == "range" => {
                (args.len() == 1 || args.len() == 2)
                    && args
                        .iter()
                        .all(|a| int_expr_ok(a, int_fns, locals, program))
                    && {
                        let mut inner = locals.clone();
                        inner.insert(name.clone());
                        int_stmts_ok(body, int_fns, &mut inner, program, returns_decimal)
                    }
            }
            Stmt::Expr(Expr::Call(name, args)) if name == "print" => args.iter().all(|a| {
                matches!(a, Expr::Str(_))
                    || int_expr_ok(a, int_fns, locals, program)
                    || int_bool_ok(a, int_fns, locals, program)
            }),
            Stmt::Expr(Expr::Call(name, args)) if name == "require" => {
                !args.is_empty()
                    && int_bool_ok(&args[0], int_fns, locals, program)
                    && (args.len() == 1 || matches!(&args[1], Expr::Str(_)))
            }
            Stmt::Expr(expr) => {
                int_expr_ok(expr, int_fns, locals, program)
                    || int_bool_ok(expr, int_fns, locals, program)
            }
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

/// Fixpoint over the numeric functions (mutual recursion allowed).
fn analyze_int(program: &Program, numeric: &HashSet<String>) -> HashSet<String> {
    let mut int_fns: HashSet<String> = program
        .functions
        .iter()
        .filter(|f| numeric.contains(&f.name) && f.params.len() <= ARG_REGS.len())
        .map(|f| f.name.clone())
        .collect();
    loop {
        let failing: Vec<String> = program
            .functions
            .iter()
            .filter(|f| {
                int_fns.contains(&f.name) && {
                    let returns_decimal = f.return_type.as_deref() == Some("Decimal");
                    let mut locals: HashSet<String> =
                        f.params.iter().map(|p| p.name.clone()).collect();
                    !int_stmts_ok(&f.body, &int_fns, &mut locals, program, returns_decimal)
                }
            })
            .map(|f| f.name.clone())
            .collect();
        if failing.is_empty() {
            return int_fns;
        }
        for name in failing {
            int_fns.remove(&name);
        }
    }
}

fn main_int_ok(program: &Program, int_fns: &HashSet<String>) -> bool {
    match &program.main {
        Some(body) => int_stmts_ok(body, int_fns, &mut HashSet::new(), program, false),
        None => false,
    }
}

/// Exact signed-division magic for a constant divisor `d > 1`
/// that is not a power of two (Hacker's Delight): for every i64
/// `n`, trunc(n / d) = ((mulhi(magic, n) + (magic < 0 ? n : 0))
/// >> shift) + (n < 0 ? 1 : 0), with arithmetic shifts. No
/// correction step is needed, so the remainder is branchless.
fn signed_div_magic(d: i64) -> (i64, u32) {
    let ad = d as u128;
    let t = (1u128 << 63) + ((1u128 << 63) % ad);
    let anc = t - 1 - (t % ad);
    let mut p: u32 = 64;
    let mut q1 = (1u128 << 64) / anc;
    let mut r1 = (1u128 << 64) % anc;
    let mut q2 = (1u128 << 64) / ad;
    let mut r2 = (1u128 << 64) % ad;
    loop {
        p += 1;
        q1 *= 2;
        r1 *= 2;
        if r1 >= anc {
            q1 += 1;
            r1 -= anc;
        }
        q2 *= 2;
        r2 *= 2;
        if r2 >= ad {
            q2 += 1;
            r2 -= ad;
        }
        let delta = ad - r2;
        if q1 > delta || (q1 == delta && r1 == 0) {
            break;
        }
    }
    let mut m = q2 + 1;
    if m >= (1u128 << 64) {
        m -= 1u128 << 64;
    }
    ((m as u64) as i64, p - 64)
}

impl<'a> Codegen<'a> {
    fn num_slot(&self, name: &str) -> usize {
        // mantissa at [rbp-(2i+1)*8], scale at [rbp-(2i+2)*8]
        self.num_locals[name]
    }

    fn collect_num_locals(stmts: &[Stmt], names: &mut Vec<String>) {
        for stmt in stmts {
            match stmt {
                Stmt::Let(name, _) | Stmt::For(name, _, _) => {
                    if !names.contains(name) {
                        names.push(name.clone());
                    }
                    if let Stmt::For(_, _, body) = stmt {
                        Self::collect_num_locals(body, names);
                    }
                }
                Stmt::If(_, then, otherwise) => {
                    Self::collect_num_locals(then, names);
                    Self::collect_num_locals(otherwise, names);
                }
                Stmt::While(_, body) => Self::collect_num_locals(body, names),
                _ => {}
            }
        }
    }

    /// Is this expression's scale statically zero (integer)?
    fn expr_zero(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Number(n) => n.s == 0,
            Expr::Ident(name) => self.num_zero.contains(name),
            Expr::Unary(_, inner) => self.expr_zero(inner),
            Expr::Bin(op, l, r) => {
                ["+", "-", "*", "%"].contains(&op.as_str())
                    && self.expr_zero(l)
                    && self.expr_zero(r)
            }
            // integer-closed function called with integer arguments
            // runs its integer version and returns scale zero
            Expr::Call(name, args) => {
                self.int_fns.contains(name)
                    && args.iter().all(|a| self.expr_zero(a))
            }
            _ => false,
        }
    }

    /// An operand that needs no evaluation: an integer local in a
    /// register or an integer literal. Only for scale-zero values.
    fn simple_operand(&self, expr: &Expr) -> Option<Simple> {
        match expr {
            Expr::Number(n) if n.s == 0 => Some(Simple::Imm(n.m as i64)),
            Expr::Ident(name) if self.num_zero.contains(name) => {
                self.num_regs.get(name).copied().map(Simple::Reg)
            }
            _ => None,
        }
    }

    /// Evaluate a scale-zero expression leaving only the mantissa
    /// in rax (rdx is not set; callers that need the pair xor it).
    fn gen_mantissa(&mut self, expr: &Expr) {
        match expr {
            Expr::Number(n) => self.emit(&format!("\tmov rax, {}", n.m)),
            Expr::Ident(name) => match self.num_regs.get(name) {
                Some(reg) => {
                    let reg = *reg;
                    self.emit(&format!("\tmov rax, {reg}"));
                }
                None => {
                    let slot = self.num_slot(name);
                    self.emit(&format!("\tmov rax, [rbp-{}]", (2 * slot + 1) * 8));
                }
            },
            _ => self.gen_num_expr(expr),
        }
    }

    /// Emit a comparison of two scale-zero operands without stack
    /// traffic when either side is simple. Returns the effective
    /// operator (swapped if the emitted cmp has operands reversed),
    /// or None when the general path is needed.
    fn emit_cmp_zero(&mut self, op: &str, left: &Expr, right: &Expr) -> Option<String> {
        if !(self.expr_zero(left) && self.expr_zero(right)) {
            return None;
        }
        let fits32 = |v: i64| v >= i32::MIN as i64 && v <= i32::MAX as i64;
        let swapped = |op: &str| -> String {
            match op {
                "<" => ">".to_string(),
                ">" => "<".to_string(),
                "<=" => ">=".to_string(),
                ">=" => "<=".to_string(),
                other => other.to_string(),
            }
        };
        match (self.simple_operand(left), self.simple_operand(right)) {
            (Some(Simple::Reg(a)), Some(Simple::Imm(v))) if fits32(v) => {
                self.emit(&format!("\tcmp {a}, {v}"));
                Some(op.to_string())
            }
            (Some(Simple::Reg(a)), Some(Simple::Reg(b))) => {
                self.emit(&format!("\tcmp {a}, {b}"));
                Some(op.to_string())
            }
            (Some(Simple::Imm(v)), Some(Simple::Reg(b))) if fits32(v) => {
                self.emit(&format!("\tcmp {b}, {v}"));
                Some(swapped(op))
            }
            (Some(Simple::Reg(a)), None) => {
                self.gen_mantissa(right);
                self.emit(&format!("\tcmp {a}, rax"));
                Some(op.to_string())
            }
            (None, Some(Simple::Reg(b))) => {
                self.gen_mantissa(left);
                self.emit(&format!("\tcmp rax, {b}"));
                Some(op.to_string())
            }
            (None, Some(Simple::Imm(v))) if fits32(v) => {
                self.gen_mantissa(left);
                self.emit(&format!("\tcmp rax, {v}"));
                Some(op.to_string())
            }
            (Some(Simple::Imm(v)), None) => {
                self.gen_mantissa(right);
                self.emit(&format!("\tmov rcx, {v}"));
                self.emit("\tcmp rcx, rax");
                Some(op.to_string())
            }
            _ => None,
        }
    }

    /// Zero the scale register. Inside the integer version the
    /// scale is never read (print/for-range handle it explicitly
    /// and callers outside zero it after the call), so the xor is
    /// skipped there.
    fn emit_zero_rdx(&mut self) {
        if !self.int_mode {
            self.emit("\txor rdx, rdx");
        }
    }

    /// cmp reg, imm64 (scratch rcx when it does not fit imm32).
    fn emit_cmp_reg_imm(&mut self, reg: &str, value: i64) {
        if value >= i32::MIN as i64 && value <= i32::MAX as i64 {
            self.emit(&format!("\tcmp {reg}, {value}"));
        } else {
            self.emit(&format!("\tmov rcx, {value}"));
            self.emit(&format!("\tcmp {reg}, rcx"));
        }
    }

    fn collect_assignments(stmts: &[Stmt], out: &mut Vec<(String, Option<Expr>)>) {
        for stmt in stmts {
            match stmt {
                Stmt::Let(name, expr) => out.push((name.clone(), Some(expr.clone()))),
                Stmt::Assign(Expr::Ident(name), expr) => {
                    out.push((name.clone(), Some(expr.clone())))
                }
                Stmt::For(name, _, body) => {
                    out.push((name.clone(), None));
                    Self::collect_assignments(body, out);
                }
                Stmt::If(_, then, otherwise) => {
                    Self::collect_assignments(then, out);
                    Self::collect_assignments(otherwise, out);
                }
                Stmt::While(_, body) => Self::collect_assignments(body, out),
                _ => {}
            }
        }
    }

    /// Generate the unboxed version: params as (mantissa, scale)
    /// pairs on the stack, result in rax=mantissa, rdx=scale.
    /// First locals live in callee-saved registers (mantissa);
    /// integer locals (scale statically zero) skip scale tests.
    /// Generate an unboxed numeric function. With `int_mode`, the
    /// integer-specialized version: mantissas in argument
    /// registers, every local scale-zero, result mantissa in rax
    /// (rdx zero). Without it, (mantissa, scale) pairs on the
    /// stack, result in rax/rdx; integer-closed functions first
    /// check the argument scales and dispatch to the integer
    /// version when they are all zero.
    fn gen_numeric_function(&mut self, label: &str, func: &Function, int_mode: bool) {
        let saved = std::mem::take(&mut self.num_locals);
        let saved_regs = std::mem::take(&mut self.num_regs);
        let saved_zero = std::mem::take(&mut self.num_zero);
        let saved_int_mode = self.int_mode;
        let saved_used = std::mem::take(&mut self.cur_used_regs);
        let saved_frame = self.cur_frame.take();
        let saved_subst = self.rem_subst.take();
        self.int_mode = int_mode;
        let mut names: Vec<String> = Vec::new();
        for param in &func.params {
            if !names.contains(&param.name) {
                names.push(param.name.clone());
            }
        }
        Self::collect_num_locals(&func.body, &mut names);
        for (i, name) in names.iter().enumerate() {
            self.num_locals.insert(name.clone(), i);
        }
        let used_regs: Vec<&'static str> = names
            .iter()
            .take(CALLEE_REGS.len())
            .enumerate()
            .map(|(i, name)| {
                self.num_regs.insert(name.clone(), CALLEE_REGS[i]);
                CALLEE_REGS[i]
            })
            .collect();
        self.cur_used_regs = used_regs.clone();
        if int_mode {
            // every local is an integer by construction
            self.num_zero = names.iter().cloned().collect();
        } else {
            // scale-zero fixpoint: a local is integer if every
            // assignment to it is an integer expression (range vars
            // count); params are unknown, hence not integer-proven.
            let mut assignments: Vec<(String, Option<Expr>)> = Vec::new();
            Self::collect_assignments(&func.body, &mut assignments);
            let param_names: HashSet<String> =
                func.params.iter().map(|p| p.name.clone()).collect();
            self.num_zero = names
                .iter()
                .filter(|n| !param_names.contains(*n))
                .cloned()
                .collect();
            loop {
                let mut changed = false;
                for (name, expr) in &assignments {
                    if !self.num_zero.contains(name) {
                        continue;
                    }
                    let ok = match expr {
                        None => true,
                        Some(e) => self.expr_zero(e),
                    };
                    if !ok {
                        self.num_zero.remove(name);
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        // integer version with every local in a register needs no
        // stack frame at all: just the callee-saved pushes
        let frameless = int_mode && names.len() <= CALLEE_REGS.len();
        let frame = ((names.len() * 2 + 2) * 8 + 15) & !15;
        self.cur_frame = if frameless { None } else { Some(frame) };
        self.epilogue = self.fresh("numret");
        self.emit("\t.p2align 4");
        self.emit(&format!("{label}:"));
        if frameless {
            for reg in &used_regs {
                self.emit(&format!("\tpush {reg}"));
            }
            for (i, param) in func.params.iter().enumerate() {
                let reg = self.num_regs[&param.name];
                self.emit(&format!("\tmov {reg}, {}", ARG_REGS[i]));
            }
        } else {
            self.emit("\tpush rbp");
            self.emit("\tmov rbp, rsp");
            if !int_mode && self.int_fns.contains(&func.name) {
                // dispatch: all argument scales zero -> integer version
                let slow = self.fresh("numslow");
                for i in 0..func.params.len() {
                    self.emit(&format!(
                        "\tcmp qword ptr [rbp+{}], 0",
                        24 + 16 * i
                    ));
                    self.emit(&format!("\tjne {slow}"));
                }
                for i in 0..func.params.len() {
                    self.emit(&format!(
                        "\tmov {}, [rbp+{}]",
                        ARG_REGS[i],
                        16 + 16 * i
                    ));
                }
                self.emit(&format!("\tcall glo_fn_{}_int", func.name));
                self.emit("\txor rdx, rdx");
                self.emit("\tpop rbp");
                self.emit("\tret");
                self.emit(&format!("{slow}:"));
            }
            self.emit(&format!("\tsub rsp, {frame}"));
            for reg in &used_regs {
                self.emit(&format!("\tpush {reg}"));
            }
            for (i, param) in func.params.iter().enumerate() {
                let slot = self.num_slot(&param.name);
                if int_mode {
                    match self.num_regs.get(&param.name) {
                        Some(reg) => {
                            let reg = *reg;
                            self.emit(&format!("\tmov {reg}, {}", ARG_REGS[i]));
                        }
                        None => {
                            self.emit(&format!(
                                "\tmov [rbp-{}], {}",
                                (2 * slot + 1) * 8,
                                ARG_REGS[i]
                            ));
                        }
                    }
                } else {
                    match self.num_regs.get(&param.name) {
                        Some(reg) => {
                            let reg = *reg;
                            self.emit(&format!("\tmov {reg}, [rbp+{}]", 16 + 16 * i));
                        }
                        None => {
                            self.emit(&format!("\tmov rax, [rbp+{}]", 16 + 16 * i));
                            self.emit(&format!("\tmov [rbp-{}], rax", (2 * slot + 1) * 8));
                        }
                    }
                    self.emit(&format!("\tmov rax, [rbp+{}]", 24 + 16 * i));
                    self.emit(&format!("\tmov [rbp-{}], rax", (2 * slot + 2) * 8));
                }
            }
        }
        for stmt in &func.body {
            self.gen_num_stmt(stmt);
        }
        self.emit("\txor rax, rax");
        self.emit("\txor rdx, rdx");
        let epi = self.epilogue.clone();
        self.emit(&format!("{epi}:"));
        if frameless {
            for reg in used_regs.iter().rev() {
                self.emit(&format!("\tpop {reg}"));
            }
        } else {
            self.emit(&format!("\tlea rsp, [rbp-{}]", frame + used_regs.len() * 8));
            for reg in used_regs.iter().rev() {
                self.emit(&format!("\tpop {reg}"));
            }
            self.emit("\tmov rsp, rbp");
            self.emit("\tpop rbp");
        }
        self.emit("\tret");
        self.num_locals = saved;
        self.num_regs = saved_regs;
        self.num_zero = saved_zero;
        self.int_mode = saved_int_mode;
        self.cur_used_regs = saved_used;
        self.cur_frame = saved_frame;
        self.rem_subst = saved_subst;
    }

    /// Boxed wrapper with the general convention (cells in/out).
    fn gen_numeric_wrapper(&mut self, label: &str, func: &Function) {
        self.emit(&format!("{label}:"));
        self.emit("\tpush rbp");
        self.emit("\tmov rbp, rsp");
        for (i, _param) in func.params.iter().enumerate().rev() {
            let offset = 16 + 8 * i;
            self.emit(&format!("\tmov rax, [rbp+{offset}]"));
            self.emit("\tcmp qword ptr [rax], 2");
            let ok = self.fresh("numarg");
            self.emit(&format!("\tje {ok}"));
            self.emit("\tlea rdi, [rip+msg_opnum]");
            self.emit("\tmov rsi, msg_opnum_end-msg_opnum");
            self.emit("\tcall glo_die");
            self.emit(&format!("{ok}:"));
            self.emit("\tpush qword ptr [rax+16]");
            self.emit("\tpush qword ptr [rax+8]");
        }
        self.emit(&format!("\tcall {label}_num"));
        if !func.params.is_empty() {
            self.emit(&format!("\tadd rsp, {}", func.params.len() * 16));
        }
        if func.return_type.as_deref() == Some("Decimal") {
            self.emit("\tmov rdi, rax");
            self.emit("\tmov rsi, rdx");
            self.emit("\tcall glo_num");
        } else {
            self.emit("\tcall glo_none");
        }
        self.emit("\tmov rsp, rbp");
        self.emit("\tpop rbp");
        self.emit("\tret");
    }

    fn gen_num_while_plain(&mut self, cond: &Expr, body: &[Stmt]) {
        // rotated loop: one conditional branch per iteration
        let body_label = self.fresh("numwhilebody");
        let cond_label = self.fresh("numwhilecond");
        self.emit(&format!("\tjmp {cond_label}"));
        self.emit("\t.p2align 4");
        self.emit(&format!("{body_label}:"));
        for s in body {
            self.gen_num_stmt(s);
        }
        self.emit(&format!("{cond_label}:"));
        self.gen_cond_jump(cond, &body_label, true);
    }

    /// rax = (reg + offset) % divisor, rdx = 0, given reg < divisor
    /// and offset < divisor (so one conditional subtract suffices).
    fn emit_rem_read(&mut self, reg: &str, offset: i64, divisor: i64) {
        if offset == 0 {
            self.emit(&format!("\tmov rax, {reg}"));
            self.emit_zero_rdx();
            return;
        }
        if offset >= i32::MIN as i64 && offset <= i32::MAX as i64 {
            self.emit(&format!("\tlea rax, [{reg}+{offset}]"));
        } else {
            self.emit(&format!("\tmov rax, {reg}"));
            self.emit(&format!("\tmov rcx, {offset}"));
            self.emit("\tadd rax, rcx");
        }
        if divisor <= i32::MAX as i64 {
            self.emit(&format!("\tcmp rax, {divisor}"));
            self.emit(&format!("\tlea rcx, [rax-{divisor}]"));
            self.emit("\tcmovge rax, rcx");
        } else {
            self.emit(&format!("\tmov rcx, {divisor}"));
            self.emit("\tcmp rax, rcx");
            self.emit("\tmov r10, rax");
            self.emit("\tsub r10, rcx");
            self.emit("\tcmovge rax, r10");
        }
        self.emit_zero_rdx();
    }

    /// reg = (reg + by) % divisor, given reg < divisor, by < divisor.
    fn emit_rem_advance(&mut self, reg: &str, by: i64, divisor: i64) {
        if by == 0 {
            return;
        }
        if by <= i32::MAX as i64 {
            self.emit(&format!("\tadd {reg}, {by}"));
        } else {
            self.emit(&format!("\tmov rcx, {by}"));
            self.emit(&format!("\tadd {reg}, rcx"));
        }
        if divisor <= i32::MAX as i64 {
            self.emit(&format!("\tcmp {reg}, {divisor}"));
            self.emit(&format!("\tlea rcx, [{reg}-{divisor}]"));
            self.emit(&format!("\tcmovge {reg}, rcx"));
        } else {
            self.emit(&format!("\tmov rcx, {divisor}"));
            self.emit(&format!("\tcmp {reg}, rcx"));
            self.emit(&format!("\tmov r10, {reg}"));
            self.emit("\tsub r10, rcx");
            self.emit(&format!("\tcmovge {reg}, r10"));
        }
    }

    /// Counted-loop optimization for `while (i < bound)` with a
    /// constant bound and a single top-level `i = i + step`
    /// (step > 0) as the only assignment to the register-resident
    /// integer induction variable `i`:
    ///
    /// - unrolling: a guarded main loop runs K iterations per
    ///   condition test, a remainder loop runs the rest; the guard
    ///   proves all K iterations would execute, so body side
    ///   effects keep their exact order;
    /// - strength reduction: when `i` is used in the body only as
    ///   `i % d` (one constant divisor), an auxiliary register
    ///   tracks `i % d` incrementally instead of recomputing the
    ///   remainder; unrolled copies read it at a compile-time
    ///   offset, so the copies stay independent. A runtime check
    ///   `i >= 0` guards this (the signed remainder sequence is
    ///   not incremental across zero); negative starts fall back
    ///   to the plain loop.
    ///
    /// Bounds near i64::MAX are excluded so the induction variable
    /// can never wrap inside the transformed loop, matching the
    /// plain loop's behavior there by falling back to it.
    fn try_gen_counted_loop(&mut self, cond: &Expr, body: &[Stmt]) -> bool {
        if self.rem_subst.is_some() {
            return false;
        }
        let (var, bound_excl) = match cond {
            Expr::Bin(op, l, r) if op == "<" || op == "<=" => match (&**l, &**r) {
                (Expr::Ident(name), Expr::Number(b)) if b.s == 0 => {
                    (name.clone(), if op == "<=" { b.m + 1 } else { b.m })
                }
                _ => return false,
            },
            _ => return false,
        };
        let i_reg = match self.num_regs.get(&var) {
            Some(reg) if self.num_zero.contains(&var) => *reg,
            _ => return false,
        };
        // exactly one assignment to the induction variable, a
        // top-level constant positive step
        let mut assignments: Vec<(String, Option<Expr>)> = Vec::new();
        Self::collect_assignments(body, &mut assignments);
        if assignments.iter().filter(|(n, _)| n == &var).count() != 1 {
            return false;
        }
        let step_of = |stmt: &Stmt| -> Option<i64> {
            if let Stmt::Assign(Expr::Ident(name), Expr::Bin(op, l, r)) = stmt {
                if name == &var && op == "+" {
                    let step = match (&**l, &**r) {
                        (Expr::Ident(n), Expr::Number(s)) if n == &var && s.s == 0 => s.m,
                        (Expr::Number(s), Expr::Ident(n)) if n == &var && s.s == 0 => s.m,
                        _ => return None,
                    };
                    if step >= 1 && step <= 1_000_000 {
                        return Some(step as i64);
                    }
                }
            }
            None
        };
        let inc_pos = match body.iter().position(|s| step_of(s).is_some()) {
            Some(pos) => pos,
            None => return false,
        };
        let step = step_of(&body[inc_pos]).unwrap();
        if bound_excl > i64::MAX as i128 - step as i128 {
            return false;
        }
        fn has_return(stmts: &[Stmt]) -> bool {
            stmts.iter().any(|s| match s {
                Stmt::Return(_) => true,
                Stmt::If(_, a, b) => has_return(a) || has_return(b),
                Stmt::While(_, b) | Stmt::For(_, _, b) => has_return(b),
                _ => false,
            })
        }
        if has_return(body) {
            return false;
        }
        fn stmt_count(stmts: &[Stmt]) -> usize {
            stmts
                .iter()
                .map(|s| match s {
                    Stmt::If(_, a, b) => 1 + stmt_count(a) + stmt_count(b),
                    Stmt::While(_, b) | Stmt::For(_, _, b) => 1 + stmt_count(b),
                    _ => 1,
                })
                .sum()
        }
        fn has_nested_loop(stmts: &[Stmt]) -> bool {
            stmts.iter().any(|s| match s {
                Stmt::While(..) | Stmt::For(..) => true,
                Stmt::If(_, a, b) => has_nested_loop(a) || has_nested_loop(b),
                _ => false,
            })
        }
        let unroll = if !has_nested_loop(body) && stmt_count(body) <= 24 {
            8i64
        } else {
            1
        };
        let limit = bound_excl - (unroll * step) as i128;
        if limit < i64::MIN as i128 {
            return false;
        }
        let bound = bound_excl as i64;
        let limit = limit as i64;
        // strength-reduction applicability: every use of the
        // induction variable outside its increment is `var % d`
        // for a single constant divisor
        fn scan_expr(expr: &Expr, var: &str, divisors: &mut Vec<i128>, other: &mut bool) {
            match expr {
                Expr::Bin(op, l, r) => {
                    if op == "%"
                        && matches!(&**l, Expr::Ident(n) if n == var)
                        && matches!(&**r, Expr::Number(d) if d.s == 0 && d.m != 0)
                    {
                        if let Expr::Number(d) = &**r {
                            divisors.push(d.m);
                        }
                    } else {
                        scan_expr(l, var, divisors, other);
                        scan_expr(r, var, divisors, other);
                    }
                }
                Expr::Ident(n) => {
                    if n == var {
                        *other = true;
                    }
                }
                Expr::Unary(_, inner) => scan_expr(inner, var, divisors, other),
                Expr::Call(_, args) => {
                    for a in args {
                        scan_expr(a, var, divisors, other);
                    }
                }
                Expr::List(items) => {
                    for a in items {
                        scan_expr(a, var, divisors, other);
                    }
                }
                Expr::Index(a, b) => {
                    scan_expr(a, var, divisors, other);
                    scan_expr(b, var, divisors, other);
                }
                Expr::Field(a, _) => scan_expr(a, var, divisors, other),
                Expr::MethodCall(a, _, args) => {
                    scan_expr(a, var, divisors, other);
                    for arg in args {
                        scan_expr(arg, var, divisors, other);
                    }
                }
                Expr::StaticCall(a, _, args) => {
                    scan_expr(a, var, divisors, other);
                    for arg in args {
                        scan_expr(arg, var, divisors, other);
                    }
                }
                Expr::Struct(fields) => {
                    for (_, v) in fields {
                        scan_expr(v, var, divisors, other);
                    }
                }
                _ => {}
            }
        }
        fn scan_stmts(
            stmts: &[Stmt],
            var: &str,
            skip: Option<usize>,
            divisors: &mut Vec<i128>,
            other: &mut bool,
        ) {
            for (idx, stmt) in stmts.iter().enumerate() {
                if skip == Some(idx) {
                    continue;
                }
                match stmt {
                    Stmt::Let(_, e) | Stmt::Expr(e) => scan_expr(e, var, divisors, other),
                    Stmt::Assign(target, e) => {
                        if !matches!(target, Expr::Ident(_)) {
                            scan_expr(target, var, divisors, other);
                        }
                        scan_expr(e, var, divisors, other);
                    }
                    Stmt::Return(Some(e)) => scan_expr(e, var, divisors, other),
                    Stmt::Return(None) => {}
                    Stmt::If(c, a, b) => {
                        scan_expr(c, var, divisors, other);
                        scan_stmts(a, var, None, divisors, other);
                        scan_stmts(b, var, None, divisors, other);
                    }
                    Stmt::While(c, b) => {
                        scan_expr(c, var, divisors, other);
                        scan_stmts(b, var, None, divisors, other);
                    }
                    Stmt::For(_, e, b) => {
                        scan_expr(e, var, divisors, other);
                        scan_stmts(b, var, None, divisors, other);
                    }
                    Stmt::Emit(_, args) => {
                        for a in args {
                            scan_expr(a, var, divisors, other);
                        }
                    }
                }
            }
        }
        let mut divisors: Vec<i128> = Vec::new();
        let mut other_use = false;
        scan_stmts(body, &var, Some(inc_pos), &mut divisors, &mut other_use);
        let divisor: Option<i64> = if !other_use && !divisors.is_empty() {
            let ad = divisors[0].unsigned_abs();
            if ad >= 2
                && ad <= i64::MAX as u128
                && divisors.iter().all(|d| d.unsigned_abs() == ad)
            {
                Some(ad as i64)
            } else {
                None
            }
        } else {
            None
        };
        let rem_reg = CALLEE_REGS
            .iter()
            .find(|r| !self.num_regs.values().any(|v| v == *r))
            .copied();
        let sr = match (divisor, rem_reg) {
            (Some(d), Some(reg)) => Some((d, reg)),
            _ => None,
        };
        if sr.is_none() && unroll == 1 {
            return false;
        }
        match sr {
            None => {
                // plain unrolling with a remainder loop
                let main_label = self.fresh("countedmain");
                let rem_label = self.fresh("countedrem");
                self.emit_cmp_reg_imm(i_reg, limit);
                self.emit(&format!("\tjg {rem_label}"));
                self.emit("\t.p2align 4");
                self.emit(&format!("{main_label}:"));
                for _ in 0..unroll {
                    for s in body {
                        self.gen_num_stmt(s);
                    }
                }
                self.emit_cmp_reg_imm(i_reg, limit);
                self.emit(&format!("\tjle {main_label}"));
                self.emit(&format!("{rem_label}:"));
                self.gen_num_while_plain(cond, body);
            }
            Some((divisor, rem_reg)) => {
                let fallback = self.fresh("countedfallback");
                let main_label = self.fresh("countedmain");
                let rem_label = self.fresh("countedrem");
                let rem_loop = self.fresh("countedremloop");
                let end_label = self.fresh("countedend");
                let done_label = self.fresh("counteddone");
                // signed remainder is incremental only from i >= 0
                self.emit(&format!("\tcmp {i_reg}, 0"));
                self.emit(&format!("\tjl {fallback}"));
                self.emit(&format!("\tpush {rem_reg}"));
                self.extra_stack += 8;
                // rem_reg = var % divisor (once, via the magic path)
                let init = Expr::Bin(
                    "%".to_string(),
                    Box::new(Expr::Ident(var.clone())),
                    Box::new(Expr::Number(crate::Decimal {
                        m: divisor as i128,
                        s: 0,
                    })),
                );
                self.gen_num_expr(&init);
                self.emit(&format!("\tmov {rem_reg}, rax"));
                self.emit_cmp_reg_imm(i_reg, limit);
                self.emit(&format!("\tjg {rem_label}"));
                self.emit("\t.p2align 4");
                self.emit(&format!("{main_label}:"));
                for copy in 0..unroll {
                    let offset = ((copy * step) % divisor) as i64;
                    self.rem_subst = Some(RemSubst {
                        var: var.clone(),
                        divisor,
                        reg: rem_reg,
                        offset,
                    });
                    for (idx, s) in body.iter().enumerate() {
                        if idx == inc_pos {
                            // induction increment deferred to the
                            // end of the unrolled block; later
                            // statements in this copy see the next
                            // remainder through the offset
                            if let Some(subst) = &mut self.rem_subst {
                                subst.offset = (((copy + 1) * step) % divisor) as i64;
                            }
                        } else {
                            self.gen_num_stmt(s);
                        }
                    }
                }
                self.rem_subst = None;
                self.emit(&format!("\tadd {i_reg}, {}", unroll * step));
                self.emit_rem_advance(rem_reg, (unroll * step) % divisor, divisor);
                self.emit_cmp_reg_imm(i_reg, limit);
                self.emit(&format!("\tjle {main_label}"));
                // remainder iterations, remainder register in sync
                self.emit(&format!("{rem_label}:"));
                self.emit_cmp_reg_imm(i_reg, bound);
                self.emit(&format!("\tjge {end_label}"));
                self.emit("\t.p2align 4");
                self.emit(&format!("{rem_loop}:"));
                self.rem_subst = Some(RemSubst {
                    var: var.clone(),
                    divisor,
                    reg: rem_reg,
                    offset: 0,
                });
                for (idx, s) in body.iter().enumerate() {
                    if idx == inc_pos {
                        if step == 1 {
                            self.emit(&format!("\tinc {i_reg}"));
                        } else {
                            self.emit(&format!("\tadd {i_reg}, {step}"));
                        }
                        self.emit_rem_advance(rem_reg, step % divisor, divisor);
                    } else {
                        self.gen_num_stmt(s);
                    }
                }
                self.rem_subst = None;
                self.emit_cmp_reg_imm(i_reg, bound);
                self.emit(&format!("\tjl {rem_loop}"));
                self.emit(&format!("{end_label}:"));
                self.emit(&format!("\tpop {rem_reg}"));
                self.extra_stack -= 8;
                self.emit(&format!("\tjmp {done_label}"));
                self.emit(&format!("{fallback}:"));
                self.gen_num_while_plain(cond, body);
                self.emit(&format!("{done_label}:"));
            }
        }
        true
    }

    /// Can this scale-zero expression be materialized directly
    /// into a register with one instruction (no evaluation)?
    fn can_simple_to_reg(&self, expr: &Expr) -> bool {
        if !self.expr_zero(expr) {
            return false;
        }
        let reg_of = |e: &Expr| match e {
            Expr::Ident(name) if self.num_zero.contains(name) => {
                self.num_regs.get(name).copied()
            }
            _ => None,
        };
        let imm_of = |e: &Expr| match e {
            Expr::Number(n) if n.s == 0 && n.m >= i32::MIN as i128 && n.m <= i32::MAX as i128 => {
                Some(n.m as i64)
            }
            _ => None,
        };
        match expr {
            Expr::Ident(_) => reg_of(expr).is_some(),
            Expr::Number(n) => n.s == 0,
            Expr::Unary(op, inner) => op == "-" && reg_of(inner).is_some(),
            Expr::Bin(op, l, r) => match op.as_str() {
                "+" | "*" => {
                    (reg_of(l).is_some() && imm_of(r).is_some())
                        || (imm_of(l).is_some() && reg_of(r).is_some())
                }
                "-" => reg_of(l).is_some() && imm_of(r).is_some(),
                _ => false,
            },
            _ => false,
        }
    }

    fn emit_simple_to_reg(&mut self, expr: &Expr, dst: &str) {
        let reg_of = |e: &Expr| match e {
            Expr::Ident(name) => self.num_regs.get(name).copied().unwrap(),
            _ => unreachable!(),
        };
        let imm_of = |e: &Expr| match e {
            Expr::Number(n) => n.m as i64,
            _ => unreachable!(),
        };
        match expr {
            Expr::Ident(_) => {
                let src = reg_of(expr);
                if src != dst {
                    self.emit(&format!("\tmov {dst}, {src}"));
                }
            }
            Expr::Number(n) => {
                if n.m == 0 {
                    let dst32 = match dst {
                        "rdi" => "edi",
                        "rsi" => "esi",
                        "rdx" => "edx",
                        "rcx" => "ecx",
                        "r8" => "r8d",
                        _ => "r9d",
                    };
                    self.emit(&format!("\txor {dst32}, {dst32}"));
                } else {
                    self.emit(&format!("\tmov {dst}, {}", n.m));
                }
            }
            Expr::Unary(_, inner) => {
                let src = reg_of(inner);
                self.emit(&format!("\tmov {dst}, {src}"));
                self.emit(&format!("\tneg {dst}"));
            }
            Expr::Bin(op, l, r) => {
                let (reg, imm) = if matches!(&**l, Expr::Ident(_)) {
                    (reg_of(l), imm_of(r))
                } else {
                    (reg_of(r), imm_of(l))
                };
                match op.as_str() {
                    "*" => self.emit(&format!("\timul {dst}, {reg}, {imm}")),
                    _ => {
                        let eff = if op == "-" { -imm } else { imm };
                        if eff >= 0 {
                            self.emit(&format!("\tlea {dst}, [{reg}+{eff}]"));
                        } else {
                            self.emit(&format!("\tlea {dst}, [{reg}-{}]", -eff));
                        }
                    }
                }
            }
            _ => unreachable!("simple-to-reg checked by can_simple_to_reg"),
        }
    }

    /// Load integer-call arguments into the argument registers.
    fn gen_int_args(&mut self, args: &[Expr]) {
        if args.iter().all(|a| self.can_simple_to_reg(a)) {
            for (i, arg) in args.iter().enumerate() {
                self.emit_simple_to_reg(arg, ARG_REGS[i]);
            }
        } else {
            for arg in args.iter().rev() {
                self.gen_num_expr(arg);
                self.emit("\tpush rax");
            }
            for i in 0..args.len() {
                self.emit(&format!("\tpop {}", ARG_REGS[i]));
            }
        }
    }

    fn gen_num_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let(name, expr) | Stmt::Assign(Expr::Ident(name), expr) => {
                // x = x + rhs / x = x - rhs on an integer register local
                let self_op = match expr {
                    Expr::Bin(op, l, r) if op == "+" || op == "-" => {
                        if matches!(&**l, Expr::Ident(n) if n == name) {
                            Some((op.clone(), (**r).clone()))
                        } else if op == "+"
                            && matches!(&**r, Expr::Ident(n) if n == name)
                        {
                            Some((op.clone(), (**l).clone()))
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let (Some(reg), Some((op, rhs))) =
                    (self.num_regs.get(name).copied(), self_op)
                {
                    if self.num_zero.contains(name) && self.expr_zero(&rhs) {
                        match self.simple_operand(&rhs) {
                            Some(Simple::Imm(1)) if op == "+" => {
                                self.emit(&format!("\tinc {reg}"));
                                return;
                            }
                            Some(Simple::Imm(1)) if op == "-" => {
                                self.emit(&format!("\tdec {reg}"));
                                return;
                            }
                            Some(Simple::Imm(v))
                                if v >= i32::MIN as i64 && v <= i32::MAX as i64 =>
                            {
                                let ins = if op == "+" { "add" } else { "sub" };
                                self.emit(&format!("\t{ins} {reg}, {v}"));
                                return;
                            }
                            Some(Simple::Reg(src)) => {
                                let ins = if op == "+" { "add" } else { "sub" };
                                self.emit(&format!("\t{ins} {reg}, {src}"));
                                return;
                            }
                            _ => {}
                        }
                        // x = x + (i % d) inside a strength-reduced
                        // loop at offset zero adds the remainder
                        // register directly
                        if let (Some(subst), Expr::Bin(rop, rl, rr)) =
                            (self.rem_subst.clone(), &rhs)
                        {
                            if rop == "%"
                                && subst.offset == 0
                                && matches!(&**rl, Expr::Ident(n) if n == &subst.var)
                                && matches!(&**rr, Expr::Number(d) if d.s == 0
                                    && d.m.unsigned_abs() == subst.divisor as u128)
                            {
                                let ins = if op == "+" { "add" } else { "sub" };
                                self.emit(&format!("\t{ins} {reg}, {}", subst.reg));
                                return;
                            }
                        }
                        self.gen_num_expr(&rhs);
                        if op == "+" {
                            self.emit(&format!("\tadd {reg}, rax"));
                        } else {
                            self.emit(&format!("\tsub {reg}, rax"));
                        }
                        return;
                    }
                }
                // direct register assignment for simple integer values
                if self.num_zero.contains(name) {
                    if let (Some(reg), Some(simple)) =
                        (self.num_regs.get(name).copied(), self.simple_operand(expr))
                    {
                        match simple {
                            Simple::Reg(src) => {
                                if src != reg {
                                    self.emit(&format!("\tmov {reg}, {src}"));
                                }
                                return;
                            }
                            Simple::Imm(0) => {
                                let reg32 = match reg {
                                    "rbx" => "ebx",
                                    "r12" => "r12d",
                                    "r13" => "r13d",
                                    "r14" => "r14d",
                                    _ => "r15d",
                                };
                                self.emit(&format!("\txor {reg32}, {reg32}"));
                                return;
                            }
                            Simple::Imm(v) => {
                                self.emit(&format!("\tmov {reg}, {v}"));
                                return;
                            }
                        }
                    }
                }
                self.gen_num_expr(expr);
                let slot = self.num_slot(name);
                match self.num_regs.get(name) {
                    Some(reg) => {
                        let reg = *reg;
                        self.emit(&format!("\tmov {reg}, rax"));
                    }
                    None => {
                        self.emit(&format!("\tmov [rbp-{}], rax", (2 * slot + 1) * 8));
                    }
                }
                if !self.num_zero.contains(name) {
                    self.emit(&format!("\tmov [rbp-{}], rdx", (2 * slot + 2) * 8));
                }
            }
            Stmt::Return(Some(expr)) => {
                // tail call: return f(args) in the integer version
                // jumps to f after restoring callee-saved registers,
                // so tail recursion runs in constant stack
                if self.int_mode && self.rem_subst.is_none() {
                    if let Expr::Call(name, args) = expr {
                        if self.int_fns.contains(name)
                            && args.iter().all(|a| self.expr_zero(a))
                        {
                            let name = name.clone();
                            let args = args.clone();
                            self.gen_int_args(&args);
                            if self.cur_frame.is_none() && self.extra_stack > 0 {
                                self.emit(&format!("\tadd rsp, {}", self.extra_stack));
                            }
                            if let Some(frame) = self.cur_frame {
                                self.emit(&format!(
                                    "\tlea rsp, [rbp-{}]",
                                    frame + self.cur_used_regs.len() * 8
                                ));
                            }
                            for reg in self.cur_used_regs.clone().iter().rev() {
                                self.emit(&format!("\tpop {reg}"));
                            }
                            if self.cur_frame.is_some() {
                                self.emit("\tmov rsp, rbp");
                                self.emit("\tpop rbp");
                            }
                            self.emit(&format!("\tjmp glo_fn_{name}_int"));
                            return;
                        }
                    }
                }
                self.gen_num_expr(expr);
                if self.cur_frame.is_none() && self.extra_stack > 0 {
                    self.emit(&format!("\tadd rsp, {}", self.extra_stack));
                }
                let epi = self.epilogue.clone();
                self.emit(&format!("\tjmp {epi}"));
            }
            Stmt::Return(None) => {
                self.emit("\txor rax, rax");
                self.emit_zero_rdx();
                if self.cur_frame.is_none() && self.extra_stack > 0 {
                    self.emit(&format!("\tadd rsp, {}", self.extra_stack));
                }
                let epi = self.epilogue.clone();
                self.emit(&format!("\tjmp {epi}"));
            }
            Stmt::If(cond, then, otherwise) => {
                if otherwise.is_empty() {
                    let end_label = self.fresh("numendif");
                    self.gen_cond_jump(cond, &end_label, false);
                    for s in then {
                        self.gen_num_stmt(s);
                    }
                    self.emit(&format!("{end_label}:"));
                } else {
                    let else_label = self.fresh("numelse");
                    let end_label = self.fresh("numendif");
                    self.gen_cond_jump(cond, &else_label, false);
                    for s in then {
                        self.gen_num_stmt(s);
                    }
                    // no jump over the else branch when the then
                    // branch already returns
                    if !matches!(then.last(), Some(Stmt::Return(_))) {
                        self.emit(&format!("\tjmp {end_label}"));
                    }
                    self.emit(&format!("{else_label}:"));
                    for s in otherwise {
                        self.gen_num_stmt(s);
                    }
                    self.emit(&format!("{end_label}:"));
                }
            }
            Stmt::While(cond, body) => {
                if !self.try_gen_counted_loop(cond, body) {
                    self.gen_num_while_plain(cond, body);
                }
            }
            Stmt::For(name, Expr::Call(_, args), body) => {
                // bounds as truncated integers on the stack (in the
                // integer version they already are integers)
                if args.len() == 1 {
                    self.gen_num_expr(&args[0]);
                    if !self.int_mode {
                        self.emit("\tcall glo_opt_to_i64");
                    }
                    self.emit("\tpush rax");
                    self.emit("\tpush 0");
                } else {
                    self.gen_num_expr(&args[1]);
                    if !self.int_mode {
                        self.emit("\tcall glo_opt_to_i64");
                    }
                    self.emit("\tpush rax");
                    self.gen_num_expr(&args[0]);
                    if !self.int_mode {
                        self.emit("\tcall glo_opt_to_i64");
                    }
                    self.emit("\tpush rax");
                }
                // [rsp]=current, [rsp+8]=stop
                let top = self.fresh("numfor");
                let end = self.fresh("numendfor");
                let slot = self.num_slot(name);
                // if the body assigns the loop variable, iteration
                // state stays on the stack (boxed semantics)
                let mut body_assigns: Vec<(String, Option<Expr>)> = Vec::new();
                Self::collect_assignments(body, &mut body_assigns);
                let reg = if body_assigns.iter().any(|(n, _)| n == name) {
                    None
                } else {
                    self.num_regs.get(name).copied()
                };
                if let Some(reg) = reg {
                    self.emit(&format!("\tmov {reg}, [rsp]"));
                } else if let Some(reg) = self.num_regs.get(name).copied() {
                    // copy current into the register each iteration below
                    let _ = reg;
                }
                self.emit(&format!("{top}:"));
                match reg {
                    Some(reg) => {
                        self.emit(&format!("\tcmp {reg}, [rsp+8]"));
                    }
                    None => {
                        self.emit("\tmov rax, [rsp]");
                        self.emit("\tcmp rax, [rsp+8]");
                    }
                }
                self.emit(&format!("\tjge {end}"));
                if reg.is_none() {
                    match self.num_regs.get(name).copied() {
                        Some(reg) => self.emit(&format!("\tmov {reg}, rax")),
                        None => {
                            self.emit(&format!("\tmov [rbp-{}], rax", (2 * slot + 1) * 8))
                        }
                    }
                }
                if !self.num_zero.contains(name) {
                    self.emit(&format!("\tmov qword ptr [rbp-{}], 0", (2 * slot + 2) * 8));
                }
                self.extra_stack += 16;
                for s in body {
                    self.gen_num_stmt(s);
                }
                self.extra_stack -= 16;
                match reg {
                    Some(reg) => self.emit(&format!("\tinc {reg}")),
                    None => self.emit("\tinc qword ptr [rsp]"),
                }
                self.emit(&format!("\tjmp {top}"));
                self.emit(&format!("{end}:"));
                self.emit("\tadd rsp, 16");
            }
            Stmt::Expr(Expr::Call(name, args)) if name == "print" => {
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        self.emit("\tcall glo_print_space");
                    }
                    match arg {
                        Expr::Str(s) => {
                            let s = s.clone();
                            self.load_string(&s);
                        }
                        _ if bool_expr_ok(
                            arg,
                            &self.numeric_fns,
                            &self.num_locals.keys().cloned().collect(),
                            self.program,
                        ) && !num_expr_ok(
                            arg,
                            &self.numeric_fns,
                            &self.num_locals.keys().cloned().collect(),
                            self.program,
                        ) =>
                        {
                            self.gen_bool_expr(arg);
                            self.emit("\tmov rdi, rax");
                            self.emit("\tcall glo_bool");
                        }
                        _ => {
                            self.gen_num_expr(arg);
                            self.emit("\tmov rdi, rax");
                            if self.int_mode {
                                self.emit("\txor esi, esi");
                            } else {
                                self.emit("\tmov rsi, rdx");
                            }
                            self.emit("\tcall glo_num");
                        }
                    }
                    self.emit("\tmov rdi, rax");
                    self.emit("\tcall glo_print_value");
                }
                self.emit("\tcall glo_print_newline");
            }
            Stmt::Expr(Expr::Call(name, args)) if name == "require" => {
                self.gen_bool_expr(&args[0]);
                self.emit("\tmov rdi, rax");
                self.emit("\tcall glo_bool");
                self.emit("\tpush rax");
                if args.len() > 1 {
                    if let Expr::Str(s) = &args[1] {
                        let s = s.clone();
                        self.load_string(&s);
                        self.emit("\tmov rsi, rax");
                    } else {
                        self.emit("\txor rsi, rsi");
                    }
                } else {
                    self.emit("\txor rsi, rsi");
                }
                self.emit("\tpop rdi");
                self.emit("\tcall glo_require");
            }
            Stmt::Expr(expr) => {
                if num_expr_ok(
                    expr,
                    &self.numeric_fns,
                    &self.num_locals.keys().cloned().collect(),
                    self.program,
                ) {
                    self.gen_num_expr(expr);
                } else {
                    self.gen_bool_expr(expr);
                }
            }
            _ => unreachable!("numeric stmt checked by analysis"),
        }
    }

    /// Result: rax=mantissa, rdx=scale.
    fn gen_num_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Number(n) => {
                self.emit(&format!("\tmov rax, {}", n.m));
                if n.s == 0 {
                    self.emit_zero_rdx();
                } else {
                    self.emit(&format!("\tmov rdx, {}", n.s));
                }
            }
            Expr::Ident(name) => {
                let slot = self.num_slot(name);
                match self.num_regs.get(name) {
                    Some(reg) => {
                        let reg = *reg;
                        self.emit(&format!("\tmov rax, {reg}"));
                    }
                    None => {
                        self.emit(&format!("\tmov rax, [rbp-{}]", (2 * slot + 1) * 8));
                    }
                }
                if self.num_zero.contains(name) {
                    self.emit_zero_rdx();
                } else {
                    self.emit(&format!("\tmov rdx, [rbp-{}]", (2 * slot + 2) * 8));
                }
            }
            Expr::Unary(_, inner) => {
                self.gen_num_expr(inner);
                self.emit("\tneg rax");
            }
            Expr::Call(name, args) => {
                if self.int_fns.contains(name)
                    && args.iter().all(|a| self.expr_zero(a))
                {
                    // integer version: mantissas in argument registers
                    self.gen_int_args(args);
                    self.emit(&format!("\tcall glo_fn_{name}_int"));
                    self.emit_zero_rdx();
                } else {
                    for arg in args.iter().rev() {
                        self.gen_num_expr(arg);
                        if self.expr_zero(arg) {
                            self.emit("\tpush 0");
                        } else {
                            self.emit("\tpush rdx");
                        }
                        self.emit("\tpush rax");
                    }
                    self.emit(&format!("\tcall glo_fn_{name}_num"));
                    if !args.is_empty() {
                        self.emit(&format!("\tadd rsp, {}", args.len() * 16));
                    }
                }
            }
            Expr::Bin(op, left, right) => self.gen_num_binop(op, left, right),
            _ => unreachable!("numeric expr checked by analysis"),
        }
    }

    fn gen_num_binop(&mut self, op: &str, left: &Expr, right: &Expr) {
        // counted-loop strength reduction: `i % d` reads the
        // auxiliary remainder register at the copy's offset
        if op == "%" {
            if let (Some(subst), Expr::Ident(name), Expr::Number(d)) =
                (self.rem_subst.clone(), left, right)
            {
                if name == &subst.var
                    && d.s == 0
                    && d.m.unsigned_abs() == subst.divisor as u128
                {
                    self.emit_rem_read(subst.reg, subst.offset, subst.divisor);
                    return;
                }
            }
        }
        // constant folding
        if let (Expr::Number(a), Expr::Number(b)) = (left, right) {
            let folded = match op {
                "+" => Some(a.add(*b)),
                "-" => Some(a.sub(*b)),
                "*" => Some(a.mul(*b)),
                "/" if !b.is_zero() => Some(a.div(*b)),
                "%" if !b.is_zero() => Some(a.rem(*b)),
                _ => None,
            };
            if let Some(value) = folded {
                if value.m >= i64::MIN as i128 && value.m <= i64::MAX as i128 {
                    self.gen_num_expr(&Expr::Number(value));
                    return;
                }
            }
        }
        // identities with a literal (left still evaluated for effects)
        if let Expr::Number(b) = right {
            let is_int = |v: i128| b.s == 0 && b.m == v;
            match op {
                "+" | "-" if b.is_zero() => {
                    self.gen_num_expr(left);
                    return;
                }
                "*" if is_int(1) => {
                    self.gen_num_expr(left);
                    return;
                }
                "/" if is_int(1) => {
                    self.gen_num_expr(left);
                    return;
                }
                "*" if b.is_zero() => {
                    self.gen_num_expr(left);
                    self.emit("\txor rax, rax");
                    self.emit_zero_rdx();
                    return;
                }
                "%" if is_int(1) || is_int(-1) => {
                    self.gen_num_expr(left);
                    self.emit("\txor rax, rax");
                    self.emit_zero_rdx();
                    return;
                }
                _ => {}
            }
            // remainder by constant: exact magic multiplication,
            // branchless, no idiv and no correction steps. The
            // remainder sign follows the dividend, so the absolute
            // divisor is used (n % -d == n % d).
            if op == "%" && b.s == 0 && b.m != 0 {
                let ad = b.m.unsigned_abs();
                if ad >= 2 && ad <= i64::MAX as u128 {
                    let ad = ad as i64;
                    self.gen_num_expr(left);
                    let slow = self.fresh("remconst_slow");
                    let done = self.fresh("remconst_done");
                    if !self.expr_zero(left) {
                        self.emit("\ttest rdx, rdx");
                        self.emit(&format!("\tjnz {slow}"));
                    }
                    // rax = n; r8 keeps n
                    self.emit("\tmov r8, rax");
                    if ad & (ad - 1) == 0 {
                        // power of two: q = (n + ((n>>63) & (ad-1))) >> k
                        let k = ad.trailing_zeros();
                        self.emit("\tmov rcx, rax");
                        self.emit("\tsar rcx, 63");
                        if ad - 1 <= i32::MAX as i64 {
                            self.emit(&format!("\tand rcx, {}", ad - 1));
                        } else {
                            self.emit(&format!("\tmov r10, {}", ad - 1));
                            self.emit("\tand rcx, r10");
                        }
                        self.emit("\tadd rax, rcx");
                        self.emit(&format!("\tsar rax, {k}"));
                        self.emit(&format!("\tshl rax, {k}"));
                    } else {
                        let (magic, shift) = signed_div_magic(ad);
                        self.emit(&format!("\tmov rcx, {magic}"));
                        self.emit("\timul rcx");
                        // rdx = mulhi(magic, n)
                        if magic < 0 {
                            self.emit("\tadd rdx, r8");
                        }
                        if shift > 0 {
                            self.emit(&format!("\tsar rdx, {shift}"));
                        }
                        self.emit("\tmov rax, r8");
                        self.emit("\tsar rax, 63");
                        self.emit("\tsub rdx, rax");
                        // rdx = trunc(n / ad); rax = q * ad
                        if ad <= i32::MAX as i64 {
                            self.emit(&format!("\timul rax, rdx, {ad}"));
                        } else {
                            self.emit(&format!("\tmov r10, {ad}"));
                            self.emit("\tmov rax, rdx");
                            self.emit("\timul rax, r10");
                        }
                    }
                    self.emit("\tsub r8, rax");
                    self.emit("\tmov rax, r8");
                    self.emit_zero_rdx();
                    if !self.expr_zero(left) {
                        self.emit(&format!("\tjmp {done}"));
                        self.emit(&format!("{slow}:"));
                        // rax=lm rdx=ls, divisor is the literal
                        self.emit(&format!("\tmov r8, {}", b.m));
                        self.emit("\txor rcx, rcx");
                        self.emit("\tcall glo_opt_rem");
                        self.emit(&format!("{done}:"));
                    }
                    return;
                }
            }
        }
        // integer arithmetic with a simple operand: no stack traffic
        if ["+", "-", "*"].contains(&op)
            && self.expr_zero(left)
            && self.expr_zero(right)
        {
            let ins = match op {
                "+" => "add",
                "-" => "sub",
                _ => "imul",
            };
            match (self.simple_operand(left), self.simple_operand(right)) {
                (_, Some(Simple::Imm(v)))
                    if v >= i32::MIN as i64 && v <= i32::MAX as i64 =>
                {
                    self.gen_mantissa(left);
                    if op == "*" {
                        self.emit(&format!("\timul rax, rax, {v}"));
                    } else {
                        self.emit(&format!("\t{ins} rax, {v}"));
                    }
                    self.emit_zero_rdx();
                    return;
                }
                (_, Some(Simple::Reg(src))) => {
                    self.gen_mantissa(left);
                    self.emit(&format!("\t{ins} rax, {src}"));
                    self.emit_zero_rdx();
                    return;
                }
                (Some(Simple::Imm(v)), None) if op != "-" => {
                    self.gen_mantissa(right);
                    if v >= i32::MIN as i64 && v <= i32::MAX as i64 {
                        if op == "*" {
                            self.emit(&format!("\timul rax, rax, {v}"));
                        } else {
                            self.emit(&format!("\tadd rax, {v}"));
                        }
                    } else {
                        self.emit(&format!("\tmov rcx, {v}"));
                        self.emit(&format!("\t{ins} rax, rcx"));
                    }
                    self.emit_zero_rdx();
                    return;
                }
                (Some(Simple::Imm(v)), None) => {
                    // v - right
                    self.gen_mantissa(right);
                    self.emit(&format!("\tmov rcx, {v}"));
                    self.emit("\tsub rcx, rax");
                    self.emit("\tmov rax, rcx");
                    self.emit_zero_rdx();
                    return;
                }
                (Some(Simple::Reg(src)), None) if op != "-" => {
                    self.gen_mantissa(right);
                    self.emit(&format!("\t{ins} rax, {src}"));
                    self.emit_zero_rdx();
                    return;
                }
                (Some(Simple::Reg(src)), None) => {
                    // src - right
                    self.gen_mantissa(right);
                    self.emit(&format!("\tmov rcx, {src}"));
                    self.emit("\tsub rcx, rax");
                    self.emit("\tmov rax, rcx");
                    self.emit_zero_rdx();
                    return;
                }
                _ => {}
            }
            // both integer, neither simple: one stack slot
            self.gen_mantissa(left);
            self.emit("\tpush rax");
            self.gen_mantissa(right);
            self.emit("\tpop rcx");
            match op {
                "+" => self.emit("\tadd rax, rcx"),
                "*" => self.emit("\timul rax, rcx"),
                _ => {
                    self.emit("\tsub rcx, rax");
                    self.emit("\tmov rax, rcx");
                }
            }
            self.emit_zero_rdx();
            return;
        }
        // integer remainder by a variable divisor, inline
        if op == "%" && self.expr_zero(left) && self.expr_zero(right) {
            match self.simple_operand(right) {
                Some(Simple::Reg(src)) => {
                    self.gen_mantissa(left);
                    self.emit(&format!("\tmov rcx, {src}"));
                }
                _ => {
                    self.gen_mantissa(left);
                    self.emit("\tpush rax");
                    self.gen_mantissa(right);
                    self.emit("\tmov rcx, rax");
                    self.emit("\tpop rax");
                }
            }
            let ok = self.fresh("remvar_ok");
            let done = self.fresh("remvar_done");
            self.emit("\ttest rcx, rcx");
            let nonzero = self.fresh("remvar_nonzero");
            self.emit(&format!("\tjnz {nonzero}"));
            self.emit("\tlea rdi, [rip+msg_divzero]");
            self.emit("\tmov rsi, msg_divzero_end-msg_divzero");
            self.emit("\tcall glo_die");
            self.emit(&format!("{nonzero}:"));
            // i64::MIN % -1 is 0 (idiv would trap)
            self.emit("\tcmp rcx, -1");
            self.emit(&format!("\tjne {ok}"));
            self.emit("\txor rax, rax");
            self.emit(&format!("\tjmp {done}"));
            self.emit(&format!("{ok}:"));
            self.emit("\tcqo");
            self.emit("\tidiv rcx");
            self.emit("\tmov rax, rdx");
            self.emit(&format!("{done}:"));
            self.emit_zero_rdx();
            return;
        }
        // general: left on stack, right in rax/rdx
        self.gen_num_expr(left);
        self.emit("\tpush rax");
        self.emit("\tpush rdx");
        self.gen_num_expr(right);
        self.emit("\tmov rcx, rdx");
        self.emit("\tmov r8, rax");
        self.emit("\tpop rdx");
        self.emit("\tpop rax");
        // rax=lm rdx=ls rcx=rs r8=rm
        match op {
            "*" => {
                self.emit("\timul rax, r8");
                if self.expr_zero(left) && self.expr_zero(right) {
                    self.emit_zero_rdx();
                } else {
                    self.emit("\tadd rdx, rcx");
                    self.emit("\tcall glo_opt_norm");
                }
            }
            "/" => {
                self.emit("\tcall glo_opt_div");
            }
            "%" => {
                self.emit("\tcall glo_opt_rem");
            }
            "+" | "-" if self.expr_zero(left) && self.expr_zero(right) => {
                if op == "+" {
                    self.emit("\tadd rax, r8");
                } else {
                    self.emit("\tsub rax, r8");
                }
                self.emit_zero_rdx();
            }
            "+" | "-" => {
                let slow = self.fresh("numadd_slow");
                let done = self.fresh("numadd_done");
                self.emit("\ttest rdx, rdx");
                self.emit(&format!("\tjnz {slow}"));
                self.emit("\ttest rcx, rcx");
                self.emit(&format!("\tjnz {slow}"));
                if op == "+" {
                    self.emit("\tadd rax, r8");
                } else {
                    self.emit("\tsub rax, r8");
                }
                self.emit_zero_rdx();
                self.emit(&format!("\tjmp {done}"));
                self.emit(&format!("{slow}:"));
                self.emit("\tcall glo_opt_align");
                if op == "+" {
                    self.emit("\tadd rax, r8");
                } else {
                    self.emit("\tsub rax, r8");
                }
                self.emit("\tcall glo_opt_norm");
                self.emit(&format!("{done}:"));
            }
            _ => unreachable!("numeric op checked by analysis"),
        }
    }

    /// Jump to `target` when cond == jump_if_true, without
    /// materializing a boolean.
    fn gen_cond_jump(&mut self, cond: &Expr, target: &str, jump_if_true: bool) {
        match cond {
            Expr::Bool(b) => {
                if *b == jump_if_true {
                    self.emit(&format!("\tjmp {target}"));
                }
            }
            Expr::Unary(op, inner) if op == "!" => {
                self.gen_cond_jump(inner, target, !jump_if_true);
            }
            Expr::Bin(op, left, right) if op == "&&" => {
                if jump_if_true {
                    let end = self.fresh("condend");
                    self.gen_cond_jump(left, &end, false);
                    self.gen_cond_jump(right, target, true);
                    self.emit(&format!("{end}:"));
                } else {
                    self.gen_cond_jump(left, target, false);
                    self.gen_cond_jump(right, target, false);
                }
            }
            Expr::Bin(op, left, right) if op == "||" => {
                if jump_if_true {
                    self.gen_cond_jump(left, target, true);
                    self.gen_cond_jump(right, target, true);
                } else {
                    let end = self.fresh("condend");
                    self.gen_cond_jump(left, &end, true);
                    self.gen_cond_jump(right, target, false);
                    self.emit(&format!("{end}:"));
                }
            }
            Expr::Bin(op, left, right)
                if ["<", ">", "<=", ">=", "==", "!="].contains(&op.as_str()) =>
            {
                let eff_op;
                if let Some(eff) = self.emit_cmp_zero(op, left, right) {
                    eff_op = eff;
                } else if self.expr_zero(left) && self.expr_zero(right) {
                    self.gen_mantissa(left);
                    self.emit("\tpush rax");
                    self.gen_mantissa(right);
                    self.emit("\tmov r8, rax");
                    self.emit("\tpop rax");
                    self.emit("\tcmp rax, r8");
                    eff_op = op.clone();
                } else {
                    self.gen_num_expr(left);
                    self.emit("\tpush rax");
                    self.emit("\tpush rdx");
                    self.gen_num_expr(right);
                    self.emit("\tmov rcx, rdx");
                    self.emit("\tmov r8, rax");
                    self.emit("\tpop rdx");
                    self.emit("\tpop rax");
                    let slow = self.fresh("condcmp_slow");
                    let cmp_label = self.fresh("condcmp");
                    self.emit("\ttest rdx, rdx");
                    self.emit(&format!("\tjnz {slow}"));
                    self.emit("\ttest rcx, rcx");
                    self.emit(&format!("\tjnz {slow}"));
                    self.emit(&format!("\tjmp {cmp_label}"));
                    self.emit(&format!("{slow}:"));
                    self.emit("\tcall glo_opt_align");
                    self.emit(&format!("{cmp_label}:"));
                    self.emit("\tcmp rax, r8");
                    eff_op = op.clone();
                }
                let cc = match (eff_op.as_str(), jump_if_true) {
                    ("<", true) | (">=", false) => "jl",
                    (">", true) | ("<=", false) => "jg",
                    ("<=", true) | (">", false) => "jle",
                    (">=", true) | ("<", false) => "jge",
                    ("==", true) | ("!=", false) => "je",
                    ("!=", true) | ("==", false) => "jne",
                    _ => unreachable!(),
                };
                self.emit(&format!("\t{cc} {target}"));
            }
            _ => {
                self.gen_bool_expr(cond);
                self.emit("\ttest rax, rax");
                self.emit(&format!(
                    "\t{} {target}",
                    if jump_if_true { "jnz" } else { "jz" }
                ));
            }
        }
    }

    /// Result: rax = 0/1.
    fn gen_bool_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Bool(b) => {
                self.emit(&format!("\tmov rax, {}", if *b { 1 } else { 0 }));
            }
            Expr::Unary(_, inner) => {
                self.gen_bool_expr(inner);
                self.emit("\txor rax, 1");
            }
            Expr::Bin(op, left, right) if op == "&&" || op == "||" => {
                let short = self.fresh("numshort");
                let end = self.fresh("numlogic");
                self.gen_bool_expr(left);
                self.emit("\ttest rax, rax");
                if op == "&&" {
                    self.emit(&format!("\tjz {short}"));
                } else {
                    self.emit(&format!("\tjnz {short}"));
                }
                self.gen_bool_expr(right);
                self.emit(&format!("\tjmp {end}"));
                self.emit(&format!("{short}:"));
                self.emit(&format!("\tmov rax, {}", if op == "&&" { 0 } else { 1 }));
                self.emit(&format!("{end}:"));
            }
            Expr::Bin(op, left, right) => {
                let eff_op;
                if let Some(eff) = self.emit_cmp_zero(op, left, right) {
                    eff_op = eff;
                } else if self.expr_zero(left) && self.expr_zero(right) {
                    self.gen_mantissa(left);
                    self.emit("\tpush rax");
                    self.gen_mantissa(right);
                    self.emit("\tmov r8, rax");
                    self.emit("\tpop rax");
                    self.emit("\tcmp rax, r8");
                    eff_op = op.clone();
                } else {
                    self.gen_num_expr(left);
                    self.emit("\tpush rax");
                    self.emit("\tpush rdx");
                    self.gen_num_expr(right);
                    self.emit("\tmov rcx, rdx");
                    self.emit("\tmov r8, rax");
                    self.emit("\tpop rdx");
                    self.emit("\tpop rax");
                    let slow = self.fresh("numcmp_slow");
                    let cmp_label = self.fresh("numcmp");
                    self.emit("\ttest rdx, rdx");
                    self.emit(&format!("\tjnz {slow}"));
                    self.emit("\ttest rcx, rcx");
                    self.emit(&format!("\tjnz {slow}"));
                    self.emit(&format!("\tjmp {cmp_label}"));
                    self.emit(&format!("{slow}:"));
                    self.emit("\tcall glo_opt_align");
                    self.emit(&format!("{cmp_label}:"));
                    self.emit("\tcmp rax, r8");
                    eff_op = op.clone();
                }
                let cc = match eff_op.as_str() {
                    "<" => "setl",
                    ">" => "setg",
                    "<=" => "setle",
                    ">=" => "setge",
                    "==" => "sete",
                    "!=" => "setne",
                    _ => unreachable!("comparison checked by analysis"),
                };
                self.emit(&format!("\t{cc} al"));
                self.emit("\tmovzx rax, al");
            }
            _ => unreachable!("bool expr checked by analysis"),
        }
    }
}


/// Generate x86-64 assembly (GAS, Intel syntax) for a program,
/// including the own native runtime.
pub fn native_asm(program: &Program) -> GResult<String> {
    let main = program
        .main
        .as_ref()
        .ok_or_else(|| "native: no main block to compile".to_string())?;
    let mut cg = Codegen::new(program);
    cg.numeric_fns = analyze_numeric(program);
    cg.int_fns = analyze_int(program, &cg.numeric_fns);
    cg.emit("# Generated by the GloFy native backend (own emitter, optimization layer on).");
    cg.emit("\t.intel_syntax noprefix");
    cg.emit("\t.text");
    // free functions
    for func in &program.functions {
        let label = format!("glo_fn_{}", func.name);
        if cg.numeric_fns.contains(&func.name) {
            cg.gen_numeric_function(&format!("{label}_num"), func, false);
            if cg.int_fns.contains(&func.name) {
                cg.gen_numeric_function(&format!("{label}_int"), func, true);
            }
            cg.gen_numeric_wrapper(&label, func);
        } else {
            cg.gen_function(&label, func, None, false)?;
        }
    }
    // components: init + methods
    for def in &program.components {
        if let Some(init) = &def.init {
            let label = format!("glo_init_{}", def.name);
            cg.gen_function(&label, init, Some(def), false)?;
        }
        for method in &def.methods {
            let label = format!("glo_method_{}_{}", def.name, method.name);
            cg.gen_function(&label, method, Some(def), true)?;
        }
    }
    // main as a function
    let main_fn = Function {
        name: "main".to_string(),
        params: Vec::new(),
        return_type: None,
        body: main.clone(),
        annotations: Vec::new(),
        is_init: false,
    };
    if main_int_ok(program, &cg.int_fns) {
        cg.gen_numeric_function("glo_main", &main_fn, true);
    } else if main_numeric_ok(program, &cg.numeric_fns) {
        cg.gen_numeric_function("glo_main", &main_fn, false);
    } else {
        cg.gen_function("glo_main", &main_fn, None, false)?;
    }

    // dispatch: component methods by (defid, name id), else builtin
    cg.emit("glo_dispatch:");
    cg.emit("\tcmp qword ptr [rdi], 6");
    cg.emit("\tjne glo_builtin_method");
    cg.emit("\tpush rbx");
    cg.emit("\tpush r12");
    cg.emit("\tpush r13");
    cg.emit("\tpush r14");
    cg.emit("\tmov rbx, rdi");
    cg.emit("\tmov r12, rsi");
    cg.emit("\tmov r13, rdx");
    cg.emit("\tmov r14, rcx");
    // collect dispatch entries first (method ids already assigned
    // for called names; defined-but-uncalled methods get ids too)
    let mut entries: Vec<(usize, i64, String)> = Vec::new();
    for (def_id, def) in program.components.iter().enumerate() {
        for method in &def.methods {
            let id = cg.method_id(&method.name);
            entries.push((def_id, id, format!("glo_method_{}_{}", def.name, method.name)));
        }
    }
    for (i, (def_id, id, _)) in entries.iter().enumerate() {
        cg.emit(&format!("\tcmp qword ptr [rbx+8], {def_id}"));
        cg.emit(&format!("\tjne .Lgdispatch_next_{i}"));
        cg.emit(&format!("\tcmp r12, {id}"));
        cg.emit(&format!("\tje .Lgdispatch_hit_{i}"));
        cg.emit(&format!(".Lgdispatch_next_{i}:"));
    }
    cg.emit("\tlea rdi, [rip+glo_msg_method]");
    cg.emit("\tmov rsi, glo_msg_method_end-glo_msg_method");
    cg.emit("\tcall glo_die");
    for (i, (_, _, label)) in entries.iter().enumerate() {
        cg.emit(&format!(".Lgdispatch_hit_{i}:"));
        // push args in reverse, then self (arg0 on top)
        cg.emit("\tmov rcx, r13");
        let loop_label = format!(".Lgdispatch_push_{i}");
        let done_label = format!(".Lgdispatch_pushed_{i}");
        cg.emit(&format!("{loop_label}:"));
        cg.emit("\ttest rcx, rcx");
        cg.emit(&format!("\tjz {done_label}"));
        cg.emit("\tdec rcx");
        cg.emit("\tpush qword ptr [r14+rcx*8]");
        cg.emit(&format!("\tjmp {loop_label}"));
        cg.emit(&format!("{done_label}:"));
        cg.emit("\tpush rbx");
        cg.emit(&format!("\tcall {label}"));
        cg.emit("\tlea rsp, [rsp+r13*8+8]");
        cg.emit("\tpop r14");
        cg.emit("\tpop r13");
        cg.emit("\tpop r12");
        cg.emit("\tpop rbx");
        cg.emit("\tret");
    }

    // string literals + embedded program text
    cg.emit("\t.section .rodata");
    let strings = cg.strings.clone();
    for (i, s) in strings.iter().enumerate() {
        cg.emit(&format!("glo_str_{i}:"));
        if s.is_empty() {
            cg.emit("\t.byte 0");
        } else {
            let bytes: Vec<String> = s.bytes().map(|b| b.to_string()).collect();
            cg.emit(&format!("\t.byte {}", bytes.join(",")));
        }
    }
    cg.emit("glo_msg_method:");
    cg.emit("\t.ascii \"method not found on component\"");
    cg.emit("glo_msg_method_end:");
    cg.emit("\t.globl glo_program_text_data");
    cg.emit("glo_program_text_data:");
    if program.source.is_empty() {
        cg.emit("\t.byte 0");
    } else {
        let bytes: Vec<String> = program.source.bytes().map(|b| b.to_string()).collect();
        // chunk to keep lines manageable
        for chunk in bytes.chunks(40) {
            cg.emit(&format!("\t.byte {}", chunk.join(",")));
        }
    }
    // cached literal cells (immutable strings / big numbers)
    cg.emit("\t.bss");
    cg.emit("\t.align 8");
    for i in 0..strings.len() {
        cg.emit(&format!("glo_str_cell_{i}: .quad 0"));
    }
    for i in 0..cg.num_literals.len() {
        cg.emit(&format!("glo_num_cell_{i}: .quad 0"));
    }
    cg.emit("\t.section .rodata");
    cg.emit("\t.align 8");
    cg.emit("\t.globl glo_program_text_len");
    cg.emit("glo_program_text_len:");
    cg.emit(&format!("\t.quad {}", program.source.len()));

    let mut asm = cg.out;
    asm.push_str("\n");
    asm.push_str(RUNTIME);
    Ok(asm)
}

/// Compile a program to a native ELF executable at `output`
/// (own emitter + system assembler/linker for machine code).
pub fn native_build(program: &Program, output: &Path) -> GResult<PathBuf> {
    let asm = native_asm(program)?;
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "glofy-native-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let asm_path = dir.join("program.s");
    let obj_path = dir.join("program.o");
    std::fs::write(&asm_path, asm)
        .map_err(|e| format!("cannot write {}: {e}", asm_path.display()))?;
    let as_out = Command::new("as")
        .arg("--64")
        .arg("-o")
        .arg(&obj_path)
        .arg(&asm_path)
        .output()
        .map_err(|e| format!("cannot run system assembler `as`: {e}"))?;
    if !as_out.status.success() {
        return Err(format!(
            "assembler failed: {}",
            String::from_utf8_lossy(&as_out.stderr)
        ));
    }
    let ld_out = Command::new("ld")
        .arg("-o")
        .arg(output)
        .arg(&obj_path)
        .output()
        .map_err(|e| format!("cannot run system linker `ld`: {e}"))?;
    if !ld_out.status.success() {
        return Err(format!(
            "linker failed: {}",
            String::from_utf8_lossy(&ld_out.stderr)
        ));
    }
    Ok(output.to_path_buf())
}

// ---------- Windows x86-64 backend (PE/.exe) ----------
// Same own emitter and same own runtime; only the operating
// system layer changes: process entry, heap reservation/commit,
// console output, file reading and process exit go through the
// Windows API (kernel32) behind the same `glo_*` interface.
// The generated program code and the rest of the runtime are
// byte-for-byte the Linux ones. Final machine-code step uses
// clang (COFF assembler) + lld (PE linker) with an import
// library generated from the own kernel32.def below, mirroring
// `as`/`ld` in the Linux ELF path.

const WINDOWS_ENTRY: &str = r#"# GloFy Windows entry + Win32 layer (own runtime, kernel32 only)
	.globl mainCRTStartup
mainCRTStartup:
	push rbx
	push r12
	push r13
	push r14
	# console in UTF-8 so program text prints unchanged
	mov rcx, 65001
	call glo_win_SetConsoleOutputCP
	mov rcx, 65001
	call glo_win_SetConsoleCP
	mov rcx, -11
	call glo_win_GetStdHandle
	mov [rip+glo_stdout], rax
	mov rcx, -12
	call glo_win_GetStdHandle
	mov [rip+glo_stderr], rax
	# reserve 4 GiB bump heap, commit on demand (see glo_alloc)
	xor rcx, rcx
	mov rdx, 4294967296
	mov r8, 0x2000
	mov r9, 4
	call glo_win_VirtualAlloc
	test rax, rax
	jz .Loom
	mov [rip+glo_heap], rax
	mov [rip+glo_heap_commit_end], rax
	mov rcx, 4294967296
	add rax, rcx
	mov [rip+glo_heap_end], rax
	mov rdi, [rip+glo_heap]
	add rdi, 67108864
	call glo_win_commit
	# argc/argv from GetCommandLineA (same layout as Linux entry)
	call glo_win_GetCommandLineA
	mov rbx, rax
	mov rax, [rip+glo_heap]
	mov [rip+glo_argv], rax
	add qword ptr [rip+glo_heap], 512
	mov r12, [rip+glo_heap]
	add qword ptr [rip+glo_heap], 32768
	xor rcx, rcx
.Lwin_cmd_copy:
	cmp rcx, 32767
	jae .Lwin_cmd_copied
	mov al, [rbx+rcx]
	mov [r12+rcx], al
	test al, al
	jz .Lwin_cmd_copied
	inc rcx
	jmp .Lwin_cmd_copy
.Lwin_cmd_copied:
	mov byte ptr [r12+rcx], 0
	xor r13, r13
	mov rsi, r12
.Lwin_arg_loop:
	cmp byte ptr [rsi], 32
	je .Lwin_arg_skip
	cmp byte ptr [rsi], 9
	je .Lwin_arg_skip
	jmp .Lwin_arg_start
.Lwin_arg_skip:
	inc rsi
	jmp .Lwin_arg_loop
.Lwin_arg_start:
	cmp byte ptr [rsi], 0
	je .Lwin_args_done
	cmp r13, 63
	jae .Lwin_args_done
	cmp byte ptr [rsi], 34
	je .Lwin_arg_quoted
	mov rax, [rip+glo_argv]
	mov [rax+r13*8], rsi
	inc r13
.Lwin_arg_scan:
	cmp byte ptr [rsi], 0
	je .Lwin_args_done
	cmp byte ptr [rsi], 32
	je .Lwin_arg_end
	cmp byte ptr [rsi], 9
	je .Lwin_arg_end
	inc rsi
	jmp .Lwin_arg_scan
.Lwin_arg_end:
	mov byte ptr [rsi], 0
	inc rsi
	jmp .Lwin_arg_loop
.Lwin_arg_quoted:
	inc rsi
	mov rax, [rip+glo_argv]
	mov [rax+r13*8], rsi
	inc r13
.Lwin_arg_qscan:
	cmp byte ptr [rsi], 0
	je .Lwin_args_done
	cmp byte ptr [rsi], 34
	je .Lwin_arg_end
	inc rsi
	jmp .Lwin_arg_qscan
.Lwin_args_done:
	mov [rip+glo_argc], r13
	lea rdi, [rip+str_alice]
	mov rsi, 5
	call glo_str
	mov [rip+glo_caller_val], rax
	call glo_list_new
	mov [rip+glo_events], rax
	call glo_list_new
	mov [rip+glo_resources], rax
	call glo_main
	call glo_print_events
	xor rcx, rcx
	call glo_win_exit
.Loom:
	lea rdi, [rip+msg_oom]
	mov rsi, msg_oom_end-msg_oom
	call glo_write_err
	mov rcx, 1
	call glo_win_exit

# commit heap pages up to rdi (needed end); preserves rbx/r12
glo_win_commit:
	push rbx
	push r12
	mov rbx, [rip+glo_heap_commit_end]
	cmp rdi, rbx
	jbe .Lwin_commit_done
	mov r12, rdi
	sub r12, rbx
	add r12, 1048575
	and r12, -1048576
	mov rcx, rbx
	mov rdx, r12
	mov r8, 0x1000
	mov r9, 4
	call glo_win_VirtualAlloc
	test rax, rax
	jz .Loom
	add rbx, r12
	mov [rip+glo_heap_commit_end], rbx
.Lwin_commit_done:
	pop r12
	pop rbx
	ret

# aligned Win64 API wrappers (shadow space + 16-byte stack)
glo_win_VirtualAlloc:
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 32
	call qword ptr [rip+__imp_VirtualAlloc]
	mov rsp, rbp
	pop rbp
	ret
glo_win_GetStdHandle:
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 32
	call qword ptr [rip+__imp_GetStdHandle]
	mov rsp, rbp
	pop rbp
	ret
glo_win_GetCommandLineA:
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 32
	call qword ptr [rip+__imp_GetCommandLineA]
	mov rsp, rbp
	pop rbp
	ret
glo_win_SetConsoleOutputCP:
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 32
	call qword ptr [rip+__imp_SetConsoleOutputCP]
	mov rsp, rbp
	pop rbp
	ret
glo_win_SetConsoleCP:
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 32
	call qword ptr [rip+__imp_SetConsoleCP]
	mov rsp, rbp
	pop rbp
	ret
glo_win_exit:	# rcx = exit code, never returns
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 32
	call qword ptr [rip+__imp_ExitProcess]
	int3
glo_win_open:	# rdi=path -> rax handle or -1
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 64
	mov rcx, rdi
	mov edx, 0x80000000
	mov r8, 1
	xor r9, r9
	mov qword ptr [rsp+32], 3
	mov qword ptr [rsp+40], 0x80
	mov qword ptr [rsp+48], 0
	call qword ptr [rip+__imp_CreateFileA]
	mov rsp, rbp
	pop rbp
	ret
glo_win_read:	# rdi=handle rsi=buf rdx=len -> rax bytes read or <=0
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 48
	mov rcx, rdi
	mov r8, rdx
	mov rdx, rsi
	lea r9, [rsp+40]
	mov dword ptr [rsp+40], 0
	mov qword ptr [rsp+32], 0
	call qword ptr [rip+__imp_ReadFile]
	test eax, eax
	jz .Lwin_read_fail
	mov eax, [rsp+40]
	mov rsp, rbp
	pop rbp
	ret
.Lwin_read_fail:
	xor rax, rax
	mov rsp, rbp
	pop rbp
	ret
glo_win_close:	# rdi=handle
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 32
	mov rcx, rdi
	call qword ptr [rip+__imp_CloseHandle]
	mov rsp, rbp
	pop rbp
	ret

"#;

const WINDOWS_OUTPUT: &str = r#"# ---------- output (Windows console) ----------
	.globl glo_write
glo_write:	# rdi=ptr rsi=len -> stdout
	mov rdx, [rip+glo_stdout]
	jmp glo_win_write
glo_write_err:	# rdi=ptr rsi=len -> stderr
	mov rdx, [rip+glo_stderr]
glo_win_write:	# rdi=ptr rsi=len rdx=handle
	push rbx
	push r12
	push r13
	mov rbx, rdi
	mov r12, rsi
	mov r13, rdx
.Lw_loop:
	test r12, r12
	jz .Lw_done
	push rbp
	mov rbp, rsp
	and rsp, -16
	sub rsp, 48
	mov rcx, r13
	mov rdx, rbx
	mov r8, r12
	cmp r8, 1073741824
	jbe .Lw_chunk
	mov r8, 1073741824
.Lw_chunk:
	lea r9, [rsp+40]
	mov dword ptr [rsp+40], 0
	mov qword ptr [rsp+32], 0
	call qword ptr [rip+__imp_WriteFile]
	mov eax, [rsp+40]
	mov rsp, rbp
	pop rbp
	test rax, rax
	jle .Lw_done
	add rbx, rax
	sub r12, rax
	jmp .Lw_loop
.Lw_done:
	pop r13
	pop r12
	pop rbx
	ret

"#;

const KERNEL32_DEF: &str = "LIBRARY kernel32.dll\nEXPORTS\n    VirtualAlloc\n    GetStdHandle\n    WriteFile\n    ReadFile\n    CreateFileA\n    CloseHandle\n    ExitProcess\n    GetCommandLineA\n    SetConsoleOutputCP\n    SetConsoleCP\n";

fn replace_once(asm: &str, from: &str, to: &str) -> GResult<String> {
    if !asm.contains(from) {
        return Err(format!(
            "windows backend: expected runtime pattern not found: {from:?}"
        ));
    }
    Ok(asm.replacen(from, to, 1))
}

/// Turn Linux native assembly (own emitter + own runtime) into
/// Windows x86-64 assembly by swapping only the OS layer.
pub fn windows_asm_from_native(asm: &str) -> GResult<String> {
    // process entry: _start + syscalls -> mainCRTStartup + Win32
    let start = asm
        .find("\t.globl _start\n")
        .ok_or("windows backend: _start not found")?;
    let alloc_marker = "# ---------- allocation ----------";
    let end = asm
        .find(alloc_marker)
        .ok_or("windows backend: allocation section not found")?;
    let mut out = String::new();
    out.push_str(&asm[..start]);
    out.push_str(WINDOWS_ENTRY);
    out.push_str(&asm[end..]);
    // heap commit on demand inside glo_alloc
    out = replace_once(
        &out,
        "\tmov [rip+glo_heap], rcx\n\tret\n",
        "\tcmp rcx, [rip+glo_heap_commit_end]\n\tjbe .Lalloc_ok\n\tpush rax\n\tpush rcx\n\tpush rdi\n\tmov rdi, rcx\n\tcall glo_win_commit\n\tpop rdi\n\tpop rcx\n\tpop rax\n.Lalloc_ok:\n\tmov [rip+glo_heap], rcx\n\tret\n",
    )?;
    // console output section
    let out_marker = "# ---------- output ----------";
    let die_marker = "\t.globl glo_die\n";
    let ostart = out
        .find(out_marker)
        .ok_or("windows backend: output section not found")?;
    let oend = out
        .find(die_marker)
        .ok_or("windows backend: glo_die not found")?;
    let mut next = String::new();
    next.push_str(&out[..ostart]);
    next.push_str(WINDOWS_OUTPUT);
    next.push_str(&out[oend..]);
    out = next;
    // process exit (die / require / access paths)
    out = out.replace(
        "\tmov rax, 60\n\tmov rdi, 1\n\tsyscall\n",
        "\tmov rcx, 1\n\tcall glo_win_exit\n",
    );
    // file reading: open / read / close
    out = replace_once(
        &out,
        "\tmov rax, 2\n\tmov rdi, rsp\n\txor rsi, rsi\n\txor rdx, rdx\n\tsyscall\n",
        "\tmov rdi, rsp\n\tcall glo_win_open\n",
    )?;
    out = replace_once(
        &out,
        "\tmov rax, 0\n\tmov rdi, rbx\n\tlea rsi, [r12+r13]\n\tmov rdx, 1048576\n\tsyscall\n",
        "\tmov rdi, rbx\n\tlea rsi, [r12+r13]\n\tmov rdx, 1048576\n\tcall glo_win_read\n",
    )?;
    out = replace_once(
        &out,
        "\tmov rax, 3\n\tmov rdi, rbx\n\tsyscall\n",
        "\tmov rdi, rbx\n\tcall glo_win_close\n",
    )?;
    // sections for COFF/PE
    out = out.replace("\t.section .rodata\n", "\t.section .rdata\n");
    out = out.replace("\t.section .note.GNU-stack,\"\",@progbits\n", "");
    // extra runtime state
    out = replace_once(
        &out,
        "glo_heap_end: .quad 0\n",
        "glo_heap_end: .quad 0\nglo_heap_commit_end: .quad 0\nglo_stdout: .quad 0\nglo_stderr: .quad 0\n",
    )?;
    // COFF cannot encode label differences in a mov immediate:
    // mov rsi, X_end-X  ->  lea rsi,[rip+X_end]; lea r11,[rip+X]; sub rsi,r11
    let mut fixed = String::new();
    for line in out.lines() {
        let trimmed = line.trim();
        let mut done = false;
        if let Some(rest) = trimmed.strip_prefix("mov rsi, ") {
            if let Some((end, start)) = rest.split_once("-") {
                if end.ends_with("_end") && !start.contains([' ', '+', '*']) {
                    fixed.push_str(&format!(
                        "\tlea rsi, [rip+{end}]\n\tlea r11, [rip+{start}]\n\tsub rsi, r11\n"
                    ));
                    done = true;
                }
            }
        }
        if !done {
            fixed.push_str(line);
            fixed.push('\n');
        }
    }
    out = fixed;
    if out.contains("\tsyscall\n") {
        return Err("windows backend: a Linux syscall survived the OS-layer swap".to_string());
    }
    Ok(out)
}

/// Generate Windows x86-64 assembly (GAS, Intel syntax) for a
/// program, including the own native runtime on the Win32 layer.
pub fn windows_asm(program: &Program) -> GResult<String> {
    windows_asm_from_native(&native_asm(program)?)
}

fn find_tool(names: &[&str]) -> Option<PathBuf> {
    for name in names {
        if let Ok(path) = std::env::var("PATH") {
            for dir in path.split(':') {
                let candidate = Path::new(dir).join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        // LLVM installs outside PATH (e.g. /usr/lib/llvm-23/bin)
        if let Ok(entries) = std::fs::read_dir("/usr/lib") {
            for entry in entries.flatten() {
                let dir = entry.path();
                if dir
                    .file_name()
                    .map(|n| n.to_string_lossy().starts_with("llvm"))
                    .unwrap_or(false)
                {
                    let candidate = dir.join("bin").join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

/// Compile a program to a Windows x86-64 PE executable (.exe) at
/// `output` (own emitter + clang COFF assembler + lld PE linker
/// with the own kernel32 import definition).
pub fn windows_build(program: &Program, output: &Path) -> GResult<PathBuf> {
    let asm = windows_asm(program)?;
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "glofy-windows-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let asm_path = dir.join("program.s");
    let obj_path = dir.join("program.obj");
    let def_path = dir.join("kernel32.def");
    let lib_path = dir.join("kernel32.lib");
    std::fs::write(&asm_path, asm)
        .map_err(|e| format!("cannot write {}: {e}", asm_path.display()))?;
    std::fs::write(&def_path, KERNEL32_DEF)
        .map_err(|e| format!("cannot write {}: {e}", def_path.display()))?;
    let clang = find_tool(&["clang"]).ok_or(
        "windows backend: clang not found (install LLVM/clang+lld for the final COFF/PE step)",
    )?;
    let dlltool = find_tool(&["llvm-dlltool"]).ok_or(
        "windows backend: llvm-dlltool not found (install LLVM/clang+lld for the final COFF/PE step)",
    )?;
    let lld = find_tool(&["ld.lld", "lld"]).ok_or(
        "windows backend: lld not found (install LLVM/clang+lld for the final COFF/PE step)",
    )?;
    let run = |tool: &Path, args: &[std::ffi::OsString], what: &str| -> GResult<()> {
        let out = Command::new(tool)
            .args(args)
            .output()
            .map_err(|e| format!("cannot run {what} ({}): {e}", tool.display()))?;
        if !out.status.success() {
            return Err(format!(
                "{what} failed: {}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(())
    };
    run(
        &clang,
        &[
            "--target=x86_64-pc-windows-msvc".into(),
            "-c".into(),
            "-o".into(),
            obj_path.clone().into(),
            asm_path.clone().into(),
        ],
        "clang (COFF assembler)",
    )?;
    run(
        &dlltool,
        &[
            "-m".into(),
            "i386:x86-64".into(),
            "-d".into(),
            def_path.clone().into(),
            "-l".into(),
            lib_path.clone().into(),
        ],
        "llvm-dlltool (kernel32 import library)",
    )?;
    run(
        &lld,
        &[
            "-flavor".into(),
            "link".into(),
            "/subsystem:console".into(),
            "/entry:mainCRTStartup".into(),
            format!("/out:{}", output.display()).into(),
            obj_path.clone().into(),
            lib_path.clone().into(),
        ],
        "lld (PE linker)",
    )?;
    Ok(output.to_path_buf())
}

/// The own native runtime as GloFy source: chunk functions that
/// return the runtime assembly text, embedded in
/// selfhost/compiler.glofy so the compiler written in GloFy can
/// emit complete native programs by itself. Regenerate the
/// marked section there with `glofy emit-runtime-glofy`.
pub fn runtime_glofy_chunks() -> String {
    fn esc(s: &str) -> String {
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\t', "\\t")
            .replace('\r', "\\r")
    }
    let mut lines: Vec<&str> = RUNTIME.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let mut out = String::new();
    out.push_str("// BEGIN native runtime assembly (generated from the own\n");
    out.push_str("// runtime; regenerate with: glofy emit-runtime-glofy)\n");
    let mut chunk_count = 0usize;
    for part in lines.chunks(150) {
        out.push_str(&format!("fn native_runtime_{chunk_count}() -> String {{\n    return "));
        let body: Vec<String> = part.iter().map(|l| format!("\"{}\\n\"", esc(l))).collect();
        out.push_str(&body.join(" +\n        "));
        out.push_str(";\n}\n\n");
        chunk_count += 1;
    }
    out.push_str("fn native_runtime_asm() -> String {\n    return ");
    let calls: Vec<String> = (0..chunk_count)
        .map(|i| format!("native_runtime_{i}()"))
        .collect();
    out.push_str(&calls.join(" +\n        "));
    out.push_str(";\n}\n");
    out.push_str("// END native runtime assembly\n");
    out
}
