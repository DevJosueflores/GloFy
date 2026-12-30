//! GloFy language v0.4 — general-purpose, long-scale programming
//! language with its own independent identity: own syntax, own
//! semantics, own standard library written from scratch in `std/`
//! (in GloFy itself) plus the native library in `lib/glofy_std`.
//! GloFy is not based on any other language; it is independent.
//!
//! This crate is only the temporary internal bootstrap host: it
//! lexes, parses, checks, simulates and transpiles `.glofy` source
//! while the compiler written in GloFy itself (see `selfhost/`)
//! grows to replace it. The host is an implementation stage, never
//! the base or identity of the language.
//!
//! Resource safety is a general concept: a `Store` holds a quantity
//! (stock, seats, quota, points, account balance as plain data), a
//! `Parcel` is an owned amount that cannot be duplicated, and a
//! `Receipt` is a read-only view.

pub mod native;
pub use native::{
    native_asm, native_build, runtime_glofy_chunks, windows_asm, windows_asm_from_native,
    windows_build,
};

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt as stdfmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub type GResult<T> = Result<T, String>;

fn err(pt: &str, en: &str) -> String {
    format!("{pt} | {en}")
}

// ---------------------------------------------------------------------
// Exact decimal numbers (never floats)
// ---------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Decimal {
    m: i128,
    s: u32,
}

impl Decimal {
    pub fn zero() -> Self {
        Decimal { m: 0, s: 0 }
    }
    pub fn from_i64(v: i64) -> Self {
        Decimal { m: v as i128, s: 0 }.norm()
    }
    pub fn parse(text: &str) -> GResult<Self> {
        let t = text.trim();
        let (neg, t) = match t.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, t.strip_prefix('+').unwrap_or(t)),
        };
        let (int_part, frac_part) = match t.split_once('.') {
            Some((a, b)) => (a, b),
            None => (t, ""),
        };
        if int_part.is_empty() && frac_part.is_empty() {
            return Err(format!("invalid number {text:?}"));
        }
        let digits = format!("{int_part}{frac_part}");
        let mut m: i128 = digits.parse().map_err(|_| format!("invalid number {text:?}"))?;
        if neg {
            m = -m;
        }
        Ok(Decimal { m, s: frac_part.len() as u32 }.norm())
    }
    fn norm(mut self) -> Self {
        if self.m == 0 {
            self.s = 0;
            return self;
        }
        while self.s > 0 && self.m % 10 == 0 {
            self.m /= 10;
            self.s -= 1;
        }
        self
    }
    fn align(self, other: Decimal) -> (i128, i128, u32) {
        let s = self.s.max(other.s);
        (self.m * 10i128.pow(s - self.s), other.m * 10i128.pow(s - other.s), s)
    }
    pub fn is_zero(self) -> bool {
        self.m == 0
    }
    pub fn is_positive(self) -> bool {
        self.m > 0
    }
    pub fn neg(self) -> Self {
        Decimal { m: -self.m, s: self.s }
    }
    pub fn add(self, o: Decimal) -> Self {
        let (a, b, s) = self.align(o);
        Decimal { m: a + b, s }.norm()
    }
    pub fn sub(self, o: Decimal) -> Self {
        self.add(o.neg())
    }
    pub fn mul(self, o: Decimal) -> Self {
        Decimal { m: self.m * o.m, s: self.s + o.s }.norm()
    }
    pub fn div(self, o: Decimal) -> Self {
        let num = self.m * 10i128.pow(o.s + 12);
        let den = o.m * 10i128.pow(self.s);
        Decimal { m: num / den, s: 12 }.norm()
    }
    pub fn rem(self, o: Decimal) -> Self {
        let (a, b, s) = self.align(o);
        Decimal { m: a % b, s }.norm()
    }
    pub fn cmp_dec(self, o: Decimal) -> std::cmp::Ordering {
        let (a, b, _) = self.align(o);
        a.cmp(&b)
    }
    pub fn to_i64(self) -> i64 {
        (self.m / 10i128.pow(self.s)) as i64
    }
}

impl stdfmt::Display for Decimal {
    fn fmt(&self, f: &mut stdfmt::Formatter<'_>) -> stdfmt::Result {
        let neg = self.m < 0;
        let digits = self.m.unsigned_abs().to_string();
        let out = if self.s == 0 {
            digits
        } else {
            let s = self.s as usize;
            let padded = format!("{:0>width$}", digits, width = s + 1);
            let split = padded.len() - s;
            format!("{}.{}", &padded[..split], &padded[split..])
        };
        if neg {
            write!(f, "-{out}")
        } else {
            write!(f, "{out}")
        }
    }
}

// ---------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Lexeme {
    pub kind: String,
    pub value: String,
    pub line: usize,
    pub col: usize,
}

const TWO_CHAR_OPS: [&str; 8] = ["::", "->", "==", "!=", "<=", ">=", "&&", "||"];
const ONE_CHAR_OPS: &str = "{}()[],;:.=<>+-*/%!#";

pub fn lex(source: &str) -> GResult<Vec<Lexeme>> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line, mut line_start) = (0usize, 1usize, 0usize);
    while i < chars.len() {
        let ch = chars[i];
        let col = i - line_start + 1;
        if ch.is_whitespace() {
            if ch == '\n' {
                line += 1;
                line_start = i + 1;
            }
            i += 1;
        } else if ch == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if ch == '"' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                } else if chars[i] == '"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            out.push(Lexeme { kind: "string".into(), value: chars[start..i].iter().collect(), line, col });
        } else if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if chars.get(i) == Some(&'.')
                && chars.get(i + 1).map(|c| c.is_ascii_digit()).unwrap_or(false)
            {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            out.push(Lexeme { kind: "number".into(), value: chars[start..i].iter().collect(), line, col });
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Lexeme { kind: "ident".into(), value: chars[start..i].iter().collect(), line, col });
        } else {
            let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
            if TWO_CHAR_OPS.contains(&two.as_str()) {
                out.push(Lexeme { kind: "op".into(), value: two, line, col });
                i += 2;
            } else if ONE_CHAR_OPS.contains(ch) {
                out.push(Lexeme { kind: "op".into(), value: ch.to_string(), line, col });
                i += 1;
            } else {
                return Err(format!("unexpected character {ch:?} at {line}:{col}"));
            }
        }
    }
    out.push(Lexeme { kind: "eof".into(), value: String::new(), line, col: 1 });
    Ok(out)
}

fn unescape(raw: &str) -> String {
    let inner = &raw[1..raw.len().saturating_sub(1)];
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

// ---------------------------------------------------------------------
// AST
// ---------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub type_name: String,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub type_name: String,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: Option<String>,
    pub body: Vec<Stmt>,
    pub annotations: Vec<(String, Vec<String>)>,
    pub is_init: bool,
}

#[derive(Clone, Debug)]
pub struct ComponentDef {
    pub name: String,
    pub fields: Vec<Field>,
    pub init: Option<Rc<Function>>,
    pub methods: Vec<Rc<Function>>,
    pub events: Vec<(String, Vec<Param>)>,
    pub limits: Vec<(String, Decimal)>,
}

impl ComponentDef {
    pub fn limit(&self, key: &str) -> Option<Decimal> {
        self.limits.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub components: Vec<ComponentDef>,
    pub functions: Vec<Rc<Function>>,
    pub main: Option<Vec<Stmt>>,
    pub imports: Vec<String>,
    /// Source text this program was parsed from (own resource:
    /// `program_text()` lets a GloFy program read itself).
    pub source: String,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Number(Decimal),
    Str(String),
    Bool(bool),
    List(Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    SelfRef,
    Ident(String),
    Struct(Vec<(String, Expr)>),
    Field(Box<Expr>, String),
    Unary(String, Box<Expr>),
    Bin(String, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    StaticCall(Box<Expr>, String, Vec<Expr>),
    MethodCall(Box<Expr>, String, Vec<Expr>),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let(String, Expr),
    Emit(String, Vec<Expr>),
    Return(Option<Expr>),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    For(String, Expr, Vec<Stmt>),
    Assign(Expr, Expr),
    Expr(Expr),
}

// ---------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------

pub struct Parser {
    lexemes: Vec<Lexeme>,
    i: usize,
}

impl Parser {
    pub fn new(lexemes: Vec<Lexeme>) -> Self {
        Parser { lexemes, i: 0 }
    }
    fn cur(&self) -> &Lexeme {
        &self.lexemes[self.i]
    }
    fn advance(&mut self) -> Lexeme {
        let lexeme = self.cur().clone();
        if lexeme.kind != "eof" {
            self.i += 1;
        }
        lexeme
    }
    fn accept(&mut self, value: &str) -> bool {
        if self.cur().value == value {
            self.advance();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, value: &str) -> GResult<Lexeme> {
        if self.cur().value != value {
            return Err(format!(
                "expected {value:?}, found {:?} at {}:{}",
                self.cur().value,
                self.cur().line,
                self.cur().col
            ));
        }
        Ok(self.advance())
    }
    fn expect_ident(&mut self) -> GResult<String> {
        if self.cur().kind != "ident" {
            return Err(format!(
                "expected identifier, found {:?} at {}:{}",
                self.cur().value,
                self.cur().line,
                self.cur().col
            ));
        }
        Ok(self.advance().value)
    }

    pub fn parse_program(&mut self) -> GResult<Program> {
        let mut program = Program::default();
        while self.cur().kind != "eof" {
            match self.cur().value.as_str() {
                "use" => {
                    self.advance();
                    let mut parts = vec![self.expect_ident()?];
                    while self.accept("::") {
                        parts.push(self.expect_ident()?);
                    }
                    self.expect(";")?;
                    let path = parts.join("::");
                    if parts[0] != "glofy" {
                        return Err(err(
                            &format!("importação proibida '{path}': código GloFy só importa da biblioteca própria glofy::"),
                            &format!("forbidden import '{path}': GloFy code only imports from the own glofy:: library"),
                        ));
                    }
                    program.imports.push(path);
                }
                "app" => program.components.push(self.parse_app()?),
                "component" => program.components.push(self.parse_component()?),
                "fn" => program.functions.push(Rc::new(self.parse_function()?)),
                "main" => {
                    self.advance();
                    program.main = Some(self.parse_block()?);
                }
                _ => {
                    return Err(format!(
                        "expected 'component', 'fn', 'app' or 'main' at {}:{}",
                        self.cur().line,
                        self.cur().col
                    ))
                }
            }
        }
        if program.components.is_empty()
            && program.functions.is_empty()
            && program.imports.is_empty()
            && program.main.is_none()
        {
            return Err("program must declare at least one component, function or main".into());
        }
        Ok(program)
    }

    fn parse_function(&mut self) -> GResult<Function> {
        self.expect("fn")?;
        let name = self.expect_ident()?;
        let params = self.parse_params()?;
        let return_type = if self.accept("->") {
            Some(self.parse_type()?)
        } else {
            None
        };
        Ok(Function {
            name,
            params,
            return_type,
            body: self.parse_block()?,
            annotations: Vec::new(),
            is_init: false,
        })
    }

    /// High-level declaration: a complete system in a few lines.
    /// Expands to a full component (state, access, limits, events).
    fn parse_app(&mut self) -> GResult<ComponentDef> {
        self.expect("app")?;
        let kind = self.expect_ident()?;
        let name = self.expect_ident()?;
        self.expect("{")?;
        let mut opts: HashMap<String, String> = HashMap::new();
        while !self.accept("}") {
            let key = self.expect_ident()?;
            self.expect(":")?;
            let value = self.advance().value;
            opts.insert(key, value);
            self.accept(";");
            self.accept(",");
        }
        let num = |k: &str, d: &str| opts.get(k).cloned().unwrap_or_else(|| d.to_string());
        let txt = |k: &str, d: &str| opts.get(k).cloned().unwrap_or_else(|| format!("\"{d}\""));
        let src = match kind.as_str() {
            "bank" => format!(r#"
component {name} {{
    state {{ store: Store, total: Decimal, owner: String, deposits: Decimal }}
    limits {{ max_transfer: {}, max_total: {} }}
    event Deposited(amount: Decimal);
    event Withdrawn(amount: Decimal);
    init() -> Component {{
        let parcel = resource({}, {});
        return instantiate(Self {{ store: Store::from(parcel), total: {}, owner: caller(), deposits: 0 }});
    }}
    method balance() -> Decimal {{ return self.store.amount(); }}
    method deposit(parcel: Parcel) {{
        self.deposits = self.deposits + parcel.amount();
        emit Deposited(parcel.amount());
        self.store.put(parcel);
    }}
    #[only(owner)]
    method withdraw(amount: Decimal) -> Parcel {{
        require(amount > 0, "amount must be positive");
        require(amount <= self.store.amount(), "insufficient balance");
        emit Withdrawn(amount);
        return self.store.take(amount);
    }}
    #[only(owner)]
    method fund(amount: Decimal) {{
        require(amount > 0, "amount must be positive");
        self.store.increase(amount);
        self.total = self.total + amount;
    }}
}}
"#, num("max_transfer", "10000"), num("max_total", "10000000"),
                txt("currency", "saldo"), num("reserve", "1000000"),
                num("reserve", "1000000")),
            "shop" => format!(r#"
component {name} {{
    state {{ store: Store, owner: String, price: Decimal, stock: Decimal, sales: Decimal }}
    event Sale(amount: Decimal);
    init() -> Component {{
        return instantiate(Self {{ store: Store::empty(), owner: caller(), price: {}, stock: {}, sales: 0 }});
    }}
    method buy(payment: Parcel) -> Decimal {{
        require(self.stock > 0, "out of stock");
        require(payment.amount() >= self.price, "payment below price");
        self.stock = self.stock - 1;
        self.sales = self.sales + 1;
        emit Sale(payment.amount());
        self.store.put(payment);
        return self.stock;
    }}
    #[only(owner)]
    method restock(amount: Decimal) {{
        require(amount > 0, "amount must be positive");
        self.stock = self.stock + amount;
    }}
    #[only(owner)]
    method withdraw(amount: Decimal) -> Parcel {{
        require(amount > 0, "amount must be positive");
        require(amount <= self.store.amount(), "insufficient balance");
        return self.store.take(amount);
    }}
    method revenue() -> Decimal {{ return self.store.amount(); }}
    method stock_left() -> Decimal {{ return self.stock; }}
}}
"#, num("price", "50"), num("stock", "10")),
            "game" => format!(r#"
component {name} {{
    state {{ store: Store, total: Decimal, owner: String, score: Decimal, level: Decimal }}
    limits {{ max_transfer: {} }}
    event Scored(points: Decimal);
    event Prize(amount: Decimal);
    init() -> Component {{
        let parcel = resource("pontos", {});
        return instantiate(Self {{ store: Store::from(parcel), total: {}, owner: caller(), score: 0, level: 1 }});
    }}
    method play(points: Decimal) -> Decimal {{
        require(points > 0, "points must be positive");
        self.score = self.score + points;
        if (self.score >= 100) {{ self.level = 2; }}
        if (self.score >= 500) {{ self.level = 3; }}
        emit Scored(points);
        return self.score;
    }}
    method claim_prize(amount: Decimal) -> Parcel {{
        require(self.score >= 100, "score too low for prize");
        require(amount > 0, "amount must be positive");
        require(amount <= self.store.amount(), "insufficient prize pool");
        emit Prize(amount);
        return self.store.take(amount);
    }}
    method score_now() -> Decimal {{ return self.score; }}
    method level_now() -> Decimal {{ return self.level; }}
    method prize_pool() -> Decimal {{ return self.store.amount(); }}
}}
"#, num("max_prize", "100"), num("prize", "1000"), num("prize", "1000")),
            "server" => format!(r#"
component {name} {{
    state {{ network: Network, owner: String, port: Decimal }}
    event Request(path: String);
    init() -> Component {{
        let net = network();
        net.route("/", "GloFy server ok");
        return instantiate(Self {{ network: net, owner: caller(), port: {} }});
    }}
    method handle(path: String) -> String {{
        emit Request(path);
        return self.network.get(path);
    }}
    #[only(owner)]
    method add_route(path: String, response: String) {{
        self.network.route(path, response);
    }}
    method requests() -> Decimal {{ return self.network.count(); }}
    method port_now() -> Decimal {{ return self.port; }}
}}
"#, num("port", "8080")),
            "automation" => format!(r#"
component {name} {{
    state {{ tasks: Tasks, owner: String, done: Decimal }}
    event TaskDone(name: String);
    init() -> Component {{
        return instantiate(Self {{ tasks: task_queue(), owner: caller(), done: 0 }});
    }}
    method schedule(name: String) {{
        self.tasks.add(name);
    }}
    method run_next() -> String {{
        let name = self.tasks.run_next();
        self.done = self.done + 1;
        emit TaskDone(name);
        return name;
    }}
    method pending() -> Decimal {{ return self.tasks.pending(); }}
    method done_count() -> Decimal {{ return self.done; }}
}}
"#),
            "database" => format!(r#"
component {name} {{
    state {{ table: Table, owner: String }}
    event Inserted(name: String);
    init() -> Component {{
        return instantiate(Self {{ table: table(), owner: caller() }});
    }}
    method insert(name: String, value: Decimal) {{
        let row = map();
        row.put("name", name);
        row.put("value", value);
        self.table.insert(row);
        emit Inserted(name);
    }}
    method count() -> Decimal {{ return self.table.count(); }}
    method total() -> Decimal {{ return self.table.sum("value"); }}
    method find(name: String) -> Decimal {{ return self.table.count_where("name", name); }}
}}
"#),
            _ => {
                return Err(err(
                    &format!("tipo de app desconhecido '{kind}' (bank, shop, game, server, automation, database)"),
                    &format!("unknown app kind '{kind}' (bank, shop, game, server, automation, database)"),
                ))
            }
        };
        Parser::new(lex(&src)?).parse_component()
    }

    fn parse_type(&mut self) -> GResult<String> {
        let name = self.expect_ident()?;
        if self.accept("<") {
            let inner = self.parse_type()?;
            self.expect(">")?;
            return Ok(format!("{name}<{inner}>"));
        }
        Ok(name)
    }

    fn parse_params(&mut self) -> GResult<Vec<Param>> {
        self.expect("(")?;
        let mut params = Vec::new();
        if !self.accept(")") {
            loop {
                let name = self.expect_ident()?;
                self.expect(":")?;
                let type_name = self.parse_type()?;
                params.push(Param { name, type_name });
                if self.accept(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        Ok(params)
    }

    fn parse_component(&mut self) -> GResult<ComponentDef> {
        self.expect("component")?;
        let name = self.expect_ident()?;
        self.expect("{")?;
        let mut fields = Vec::new();
        let mut init = None;
        let mut methods = Vec::new();
        let mut events = Vec::new();
        let mut limits = Vec::new();
        while !self.accept("}") {
            match self.cur().value.as_str() {
                "state" => {
                    self.advance();
                    self.expect("{")?;
                    while !self.accept("}") {
                        let fname = self.expect_ident()?;
                        self.expect(":")?;
                        let type_name = self.parse_type()?;
                        fields.push(Field { name: fname, type_name });
                        self.accept(",");
                    }
                }
                "init" => {
                    self.advance();
                    let params = self.parse_params()?;
                    let return_type = if self.accept("->") {
                        Some(self.parse_type()?)
                    } else {
                        None
                    };
                    init = Some(Rc::new(Function {
                        name: "init".into(),
                        params,
                        return_type,
                        body: self.parse_block()?,
                        annotations: Vec::new(),
                        is_init: true,
                    }));
                }
                "event" => {
                    self.advance();
                    let ename = self.expect_ident()?;
                    let params = self.parse_params()?;
                    self.expect(";")?;
                    events.push((ename, params));
                }
                "limits" => {
                    self.advance();
                    self.expect("{")?;
                    while !self.accept("}") {
                        let key = self.expect_ident()?;
                        self.expect(":")?;
                        if self.cur().kind != "number" {
                            return Err(format!("limit {key} must be a number"));
                        }
                        let value = Decimal::parse(&self.advance().value)?;
                        limits.push((key, value));
                        self.accept(",");
                    }
                }
                "method" | "#" => methods.push(Rc::new(self.parse_method()?)),
                _ => {
                    return Err(format!(
                        "expected state/init/method in component {name} at {}:{}",
                        self.cur().line,
                        self.cur().col
                    ))
                }
            }
        }
        Ok(ComponentDef { name, fields, init, methods, events, limits })
    }

    fn parse_method(&mut self) -> GResult<Function> {
        let mut annotations = Vec::new();
        while self.accept("#") {
            self.expect("[")?;
            let ann = self.expect_ident()?;
            let mut args = Vec::new();
            if self.accept("(") {
                while !self.accept(")") {
                    args.push(self.advance().value.trim_matches('"').to_string());
                    self.accept(",");
                }
            }
            self.expect("]")?;
            annotations.push((ann, args));
        }
        self.expect("method")?;
        let name = self.expect_ident()?;
        let params = self.parse_params()?;
        let return_type = if self.accept("->") {
            Some(self.parse_type()?)
        } else {
            None
        };
        Ok(Function {
            name,
            params,
            return_type,
            body: self.parse_block()?,
            annotations,
            is_init: false,
        })
    }

    fn parse_block(&mut self) -> GResult<Vec<Stmt>> {
        self.expect("{")?;
        let mut stmts = Vec::new();
        while !self.accept("}") {
            stmts.push(self.parse_stmt()?);
        }
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> GResult<Stmt> {
        match self.cur().value.as_str() {
            "let" => {
                self.advance();
                let name = self.expect_ident()?;
                if self.accept(":") {
                    self.parse_type()?;
                }
                self.expect("=")?;
                let value = self.parse_expr()?;
                self.expect(";")?;
                Ok(Stmt::Let(name, value))
            }
            "emit" => {
                self.advance();
                let name = self.expect_ident()?;
                let args = self.parse_args()?;
                self.expect(";")?;
                Ok(Stmt::Emit(name, args))
            }
            "return" => {
                self.advance();
                if self.accept(";") {
                    return Ok(Stmt::Return(None));
                }
                let value = self.parse_expr()?;
                self.expect(";")?;
                Ok(Stmt::Return(Some(value)))
            }
            "if" => {
                self.advance();
                self.expect("(")?;
                let cond = self.parse_expr()?;
                self.expect(")")?;
                let then = self.parse_block()?;
                let mut otherwise = Vec::new();
                if self.accept("else") {
                    if self.cur().value == "if" {
                        otherwise = vec![self.parse_stmt()?];
                    } else {
                        otherwise = self.parse_block()?;
                    }
                }
                Ok(Stmt::If(cond, then, otherwise))
            }
            "while" => {
                self.advance();
                self.expect("(")?;
                let cond = self.parse_expr()?;
                self.expect(")")?;
                Ok(Stmt::While(cond, self.parse_block()?))
            }
            "for" => {
                self.advance();
                let name = self.expect_ident()?;
                self.expect("in")?;
                let iterable = self.parse_expr()?;
                Ok(Stmt::For(name, iterable, self.parse_block()?))
            }
            _ => {
                let expr = self.parse_expr()?;
                if self.accept("=") {
                    if !matches!(expr, Expr::Ident(_) | Expr::Field(..) | Expr::Index(..)) {
                        return Err("invalid assignment target".into());
                    }
                    let value = self.parse_expr()?;
                    self.expect(";")?;
                    return Ok(Stmt::Assign(expr, value));
                }
                self.expect(";")?;
                Ok(Stmt::Expr(expr))
            }
        }
    }

    fn parse_expr(&mut self) -> GResult<Expr> {
        self.parse_or()
    }
    fn binary(&mut self, sub: fn(&mut Self) -> GResult<Expr>, ops: &[&str]) -> GResult<Expr> {
        let mut left = sub(self)?;
        while ops.contains(&self.cur().value.as_str()) {
            let op = self.advance().value;
            let right = sub(self)?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn parse_or(&mut self) -> GResult<Expr> {
        self.binary(Self::parse_and, &["||"])
    }
    fn parse_and(&mut self) -> GResult<Expr> {
        self.binary(Self::parse_equality, &["&&"])
    }
    fn parse_equality(&mut self) -> GResult<Expr> {
        self.binary(Self::parse_comparison, &["==", "!="])
    }
    fn parse_comparison(&mut self) -> GResult<Expr> {
        self.binary(Self::parse_additive, &["<", ">", "<=", ">="])
    }
    fn parse_additive(&mut self) -> GResult<Expr> {
        self.binary(Self::parse_multiplicative, &["+", "-"])
    }
    fn parse_multiplicative(&mut self) -> GResult<Expr> {
        self.binary(Self::parse_unary, &["*", "/", "%"])
    }
    fn parse_unary(&mut self) -> GResult<Expr> {
        if self.cur().value == "!" || self.cur().value == "-" {
            let op = self.advance().value;
            return Ok(Expr::Unary(op, Box::new(self.parse_unary()?)));
        }
        self.parse_postfix()
    }
    fn parse_args(&mut self) -> GResult<Vec<Expr>> {
        self.expect("(")?;
        let mut args = Vec::new();
        if !self.accept(")") {
            loop {
                args.push(self.parse_expr()?);
                if self.accept(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        Ok(args)
    }
    fn parse_postfix(&mut self) -> GResult<Expr> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.accept(".") {
                let name = self.expect_ident()?;
                if self.cur().value == "(" {
                    let args = self.parse_args()?;
                    expr = Expr::MethodCall(Box::new(expr), name, args);
                } else {
                    expr = Expr::Field(Box::new(expr), name);
                }
            } else if self.accept("::") {
                let name = self.expect_ident()?;
                let args = self.parse_args()?;
                expr = Expr::StaticCall(Box::new(expr), name, args);
            } else if self.accept("[") {
                let idx = self.parse_expr()?;
                self.expect("]")?;
                expr = Expr::Index(Box::new(expr), Box::new(idx));
            } else {
                return Ok(expr);
            }
        }
    }
    fn parse_primary(&mut self) -> GResult<Expr> {
        let tok = self.cur().clone();
        if tok.kind == "number" {
            self.advance();
            return Ok(Expr::Number(Decimal::parse(&tok.value)?));
        }
        if tok.kind == "string" {
            self.advance();
            return Ok(Expr::Str(unescape(&tok.value)));
        }
        match tok.value.as_str() {
            "true" => {
                self.advance();
                Ok(Expr::Bool(true))
            }
            "false" => {
                self.advance();
                Ok(Expr::Bool(false))
            }
            "self" => {
                self.advance();
                Ok(Expr::SelfRef)
            }
            "(" => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect(")")?;
                Ok(expr)
            }
            "[" => {
                self.advance();
                let mut items = Vec::new();
                if !self.accept("]") {
                    loop {
                        items.push(self.parse_expr()?);
                        if self.accept("]") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                Ok(Expr::List(items))
            }
            _ if tok.kind == "ident" => {
                let name = self.advance().value;
                if name == "Self" && self.cur().value == "{" {
                    self.advance();
                    let mut fields = Vec::new();
                    while !self.accept("}") {
                        let fname = self.expect_ident()?;
                        self.expect(":")?;
                        fields.push((fname, self.parse_expr()?));
                        self.accept(",");
                    }
                    return Ok(Expr::Struct(fields));
                }
                if self.cur().value == "(" {
                    return Ok(Expr::Call(name, self.parse_args()?));
                }
                Ok(Expr::Ident(name))
            }
            _ => Err(format!("unexpected {:?} at {}:{}", tok.value, tok.line, tok.col)),
        }
    }
}

pub fn parse(source: &str) -> GResult<Program> {
    let mut program = Parser::new(lex(source)?).parse_program()?;
    program.source = source.to_string();
    Ok(program)
}

/// Merge components/functions from the own GloFy stdlib (`std/*.glofy`).
pub fn resolve_imports(program: &mut Program, std_dir: &Path) -> GResult<()> {
    let imports = program.imports.clone();
    for imp in &imports {
        let module = imp.rsplit("::").next().unwrap_or(imp);
        let path = std_dir.join(format!("{module}.glofy"));
        if !path.exists() {
            return Err(err(
                &format!("módulo da biblioteca GloFy não encontrado: {imp}"),
                &format!("GloFy library module not found: {imp}"),
            ));
        }
        let source = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut sub = parse(&source)?;
        resolve_imports(&mut sub, std_dir)?;
        for comp in sub.components {
            if !program.components.iter().any(|c| c.name == comp.name) {
                program.components.push(comp);
            }
        }
        for fn_ in sub.functions {
            if !program.functions.iter().any(|f| f.name == fn_.name) {
                program.functions.push(fn_);
            }
        }
    }
    Ok(())
}

/// Locate the own stdlib: `$GLOFY_STD`, `./std`, or an ancestor of
/// the input file / current directory containing `std/`.
pub fn find_std_dir(input: Option<&Path>) -> PathBuf {
    if let Ok(dir) = std::env::var("GLOFY_STD") {
        return PathBuf::from(dir);
    }
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Some(path) = input {
        if let Ok(abs) = std::fs::canonicalize(path) {
            starts.push(abs);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    for start in starts {
        let mut dir = Some(start.as_path());
        while let Some(d) = dir {
            let candidate = d.join("std");
            if candidate.is_dir() {
                return candidate;
            }
            dir = d.parent();
        }
    }
    PathBuf::from("std")
}

// ---------------------------------------------------------------------
// Compiler safety checks
// ---------------------------------------------------------------------

fn walk_expr<'a>(expr: &'a Expr, out: &mut Vec<&'a Expr>) {
    out.push(expr);
    match expr {
        Expr::List(items) => items.iter().for_each(|e| walk_expr(e, out)),
        Expr::Index(a, b) | Expr::Bin(_, a, b) => {
            walk_expr(a, out);
            walk_expr(b, out);
        }
        Expr::Struct(fields) => fields.iter().for_each(|(_, e)| walk_expr(e, out)),
        Expr::Field(a, _) | Expr::Unary(_, a) => walk_expr(a, out),
        Expr::Call(_, args) => args.iter().for_each(|e| walk_expr(e, out)),
        Expr::StaticCall(a, _, args) | Expr::MethodCall(a, _, args) => {
            walk_expr(a, out);
            args.iter().for_each(|e| walk_expr(e, out));
        }
        _ => {}
    }
}

fn walk_stmts<'a>(stmts: &'a [Stmt], exprs: &mut Vec<&'a Expr>, all: &mut Vec<&'a Stmt>) {
    for stmt in stmts {
        all.push(stmt);
        match stmt {
            Stmt::Let(_, e) | Stmt::Return(Some(e)) | Stmt::Expr(e) => walk_expr(e, exprs),
            Stmt::Return(None) => {}
            Stmt::Emit(_, args) => args.iter().for_each(|e| walk_expr(e, exprs)),
            Stmt::If(cond, then, otherwise) => {
                walk_expr(cond, exprs);
                walk_stmts(then, exprs, all);
                walk_stmts(otherwise, exprs, all);
            }
            Stmt::While(cond, body) => {
                walk_expr(cond, exprs);
                walk_stmts(body, exprs, all);
            }
            Stmt::For(_, iterable, body) => {
                walk_expr(iterable, exprs);
                walk_stmts(body, exprs, all);
            }
            Stmt::Assign(a, b) => {
                walk_expr(a, exprs);
                walk_expr(b, exprs);
            }
        }
    }
}

/// Access, balance, totals and undefined-name checks.
pub fn analyze(program: &Program) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut known: HashSet<String> = program.components.iter().map(|c| c.name.clone()).collect();
    for name in ["Store", "Parcel", "Receipt", "Self"] {
        known.insert(name.to_string());
    }

    fn check_fn(
        owner: &str,
        fn_: &Function,
        fields: &[Field],
        known: &HashSet<String>,
        errors: &mut Vec<String>,
        warnings: &mut Vec<String>,
    ) {
        let (mut exprs, mut stmts) = (Vec::new(), Vec::new());
        walk_stmts(&fn_.body, &mut exprs, &mut stmts);
        let calls: Vec<&str> = exprs
            .iter()
            .filter_map(|e| match e {
                Expr::MethodCall(_, name, _) => Some(name.as_str()),
                _ => None,
            })
            .collect();
        let guarded = fn_.annotations.iter().any(|(a, _)| a == "only" || a == "role");
        let reqs = exprs
            .iter()
            .filter(|e| matches!(e, Expr::Call(name, _) if name == "require"))
            .count();
        let moves = calls.iter().any(|c| ["increase", "decrease"].contains(c));
        if moves && !guarded && !fn_.is_init {
            errors.push(format!(
                "{owner}.{}: aumentar/diminuir recurso sem #[only(...)] | increasing/decreasing a resource without #[only(...)]",
                fn_.name
            ));
        }
        if calls.contains(&"take") && !guarded && !fn_.is_init && reqs == 0 {
            warnings.push(format!(
                "{owner}.{}: retirada pública (store.take sem acesso nem require) | public withdrawal (store.take without access rule or require)",
                fn_.name
            ));
        }
        if calls.iter().any(|c| ["take", "increase", "decrease"].contains(c))
            && reqs == 0
            && !fn_.is_init
        {
            warnings.push(format!(
                "{owner}.{}: sem require de saldo/valor antes de mover recurso | no require balance/amount check before moving resources",
                fn_.name
            ));
        }
        let total_assign = stmts
            .iter()
            .any(|s| matches!(s, Stmt::Assign(Expr::Field(_, name), _) if name == "total"));
        if total_assign && !moves && !fn_.is_init {
            warnings.push(format!(
                "{owner}.{}: altera total sem increase/decrease | changes total without increase/decrease",
                fn_.name
            ));
        }
        if moves && !total_assign && !fn_.is_init && fields.iter().any(|f| f.name == "total") {
            warnings.push(format!(
                "{owner}.{}: increase/decrease sem atualizar total | increase/decrease without updating total",
                fn_.name
            ));
        }
        let mut defined: HashSet<String> = fn_.params.iter().map(|p| p.name.clone()).collect();
        for stmt in &stmts {
            match stmt {
                Stmt::Let(name, _) | Stmt::For(name, ..) => {
                    defined.insert(name.clone());
                }
                _ => {}
            }
        }
        for expr in &exprs {
            if let Expr::Ident(name) = expr {
                if !defined.contains(name) && !known.contains(name) {
                    warnings.push(format!(
                        "{owner}.{}: nome não definido '{name}' | undefined name '{name}'",
                        fn_.name
                    ));
                    break;
                }
            }
        }
    }

    for comp in &program.components {
        let fns: Vec<&Function> = comp
            .init
            .iter()
            .chain(comp.methods.iter())
            .map(|f| &**f)
            .collect();
        for fn_ in fns {
            check_fn(&comp.name, fn_, &comp.fields, &known, &mut errors, &mut warnings);
        }
    }
    for fn_ in &program.functions {
        check_fn("fn", fn_, &[], &known, &mut errors, &mut warnings);
    }
    (errors, warnings)
}

// ---------------------------------------------------------------------
// Simulator (reference semantics of this version)
// ---------------------------------------------------------------------

#[derive(Debug)]
pub struct ResourceData {
    pub id: usize,
    pub name: String,
    pub total: Decimal,
    pub kind: String,
    pub max_total: Option<Decimal>,
}

#[derive(Debug)]
pub struct ParcelData {
    pub resource: Rc<RefCell<ResourceData>>,
    pub amount: Decimal,
    pub item_ids: Vec<i64>,
}

#[derive(Debug, Default)]
pub struct StoreData {
    pub resource: Option<Rc<RefCell<ResourceData>>>,
    pub amount: Decimal,
    pub item_ids: Vec<i64>,
}

#[derive(Debug)]
pub struct ReceiptData {
    pub resource: Rc<RefCell<ResourceData>>,
    pub amount: Decimal,
    pub item_ids: Vec<i64>,
}

#[derive(Debug)]
pub struct ComponentData {
    pub definition: Rc<ComponentDef>,
    pub state: HashMap<String, Value>,
}

#[derive(Debug, Default)]
pub struct TableData {
    pub rows: Vec<Vec<(Value, Value)>>,
}

#[derive(Debug, Default)]
pub struct FilesData {
    pub data: Vec<(String, String)>,
}

#[derive(Debug, Default)]
pub struct NetworkData {
    pub routes: Vec<(String, String)>,
    pub requests: Vec<String>,
}

#[derive(Debug, Default)]
pub struct TasksData {
    pub queue: Vec<String>,
    pub done: Vec<String>,
}

#[derive(Debug, Default)]
pub struct EventLogData {
    pub entries: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Value {
    None,
    Bool(bool),
    Number(Decimal),
    Str(String),
    List(Rc<RefCell<Vec<Value>>>),
    Map(Rc<RefCell<Vec<(Value, Value)>>>),
    Component(Rc<RefCell<ComponentData>>),
    Store(Rc<RefCell<StoreData>>),
    Parcel(Rc<RefCell<ParcelData>>),
    Receipt(Rc<ReceiptData>),
    Table(Rc<RefCell<TableData>>),
    Files(Rc<RefCell<FilesData>>),
    Network(Rc<RefCell<NetworkData>>),
    Tasks(Rc<RefCell<TasksData>>),
    EventLog(Rc<RefCell<EventLogData>>),
}

impl Value {
    pub fn as_decimal(&self) -> Option<Decimal> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    fn truthy(&self) -> bool {
        match self {
            Value::None => false,
            Value::Bool(b) => *b,
            Value::Number(n) => !n.is_zero(),
            Value::Str(s) => !s.is_empty(),
            Value::List(l) => !l.borrow().is_empty(),
            Value::Map(m) => !m.borrow().is_empty(),
            _ => true,
        }
    }
    fn equals(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::None, Value::None) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::List(a), Value::List(b)) => {
                let (a, b) = (a.borrow(), b.borrow());
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.equals(y))
            }
            (Value::Map(a), Value::Map(b)) => {
                let (a, b) = (a.borrow(), b.borrow());
                a.len() == b.len()
                    && a.iter().all(|(k, v)| b.iter().any(|(k2, v2)| k.equals(k2) && v.equals(v2)))
            }
            _ => false,
        }
    }
}

pub fn fmt_value(value: &Value) -> String {
    match value {
        Value::None => "None".to_string(),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Str(s) => s.clone(),
        Value::List(l) => format!("[{}]", l.borrow().iter().map(fmt_value).collect::<Vec<_>>().join(", ")),
        Value::Map(m) => format!(
            "{{{}}}",
            m.borrow().iter().map(|(k, v)| format!("{}: {}", fmt_value(k), fmt_value(v))).collect::<Vec<_>>().join(", ")
        ),
        Value::Component(c) => format!("Component<{}>", c.borrow().definition.name),
        Value::Store(s) => {
            let s = s.borrow();
            let name = s.resource.as_ref().map(|r| r.borrow().name.clone()).unwrap_or_else(|| "empty".to_string());
            format!("Store({} {name})", s.amount)
        }
        Value::Parcel(p) => {
            let p = p.borrow();
            format!("Parcel({} {})", p.amount, p.resource.borrow().name)
        }
        Value::Receipt(r) => format!("Receipt({} {})", r.amount, r.resource.borrow().name),
        Value::Table(t) => format!("Table({} rows)", t.borrow().rows.len()),
        Value::Files(f) => format!("Files({} files)", f.borrow().data.len()),
        Value::Network(n) => format!("Network({} routes)", n.borrow().routes.len()),
        Value::Tasks(t) => format!("Tasks({} pending)", t.borrow().queue.len()),
        Value::EventLog(e) => format!("EventLog({} entries)", e.borrow().entries.len()),
    }
}

enum Flow {
    Normal,
    Return(Value),
}

type Env = HashMap<String, Value>;

pub struct Simulator {
    pub program: Program,
    pub caller_name: String,
    pub output: Vec<String>,
    pub events: Vec<(String, Vec<Value>)>,
    /// Own language resources for self-hosting: text handed to the
    /// running program (`input_text()`), what to do with it
    /// (`input_mode()`: "run", "check" or "build"), and where the
    /// own library lives (`library_text(name)`).
    pub input_text: String,
    pub input_mode: String,
    pub std_dir: Option<PathBuf>,
    resources: Vec<Rc<RefCell<ResourceData>>>,
    depth: usize,
}

impl Simulator {
    pub fn new(program: Program) -> Self {
        Simulator {
            program,
            caller_name: "alice".to_string(),
            output: Vec::new(),
            events: Vec::new(),
            input_text: String::new(),
            input_mode: "run".to_string(),
            std_dir: None,
            resources: Vec::new(),
            depth: 0,
        }
    }

    pub fn run_main(&mut self) -> GResult<Vec<String>> {
        let main = self.program.main.clone().ok_or_else(|| "no main block to run".to_string())?;
        let mut env = Env::new();
        self.exec_block(&main, &mut env, None, None)?;
        Ok(self.output.clone())
    }

    fn exec_block(
        &mut self,
        stmts: &[Stmt],
        env: &mut Env,
        self_obj: Option<&Value>,
        comp_def: Option<&Rc<ComponentDef>>,
    ) -> GResult<Flow> {
        for stmt in stmts {
            if let Flow::Return(v) = self.exec_stmt(stmt, env, self_obj, comp_def)? {
                return Ok(Flow::Return(v));
            }
        }
        Ok(Flow::Normal)
    }

    fn exec_stmt(
        &mut self,
        stmt: &Stmt,
        env: &mut Env,
        self_obj: Option<&Value>,
        comp_def: Option<&Rc<ComponentDef>>,
    ) -> GResult<Flow> {
        match stmt {
            Stmt::Let(name, expr) => {
                let value = self.eval(expr, env, self_obj, comp_def)?;
                env.insert(name.clone(), value);
            }
            Stmt::Assign(target, expr) => {
                let value = self.eval(expr, env, self_obj, comp_def)?;
                match target {
                    Expr::Ident(name) => {
                        env.insert(name.clone(), value);
                    }
                    Expr::Index(obj_expr, idx_expr) => {
                        let obj = self.eval(obj_expr, env, self_obj, comp_def)?;
                        let idx = self.eval(idx_expr, env, self_obj, comp_def)?;
                        match (&obj, &idx) {
                            (Value::List(l), Value::Number(n)) => {
                                l.borrow_mut()[n.to_i64() as usize] = value;
                            }
                            (Value::Map(m), _) => map_put(&mut m.borrow_mut(), idx, value),
                            _ => return Err("invalid assignment target".into()),
                        }
                    }
                    Expr::Field(obj_expr, name) => {
                        let obj = self.eval(obj_expr, env, self_obj, comp_def)?;
                        match &obj {
                            Value::Component(c) => {
                                c.borrow_mut().state.insert(name.clone(), value);
                            }
                            _ => return Err("assignment target is not a component field".into()),
                        }
                    }
                    _ => return Err("invalid assignment target".into()),
                }
            }
            Stmt::Return(expr) => {
                let value = match expr {
                    Some(e) => self.eval(e, env, self_obj, comp_def)?,
                    None => Value::None,
                };
                return Ok(Flow::Return(value));
            }
            Stmt::If(cond, then, otherwise) => {
                let branch = if self.eval(cond, env, self_obj, comp_def)?.truthy() {
                    then
                } else {
                    otherwise
                };
                return self.exec_block(branch, env, self_obj, comp_def);
            }
            Stmt::While(cond, body) => {
                let mut guard = 0usize;
                while self.eval(cond, env, self_obj, comp_def)?.truthy() {
                    guard += 1;
                    if guard > 100_000_000 {
                        return Err("while loop exceeded 100000000 iterations".into());
                    }
                    if let Flow::Return(v) = self.exec_block(body, env, self_obj, comp_def)? {
                        return Ok(Flow::Return(v));
                    }
                }
            }
            Stmt::For(name, iterable_expr, body) => {
                let iterable = self.eval(iterable_expr, env, self_obj, comp_def)?;
                let items: Vec<Value> = match &iterable {
                    Value::List(l) => l.borrow().clone(),
                    Value::Str(s) => s.chars().map(|c| Value::Str(c.to_string())).collect(),
                    Value::Map(m) => m.borrow().iter().map(|(k, _)| k.clone()).collect(),
                    _ => return Err(err("for precisa de lista ou texto", "for needs a list or text")),
                };
                for item in items {
                    env.insert(name.clone(), item);
                    if let Flow::Return(v) = self.exec_block(body, env, self_obj, comp_def)? {
                        return Ok(Flow::Return(v));
                    }
                }
            }
            Stmt::Emit(name, args) => {
                let mut values = Vec::new();
                for arg in args {
                    values.push(self.eval(arg, env, self_obj, comp_def)?);
                }
                self.events.push((name.clone(), values));
            }
            Stmt::Expr(expr) => {
                self.eval(expr, env, self_obj, comp_def)?;
            }
        }
        Ok(Flow::Normal)
    }

    fn call_function(
        &mut self,
        fn_: &Function,
        args: Vec<Value>,
        self_obj: Option<&Value>,
        comp_def: Option<&Rc<ComponentDef>>,
    ) -> GResult<Value> {
        if args.len() != fn_.params.len() {
            return Err(format!("{} expects {} arguments, got {}", fn_.name, fn_.params.len(), args.len()));
        }
        let mut env: Env = fn_.params.iter().map(|p| p.name.clone()).zip(args).collect();
        self.depth += 1;
        if self.depth > 10000 {
            self.depth -= 1;
            return Err(err(
                "profundidade de chamadas excedida (recursão sem fim?)",
                "call depth exceeded (endless recursion?)",
            ));
        }
        let result = self.exec_block(&fn_.body, &mut env, self_obj, comp_def);
        self.depth -= 1;
        match result? {
            Flow::Return(v) => Ok(v),
            Flow::Normal => Ok(Value::None),
        }
    }

    pub fn instantiate(&mut self, component_name: &str, args: Vec<Value>) -> GResult<Value> {
        let comp_def = Rc::new(
            self.program
                .components
                .iter()
                .find(|c| c.name == component_name)
                .cloned()
                .ok_or_else(|| format!("unknown component {component_name}"))?,
        );
        let init = comp_def
            .init
            .clone()
            .ok_or_else(|| format!("component {component_name} has no init"))?;
        let result = self.call_function(&init, args, None, Some(&comp_def))?;
        match result {
            Value::Component(_) => Ok(result),
            _ => Err(format!("{component_name}.init must return instantiate(Self {{...}})")),
        }
    }

    pub fn call_method(&mut self, component: &Value, name: &str, args: Vec<Value>) -> GResult<Value> {
        // Only the fields the access/limit checks read are copied;
        // cloning the whole state on every call made the compiler
        // written in GloFy crawl when interpreting itself.
        let definition = match component {
            Value::Component(c) => c.borrow().definition.clone(),
            _ => return Err("call_method expects a component".into()),
        };
        let fn_ = definition
            .methods
            .iter()
            .find(|m| m.name == name)
            .cloned()
            .ok_or_else(|| format!("{} has no method {name}", definition.name))?;
        let state_snapshot = match component {
            Value::Component(c) => {
                let c = c.borrow();
                let mut snapshot = HashMap::new();
                if let Some(total) = c.state.get("total") {
                    snapshot.insert("total".to_string(), total.clone());
                }
                for (ann, aargs) in &fn_.annotations {
                    if (ann == "only" || ann == "role") && !aargs.is_empty() {
                        if let Some(value) = c.state.get(&aargs[0]) {
                            snapshot.insert(aargs[0].clone(), value.clone());
                        }
                    }
                }
                snapshot
            }
            _ => HashMap::new(),
        };
        for (ann, aargs) in &fn_.annotations {
            if (ann == "only" || ann == "role") && !aargs.is_empty() {
                let allowed = state_snapshot.get(&aargs[0]).map(fmt_value).unwrap_or_default();
                if self.caller_name != allowed {
                    return Err(err(
                        &format!("acesso negado: {name} é só de {} ({allowed:?}), quem chamou foi {:?}", aargs[0], self.caller_name),
                        &format!("access denied: {name} is #[{ann}({})], caller is {:?}", aargs[0], self.caller_name),
                    ));
                }
            }
            if ann == "max_transfer" && !aargs.is_empty() {
                let limit = Decimal::parse(&aargs[0])?;
                for a in &args {
                    if let Value::Number(n) = a {
                        if n.cmp_dec(limit) == std::cmp::Ordering::Greater {
                            return Err(err(
                                &format!("limite de segurança: {n} passa do máximo {limit} por transferência"),
                                &format!("safety limit: {n} exceeds max {limit} per transfer"),
                            ));
                        }
                    }
                }
            }
        }
        let moves_out = fn_.return_type.as_deref() == Some("Parcel")
            || ["withdraw", "transfer", "take"].contains(&name);
        if let (Some(limit), true) = (definition.limit("max_transfer"), moves_out) {
            for (p, a) in fn_.params.iter().zip(args.iter()) {
                if p.name == "amount" {
                    if let Value::Number(n) = a {
                        if n.cmp_dec(limit) == std::cmp::Ordering::Greater {
                            return Err(err(
                                &format!("limite de segurança: {n} passa do máximo {limit} por transferência"),
                                &format!("safety limit: {n} exceeds max {limit} per transfer"),
                            ));
                        }
                    }
                }
            }
        }
        if let (Some(percent), true) = (definition.limit("max_share_percent"), moves_out) {
            if let Some(Value::Number(total)) = state_snapshot.get("total") {
                let cap = total.mul(percent).div(Decimal::from_i64(100));
                for (p, a) in fn_.params.iter().zip(args.iter()) {
                    if p.name == "amount" {
                        if let Value::Number(n) = a {
                            if n.cmp_dec(cap) == std::cmp::Ordering::Greater {
                                return Err(err(
                                    &format!("limite de segurança: {n} passa de {percent}% do total ({cap})"),
                                    &format!("safety limit: {n} exceeds {percent}% of total ({cap})"),
                                ));
                            }
                        }
                    }
                }
            }
        }
        self.call_function(&fn_, args, Some(component), Some(&definition))
    }

    fn eval(
        &mut self,
        expr: &Expr,
        env: &mut Env,
        self_obj: Option<&Value>,
        comp_def: Option<&Rc<ComponentDef>>,
    ) -> GResult<Value> {
        match expr {
            Expr::Number(n) => Ok(Value::Number(*n)),
            Expr::Str(s) => Ok(Value::Str(s.clone())),
            Expr::Bool(b) => Ok(Value::Bool(*b)),
            Expr::List(items) => {
                let mut values = Vec::new();
                for item in items {
                    values.push(self.eval(item, env, self_obj, comp_def)?);
                }
                Ok(Value::List(Rc::new(RefCell::new(values))))
            }
            Expr::Index(obj_expr, idx_expr) => {
                let obj = self.eval(obj_expr, env, self_obj, comp_def)?;
                let idx = self.eval(idx_expr, env, self_obj, comp_def)?;
                match (&obj, &idx) {
                    (Value::List(l), Value::Number(n)) => l
                        .borrow()
                        .get(n.to_i64() as usize)
                        .cloned()
                        .ok_or_else(|| err(&format!("índice/chave não existe: {}", fmt_value(&idx)), &format!("index/key not found: {}", fmt_value(&idx)))),
                    (Value::Str(s), Value::Number(n)) => s
                        .chars()
                        .nth(n.to_i64() as usize)
                        .map(|c| Value::Str(c.to_string()))
                        .ok_or_else(|| err(&format!("índice/chave não existe: {}", fmt_value(&idx)), &format!("index/key not found: {}", fmt_value(&idx)))),
                    (Value::Map(m), _) => map_get(&m.borrow(), &idx).ok_or_else(|| {
                        err(&format!("índice/chave não existe: {}", fmt_value(&idx)), &format!("index/key not found: {}", fmt_value(&idx)))
                    }),
                    _ => Err("value is not indexable".into()),
                }
            }
            Expr::SelfRef => self_obj.cloned().ok_or_else(|| "self used outside a method".to_string()),
            Expr::Ident(name) => env.get(name).cloned().ok_or_else(|| format!("undefined variable {name}")),
            Expr::Struct(fields) => {
                let comp_def = comp_def.ok_or_else(|| "Self {...} used outside a component".to_string())?;
                let mut state = HashMap::new();
                for (name, value_expr) in fields {
                    let value = self.eval(value_expr, env, self_obj, Some(comp_def))?;
                    state.insert(name.clone(), value);
                }
                let declared: HashSet<&str> = comp_def.fields.iter().map(|f| f.name.as_str()).collect();
                let given: HashSet<&str> = state.keys().map(|k| k.as_str()).collect();
                if declared != given {
                    let mut missing: Vec<_> = declared.difference(&given).cloned().collect();
                    let mut extra: Vec<_> = given.difference(&declared).cloned().collect();
                    missing.sort();
                    extra.sort();
                    return Err(format!("state mismatch for {}: missing={missing:?} extra={extra:?}", comp_def.name));
                }
                Ok(Value::Component(Rc::new(RefCell::new(ComponentData {
                    definition: comp_def.clone(),
                    state,
                }))))
            }
            Expr::Field(obj_expr, name) => {
                let obj = self.eval(obj_expr, env, self_obj, comp_def)?;
                match &obj {
                    Value::Component(c) => c.borrow().state.get(name).cloned().ok_or_else(|| format!("no field {name}")),
                    _ => Err(format!("no field {name}")),
                }
            }
            Expr::Unary(op, inner) => {
                let value = self.eval(inner, env, self_obj, comp_def)?;
                if op == "!" {
                    Ok(Value::Bool(!value.truthy()))
                } else {
                    match value {
                        Value::Number(n) => Ok(Value::Number(n.neg())),
                        _ => Err("unary - expects a number".into()),
                    }
                }
            }
            Expr::Bin(op, left_expr, right_expr) => {
                if op == "&&" {
                    let left = self.eval(left_expr, env, self_obj, comp_def)?;
                    if !left.truthy() {
                        return Ok(Value::Bool(false));
                    }
                    return Ok(Value::Bool(self.eval(right_expr, env, self_obj, comp_def)?.truthy()));
                }
                if op == "||" {
                    let left = self.eval(left_expr, env, self_obj, comp_def)?;
                    if left.truthy() {
                        return Ok(Value::Bool(true));
                    }
                    return Ok(Value::Bool(self.eval(right_expr, env, self_obj, comp_def)?.truthy()));
                }
                let left = self.eval(left_expr, env, self_obj, comp_def)?;
                let right = self.eval(right_expr, env, self_obj, comp_def)?;
                self.binary_op(op, left, right)
            }
            Expr::Call(name, arg_exprs) => {
                let mut args = Vec::new();
                for arg in arg_exprs {
                    args.push(self.eval(arg, env, self_obj, comp_def)?);
                }
                self.builtin(name, args, comp_def)
            }
            Expr::StaticCall(owner_expr, name, arg_exprs) => {
                let owner = match &**owner_expr {
                    Expr::Ident(n) => Some(n.clone()),
                    _ => None,
                };
                let mut args = Vec::new();
                for arg in arg_exprs {
                    args.push(self.eval(arg, env, self_obj, comp_def)?);
                }
                self.static_call(owner.as_deref(), name, args)
            }
            Expr::MethodCall(obj_expr, name, arg_exprs) => {
                let obj = self.eval(obj_expr, env, self_obj, comp_def)?;
                let mut args = Vec::new();
                for arg in arg_exprs {
                    args.push(self.eval(arg, env, self_obj, comp_def)?);
                }
                self.method_call(obj, name, args)
            }
        }
    }

    fn binary_op(&self, op: &str, left: Value, right: Value) -> GResult<Value> {
        if op == "+" && (matches!(left, Value::Str(_)) || matches!(right, Value::Str(_))) {
            return Ok(Value::Str(format!("{}{}", fmt_value(&left), fmt_value(&right))));
        }
        match op {
            "==" => return Ok(Value::Bool(left.equals(&right))),
            "!=" => return Ok(Value::Bool(!left.equals(&right))),
            _ => {}
        }
        if let (Value::Str(a), Value::Str(b)) = (&left, &right) {
            let ord = a.cmp(b);
            return Ok(Value::Bool(match op {
                "<" => ord == std::cmp::Ordering::Less,
                ">" => ord == std::cmp::Ordering::Greater,
                "<=" => ord != std::cmp::Ordering::Greater,
                ">=" => ord != std::cmp::Ordering::Less,
                _ => return Err(format!("operator {op} not supported for text")),
            }));
        }
        let (a, b) = match (&left, &right) {
            (Value::Number(a), Value::Number(b)) => (*a, *b),
            _ => {
                return Err(format!(
                    "operator {op} expects numbers, got {} and {}",
                    fmt_value(&left),
                    fmt_value(&right)
                ))
            }
        };
        if (op == "/" || op == "%") && b.is_zero() {
            return Err(err(
                "divisão por zero não é permitida (matemática segura)",
                "division by zero is not allowed (safe math)",
            ));
        }
        Ok(match op {
            "+" => Value::Number(a.add(b)),
            "-" => Value::Number(a.sub(b)),
            "*" => Value::Number(a.mul(b)),
            "/" => Value::Number(a.div(b)),
            "%" => Value::Number(a.rem(b)),
            "<" => Value::Bool(a.cmp_dec(b) == std::cmp::Ordering::Less),
            ">" => Value::Bool(a.cmp_dec(b) == std::cmp::Ordering::Greater),
            "<=" => Value::Bool(a.cmp_dec(b) != std::cmp::Ordering::Greater),
            ">=" => Value::Bool(a.cmp_dec(b) != std::cmp::Ordering::Less),
            _ => return Err(format!("unknown operator {op}")),
        })
    }
}

fn map_get(map: &[(Value, Value)], key: &Value) -> Option<Value> {
    map.iter().find(|(k, _)| k.equals(key)).map(|(_, v)| v.clone())
}

fn map_put(map: &mut Vec<(Value, Value)>, key: Value, value: Value) {
    if let Some(slot) = map.iter_mut().find(|(k, _)| k.equals(&key)) {
        slot.1 = value;
    } else {
        map.push((key, value));
    }
}

trait DecimalOrZero {
    fn unwrap_or_default_zero(self) -> Decimal;
}
impl DecimalOrZero for Option<Decimal> {
    fn unwrap_or_default_zero(self) -> Decimal {
        self.unwrap_or_else(Decimal::zero)
    }
}

impl Simulator {
    pub fn builtin(&mut self, name: &str, args: Vec<Value>, comp_def: Option<&Rc<ComponentDef>>) -> GResult<Value> {
        match name {
            "print" => {
                self.output.push(args.iter().map(fmt_value).collect::<Vec<_>>().join(" "));
                Ok(Value::None)
            }
            "caller" => Ok(Value::Str(self.caller_name.clone())),
            "set_caller" => {
                self.caller_name = fmt_value(&args[0]);
                Ok(Value::None)
            }
            "require" => {
                if !args[0].truthy() {
                    let msg = args.get(1).map(fmt_value).unwrap_or_else(|| "condition".into());
                    return Err(err(&format!("condição não cumprida: {msg}"), &format!("require failed: {msg}")));
                }
                Ok(Value::None)
            }
            "resource" => {
                let res_name = fmt_value(&args[0]);
                let amount = args[1].as_decimal().ok_or("resource amount must be a number")?;
                if amount.cmp_dec(Decimal::zero()) == std::cmp::Ordering::Less {
                    return Err("resource amount must not be negative".into());
                }
                let max_total = comp_def.and_then(|c| c.limit("max_total"));
                let existing = self
                    .resources
                    .iter()
                    .find(|r| {
                        let r = r.borrow();
                        r.name == res_name && r.kind == "quantity"
                    })
                    .cloned();
                let resource = match existing {
                    None => {
                        if let Some(limit) = max_total {
                            if amount.cmp_dec(limit) == std::cmp::Ordering::Greater {
                                return Err(err(
                                    &format!("total {amount} passa do máximo {limit}"),
                                    &format!("total {amount} exceeds max total {limit}"),
                                ));
                            }
                        }
                        let resource = Rc::new(RefCell::new(ResourceData {
                            id: self.resources.len(),
                            name: res_name,
                            total: amount,
                            kind: "quantity".into(),
                            max_total,
                        }));
                        self.resources.push(resource.clone());
                        resource
                    }
                    Some(resource) => {
                        {
                            let mut r = resource.borrow_mut();
                            let limit = r.max_total.or(max_total);
                            if let Some(limit) = limit {
                                if r.total.add(amount).cmp_dec(limit) == std::cmp::Ordering::Greater {
                                    return Err(err(
                                        &format!("total {} passa do máximo {limit}", r.total.add(amount)),
                                        &format!("total {} exceeds max total {limit}", r.total.add(amount)),
                                    ));
                                }
                            }
                            r.total = r.total.add(amount);
                            if r.max_total.is_none() {
                                r.max_total = max_total;
                            }
                        }
                        resource
                    }
                };
                Ok(Value::Parcel(Rc::new(RefCell::new(ParcelData {
                    resource,
                    amount,
                    item_ids: Vec::new(),
                }))))
            }
            "unique_item" | "unique_items" => {
                let res_name = fmt_value(&args[0]);
                let ids: Vec<i64> = if name == "unique_item" {
                    vec![args[1].as_decimal().unwrap_or_default_zero().to_i64()]
                } else {
                    let count = args[1].as_decimal().unwrap_or_default_zero().to_i64();
                    (1..=count).collect()
                };
                let resource = Rc::new(RefCell::new(ResourceData {
                    id: self.resources.len(),
                    name: res_name,
                    total: Decimal::from_i64(ids.len() as i64),
                    kind: "unique".into(),
                    max_total: None,
                }));
                self.resources.push(resource.clone());
                Ok(Value::Parcel(Rc::new(RefCell::new(ParcelData {
                    resource,
                    amount: Decimal::from_i64(ids.len() as i64),
                    item_ids: ids,
                }))))
            }
            "map" => Ok(Value::Map(Rc::new(RefCell::new(Vec::new())))),
            "table" => Ok(Value::Table(Rc::new(RefCell::new(TableData::default())))),
            "files" => Ok(Value::Files(Rc::new(RefCell::new(FilesData::default())))),
            "network" => Ok(Value::Network(Rc::new(RefCell::new(NetworkData::default())))),
            "task_queue" => Ok(Value::Tasks(Rc::new(RefCell::new(TasksData::default())))),
            "event_log" => Ok(Value::EventLog(Rc::new(RefCell::new(EventLogData::default())))),
            "range" => {
                let (start, stop) = if args.len() == 1 {
                    (0, args[0].as_decimal().unwrap_or_default_zero().to_i64())
                } else {
                    (
                        args[0].as_decimal().unwrap_or_default_zero().to_i64(),
                        args[1].as_decimal().unwrap_or_default_zero().to_i64(),
                    )
                };
                Ok(Value::List(Rc::new(RefCell::new(
                    (start..stop).map(|i| Value::Number(Decimal::from_i64(i))).collect(),
                ))))
            }
            "len" => {
                let n = match &args[0] {
                    Value::List(l) => l.borrow().len(),
                    Value::Map(m) => m.borrow().len(),
                    Value::Str(s) => s.chars().count(),
                    _ => return Err("len expects list, map or text".into()),
                };
                Ok(Value::Number(Decimal::from_i64(n as i64)))
            }
            "text" => Ok(Value::Str(fmt_value(&args[0]))),
            "number" => {
                let text = fmt_value(&args[0]);
                Decimal::parse(&text).map(Value::Number).map_err(|_| {
                    err(&format!("texto não é número: {text}"), &format!("text is not a number: {text}"))
                })
            }
            // Own self-hosting resources: a GloFy program can read
            // the text handed to it, its own source, and the source
            // of its own library modules, and ask the kind of a
            // value. This is what lets the compiler written in
            // GloFy (selfhost/compiler.glofy) build programs itself.
            "input_text" => Ok(Value::Str(self.input_text.clone())),
            "input_mode" => Ok(Value::Str(self.input_mode.clone())),
            "program_text" => Ok(Value::Str(self.program.source.clone())),
            "library_text" => {
                let module = fmt_value(&args[0]);
                let dir = self.std_dir.clone().unwrap_or_else(|| find_std_dir(None));
                let path = dir.join(format!("{module}.glofy"));
                let text = std::fs::read_to_string(&path).map_err(|_| {
                    err(
                        &format!("módulo da biblioteca GloFy não encontrado: glofy::{module}"),
                        &format!("GloFy library module not found: glofy::{module}"),
                    )
                })?;
                Ok(Value::Str(text))
            }
            "kind_of" => Ok(Value::Str(
                match &args[0] {
                    Value::None => "none",
                    Value::Bool(_) => "bool",
                    Value::Number(_) => "number",
                    Value::Str(_) => "string",
                    Value::List(_) => "list",
                    Value::Map(_) => "map",
                    Value::Component(_) => "component",
                    Value::Store(_) => "store",
                    Value::Parcel(_) => "parcel",
                    Value::Receipt(_) => "receipt",
                    Value::Table(_) => "table",
                    Value::Files(_) => "files",
                    Value::Network(_) => "network",
                    Value::Tasks(_) => "tasks",
                    Value::EventLog(_) => "eventlog",
                }
                .to_string(),
            )),
            "instantiate" => match &args[0] {
                Value::Component(_) => Ok(args[0].clone()),
                _ => Err("instantiate expects Self {...}".into()),
            },
            _ => {
                if let Some(fn_) = self.program.functions.iter().find(|f| f.name == name).cloned() {
                    return self.call_function(&fn_, args, None, None);
                }
                Err(format!("unknown function {name}"))
            }
        }
    }

    fn static_call(&mut self, owner: Option<&str>, name: &str, args: Vec<Value>) -> GResult<Value> {
        match (owner, name) {
            (Some("Store"), "from") => match &args[0] {
                Value::Parcel(p) => {
                    let mut p = p.borrow_mut();
                    let store = StoreData {
                        resource: Some(p.resource.clone()),
                        amount: p.amount,
                        item_ids: std::mem::take(&mut p.item_ids),
                    };
                    p.amount = Decimal::zero();
                    Ok(Value::Store(Rc::new(RefCell::new(store))))
                }
                _ => Err("Store::from expects a Parcel".into()),
            },
            (Some("Store"), "empty") => Ok(Value::Store(Rc::new(RefCell::new(StoreData {
                resource: None,
                amount: Decimal::zero(),
                item_ids: Vec::new(),
            })))),
            (Some(owner), "instantiate") if self.program.components.iter().any(|c| c.name == owner) => {
                self.instantiate(owner, args)
            }
            _ => Err(format!("unknown static call {}::{name}", owner.unwrap_or("?"))),
        }
    }

    fn method_call(&mut self, obj: Value, name: &str, args: Vec<Value>) -> GResult<Value> {
        match &obj {
            Value::List(l) => {
                let mut list = l.borrow_mut();
                match name {
                    "push" => {
                        list.push(args[0].clone());
                        Ok(Value::None)
                    }
                    "pop" => list.pop().ok_or_else(|| err("lista vazia", "empty list")),
                    "len" => Ok(Value::Number(Decimal::from_i64(list.len() as i64))),
                    "get" => {
                        let idx = args[0].as_decimal().unwrap_or_default_zero().to_i64();
                        list.get(idx as usize)
                            .cloned()
                            .ok_or_else(|| err("índice fora da lista", "index out of list"))
                    }
                    "sum" => {
                        let mut total = Decimal::zero();
                        for item in list.iter() {
                            if let Value::Number(n) = item {
                                total = total.add(*n);
                            }
                        }
                        Ok(Value::Number(total))
                    }
                    "contains" => Ok(Value::Bool(list.iter().any(|x| x.equals(&args[0])))),
                    "remove" => {
                        if let Some(pos) = list.iter().position(|x| x.equals(&args[0])) {
                            list.remove(pos);
                            Ok(Value::Bool(true))
                        } else {
                            Ok(Value::Bool(false))
                        }
                    }
                    _ => Err(format!("List has no method {name}")),
                }
            }
            Value::Map(m) => {
                let mut map = m.borrow_mut();
                match name {
                    "put" => {
                        map_put(&mut map, args[0].clone(), args[1].clone());
                        Ok(Value::None)
                    }
                    "get" => Ok(map_get(&map, &args[0]).unwrap_or(Value::Number(Decimal::zero()))),
                    "has" => Ok(Value::Bool(map_get(&map, &args[0]).is_some())),
                    "len" => Ok(Value::Number(Decimal::from_i64(map.len() as i64))),
                    "keys" => Ok(Value::List(Rc::new(RefCell::new(
                        map.iter().map(|(k, _)| k.clone()).collect(),
                    )))),
                    _ => Err(format!("Map has no method {name}")),
                }
            }
            Value::Str(s) => {
                let s = s.clone();
                match name {
                    "len" => Ok(Value::Number(Decimal::from_i64(s.chars().count() as i64))),
                    "upper" => Ok(Value::Str(s.to_uppercase())),
                    "lower" => Ok(Value::Str(s.to_lowercase())),
                    "trim" => Ok(Value::Str(s.trim().to_string())),
                    "contains" => Ok(Value::Bool(s.contains(&fmt_value(&args[0])))),
                    "starts_with" => Ok(Value::Bool(s.starts_with(&fmt_value(&args[0])))),
                    "char_at" => {
                        let idx = args[0].as_decimal().unwrap_or_default_zero().to_i64();
                        s.chars().nth(idx as usize).map(|c| Value::Str(c.to_string())).ok_or_else(|| {
                            err(&format!("posição fora do texto: {idx}"), &format!("position outside text: {idx}"))
                        })
                    }
                    "substring" => {
                        let chars: Vec<char> = s.chars().collect();
                        let start = (args[0].as_decimal().unwrap_or_default_zero().to_i64()).max(0) as usize;
                        let stop = if args.len() > 1 {
                            (args[1].as_decimal().unwrap_or_default_zero().to_i64()).clamp(0, chars.len() as i64) as usize
                        } else {
                            chars.len()
                        };
                        if start >= chars.len() || start > stop {
                            return Ok(Value::Str(String::new()));
                        }
                        Ok(Value::Str(chars[start..stop].iter().collect()))
                    }
                    "split" => {
                        let sep = args.first().map(fmt_value).unwrap_or_default();
                        let parts: Vec<Value> = if sep.is_empty() {
                            s.chars().map(|c| Value::Str(c.to_string())).collect()
                        } else {
                            s.split(&sep).map(|p| Value::Str(p.to_string())).collect()
                        };
                        Ok(Value::List(Rc::new(RefCell::new(parts))))
                    }
                    "replace" => Ok(Value::Str(s.replace(&fmt_value(&args[0]), &fmt_value(&args[1])))),
                    _ => Err(format!("String has no method {name}")),
                }
            }
            Value::Component(_) => self.call_method(&obj, name, args),
            Value::Store(store) => store_call(store, name, &args),
            Value::Parcel(parcel) => parcel_call(parcel, name, &args),
            Value::Receipt(r) => match name {
                "amount" => Ok(Value::Number(r.amount)),
                "name" => Ok(Value::Str(r.resource.borrow().name.clone())),
                _ => Err(format!("Receipt has no method {name}")),
            },
            Value::Table(t) => table_call(t, name, &args),
            Value::Files(f) => files_call(f, name, &args),
            Value::Network(n) => network_call(n, name, &args),
            Value::Tasks(t) => tasks_call(t, name, &args),
            Value::EventLog(e) => {
                let mut log = e.borrow_mut();
                match name {
                    "record" => {
                        log.entries.push(fmt_value(&args[0]));
                        Ok(Value::None)
                    }
                    "count" => Ok(Value::Number(Decimal::from_i64(log.entries.len() as i64))),
                    "last" => Ok(Value::Str(log.entries.last().cloned().unwrap_or_default())),
                    "all" => Ok(Value::List(Rc::new(RefCell::new(
                        log.entries.iter().map(|e| Value::Str(e.clone())).collect(),
                    )))),
                    _ => Err(format!("EventLog has no method {name}")),
                }
            }
            _ => Err(format!("cannot call {name} on {}", fmt_value(&obj))),
        }
    }
}

fn positive_amount(args: &[Value]) -> GResult<Decimal> {
    let amount = args[0].as_decimal().ok_or("amount must be a number")?;
    if !amount.is_positive() {
        return Err("amount must be positive".into());
    }
    Ok(amount)
}

fn store_call(store: &Rc<RefCell<StoreData>>, name: &str, args: &[Value]) -> GResult<Value> {
    let mut store = store.borrow_mut();
    match name {
        "amount" => Ok(Value::Number(store.amount)),
        "name" => Ok(Value::Str(
            store.resource.as_ref().map(|r| r.borrow().name.clone()).unwrap_or_default(),
        )),
        "put" => match &args[0] {
            Value::Parcel(p) => {
                let mut p = p.borrow_mut();
                if store.resource.is_none() {
                    store.resource = Some(p.resource.clone());
                }
                if !Rc::ptr_eq(store.resource.as_ref().unwrap(), &p.resource) {
                    return Err(err("recurso diferente não entra neste store", "different resource does not belong in this store"));
                }
                store.amount = store.amount.add(p.amount);
                store.item_ids.extend(std::mem::take(&mut p.item_ids));
                p.amount = Decimal::zero();
                Ok(Value::None)
            }
            _ => Err("store.put expects a Parcel".into()),
        },
        "take_item" => {
            let item_id = args[0].as_decimal().unwrap_or_default_zero().to_i64();
            let pos = store.item_ids.iter().position(|id| *id == item_id).ok_or_else(|| {
                err(&format!("item {item_id} não está neste store"), &format!("item {item_id} is not in this store"))
            })?;
            store.item_ids.remove(pos);
            store.amount = store.amount.sub(Decimal::from_i64(1));
            Ok(Value::Parcel(Rc::new(RefCell::new(ParcelData {
                resource: store.resource.clone().ok_or("empty store")?,
                amount: Decimal::from_i64(1),
                item_ids: vec![item_id],
            }))))
        }
        "item_ids" => Ok(Value::List(Rc::new(RefCell::new(
            store.item_ids.iter().map(|id| Value::Number(Decimal::from_i64(*id))).collect(),
        )))),
        "take" => {
            let amount = positive_amount(args)?;
            if store.resource.is_none() || amount.cmp_dec(store.amount) == std::cmp::Ordering::Greater {
                return Err(err(
                    &format!("saldo insuficiente no store: tem {}, quer {amount}", store.amount),
                    &format!("insufficient store balance: has {}, wants {amount}", store.amount),
                ));
            }
            store.amount = store.amount.sub(amount);
            let resource = store.resource.clone().unwrap();
            let ids = if resource.borrow().kind == "unique" {
                let n = (amount.to_i64().max(0) as usize).min(store.item_ids.len());
                store.item_ids.drain(..n).collect()
            } else {
                Vec::new()
            };
            Ok(Value::Parcel(Rc::new(RefCell::new(ParcelData { resource, amount, item_ids: ids }))))
        }
        "increase" => {
            let amount = positive_amount(args)?;
            let resource = store.resource.clone().ok_or("cannot increase an empty store with no resource")?;
            {
                let mut r = resource.borrow_mut();
                if let Some(limit) = r.max_total {
                    if r.total.add(amount).cmp_dec(limit) == std::cmp::Ordering::Greater {
                        return Err(err(
                            &format!("aumento passa do total máximo {limit}"),
                            &format!("increase exceeds max total {limit}"),
                        ));
                    }
                }
                r.total = r.total.add(amount);
            }
            store.amount = store.amount.add(amount);
            Ok(Value::None)
        }
        "decrease" => {
            let amount = positive_amount(args)?;
            if store.resource.is_none() || amount.cmp_dec(store.amount) == std::cmp::Ordering::Greater {
                return Err("insufficient store balance to decrease".into());
            }
            store.amount = store.amount.sub(amount);
            let resource = store.resource.clone().unwrap();
            let new_total = resource.borrow().total.sub(amount);
            resource.borrow_mut().total = new_total;
            Ok(Value::None)
        }
        "receipt" => {
            let resource = store.resource.clone().ok_or("cannot create receipt from empty store")?;
            Ok(Value::Receipt(Rc::new(ReceiptData {
                resource,
                amount: store.amount,
                item_ids: store.item_ids.clone(),
            })))
        }
        _ => Err(format!("Store has no method {name}")),
    }
}

fn parcel_call(parcel: &Rc<RefCell<ParcelData>>, name: &str, args: &[Value]) -> GResult<Value> {
    let mut parcel = parcel.borrow_mut();
    match name {
        "amount" => Ok(Value::Number(parcel.amount)),
        "name" => Ok(Value::Str(parcel.resource.borrow().name.clone())),
        "take" => {
            let amount = positive_amount(args)?;
            if amount.cmp_dec(parcel.amount) == std::cmp::Ordering::Greater {
                return Err("insufficient parcel balance".into());
            }
            parcel.amount = parcel.amount.sub(amount);
            let ids = if parcel.resource.borrow().kind == "unique" {
                let n = (amount.to_i64().max(0) as usize).min(parcel.item_ids.len());
                parcel.item_ids.drain(..n).collect()
            } else {
                Vec::new()
            };
            Ok(Value::Parcel(Rc::new(RefCell::new(ParcelData {
                resource: parcel.resource.clone(),
                amount,
                item_ids: ids,
            }))))
        }
        "item_ids" => Ok(Value::List(Rc::new(RefCell::new(
            parcel.item_ids.iter().map(|id| Value::Number(Decimal::from_i64(*id))).collect(),
        )))),
        "put" => match &args[0] {
            Value::Parcel(other) => {
                let mut other = other.borrow_mut();
                if !Rc::ptr_eq(&parcel.resource, &other.resource) {
                    return Err("parcel.put: resource mismatch".into());
                }
                parcel.amount = parcel.amount.add(other.amount);
                parcel.item_ids.extend(std::mem::take(&mut other.item_ids));
                other.amount = Decimal::zero();
                Ok(Value::None)
            }
            _ => Err("parcel.put expects a Parcel".into()),
        },
        "destroy" => {
            let destroyed = parcel.amount;
            let new_total = parcel.resource.borrow().total.sub(destroyed);
            parcel.resource.borrow_mut().total = new_total;
            parcel.amount = Decimal::zero();
            parcel.item_ids.clear();
            Ok(Value::Number(destroyed))
        }
        "receipt" => Ok(Value::Receipt(Rc::new(ReceiptData {
            resource: parcel.resource.clone(),
            amount: parcel.amount,
            item_ids: parcel.item_ids.clone(),
        }))),
        _ => Err(format!("Parcel has no method {name}")),
    }
}

fn table_call(table: &Rc<RefCell<TableData>>, name: &str, args: &[Value]) -> GResult<Value> {
    let mut table = table.borrow_mut();
    match name {
        "insert" => match &args[0] {
            Value::Map(row) => {
                table.rows.push(row.borrow().clone());
                Ok(Value::None)
            }
            _ => Err("table.insert expects a row map".into()),
        },
        "count" => Ok(Value::Number(Decimal::from_i64(table.rows.len() as i64))),
        "all" => Ok(Value::List(Rc::new(RefCell::new(
            table.rows.iter().map(|row| Value::Map(Rc::new(RefCell::new(row.clone())))).collect(),
        )))),
        "get" => {
            let idx = args[0].as_decimal().unwrap_or_default_zero().to_i64();
            table
                .rows
                .get(idx as usize)
                .map(|row| Value::Map(Rc::new(RefCell::new(row.clone()))))
                .ok_or_else(|| err("linha não existe", "row not found"))
        }
        "sum" => {
            let field = fmt_value(&args[0]);
            let mut total = Decimal::zero();
            for row in &table.rows {
                if let Some(Value::Number(n)) = map_get(row, &Value::Str(field.clone())) {
                    total = total.add(n);
                }
            }
            Ok(Value::Number(total))
        }
        "count_where" => {
            let field = fmt_value(&args[0]);
            let count = table
                .rows
                .iter()
                .filter(|row| map_get(row, &Value::Str(field.clone())).map(|v| v.equals(&args[1])).unwrap_or(false))
                .count();
            Ok(Value::Number(Decimal::from_i64(count as i64)))
        }
        "find" => {
            let field = fmt_value(&args[0]);
            Ok(Value::List(Rc::new(RefCell::new(
                table
                    .rows
                    .iter()
                    .filter(|row| map_get(row, &Value::Str(field.clone())).map(|v| v.equals(&args[1])).unwrap_or(false))
                    .map(|row| Value::Map(Rc::new(RefCell::new(row.clone()))))
                    .collect(),
            ))))
        }
        _ => Err(format!("Table has no method {name}")),
    }
}

fn files_call(files: &Rc<RefCell<FilesData>>, name: &str, args: &[Value]) -> GResult<Value> {
    let mut files = files.borrow_mut();
    match name {
        "write" => {
            let path = fmt_value(&args[0]);
            let content = fmt_value(&args[1]);
            if let Some(slot) = files.data.iter_mut().find(|(p, _)| *p == path) {
                slot.1 = content;
            } else {
                files.data.push((path, content));
            }
            Ok(Value::None)
        }
        "read" => {
            let path = fmt_value(&args[0]);
            files
                .data
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(_, c)| Value::Str(c.clone()))
                .ok_or_else(|| err(&format!("arquivo não encontrado: {path}"), &format!("file not found: {path}")))
        }
        "exists" => Ok(Value::Bool(files.data.iter().any(|(p, _)| *p == fmt_value(&args[0])))),
        "list" => {
            let mut names: Vec<String> = files.data.iter().map(|(p, _)| p.clone()).collect();
            names.sort();
            Ok(Value::List(Rc::new(RefCell::new(names.into_iter().map(Value::Str).collect()))))
        }
        "delete" => {
            let path = fmt_value(&args[0]);
            if let Some(pos) = files.data.iter().position(|(p, _)| *p == path) {
                files.data.remove(pos);
                Ok(Value::Bool(true))
            } else {
                Ok(Value::Bool(false))
            }
        }
        _ => Err(format!("Files has no method {name}")),
    }
}

fn network_call(network: &Rc<RefCell<NetworkData>>, name: &str, args: &[Value]) -> GResult<Value> {
    let mut network = network.borrow_mut();
    match name {
        "route" => {
            let path = fmt_value(&args[0]);
            let response = fmt_value(&args[1]);
            if let Some(slot) = network.routes.iter_mut().find(|(p, _)| *p == path) {
                slot.1 = response;
            } else {
                network.routes.push((path, response));
            }
            Ok(Value::None)
        }
        "get" | "post" => {
            let path = fmt_value(&args[0]);
            network.requests.push(path.clone());
            network
                .routes
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(_, r)| Value::Str(r.clone()))
                .ok_or_else(|| err(&format!("rota não encontrada: {path}"), &format!("route not found: {path}")))
        }
        "has_route" => Ok(Value::Bool(network.routes.iter().any(|(p, _)| *p == fmt_value(&args[0])))),
        "count" => Ok(Value::Number(Decimal::from_i64(network.requests.len() as i64))),
        _ => Err(format!("Network has no method {name}")),
    }
}

fn tasks_call(tasks: &Rc<RefCell<TasksData>>, name: &str, args: &[Value]) -> GResult<Value> {
    let mut tasks = tasks.borrow_mut();
    match name {
        "add" => {
            tasks.queue.push(fmt_value(&args[0]));
            Ok(Value::None)
        }
        "run_next" => {
            if tasks.queue.is_empty() {
                return Err(err("nenhuma tarefa pendente", "no pending task"));
            }
            let task = tasks.queue.remove(0);
            tasks.done.push(task.clone());
            Ok(Value::Str(task))
        }
        "pending" => Ok(Value::Number(Decimal::from_i64(tasks.queue.len() as i64))),
        "done_count" => Ok(Value::Number(Decimal::from_i64(tasks.done.len() as i64))),
        "peek" => Ok(Value::Str(tasks.queue.first().cloned().unwrap_or_default())),
        _ => Err(format!("Tasks has no method {name}")),
    }
}

// ---------------------------------------------------------------------
// Transpiler: GloFy -> native backend code on the own glofy_std
// library. The backend target is an output stage of the bootstrap,
// not the identity of the language.
// ---------------------------------------------------------------------

fn backend_type(type_name: &str, comp_def: Option<&ComponentDef>) -> String {
    if type_name == "Component" {
        if let Some(comp) = comp_def {
            return format!("Global<{}>", comp.name);
        }
    }
    if let Some(open) = type_name.find('<') {
        let outer = &type_name[..open];
        let inner = &type_name[open + 1..type_name.len() - 1];
        let mapped = match outer {
            "List" => "Vec",
            "Map" => "HashMap",
            other => other,
        };
        return format!("{mapped}<{}>", backend_type(inner, comp_def));
    }
    match type_name {
        "Bool" => "bool".to_string(),
        "Int" => "i64".to_string(),
        other => other.to_string(),
    }
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(ch.to_ascii_lowercase());
    }
    out
}

struct Transpiler<'a> {
    program: &'a Program,
    comp_def: Option<ComponentDef>,
}

impl<'a> Transpiler<'a> {
    fn generate(&mut self) -> String {
        let mut out: Vec<String> = vec![
            "// Generated by the GloFy transpiler from .glofy source.".into(),
            "// Backend code on the own glofy_std library (lib/glofy_std),".into(),
            "// written from scratch. General-purpose systems code.".into(),
            "use glofy_std::prelude::*;".into(),
            "use std::collections::HashMap;".into(),
            String::new(),
        ];
        for fn_ in &self.program.functions.clone() {
            self.comp_def = None;
            out.extend(self.gen_function(fn_, None));
        }
        for comp_def in &self.program.components.clone() {
            out.extend(self.gen_component(comp_def));
            out.push(String::new());
        }
        if self.program.main.is_some() {
            out.push("// The GloFy `main` block is a local simulator driver;".into());
            out.push("// it is not part of the generated component code.".into());
        }
        out.join("\n") + "\n"
    }

    fn gen_component(&mut self, comp_def: &ComponentDef) -> Vec<String> {
        self.comp_def = Some(comp_def.clone());
        let mut lines = vec![
            format!("pub mod {} {{", snake(&comp_def.name)),
            "    use super::*;".to_string(),
        ];
        for (ename, eparams) in &comp_def.events {
            let fields = eparams
                .iter()
                .map(|p| format!("pub {}: {}", p.name, backend_type(&p.type_name, Some(comp_def))))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("    #[derive(Debug, Clone)] pub struct {ename} {{ {fields} }}"));
        }
        for (key, value) in &comp_def.limits {
            lines.push(format!(
                "    pub const {}: Decimal = {value}; // native GloFy safety limit",
                key.to_uppercase()
            ));
        }
        lines.push(format!("    pub struct {} {{", comp_def.name));
        for f in &comp_def.fields {
            lines.push(format!("        {}: {},", f.name, backend_type(&f.type_name, Some(comp_def))));
        }
        lines.push("    }".into());
        lines.push(String::new());
        lines.push(format!("    impl {} {{", comp_def.name));
        if let Some(init) = &comp_def.init {
            lines.extend(self.gen_function(init, Some(comp_def)));
        }
        for method in &comp_def.methods {
            lines.extend(self.gen_function(method, Some(comp_def)));
        }
        lines.push("    }".into());
        lines.push("}".into());
        lines
    }

    fn mutates(&self, stmts: &[Stmt]) -> bool {
        let (mut exprs, mut all) = (Vec::new(), Vec::new());
        walk_stmts(stmts, &mut exprs, &mut all);
        let call_mutates = exprs.iter().any(|e| {
            matches!(e, Expr::MethodCall(_, name, _)
                if ["take", "put", "increase", "decrease", "push", "insert", "write", "route", "add", "record"].contains(&name.as_str()))
        });
        let self_assign = all.iter().any(|s| {
            matches!(s, Stmt::Assign(Expr::Field(obj, _), _) if matches!(&**obj, Expr::SelfRef))
        });
        call_mutates || self_assign
    }

    fn gen_function(&mut self, fn_: &Function, comp_def: Option<&ComponentDef>) -> Vec<String> {
        let depth = if comp_def.is_some() { 2 } else { 0 };
        let pad = "    ".repeat(depth);
        let (name, receiver) = match comp_def {
            None => (fn_.name.clone(), String::new()),
            Some(comp) if fn_.is_init => (format!("instantiate_{}", snake(&comp.name)), String::new()),
            Some(_) => {
                let mut receiver = if self.mutates(&fn_.body) {
                    "&mut self, ".to_string()
                } else {
                    "&self, ".to_string()
                };
                if fn_.params.is_empty() {
                    receiver = receiver.trim_end_matches(", ").to_string();
                }
                (fn_.name.clone(), receiver)
            }
        };
        let params = fn_
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, backend_type(&p.type_name, comp_def)))
            .collect::<Vec<_>>()
            .join(", ");
        let ret = fn_
            .return_type
            .as_ref()
            .map(|t| format!(" -> {}", backend_type(t, comp_def)))
            .unwrap_or_default();
        let mut lines = Vec::new();
        for (ann, aargs) in &fn_.annotations {
            if (ann == "only" || ann == "role") && !aargs.is_empty() {
                lines.push(format!(
                    "{pad}// GloFy #[{ann}({})]: declarative access, enforced by glofy_std::access.",
                    aargs[0]
                ));
            }
            if ann == "max_transfer" && !aargs.is_empty() {
                lines.push(format!("{pad}// GloFy safety limit: max {} per transfer.", aargs[0]));
            }
        }
        lines.push(format!("{pad}pub fn {name}({receiver}{params}){ret} {{"));
        for stmt in &fn_.body {
            lines.extend(self.gen_stmt(stmt, depth + 1));
        }
        lines.push(format!("{pad}}}"));
        lines.push(String::new());
        lines
    }

    fn gen_block(&mut self, stmts: &[Stmt], depth: usize) -> Vec<String> {
        stmts.iter().flat_map(|s| self.gen_stmt(s, depth)).collect()
    }

    fn gen_stmt(&mut self, stmt: &Stmt, depth: usize) -> Vec<String> {
        let pad = "    ".repeat(depth);
        match stmt {
            Stmt::Emit(name, args) => {
                let params: Option<Vec<Param>> = self
                    .comp_def
                    .as_ref()
                    .and_then(|c| c.events.iter().find(|(e, _)| e == name))
                    .map(|(_, params)| params.clone());
                let fields = match params {
                    Some(params) => params
                        .iter()
                        .zip(args.iter())
                        .map(|(p, a)| format!("{}: {}", p.name, self.gen_expr(a)))
                        .collect::<Vec<_>>()
                        .join(", "),
                    None => args.iter().map(|a| self.gen_expr(a)).collect::<Vec<_>>().join(", "),
                };
                vec![format!("{pad}glofy_std::emit({name} {{ {fields} }});")]
            }
            Stmt::Let(name, expr) => vec![format!("{pad}let {name} = {};", self.gen_expr(expr))],
            Stmt::Assign(target, value) => {
                vec![format!("{pad}{} = {};", self.gen_expr(target), self.gen_expr(value))]
            }
            Stmt::Return(None) => vec![format!("{pad}return;")],
            Stmt::Return(Some(expr)) => vec![format!("{pad}return {};", self.gen_expr(expr))],
            Stmt::Expr(expr) => match expr {
                Expr::Call(name, args) if name == "require" => {
                    let cond = self.gen_expr(&args[0]);
                    let msg = args.get(1).map(|a| self.gen_expr(a)).unwrap_or_else(|| "\"require failed\"".to_string());
                    vec![format!("{pad}assert!({cond}, {msg});")]
                }
                Expr::Call(name, args) if name == "print" => {
                    let joined = args.iter().map(|a| self.gen_expr(a)).collect::<Vec<_>>().join(", ");
                    vec![format!("{pad}println!(\"{{:?}}\", ({joined}));")]
                }
                Expr::Call(name, _) if name == "set_caller" => {
                    vec![format!("{pad}// set_caller is simulator-only.")]
                }
                _ => vec![format!("{pad}{};", self.gen_expr(expr))],
            },
            Stmt::If(cond, then, otherwise) => {
                let mut lines = vec![format!("{pad}if {} {{", self.gen_expr(cond))];
                lines.extend(self.gen_block(then, depth + 1));
                if !otherwise.is_empty() {
                    lines.push(format!("{pad}}} else {{"));
                    lines.extend(self.gen_block(otherwise, depth + 1));
                }
                lines.push(format!("{pad}}}"));
                lines
            }
            Stmt::While(cond, body) => {
                let mut lines = vec![format!("{pad}while {} {{", self.gen_expr(cond))];
                lines.extend(self.gen_block(body, depth + 1));
                lines.push(format!("{pad}}}"));
                lines
            }
            Stmt::For(name, iterable, body) => {
                let mut lines = vec![format!("{pad}for {name} in {} {{", self.gen_expr(iterable))];
                lines.extend(self.gen_block(body, depth + 1));
                lines.push(format!("{pad}}}"));
                lines
            }
        }
    }

    fn gen_expr(&mut self, expr: &Expr) -> String {
        match expr {
            Expr::Number(n) => n.to_string(),
            Expr::Str(s) => format!(
                "\"{}\"",
                s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
            ),
            Expr::Bool(b) => b.to_string(),
            Expr::SelfRef => "self".to_string(),
            Expr::List(items) => format!(
                "vec![{}]",
                items.iter().map(|x| self.gen_expr(x)).collect::<Vec<_>>().join(", ")
            ),
            Expr::Index(obj, idx) => format!("{}[{} as usize]", self.gen_expr(obj), self.gen_expr(idx)),
            Expr::Ident(name) => name.clone(),
            Expr::Field(obj, name) => format!("{}.{name}", self.gen_expr(obj)),
            Expr::Unary(op, inner) => format!("{op}{}", self.gen_expr(inner)),
            Expr::Bin(op, left, right) => {
                format!("({} {op} {})", self.gen_expr(left), self.gen_expr(right))
            }
            Expr::Struct(fields) => format!(
                "Self {{ {} }}",
                fields
                    .iter()
                    .map(|(n, v)| format!("{n}: {}", self.gen_expr(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Expr::Call(name, args) => {
                let joined = args.iter().map(|a| self.gen_expr(a)).collect::<Vec<_>>().join(", ");
                match name.as_str() {
                    "resource" => format!("glofy_std::Resource::create({joined})"),
                    "unique_items" => format!("glofy_std::Resource::unique_items({joined})"),
                    "unique_item" => format!("glofy_std::Resource::unique_item({joined})"),
                    "map" => "HashMap::new()".to_string(),
                    "table" => "glofy_std::Table::new()".to_string(),
                    "files" => "glofy_std::Files::new()".to_string(),
                    "network" => "glofy_std::Network::new()".to_string(),
                    "task_queue" => "glofy_std::Tasks::new()".to_string(),
                    "event_log" => "glofy_std::EventLog::new()".to_string(),
                    "range" => format!("glofy_std::range({joined})"),
                    "instantiate" => format!("glofy_std::globalize({})", self.gen_expr(&args[0])),
                    "caller" => "glofy_std::caller()".to_string(),
                    _ => format!("{name}({joined})"),
                }
            }
            Expr::StaticCall(owner_expr, name, args) => {
                let owner = match &**owner_expr {
                    Expr::Ident(n) => n.clone(),
                    other => self.gen_expr(other),
                };
                let joined = args.iter().map(|a| self.gen_expr(a)).collect::<Vec<_>>().join(", ");
                if owner == "Store" && name == "from" {
                    format!("Store::from_parcel({joined})")
                } else if owner == "Store" && name == "empty" {
                    "Store::empty()".to_string()
                } else {
                    format!("{owner}::{name}({joined})")
                }
            }
            Expr::MethodCall(obj, name, args) => {
                let joined = args.iter().map(|a| self.gen_expr(a)).collect::<Vec<_>>().join(", ");
                format!("{}.{name}({joined})", self.gen_expr(obj))
            }
        }
    }
}

pub fn transpile(program: &Program) -> String {
    Transpiler { program, comp_def: None }.generate()
}

/// Load a `.glofy` file: parse, resolve own-library imports, check.
pub fn load_program(path: &Path) -> GResult<Program> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut program = parse(&source)?;
    resolve_imports(&mut program, &find_std_dir(Some(path)))?;
    Ok(program)
}
