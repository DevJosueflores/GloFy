/* GloFy Playground — interpretador de um subconjunto REAL da linguagem GloFy,
   rodando de verdade no navegador (sem servidor).
   Subconjunto educacional: main, fn/recursao, let/atribuicao, print,
   if/else, while, for in range/lista/texto, listas, mapas, texto
   (len/upper/lower/split/...), operadores e decimal exato (0.1 + 0.2 = 0.3).
   Componentes, app, use glofy::..., Store/Parcel e a biblioteca completa
   rodam no `glofy run` e no executavel nativo — nao aqui.
   Criada pelo Desenvolvedor Josue Flores no dia 29/12/2026. */
(function (global) {
  "use strict";

  /* ---------- decimal exato: mantissa BigInt + escala ---------- */
  function Dec(m, s) { this.m = m; this.s = s; }
  function decNorm(m, s) {
    if (m === 0n) return new Dec(0n, 0);
    while (s > 0 && m % 10n === 0n) { m /= 10n; s--; }
    return new Dec(m, s);
  }
  function decParse(text) {
    var neg = false;
    if (text[0] === "-") { neg = true; text = text.slice(1); }
    var dot = text.indexOf(".");
    if (dot < 0) return decNorm(BigInt(text) * (neg ? -1n : 1n), 0);
    var digits = text.slice(0, dot) + text.slice(dot + 1);
    return decNorm(BigInt(digits || "0") * (neg ? -1n : 1n), text.length - dot - 1);
  }
  function decAlign(a, b) {
    var s = Math.max(a.s, b.s);
    return [a.m * 10n ** BigInt(s - a.s), b.m * 10n ** BigInt(s - b.s), s];
  }
  Dec.prototype.add = function (o) { var p = decAlign(this, o); return decNorm(p[0] + p[1], p[2]); };
  Dec.prototype.sub = function (o) { var p = decAlign(this, o); return decNorm(p[0] - p[1], p[2]); };
  Dec.prototype.mul = function (o) { return decNorm(this.m * o.m, this.s + o.s); };
  Dec.prototype.div = function (o) {
    if (o.m === 0n) throw new GloError("divisao por zero | division by zero");
    var num = this.m * 10n ** BigInt(o.s), den = o.m * 10n ** BigInt(this.s);
    var neg = (num < 0n) !== (den < 0n);
    num = num < 0n ? -num : num; den = den < 0n ? -den : den;
    var scale = 0, q = num / den, r = num % den;
    while (r !== 0n && scale < 12) { r *= 10n; q = q * 10n + r / den; r %= den; scale++; }
    return decNorm(neg ? -q : q, scale);
  };
  Dec.prototype.mod = function (o) {
    if (o.m === 0n) throw new GloError("divisao por zero | division by zero");
    var p = decAlign(this, o);
    return decNorm(p[0] % p[1], p[2]);
  };
  Dec.prototype.cmp = function (o) { var p = decAlign(this, o); return p[0] < p[1] ? -1 : p[0] > p[1] ? 1 : 0; };
  Dec.prototype.toString = function () {
    var neg = this.m < 0n, digits = (neg ? -this.m : this.m).toString();
    if (this.s === 0) return (neg ? "-" : "") + digits;
    while (digits.length <= this.s) digits = "0" + digits;
    return (neg ? "-" : "") + digits.slice(0, -this.s) + "." + digits.slice(-this.s);
  };

  function GloError(message, line) {
    this.message = message; this.line = line || 0;
  }
  GloError.prototype = Object.create(Error.prototype);

  function GloMap() { this.map = new Map(); }

  /* ---------- lexer ---------- */
  var KEYWORDS = { main: 1, fn: 1, let: 1, if: 1, else: 1, while: 1, for: 1, in: 1, return: 1, true: 1, false: 1 };
  var UNSUPPORTED = { component: 1, app: 1, use: 1, state: 1, method: 1, init: 1, event: 1, emit: 1, limits: 1, self: 1 };
  function lex(src) {
    var tokens = [], i = 0, line = 1;
    while (i < src.length) {
      var c = src[i];
      if (c === "\n") { line++; i++; continue; }
      if (c === " " || c === "\t" || c === "\r") { i++; continue; }
      if (c === "/" && src[i + 1] === "/") { while (i < src.length && src[i] !== "\n") i++; continue; }
      if (/[0-9]/.test(c)) {
        var j = i;
        while (j < src.length && /[0-9]/.test(src[j])) j++;
        if (src[j] === "." && /[0-9]/.test(src[j + 1] || "")) {
          j++;
          while (j < src.length && /[0-9]/.test(src[j])) j++;
        }
        tokens.push({ t: "num", v: src.slice(i, j), line: line }); i = j; continue;
      }
      if (c === '"') {
        var out = "", k = i + 1;
        while (k < src.length && src[k] !== '"') {
          if (src[k] === "\\") {
            var e = src[k + 1];
            out += e === "n" ? "\n" : e === "t" ? "\t" : e === '"' ? '"' : e === "\\" ? "\\" : e;
            k += 2;
          } else { out += src[k]; k++; }
        }
        if (k >= src.length) throw new GloError("texto sem fechar aspas | unterminated string", line);
        tokens.push({ t: "str", v: out, line: line }); i = k + 1; continue;
      }
      if (/[\p{L}_]/u.test(c)) {
        var m = i;
        while (m < src.length && /[\p{L}\p{N}_]/u.test(src[m])) m++;
        var word = src.slice(i, m);
        tokens.push({ t: KEYWORDS[word] ? "kw" : "id", v: word, line: line }); i = m; continue;
      }
      var two = src.substr(i, 2);
      if (["==", "!=", "<=", ">=", "&&", "||", "->", "::"].indexOf(two) >= 0) {
        tokens.push({ t: "sym", v: two, line: line }); i += 2; continue;
      }
      if ("+-*/%<>=!(){}[],;.:".indexOf(c) >= 0) {
        tokens.push({ t: "sym", v: c, line: line }); i++; continue;
      }
      throw new GloError("caractere inesperado: " + c + " | unexpected character: " + c, line);
    }
    tokens.push({ t: "eof", v: "", line: line });
    return tokens;
  }

  /* ---------- parser ---------- */
  function Parser(tokens) { this.toks = tokens; this.pos = 0; }
  Parser.prototype.peek = function () { return this.toks[this.pos]; };
  Parser.prototype.next = function () { return this.toks[this.pos++]; };
  Parser.prototype.at = function (v) { var t = this.peek(); return (t.t === "sym" || t.t === "kw") && t.v === v; };
  Parser.prototype.eat = function (v) { if (this.at(v)) { this.pos++; return true; } return false; };
  Parser.prototype.expect = function (v) {
    if (!this.eat(v)) {
      var t = this.peek();
      throw new GloError("esperado '" + v + "', veio '" + (t.v || "fim do programa") + "' | expected '" + v + "'", t.line);
    }
  };
  Parser.prototype.expectId = function () {
    var t = this.next();
    if (t.t !== "id") throw new GloError("esperado um nome, veio '" + t.v + "' | expected a name", t.line);
    return t;
  };
  Parser.prototype.skipType = function () { /* : Decimal, -> List<Decimal> etc. (anotacao, nao muda a execucao) */
    var depth = 0;
    while (true) {
      var t = this.peek();
      if (t.t === "eof") break;
      if (t.v === "<") depth++;
      if (t.v === ">") { if (depth === 0) break; depth--; this.pos++; continue; }
      if (depth === 0 && (t.v === "," || t.v === ")" || t.v === "{" || t.v === "=" || t.v === ";")) break;
      this.pos++;
    }
  };
  Parser.prototype.parseProgram = function () {
    var fns = {}, main = null;
    while (this.peek().t !== "eof") {
      var t = this.peek();
      if (UNSUPPORTED[t.v]) {
        throw new GloError("'" + t.v + "' faz parte da GloFy completa e nao do playground: rode com `glofy run` ou compile nativo | full GloFy feature, use `glofy run`", t.line);
      }
      if (this.at("fn")) {
        this.next();
        var name = this.expectId().v, params = [];
        this.expect("(");
        if (!this.at(")")) {
          while (true) {
            params.push(this.expectId().v);
            if (this.eat(":")) this.skipType();
            if (!this.eat(",")) break;
          }
        }
        this.expect(")");
        if (this.eat("->")) this.skipType();
        fns[name] = { params: params, body: this.parseBlock() };
      } else if (this.at("main")) {
        this.next();
        main = this.parseBlock();
      } else {
        throw new GloError("o programa comeca com `main { ... }` (funcoes `fn` vem antes) | program starts with `main { ... }`", t.line);
      }
    }
    if (!main) throw new GloError("falta o bloco `main { ... }` | missing `main { ... }` block", 1);
    return { fns: fns, main: main };
  };
  Parser.prototype.parseBlock = function () {
    this.expect("{");
    var stmts = [];
    while (!this.at("}")) {
      if (this.peek().t === "eof") throw new GloError("bloco sem fechar '}' | unclosed block", this.peek().line);
      stmts.push(this.parseStmt());
    }
    this.expect("}");
    return stmts;
  };
  Parser.prototype.parseStmt = function () {
    var t = this.peek();
    if (this.eat("let")) {
      var name = this.expectId().v;
      if (this.eat(":")) this.skipType();
      this.expect("=");
      var init = this.parseExpr();
      this.expect(";");
      return { k: "let", name: name, init: init, line: t.line };
    }
    if (this.eat("return")) {
      var val = this.at(";") ? null : this.parseExpr();
      this.expect(";");
      return { k: "return", val: val, line: t.line };
    }
    if (this.eat("if")) {
      this.expect("(");
      var cond = this.parseExpr();
      this.expect(")");
      var thenB = this.parseBlock(), elseB = null;
      if (this.eat("else")) {
        elseB = this.at("if") ? [this.parseStmt()] : this.parseBlock();
      }
      return { k: "if", cond: cond, thenB: thenB, elseB: elseB, line: t.line };
    }
    if (this.eat("while")) {
      this.expect("(");
      var wcond = this.parseExpr();
      this.expect(")");
      return { k: "while", cond: wcond, body: this.parseBlock(), line: t.line };
    }
    if (this.eat("for")) {
      var varName = this.expectId().v;
      this.expect("in");
      var iter = this.parseExpr();
      return { k: "for", name: varName, iter: iter, body: this.parseBlock(), line: t.line };
    }
    var expr = this.parseExpr();
    if (this.eat("=")) {
      if (expr.k !== "var" && expr.k !== "index") {
        throw new GloError("atribuicao precisa de variavel ou lista[indice] | invalid assignment target", t.line);
      }
      var rhs = this.parseExpr();
      this.expect(";");
      return { k: "assign", target: expr, val: rhs, line: t.line };
    }
    this.expect(";");
    return { k: "expr", expr: expr, line: t.line };
  };
  Parser.prototype.parseExpr = function () { return this.parseOr(); };
  Parser.prototype.binary = function (nextFn, ops) {
    var left = nextFn.call(this);
    while (ops.indexOf(this.peek().v) >= 0 && this.peek().t === "sym") {
      var op = this.next();
      left = { k: "bin", op: op.v, left: left, right: nextFn.call(this), line: op.line };
    }
    return left;
  };
  Parser.prototype.parseOr = function () { return this.binary(this.parseAnd, ["||"]); };
  Parser.prototype.parseAnd = function () { return this.binary(this.parseCmp, ["&&"]); };
  Parser.prototype.parseCmp = function () { return this.binary(this.parseAdd, ["==", "!=", "<", ">", "<=", ">="]); };
  Parser.prototype.parseAdd = function () { return this.binary(this.parseMul, ["+", "-"]); };
  Parser.prototype.parseMul = function () { return this.binary(this.parseUnary, ["*", "/", "%"]); };
  Parser.prototype.parseUnary = function () {
    var t = this.peek();
    if (t.t === "sym" && (t.v === "!" || t.v === "-")) {
      this.next();
      return { k: "un", op: t.v, val: this.parseUnary(), line: t.line };
    }
    return this.parsePostfix();
  };
  Parser.prototype.parsePostfix = function () {
    var expr = this.parsePrimary();
    while (true) {
      var t = this.peek();
      if (this.eat(".")) {
        var method = this.expectId().v;
        this.expect("(");
        expr = { k: "method", obj: expr, name: method, args: this.parseArgs(), line: t.line };
      } else if (this.eat("[")) {
        var idx = this.parseExpr();
        this.expect("]");
        expr = { k: "index", obj: expr, idx: idx, line: t.line };
      } else if (this.at("(") && expr.k === "var") {
        this.next();
        expr = { k: "call", name: expr.name, args: this.parseArgs(), line: t.line };
      } else break;
    }
    return expr;
  };
  Parser.prototype.parseArgs = function () {
    var args = [];
    if (!this.at(")")) {
      while (true) {
        args.push(this.parseExpr());
        if (!this.eat(",")) break;
      }
    }
    this.expect(")");
    return args;
  };
  Parser.prototype.parsePrimary = function () {
    var t = this.next();
    if (t.t === "num") return { k: "num", v: decParse(t.v), line: t.line };
    if (t.t === "str") return { k: "str", v: t.v, line: t.line };
    if (t.t === "kw" && (t.v === "true" || t.v === "false")) return { k: "bool", v: t.v === "true", line: t.line };
    if (t.t === "id") {
      if (UNSUPPORTED[t.v]) {
        throw new GloError("'" + t.v + "' faz parte da GloFy completa e nao do playground: rode com `glofy run` | full GloFy feature, use `glofy run`", t.line);
      }
      return { k: "var", name: t.v, line: t.line };
    }
    if (t.v === "(") {
      var inner = this.parseExpr();
      this.expect(")");
      return inner;
    }
    if (t.v === "[") {
      var items = [];
      if (!this.at("]")) {
        while (true) {
          items.push(this.parseExpr());
          if (!this.eat(",")) break;
          if (this.at("]")) break;
        }
      }
      this.expect("]");
      return { k: "list", items: items, line: t.line };
    }
    throw new GloError("expressao inesperada: '" + (t.v || "fim") + "' | unexpected expression", t.line);
  };

  /* ---------- interpretador ---------- */
  function Env(parent) { this.vars = Object.create(null); this.parent = parent || null; }
  Env.prototype.get = function (name, line) {
    if (name in this.vars) return this.vars[name];
    if (this.parent) return this.parent.get(name, line);
    throw new GloError("nome nao definido: " + name + " | undefined name: " + name, line);
  };
  Env.prototype.set = function (name, value, line) {
    if (name in this.vars) { this.vars[name] = value; return; }
    if (this.parent) { this.parent.set(name, value, line); return; }
    throw new GloError("nome nao definido: " + name + " (crie com `let`) | undefined name: " + name, line);
  };

  function truthy(v) {
    if (v === null || v === undefined || v === false) return false;
    if (v instanceof Dec) return v.m !== 0n;
    if (typeof v === "string") return v.length > 0;
    return true;
  }
  function fmt(v) {
    if (v === null || v === undefined) return "none";
    if (v instanceof Dec) return v.toString();
    if (typeof v === "boolean") return v ? "true" : "false";
    if (typeof v === "string") return v;
    if (Array.isArray(v)) return "[" + v.map(fmt).join(", ") + "]";
    if (v instanceof GloMap) {
      var parts = [];
      v.map.forEach(function (val, key) { parts.push(key + ": " + fmt(val)); });
      return "{" + parts.join(", ") + "}";
    }
    return String(v);
  }
  function chars(s) { return Array.from(s); } /* UTF-8 por caractere */

  function ReturnSignal(value) { this.value = value; }

  function Interp(program, out, trace) {
    this.fns = program.fns; this.out = out;
    this.steps = 0; this.depth = 0;
    this.trace = trace || null; /* depurador: trilha real da execucao */
  }
  Interp.prototype.snapshot = function (env) {
    var chain = [], vars = {};
    for (var e = env; e; e = e.parent) chain.unshift(e);
    chain.forEach(function (scope) {
      Object.keys(scope.vars).forEach(function (name) { vars[name] = fmt(scope.vars[name]); });
    });
    return vars;
  };
  Interp.prototype.tick = function (line) {
    if (++this.steps > 2000000) {
      throw new GloError("limite de passos do playground atingido (laco infinito?) | playground step limit reached", line);
    }
  };
  Interp.prototype.execBlock = function (stmts, env) {
    for (var i = 0; i < stmts.length; i++) this.execStmt(stmts[i], env);
  };
  Interp.prototype.execStmt = function (st, env) {
    this.tick(st.line);
    if (this.trace && this.trace.steps.length < 10000) {
      this.trace.steps.push({
        line: st.line, kind: st.k, depth: this.depth,
        vars: this.snapshot(env), output: this.out.slice()
      });
    } else if (this.trace) {
      this.trace.truncated = true;
    }
    switch (st.k) {
      case "let": env.vars[st.name] = this.evalExpr(st.init, env); return;
      case "expr": this.evalExpr(st.expr, env); return;
      case "return": throw new ReturnSignal(st.val ? this.evalExpr(st.val, env) : null);
      case "assign": {
        var value = this.evalExpr(st.val, env);
        if (st.target.k === "var") env.set(st.target.name, value, st.line);
        else {
          var obj = this.evalExpr(st.target.obj, env);
          var idx = this.evalExpr(st.target.idx, env);
          if (!Array.isArray(obj)) throw new GloError("so lista aceita lista[indice] = valor | only lists support index assignment", st.line);
          var pos = this.toIndex(idx, obj.length, st.line);
          obj[pos] = value;
        }
        return;
      }
      case "if":
        if (truthy(this.evalExpr(st.cond, env))) this.execBlock(st.thenB, new Env(env));
        else if (st.elseB) this.execBlock(st.elseB, new Env(env));
        return;
      case "while":
        while (truthy(this.evalExpr(st.cond, env))) {
          this.tick(st.line);
          this.execBlock(st.body, new Env(env));
        }
        return;
      case "for": {
        var iter = this.evalExpr(st.iter, env);
        var items = Array.isArray(iter) ? iter : typeof iter === "string" ? chars(iter) : null;
        if (!items) throw new GloError("for percorre lista, range(n) ou texto | for needs a list, range(n) or text", st.line);
        for (var i = 0; i < items.length; i++) {
          this.tick(st.line);
          var child = new Env(env);
          child.vars[st.name] = items[i];
          this.execBlock(st.body, child);
        }
        return;
      }
    }
  };
  Interp.prototype.toIndex = function (idx, length, line) {
    if (!(idx instanceof Dec) || idx.s !== 0) throw new GloError("indice precisa ser numero inteiro | index must be an integer", line);
    var pos = Number(idx.m);
    if (pos < 0 || pos >= length) throw new GloError("indice fora da lista: " + pos + " | index out of range: " + pos, line);
    return pos;
  };
  Interp.prototype.evalExpr = function (expr, env) {
    this.tick(expr.line);
    switch (expr.k) {
      case "num": case "str": case "bool": return expr.v;
      case "var": return env.get(expr.name, expr.line);
      case "list": return expr.items.map(function (item) { return this.evalExpr(item, env); }, this);
      case "un": {
        var v = this.evalExpr(expr.val, env);
        if (expr.op === "!") return !truthy(v);
        if (v instanceof Dec) return decNorm(-v.m, v.s);
        throw new GloError("sinal '-' so em numero | unary '-' needs a number", expr.line);
      }
      case "bin": return this.evalBin(expr, env);
      case "index": {
        var obj = this.evalExpr(expr.obj, env);
        var idx = this.evalExpr(expr.idx, env);
        if (Array.isArray(obj)) return obj[this.toIndex(idx, obj.length, expr.line)];
        if (typeof obj === "string") { var cs = chars(obj); return cs[this.toIndex(idx, cs.length, expr.line)]; }
        if (obj instanceof GloMap) return obj.map.has(fmt(idx)) ? obj.map.get(fmt(idx)) : null;
        throw new GloError("indice so em lista, texto ou mapa | indexing needs list, text or map", expr.line);
      }
      case "call": return this.evalCall(expr, env);
      case "method": return this.evalMethod(expr, env);
    }
    throw new GloError("expressao desconhecida | unknown expression", expr.line);
  };
  Interp.prototype.evalBin = function (expr, env) {
    if (expr.op === "&&") return truthy(this.evalExpr(expr.left, env)) && truthy(this.evalExpr(expr.right, env));
    if (expr.op === "||") return truthy(this.evalExpr(expr.left, env)) || truthy(this.evalExpr(expr.right, env));
    var a = this.evalExpr(expr.left, env), b = this.evalExpr(expr.right, env);
    if (expr.op === "==" || expr.op === "!=") {
      var eq;
      if (a instanceof Dec && b instanceof Dec) eq = a.cmp(b) === 0;
      else if (Array.isArray(a) && Array.isArray(b)) eq = fmt(a) === fmt(b);
      else eq = a === b;
      return expr.op === "==" ? eq : !eq;
    }
    if (["<", ">", "<=", ">="].indexOf(expr.op) >= 0) {
      var c;
      if (a instanceof Dec && b instanceof Dec) c = a.cmp(b);
      else if (typeof a === "string" && typeof b === "string") c = a < b ? -1 : a > b ? 1 : 0;
      else throw new GloError("comparacao entre tipos diferentes | cannot compare different types", expr.line);
      return expr.op === "<" ? c < 0 : expr.op === ">" ? c > 0 : expr.op === "<=" ? c <= 0 : c >= 0;
    }
    if (expr.op === "+" && (typeof a === "string" || typeof b === "string")) return fmt(a) + fmt(b);
    if (a instanceof Dec && b instanceof Dec) {
      if (expr.op === "+") return a.add(b);
      if (expr.op === "-") return a.sub(b);
      if (expr.op === "*") return a.mul(b);
      if (expr.op === "/") return a.div(b);
      if (expr.op === "%") return a.mod(b);
    }
    throw new GloError("operador '" + expr.op + "' nao aceita esses valores | operator '" + expr.op + "' on incompatible values", expr.line);
  };
  Interp.prototype.evalCall = function (expr, env) {
    var self = this;
    var args = expr.args.map(function (arg) { return self.evalExpr(arg, env); });
    switch (expr.name) {
      case "print":
        this.out.push(args.map(fmt).join(" "));
        if (this.out.length > 1000) throw new GloError("saida grande demais para o playground | output too large", expr.line);
        return null;
      case "range": {
        var n = args[0];
        if (!(n instanceof Dec)) throw new GloError("range(n) precisa de numero | range(n) needs a number", expr.line);
        var list = [];
        for (var i = 0n; i < n.m / 10n ** BigInt(n.s); i++) list.push(new Dec(i, 0));
        return list;
      }
      case "map": return new GloMap();
      case "len": return new Dec(BigInt(this.lengthOf(args[0], expr.line)), 0);
      case "text": return fmt(args[0]);
      case "number": {
        if (typeof args[0] !== "string" || !/^-?[0-9]+(\.[0-9]+)?$/.test(args[0].trim())) {
          throw new GloError("number(texto) precisa de texto numerico | number(text) needs numeric text", expr.line);
        }
        return decParse(args[0].trim());
      }
      case "require":
        if (!truthy(args[0])) throw new GloError(fmt(args[1] || "require falhou | require failed"), expr.line);
        return null;
    }
    var fn = this.fns[expr.name];
    if (!fn) {
      throw new GloError("funcao nao definida: " + expr.name + " (componentes e biblioteca rodam no `glofy run`) | undefined function: " + expr.name, expr.line);
    }
    if (args.length !== fn.params.length) {
      throw new GloError(expr.name + " espera " + fn.params.length + " argumento(s), recebeu " + args.length + " | wrong argument count", expr.line);
    }
    if (++this.depth > 500) { this.depth--; throw new GloError("recursao profunda demais no playground | recursion too deep", expr.line); }
    var local = new Env(null);
    fn.params.forEach(function (param, i) { local.vars[param] = args[i]; });
    try {
      this.execBlock(fn.body, local);
    } catch (signal) {
      this.depth--;
      if (signal instanceof ReturnSignal) return signal.value;
      throw signal;
    }
    this.depth--;
    return null;
  };
  Interp.prototype.lengthOf = function (v, line) {
    if (typeof v === "string") return chars(v).length;
    if (Array.isArray(v)) return v.length;
    if (v instanceof GloMap) return v.map.size;
    throw new GloError("len() so em texto, lista ou mapa | len() needs text, list or map", line);
  };
  Interp.prototype.evalMethod = function (expr, env) {
    var obj = this.evalExpr(expr.obj, env);
    var self = this;
    var args = expr.args.map(function (arg) { return self.evalExpr(arg, env); });
    var name = expr.name;
    function bad() {
      throw new GloError("metodo '" + name + "' nao existe nesse valor no playground (biblioteca completa: `glofy run`) | unknown method '" + name + "'", expr.line);
    }
    if (typeof obj === "string") {
      var cs = chars(obj);
      switch (name) {
        case "len": return new Dec(BigInt(cs.length), 0);
        case "upper": return obj.toUpperCase();
        case "lower": return obj.toLowerCase();
        case "trim": return obj.trim();
        case "contains": return obj.indexOf(fmt(args[0])) >= 0;
        case "starts_with": return obj.startsWith(fmt(args[0]));
        case "ends_with": return obj.endsWith(fmt(args[0]));
        case "split": return obj.split(fmt(args[0]));
        case "replace": return obj.split(fmt(args[0])).join(fmt(args[1]));
        case "char_at": return cs[this.toIndex(args[0], cs.length, expr.line)];
        case "substring": {
          var from = Math.max(0, Number(args[0].m)), to = args[1] ? Number(args[1].m) : cs.length;
          return cs.slice(from, to).join("");
        }
        default: return bad();
      }
    }
    if (Array.isArray(obj)) {
      switch (name) {
        case "push": obj.push(args[0]); return null;
        case "pop": return obj.length ? obj.pop() : null;
        case "len": return new Dec(BigInt(obj.length), 0);
        case "get": return obj[this.toIndex(args[0], obj.length, expr.line)];
        case "contains": return obj.some(function (item) { return fmt(item) === fmt(args[0]); });
        case "remove": return obj.splice(this.toIndex(args[0], obj.length, expr.line), 1)[0];
        case "sum": {
          var total = new Dec(0n, 0);
          obj.forEach(function (item) {
            if (!(item instanceof Dec)) throw new GloError("sum() so em lista de numeros | sum() needs numbers", expr.line);
            total = total.add(item);
          });
          return total;
        }
        default: return bad();
      }
    }
    if (obj instanceof GloMap) {
      switch (name) {
        case "put": obj.map.set(fmt(args[0]), args[1]); return null;
        case "get": return obj.map.has(fmt(args[0])) ? obj.map.get(fmt(args[0])) : null;
        case "has": return obj.map.has(fmt(args[0]));
        case "len": return new Dec(BigInt(obj.map.size), 0);
        case "keys": return Array.from(obj.map.keys());
        default: return bad();
      }
    }
    return bad();
  };

  /* ---------- API ---------- */
  function runGloFy(source, opts) {
    var out = [];
    var trace = opts && opts.trace ? { steps: [], truncated: false } : null;
    try {
      var program = new Parser(lex(String(source))).parseProgram();
      var interp = new Interp(program, out, trace);
      try {
        interp.execBlock(program.main, new Env(null));
      } catch (signal) {
        if (!(signal instanceof ReturnSignal)) throw signal;
      }
      if (trace) trace.steps.push({ line: 0, kind: "fim", depth: 0, vars: {}, output: out.slice() });
      return { ok: true, output: out.join("\n"), lines: out, error: null, trace: trace };
    } catch (err) {
      var message = err && err.message ? err.message : String(err);
      if (err && err.line) message = "linha " + err.line + ": " + message;
      return { ok: false, output: out.join("\n"), lines: out, error: message, trace: trace };
    }
  }

  var EXAMPLES = {
    ola: 'main {\n    print("Ola, GloFy!");\n    print("Estou programando no navegador.");\n}\n',
    soma: "main {\n    let total = 0;\n    for numero in range(101) {\n        total = total + numero;\n    }\n    print(\"soma de 0 a 100:\", total);\n    print(\"decimal exato:\", 0.1 + 0.2);\n}\n",
    fibonacci: "fn fib(n: Decimal) -> Decimal {\n    if (n < 2) {\n        return n;\n    }\n    return fib(n - 1) + fib(n - 2);\n}\n\nmain {\n    for i in range(11) {\n        print(\"fib(\" + text(i) + \") =\", fib(i));\n    }\n}\n",
    listas: 'main {\n    let nomes = ["ana", "bob", "cid"];\n    nomes.push("duda");\n    print("quantidade:", nomes.len());\n    for nome in nomes {\n        print("ola", nome.upper());\n    }\n    let precos = map();\n    precos.put("cafe", 12);\n    precos.put("bolo", 30);\n    print("preco do bolo:", precos.get("bolo"));\n    print("tem cafe?", precos.has("cafe"));\n}\n',
    texto: 'main {\n    let palavra = "acao";\n    print("letras:", palavra.len());\n    print("maiusculas:", "glofy".upper());\n    let partes = "ana,bob,cid".split(",");\n    print("partes:", partes.len(), partes);\n    let nota = 8;\n    if (nota >= 7) {\n        print("aprovado");\n    } else {\n        print("continue estudando");\n    }\n}\n'
  };

  global.GloFyPlayground = { run: runGloFy, examples: EXAMPLES };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = { run: runGloFy, examples: EXAMPLES };
  }

  /* ---------- ligacao com a pagina (fragmentos/playground.html) ---------- */
  function wire() {
    var editor = document.getElementById("glofy-editor");
    var runBtn = document.getElementById("glofy-run");
    var output = document.getElementById("glofy-output");
    if (!editor || !runBtn || !output) return;
    function run() {
      var result = runGloFy(editor.value);
      output.textContent = (result.output ? result.output + "\n" : "") +
        (result.ok ? "" : "[erro] " + result.error + "\n");
      if (!result.output && result.ok) output.textContent = "(sem saida — use print(...) para mostrar valores)\n";
    }
    runBtn.addEventListener("click", run);
    editor.addEventListener("keydown", function (ev) {
      if (ev.key === "Tab") {
        ev.preventDefault();
        var start = editor.selectionStart;
        editor.setRangeText("    ", start, editor.selectionEnd, "end");
      }
      if ((ev.ctrlKey || ev.metaKey) && ev.key === "Enter") run();
    });
    document.querySelectorAll("[data-glofy-example]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var code = EXAMPLES[btn.getAttribute("data-glofy-example")];
        if (code) { editor.value = code; run(); }
      });
    });
    if (!editor.value.trim()) editor.value = EXAMPLES.fibonacci;
  }
  if (typeof document !== "undefined") {
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", wire);
    else wire();
  }
})(typeof window !== "undefined" ? window : globalThis);
