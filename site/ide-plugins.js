/* Plugins da GloFy IDE — conjunto completo, todos reais e agindo no
   arquivo aberto: formatador, linter, snippets, temas, estatisticas,
   exportar, busca/substituicao, mapa do codigo, seguranca, documentacao,
   modelos, biblioteca, contratos inteligentes em GloFy, testes,
   historico, GitHub, acessibilidade e autocompletar. Ativar/desativar fica
   salvo no navegador. Nenhum plugin faz deploy real. */
(function () {
  "use strict";
  var api = window.GloFyIDE;
  var host = document.getElementById("ide-plugins");
  if (!api || !host) return;

  var enabled = {};
  try { enabled = JSON.parse(localStorage.getItem("glofy-ide-plugins") || "{}"); } catch (e) {}
  function isOn(id) { return enabled[id] !== false; }
  function saveEnabled() {
    try { localStorage.setItem("glofy-ide-plugins", JSON.stringify(enabled)); } catch (e) {}
  }
  function esc(s) {
    return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  }
  function download(name, text, type) {
    var blob = new Blob([text], { type: type || "text/plain;charset=utf-8" });
    var a = document.createElement("a");
    a.href = URL.createObjectURL(blob); a.download = name; a.click();
    setTimeout(function () { URL.revokeObjectURL(a.href); }, 500);
  }
  function copyText(text, out, label) {
    function done() { out.textContent = label + " copiado para a area de transferencia."; }
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done, function () { out.textContent = text; });
    } else {
      var ta = document.createElement("textarea");
      ta.value = text; document.body.appendChild(ta); ta.select();
      try { document.execCommand("copy"); done(); } catch (e) { out.textContent = text; }
      ta.remove();
    }
  }
  function stripCode(src) {
    return src.replace(/"(?:[^"\\]|\\.)*"/g, '""').replace(/\/\/[^\n]*/g, "");
  }
  function count(re, src) { var m = src.match(re); return m ? m.length : 0; }

  /* ---------- motores dos plugins ---------- */
  function formatCode(src) {
    var lines = src.replace(/\r\n?/g, "\n").split("\n");
    var out = [], depth = 0, blank = false;
    lines.forEach(function (raw) {
      var line = raw.replace(/\t/g, "    ").trim();
      if (!line) {
        if (!blank && out.length) out.push("");
        blank = true; return;
      }
      blank = false;
      var stripped = stripCode(line);
      var closes = (stripped.match(/^\}+/) || [""])[0].length;
      var level = Math.max(0, depth - closes);
      out.push(new Array(level + 1).join("    ") + line.replace(/\s+$/g, ""));
      depth += count(/\{/g, stripped) - count(/\}/g, stripped);
      if (depth < 0) depth = 0;
    });
    while (out.length && out[out.length - 1] === "") out.pop();
    return out.join("\n") + "\n";
  }

  function lint(src) {
    var problems = [], lines = src.split("\n");
    api.check(src).forEach(function (p) { problems.push("[erro] " + p); });
    lines.forEach(function (line, i) {
      var n = i + 1;
      if (line.length > 100) problems.push("[aviso] linha " + n + ": " + line.length + " colunas (ideal ate 100)");
      if (/\t/.test(line)) problems.push("[aviso] linha " + n + ": usa TAB; o padrao GloFy e 4 espacos");
      if (/[ \t]+$/.test(line)) problems.push("[aviso] linha " + n + ": espacos sobrando no fim");
      if (/\b(TODO|FIXME)\b/.test(line)) problems.push("[pendencia] linha " + n + ": " + line.trim());
      var t = line.trim();
      if (t && !/[{};:,]$/.test(t) && !/^(\/\/|#\[|else\b|state\b|limits\b)/.test(t) &&
          /^(let|return|print|emit|require|self\.|[A-Za-z_][\w.]*\s*[=+\-])/.test(t))
        problems.push("[aviso] linha " + n + ": confira o ponto e virgula no fim da instrucao");
    });
    var lets = src.match(/\blet\s+([A-Za-z_][\w]*)/g) || [];
    lets.forEach(function (decl) {
      var name = decl.replace(/\blet\s+/, "");
      var uses = count(new RegExp("\\b" + name + "\\b", "g"), stripCode(src));
      if (uses <= 1) problems.push("[aviso] variavel '" + name + "' declarada e nunca usada");
    });
    if (count(/\bprint\s*\(/g, src) > 12)
      problems.push("[aviso] muitos print(...) de depuracao: " + count(/\bprint\s*\(/g, src));
    return problems;
  }

  function symbols(src) {
    var found = [];
    src.split("\n").forEach(function (line, i) {
      var m;
      if ((m = line.match(/^\s*component\s+([A-Za-z_][\w]*)/))) found.push({ kind: "componente", name: m[1], line: i + 1 });
      else if ((m = line.match(/^\s*app\s+(\w+)\s+([A-Za-z_][\w]*)/))) found.push({ kind: "app " + m[1], name: m[2], line: i + 1 });
      else if ((m = line.match(/^\s*fn\s+([A-Za-z_][\w]*)/))) found.push({ kind: "funcao", name: m[1], line: i + 1 });
      else if ((m = line.match(/^\s*method\s+([A-Za-z_][\w]*)/))) found.push({ kind: "metodo", name: m[1], line: i + 1 });
      else if ((m = line.match(/^\s*event\s+([A-Za-z_][\w]*)/))) found.push({ kind: "evento", name: m[1], line: i + 1 });
      else if (/^\s*main\s*\{/.test(line)) found.push({ kind: "entrada", name: "main", line: i + 1 });
    });
    return found;
  }

  function stats(src) {
    var lines = src.split("\n");
    var code = lines.filter(function (l) { return l.trim() && !/^\s*\/\//.test(l); }).length;
    var comments = lines.filter(function (l) { return /^\s*\/\//.test(l); }).length;
    var branches = count(/\b(if|else|while|for)\b/g, stripCode(src));
    return [
      "arquivo: " + api.getName(),
      "linhas: " + lines.length + " (codigo " + code + ", comentarios " + comments + ", vazias " + (lines.length - code - comments) + ")",
      "caracteres: " + src.length + " · palavras: " + count(/\S+/g, src),
      "funcoes: " + count(/\bfn\s+\w+/g, src) + " · metodos: " + count(/\bmethod\s+\w+/g, src) +
        " · componentes: " + count(/\bcomponent\s+\w+/g, src) + " · eventos: " + count(/\bevent\s+\w+/g, src),
      "decisoes/repeticoes: " + branches + " · complexidade aproximada: " + (branches + 1),
      "print(...): " + count(/\bprint\s*\(/g, src) + " · require(...): " + count(/\brequire\s*\(/g, src) +
        " · emit: " + count(/\bemit\s+\w+/g, src)
    ].join("\n");
  }

  function securityAudit(src) {
    var notes = [], clean = stripCode(src);
    var methods = src.split("\n");
    var pendingOnly = false;
    methods.forEach(function (line, i) {
      if (/#\[(only|role)\(/.test(line)) pendingOnly = true;
      var m = line.match(/^\s*method\s+([A-Za-z_][\w]*)/);
      if (m) {
        var sensitive = /(withdraw|saque|sacar|transfer|fund|mint|burn|encerrar|fechar|delete|remover|admin|owner)/i.test(m[1]);
        if (sensitive && !pendingOnly)
          notes.push("[atencao] linha " + (i + 1) + ": metodo sensivel '" + m[1] + "' sem #[only(...)]/#[role(...)] antes dele");
        pendingOnly = false;
      }
    });
    if (/\bStore\b/.test(clean) && !/\blimits\s*\{/.test(clean))
      notes.push("[atencao] usa Store sem bloco limits: defina max_transfer/max_total");
    if (/\b(increase|take)\s*\(/.test(clean) && !/\brequire\s*\(/.test(clean))
      notes.push("[atencao] mexe em recurso sem nenhum require(...) de guarda");
    if (/\bcomponent\b/.test(clean) && !/\bevent\s+\w+/.test(clean))
      notes.push("[sugestao] componente sem eventos: emita eventos para auditoria");
    if (/\bcaller\(\)/.test(clean)) notes.push("[ok] identidade conferida com caller()");
    if (/#\[only\(/.test(clean)) notes.push("[ok] acesso restrito com #[only(...)] presente");
    if (/\blimits\s*\{/.test(clean)) notes.push("[ok] limites de recurso declarados");
    if (!notes.length) notes.push("[ok] nenhum sinal de risco encontrado nesta leitura");
    notes.push("Leitura estatica do plugin: nao substitui glofy check nem auditoria humana.");
    return notes.join("\n");
  }

  function docsMarkdown(src) {
    var lines = ["# " + api.getName(), "", "Documentacao gerada pelo plugin Documentacao da GloFy IDE.", ""];
    var comments = src.split("\n").filter(function (l) { return /^\s*\/\//.test(l); })
      .map(function (l) { return l.replace(/^\s*\/\/\s?/, ""); });
    if (comments.length) { lines.push("## Comentarios do codigo", ""); comments.forEach(function (c) { lines.push("- " + c); }); lines.push(""); }
    lines.push("## Estrutura", "");
    var syms = symbols(src);
    if (!syms.length) lines.push("- (sem simbolos declarados)");
    syms.forEach(function (s) { lines.push("- **" + s.kind + "** `" + s.name + "` — linha " + s.line); });
    lines.push("", "## Estatisticas", "", "```", stats(src), "```", "");
    return lines.join("\n");
  }

  var SNIPPETS = [
    ["main", "main {\n    print(\"Ola, GloFy!\");\n}\n"],
    ["funcao", "fn soma(a: Decimal, b: Decimal) -> Decimal {\n    return a + b;\n}\n"],
    ["se / senao", "if (valor > 0) {\n    print(\"positivo\");\n} else {\n    print(\"zero ou negativo\");\n}\n"],
    ["repetir (for)", "for numero in range(10) {\n    print(numero);\n}\n"],
    ["enquanto (while)", "let contador = 0;\nwhile (contador < 10) {\n    contador = contador + 1;\n}\n"],
    ["lista e mapa", "let nomes = [\"ana\", \"bruno\"];\nlet pontos = map();\npontos.put(\"ana\", 10);\nprint(nomes.len(), pontos.get(\"ana\"));\n"],
    ["componente", "component Cofrinho {\n    state {\n        saldo: Decimal,\n        owner: String,\n    }\n\n    event Depositado(valor: Decimal);\n\n    init() -> Component {\n        return instantiate(Self {\n            saldo: 0,\n            owner: caller(),\n        });\n    }\n\n    #[only(owner)]\n    method depositar(valor: Decimal) {\n        require(valor > 0, \"valor deve ser positivo | amount must be positive\");\n        self.saldo = self.saldo + valor;\n        emit Depositado(valor);\n    }\n\n    method saldo_atual() -> Decimal {\n        return self.saldo;\n    }\n}\n"],
    ["require", "require(valor > 0, \"valor deve ser positivo | amount must be positive\");\n"]
  ];

  var TEMPLATES = [
    ["banco-curto", "// Banco em poucas linhas, em GloFy.\napp bank MeuBanco {\n    currency: \"BRL\";\n    reserve: 1000000;\n}\n\nmain {\n    set_caller(\"alice\");\n    let banco = MeuBanco::instantiate();\n    print(\"saldo:\", banco.balance());\n    let saque = banco.withdraw(500);\n    banco.deposit(saque);\n    print(\"saldo apos deposito:\", banco.balance());\n}\n"],
    ["loja-curta", "// Loja em poucas linhas, em GloFy.\nuse glofy::resource;\n\napp shop MinhaLoja {\n    price: 50;\n    stock: 10;\n}\n\nmain {\n    set_caller(\"alice\");\n    let conta = GloFyStdAccount::instantiate(\"saldo\", 1000);\n    let loja = MinhaLoja::instantiate();\n    print(\"estoque restante:\", loja.buy(conta.withdraw(50)));\n    print(\"receita da loja:\", loja.revenue());\n}\n"],
    ["servidor-curto", "// Servidor em poucas linhas, em GloFy.\napp server MeuServidor {\n    port: 8080;\n}\n\nmain {\n    let servidor = MeuServidor::instantiate();\n    print(\"port:\", servidor.port_now());\n    print(\"GET /:\", servidor.handle(\"/\"));\n}\n"],
    ["automacao-curta", "// Automacao em poucas linhas, em GloFy.\napp automation MinhaAutomacao {\n}\n\nmain {\n    let robo = MinhaAutomacao::instantiate();\n    robo.schedule(\"backup\");\n    print(\"pending:\", robo.pending());\n    print(\"ran:\", robo.run_next());\n}\n"]
  ];

  /* Contratos inteligentes escritos na linguagem GloFy mesmo:
     componentes com estado, acesso, limites, eventos e Parcel.
     O plugin cria e checa; deploy real nunca acontece sem aprovacao. */
  var CONTRACTS = [
    ["cofre-glofy", "// Contrato inteligente em GloFy: cofre com dono, limites e eventos.\n// Criado pelo plugin Contratos da GloFy IDE. Sem deploy automatico:\n// confira, rode com glofy run e aprove antes de qualquer publicacao.\n\ncomponent Cofre {\n    state {\n        store: Store,\n        total: Decimal,\n        owner: String,\n    }\n\n    limits {\n        max_transfer: 10000,\n        max_total: 10000000\n    }\n\n    event Depositado(valor: Decimal);\n    event Retirado(valor: Decimal);\n\n    init(nome: String, valor_inicial: Decimal) -> Component {\n        let parcel = resource(nome, valor_inicial);\n        return instantiate(Self {\n            store: Store::from(parcel),\n            total: valor_inicial,\n            owner: caller(),\n        });\n    }\n\n    method saldo() -> Decimal {\n        return self.store.amount();\n    }\n\n    #[only(owner)]\n    method depositar(valor: Decimal) {\n        require(valor > 0, \"valor deve ser positivo | amount must be positive\");\n        self.store.increase(valor);\n        self.total = self.total + valor;\n        emit Depositado(valor);\n    }\n\n    #[only(owner)]\n    method retirar(valor: Decimal) -> Parcel {\n        require(valor > 0, \"valor deve ser positivo | amount must be positive\");\n        require(valor <= self.store.amount(), \"saldo insuficiente | insufficient balance\");\n        emit Retirado(valor);\n        return self.store.take(valor);\n    }\n}\n\nmain {\n    set_caller(\"dono\");\n    let cofre = Cofre::instantiate(\"reserva\", 1000);\n    cofre.depositar(250);\n    print(\"saldo do cofre:\", cofre.saldo());\n    let retirado = cofre.retirar(100);\n    print(\"retirado:\", retirado.amount());\n    print(\"saldo final:\", cofre.saldo());\n}\n"],
    ["votacao-glofy", "// Contrato inteligente em GloFy: votacao com voto duplicado barrado.\n// Criado pelo plugin Contratos da GloFy IDE. Sem deploy automatico.\n\ncomponent Votacao {\n    state {\n        organizador: String,\n        candidatos: List<String>,\n        votos: Map<Decimal>,\n        ja_votou: Map<Bool>,\n        aberta: Bool,\n    }\n\n    event CandidatoAdicionado(nome: String);\n    event VotoRegistrado(eleitor: String, candidato: String);\n    event VotacaoEncerrada(vencedor: String);\n\n    init() -> Component {\n        return instantiate(Self {\n            organizador: caller(),\n            candidatos: [],\n            votos: map(),\n            ja_votou: map(),\n            aberta: true,\n        });\n    }\n\n    #[only(organizador)]\n    method adicionar_candidato(nome: String) {\n        require(self.aberta, \"votacao encerrada | voting is closed\");\n        require(!self.candidatos.contains(nome), \"candidato ja existe | candidate already exists\");\n        self.candidatos.push(nome);\n        self.votos.put(nome, 0);\n        emit CandidatoAdicionado(nome);\n    }\n\n    method votar(candidato: String) {\n        require(self.aberta, \"votacao encerrada | voting is closed\");\n        require(self.candidatos.contains(candidato), \"candidato nao existe | unknown candidate\");\n        require(!self.ja_votou.has(caller()), \"eleitor ja votou | voter has already voted\");\n        self.ja_votou.put(caller(), true);\n        self.votos.put(candidato, self.votos.get(candidato) + 1);\n        emit VotoRegistrado(caller(), candidato);\n    }\n\n    #[only(organizador)]\n    method encerrar() {\n        require(self.aberta, \"votacao ja encerrada | voting already closed\");\n        self.aberta = false;\n        emit VotacaoEncerrada(\"apuracao no metodo votos_de\");\n    }\n\n    method votos_de(candidato: String) -> Decimal {\n        return self.votos.get(candidato);\n    }\n}\n\nmain {\n    set_caller(\"organizador\");\n    let votacao = Votacao::instantiate();\n    votacao.adicionar_candidato(\"Ana\");\n    votacao.adicionar_candidato(\"Bruno\");\n    set_caller(\"eleitor-1\");\n    votacao.votar(\"Ana\");\n    print(\"Ana:\", votacao.votos_de(\"Ana\"));\n    print(\"Bruno:\", votacao.votos_de(\"Bruno\"));\n}\n"],
    ["registro-glofy", "// Contrato inteligente em GloFy: registro com dono e historico por eventos.\n// Criado pelo plugin Contratos da GloFy IDE. Sem deploy automatico.\n\ncomponent Registro {\n    state {\n        owner: String,\n        itens: Map<String>,\n        quantidade_total: Decimal,\n    }\n\n    event Registrado(chave: String);\n\n    init() -> Component {\n        return instantiate(Self {\n            owner: caller(),\n            itens: map(),\n            quantidade_total: 0,\n        });\n    }\n\n    #[only(owner)]\n    method registrar(chave: String, valor: String) {\n        require(!self.itens.has(chave), \"chave ja registrada | key already registered\");\n        self.itens.put(chave, valor);\n        self.quantidade_total = self.quantidade_total + 1;\n        emit Registrado(chave);\n    }\n\n    method consultar(chave: String) -> String {\n        return self.itens.get(chave);\n    }\n\n    method quantidade() -> Decimal {\n        return self.quantidade_total;\n    }\n}\n\nmain {\n    set_caller(\"dono\");\n    let registro = Registro::instantiate();\n    registro.registrar(\"documento-1\", \"conteudo guardado\");\n    print(registro.consultar(\"documento-1\"));\n    print(\"total:\", registro.quantidade());\n}\n"]
  ];

  function contractCheck(src) {
    var notes = [];
    api.check(src).forEach(function (p) { notes.push("[erro] " + p); });
    if (!/\bcomponent\s+\w+/.test(src)) notes.push("[erro] nenhum component: contrato em GloFy e um componente");
    if (!/\bstate\s*\{/.test(src)) notes.push("[atencao] sem bloco state: o contrato nao guarda estado");
    if (!/\binit\s*\(/.test(src)) notes.push("[atencao] sem init(): confira como o contrato nasce");
    if (!/#\[(only|role)\(/.test(src)) notes.push("[atencao] nenhum metodo protegido com #[only(...)]/#[role(...)]");
    if (/\bStore\b/.test(src) && !/\blimits\s*\{/.test(src)) notes.push("[atencao] Store sem limits: defina max_transfer/max_total");
    if (!/\bevent\s+\w+/.test(src) || !/\bemit\s+\w+/.test(src)) notes.push("[atencao] eventos ausentes ou nunca emitidos: auditoria fica cega");
    if (!/\brequire\s*\(/.test(src)) notes.push("[atencao] nenhum require(...): guardas de entrada ausentes");
    if (!notes.length) notes.push("[ok] estrutura de contrato completa nesta leitura");
    notes.push("Checagem local do plugin. Deploy/publicacao: nunca automatico, so com aprovacao explicita apos glofy check e teste.");
    return notes.join("\n");
  }

  var LIBS = ["data", "collections", "math", "access", "events", "files", "network", "tasks", "resource",
              "science", "physics", "quantum", "security", "hardware"];
  var KEYWORDS = ["main", "fn", "let", "if", "else", "while", "for", "in", "return", "component",
                  "state", "method", "init", "event", "emit", "use glofy::", "app", "limits",
                  "print(", "require(", "caller()", "range(", "map()", "true", "false"];

  /* ZIP sem biblioteca externa (metodo stored), para exportar o projeto */
  var CRC_TABLE = null;
  function crc32(bytes) {
    if (!CRC_TABLE) {
      CRC_TABLE = [];
      for (var n = 0; n < 256; n++) {
        var c = n;
        for (var k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
        CRC_TABLE[n] = c >>> 0;
      }
    }
    var crc = 0xffffffff;
    for (var i = 0; i < bytes.length; i++) crc = CRC_TABLE[(crc ^ bytes[i]) & 0xff] ^ (crc >>> 8);
    return (crc ^ 0xffffffff) >>> 0;
  }
  function zipBlob(entries) {
    var enc = new TextEncoder(), chunks = [], central = [], offset = 0;
    entries.forEach(function (entry) {
      var name = enc.encode(entry.name), data = enc.encode(entry.text), crc = crc32(data);
      var local = new DataView(new ArrayBuffer(30));
      local.setUint32(0, 0x04034b50, true); local.setUint16(4, 20, true);
      local.setUint16(8, 0, true); local.setUint32(14, crc, true);
      local.setUint32(18, data.length, true); local.setUint32(22, data.length, true);
      local.setUint16(26, name.length, true);
      chunks.push(new Uint8Array(local.buffer), name, data);
      var cen = new DataView(new ArrayBuffer(46));
      cen.setUint32(0, 0x02014b50, true); cen.setUint16(4, 20, true); cen.setUint16(6, 20, true);
      cen.setUint32(16, crc, true); cen.setUint32(20, data.length, true); cen.setUint32(24, data.length, true);
      cen.setUint16(28, name.length, true); cen.setUint32(42, offset, true);
      central.push(new Uint8Array(cen.buffer), name);
      offset += 30 + name.length + data.length;
    });
    var centralSize = central.reduce(function (sum, c) { return sum + c.length; }, 0);
    var end = new DataView(new ArrayBuffer(22));
    end.setUint32(0, 0x06054b50, true);
    end.setUint16(8, entries.length, true); end.setUint16(10, entries.length, true);
    end.setUint32(12, centralSize, true); end.setUint32(16, offset, true);
    return new Blob(chunks.concat(central, [new Uint8Array(end.buffer)]), { type: "application/zip" });
  }
  function projectEntries() {
    var mine = api.listFiles().filter(function (f) { return f.folder === "meus arquivos"; });
    var entries = mine.map(function (f) { return { name: f.name, text: f.code }; });
    entries.push({ name: "README.md", text: "# Projeto GloFy\n\nProjeto escrito na linguagem GloFy, criado pelo Desenvolvedor Josue Flores no dia 29/12/2026.\n\n## Arquivos\n\n" +
      mine.map(function (f) { return "- `" + f.name + "`"; }).join("\n") +
      "\n\n## Rodar\n\n```bash\nglofy check " + (mine[0] ? mine[0].name : "meu-programa.glofy") +
      "\nglofy run " + (mine[0] ? mine[0].name : "meu-programa.glofy") + "\n```\n" });
    entries.push({ name: ".gitignore", text: "*.exe\n*.o\n/target/\n" });
    return entries;
  }
  function githubCommands() {
    return [
      "# Na pasta do projeto exportado:",
      "git init",
      "git add .",
      "git commit -m \"Projeto GloFy\"",
      "git branch -M main",
      "# Troque USUARIO e REPOSITORIO pelos seus (crie o repo vazio no GitHub antes):",
      "git remote add origin https://github.com/USUARIO/REPOSITORIO.git",
      "git push -u origin main",
      "",
      "# Push real so com a sua aprovacao e o seu token/login do GitHub.",
      "# Ou use o botao Enviar tudo pro GitHub, aqui na IDE."
    ].join("\n");
  }

  function base64Utf8(text) {
    var bytes = new TextEncoder().encode(text), binary = "";
    for (var i = 0; i < bytes.length; i += 0x8000)
      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(binary);
  }
  /* Envio real pela API oficial do GitHub, direto da IDE: cria o
     repositorio se nao existir, sobe todos os arquivos do projeto num
     commit e atualiza a branch. So roda com confirmacao na tela e o
     token digitado pelo dono na hora; nada fica guardado. */
  function sendToGitHub(out, card) {
    var owner = card.querySelector("[data-gh-owner]").value.trim();
    var repo = card.querySelector("[data-gh-repo]").value.trim();
    var branch = card.querySelector("[data-gh-branch]").value.trim() || "main";
    var message = card.querySelector("[data-gh-message]").value.trim() || "Projeto GloFy";
    var tokenEl = card.querySelector("[data-gh-token]");
    var token = tokenEl.value.trim();
    var priv = card.querySelector("[data-gh-private]").checked;
    if (!owner || !repo) { out.textContent = "Preencha usuario e repositorio do GitHub."; return; }
    if (!token) { out.textContent = "Cole o seu token do GitHub para enviar. Ele nao fica guardado."; return; }
    var entries = projectEntries();
    if (!window.confirm("Enviar " + entries.length + " arquivos para github.com/" + owner + "/" + repo +
        " (branch " + branch + ")? Isso faz um commit real no GitHub."))
      { out.textContent = "Envio cancelado. Nada foi enviado."; return; }
    var headers = {
      "Authorization": "Bearer " + token,
      "Accept": "application/vnd.github+json",
      "X-GitHub-Api-Version": "2022-11-28",
      "Content-Type": "application/json"
    };
    function gh(method, path, body) {
      return fetch("https://api.github.com" + path, {
        method: method, headers: headers,
        body: body ? JSON.stringify(body) : undefined
      }).then(function (res) {
        return res.text().then(function (text) {
          var data = {};
          try { data = text ? JSON.parse(text) : {}; } catch (e) {}
          if (!res.ok) {
            var err = new Error("GitHub " + res.status + ": " + (data.message || text || "erro"));
            err.status = res.status;
            throw err;
          }
          return data;
        });
      });
    }
    out.textContent = "Enviando para github.com/" + owner + "/" + repo + " ...";
    api.log("[plugin github] enviando " + entries.length + " arquivos para " + owner + "/" + repo);
    gh("GET", "/user").then(function (me) {
      if (me.login && me.login.toLowerCase() !== owner.toLowerCase())
        throw new Error("O token e de @" + me.login + ", mas o usuario preenchido e " + owner + ". Corrija o usuario.");
      return gh("GET", "/repos/" + owner + "/" + repo).catch(function (err) {
        if (err.status !== 404) throw err;
        out.textContent = "Repositorio nao existe: criando " + owner + "/" + repo + " ...";
        return gh("POST", "/user/repos", { name: repo, private: priv, auto_init: false });
      });
    }).then(function () {
      return gh("GET", "/repos/" + owner + "/" + repo + "/git/ref/heads/" + encodeURIComponent(branch))
        .then(function (ref) {
          return gh("GET", "/repos/" + owner + "/" + repo + "/git/commits/" + ref.object.sha)
            .then(function (commit) { return { parent: ref.object.sha, baseTree: commit.tree.sha, exists: true }; });
        })
        .catch(function (err) {
          if (err.status === 404 || err.status === 409) return { parent: null, baseTree: null, exists: false };
          throw err;
        });
    }).then(function (state) {
      return Promise.all(entries.map(function (entry) {
        return gh("POST", "/repos/" + owner + "/" + repo + "/git/blobs",
          { content: base64Utf8(entry.text), encoding: "base64" })
          .then(function (blob) {
            return { path: entry.name, mode: "100644", type: "blob", sha: blob.sha };
          });
      })).then(function (tree) {
        var body = { tree: tree };
        if (state.baseTree) body.base_tree = state.baseTree;
        return gh("POST", "/repos/" + owner + "/" + repo + "/git/trees", body);
      }).then(function (tree) {
        return gh("POST", "/repos/" + owner + "/" + repo + "/git/commits", {
          message: message, tree: tree.sha,
          parents: state.parent ? [state.parent] : []
        });
      }).then(function (commit) {
        if (state.exists)
          return gh("PATCH", "/repos/" + owner + "/" + repo + "/git/refs/heads/" + encodeURIComponent(branch),
            { sha: commit.sha, force: false }).then(function () { return commit; });
        return gh("POST", "/repos/" + owner + "/" + repo + "/git/refs",
          { ref: "refs/heads/" + branch, sha: commit.sha }).then(function () { return commit; });
      });
    }).then(function (commit) {
      out.textContent = "Enviado! " + entries.length + " arquivos em github.com/" + owner + "/" + repo +
        " (branch " + branch + ", commit " + String(commit.sha).slice(0, 7) + ").\nhttps://github.com/" + owner + "/" + repo;
      api.log("[plugin github] commit enviado: " + String(commit.sha).slice(0, 7));
    }).catch(function (err) {
      out.textContent = "[erro] " + err.message + "\nNada foi apagado da IDE. Confira usuario, repositorio e token e tente de novo.";
      api.log("[plugin github] erro: " + err.message);
    }).then(function () {
      tokenEl.value = "";
    });
  }

  /* ---------- registro de plugins ---------- */
  var PLUGINS = [
    { id: "formatador", ico: "F", name: "Formatador", cat: "Codigo",
      desc: "Reindenta o arquivo com 4 espacos, limpa linhas e fecha com quebra final.",
      actions: [["Formatar arquivo", function (out) {
        var before = api.getCode(), after = formatCode(before);
        if (api.setCode(after)) out.textContent = before === after ? "Ja estava formatado." : "Formatado: " + after.split("\n").length + " linhas.";
      }]] },
    { id: "linter", ico: "L", name: "Linter e checagens", cat: "Qualidade",
      desc: "Aponta erros de estrutura, linhas longas, TODO, variavel sem uso e instrucao sem ponto e virgula.",
      actions: [["Analisar", function (out) {
        var p = lint(api.getCode());
        out.textContent = p.length ? p.join("\n") : "[ok] nenhum problema encontrado.";
        api.log("[plugin linter] " + p.length + " apontamento(s) em " + api.getName());
      }]] },
    { id: "snippets", ico: "S", name: "Snippets", cat: "Codigo",
      desc: "Insere trechos prontos e validos de GloFy na posicao do cursor.",
      actions: SNIPPETS.map(function (s) {
        return [s[0], function (out) { if (api.insert(s[1])) out.textContent = "Snippet inserido: " + s[0]; }];
      }) },
    { id: "temas", ico: "T", name: "Temas", cat: "Aparencia",
      desc: "Troca as cores do editor na hora: prata oficial, azul noite, terminal verde e alto contraste.",
      actions: [["Prata oficial", function () { setTheme("prata"); }],
                ["Azul noite", function () { setTheme("azul"); }],
                ["Terminal verde", function () { setTheme("terminal"); }],
                ["Alto contraste", function () { setTheme("contraste"); }]] },
    { id: "estatisticas", ico: "E", name: "Estatisticas do codigo", cat: "Qualidade",
      desc: "Linhas, funcoes, componentes, eventos e complexidade aproximada do arquivo aberto.",
      actions: [["Medir", function (out) { out.textContent = stats(api.getCode()); }]] },
    { id: "exportar", ico: "X", name: "Exportar", cat: "Arquivos",
      desc: "Baixa o programa, copia o codigo ou gera relatorio e pagina HTML do arquivo.",
      actions: [
        ["Baixar .glofy", function (out) { download(api.getName(), api.getCode()); out.textContent = "Baixado: " + api.getName(); }],
        ["Copiar codigo", function (out) { copyText(api.getCode(), out, "Codigo"); }],
        ["Relatorio .md", function (out) { download(api.getName().replace(/\.glofy$/, "") + "-relatorio.md", docsMarkdown(api.getCode()), "text/markdown"); out.textContent = "Relatorio baixado."; }],
        ["Pagina .html", function (out) {
          download(api.getName().replace(/\.glofy$/, "") + ".html",
            "<!doctype html><html lang=\"pt-BR\"><meta charset=\"utf-8\"><title>" + esc(api.getName()) +
            "</title><body style=\"background:#08080a;color:#ececf2;font-family:monospace;padding:24px\"><h1>" +
            esc(api.getName()) + "</h1><pre>" + esc(api.getCode()) + "</pre></body></html>", "text/html");
          out.textContent = "Pagina HTML baixada.";
        }]] },
    { id: "busca", ico: "B", name: "Busca e substituicao", cat: "Codigo",
      desc: "Encontra ocorrencias no arquivo e substitui todas de uma vez.",
      extra: '<div class="plg-row"><input class="plg-input" data-plg-find placeholder="buscar"><input class="plg-input" data-plg-replace placeholder="substituir por"></div>',
      actions: [
        ["Contar", function (out, card) {
          var q = card.querySelector("[data-plg-find]").value;
          if (!q) { out.textContent = "Digite o que buscar."; return; }
          out.textContent = api.getCode().split(q).length - 1 + " ocorrencia(s) de \"" + q + "\".";
        }],
        ["Substituir todas", function (out, card) {
          var q = card.querySelector("[data-plg-find]").value;
          var r = card.querySelector("[data-plg-replace]").value;
          if (!q) { out.textContent = "Digite o que buscar."; return; }
          var n = api.getCode().split(q).length - 1;
          if (api.setCode(api.getCode().split(q).join(r))) out.textContent = n + " substituicao(oes) feita(s).";
        }]] },
    { id: "mapa", ico: "M", name: "Mapa do codigo", cat: "Navegacao",
      desc: "Lista componentes, funcoes, metodos e eventos com a linha de cada um; clique para pular.",
      actions: [["Mapear", function (out) {
        var syms = symbols(api.getCode());
        out.innerHTML = "";
        if (!syms.length) { out.textContent = "Nenhum simbolo declarado neste arquivo."; return; }
        syms.forEach(function (s) {
          var b = document.createElement("button");
          b.type = "button"; b.className = "plg-chip"; b.style.margin = "0 6px 6px 0";
          b.textContent = s.kind + " " + s.name + " · linha " + s.line;
          b.addEventListener("click", function () { jumpToLine(s.line); });
          out.appendChild(b);
        });
      }]] },
    { id: "seguranca", ico: "G", name: "Seguranca", cat: "Qualidade",
      desc: "Auditoria estatica: metodo sensivel sem dono, Store sem limites, recurso sem require.",
      actions: [["Auditar", function (out) { out.textContent = securityAudit(api.getCode()); }]] },
    { id: "documentacao", ico: "D", name: "Documentacao", cat: "Arquivos",
      desc: "Gera documentacao Markdown do arquivo a partir dos comentarios e da estrutura.",
      actions: [
        ["Gerar e mostrar", function (out) { out.textContent = docsMarkdown(api.getCode()); }],
        ["Baixar .md", function (out) { download(api.getName().replace(/\.glofy$/, "") + "-docs.md", docsMarkdown(api.getCode()), "text/markdown"); out.textContent = "Documentacao baixada."; }]] },
    { id: "modelos", ico: "P", name: "Modelos de projeto", cat: "Projetos",
      desc: "Cria arquivo novo de banco, loja, servidor ou automacao em poucas linhas de GloFy.",
      actions: TEMPLATES.map(function (t) {
        return [t[0], function (out) { out.textContent = "Criado e aberto: " + api.newFile(t[0] + ".glofy", t[1]); }];
      }) },
    { id: "biblioteca", ico: "U", name: "Biblioteca (use glofy::)", cat: "Codigo",
      desc: "Insere a importacao de qualquer um dos 14 modulos da biblioteca propria.",
      actions: LIBS.map(function (lib) {
        return ["glofy::" + lib, function (out) {
          if (api.getCode().indexOf("use glofy::" + lib + ";") >= 0) { out.textContent = "Ja importado: glofy::" + lib; return; }
          if (api.setCode("use glofy::" + lib + ";\n" + api.getCode())) out.textContent = "Importado: glofy::" + lib;
        }];
      }) },
    { id: "contratos", ico: "C", name: "Contratos inteligentes", cat: "Contratos",
      desc: "Contratos escritos na linguagem GloFy mesmo: cofre, votacao e registro com dono, limites e eventos. Cria e checa; deploy real nunca sem aprovacao.",
      actions: CONTRACTS.map(function (c) {
        return ["Criar " + c[0], function (out) {
          out.textContent = "Contrato criado e aberto: " + api.newFile(c[0] + ".glofy", c[1]) +
            "\nConfira com Checar contrato e rode na IDE antes de qualquer publicacao.";
        }];
      }).concat([["Checar contrato aberto", function (out) { out.textContent = contractCheck(api.getCode()); }]]) },
    { id: "testes", ico: "V", name: "Testes", cat: "Qualidade",
      desc: "Compila, executa e confere a saida; tambem insere um bloco de conferencia com require.",
      actions: [
        ["Compilar e executar", function (out) {
          var ok = api.compile();
          out.textContent = ok ? "Compilou sem erros. Executando no console..." : "Compilacao com problemas: veja o console.";
          if (ok) api.run();
        }],
        ["Inserir conferencia", function (out) {
          if (api.insert("    require(1 + 1 == 2, \"conferencia falhou | check failed\");\n    print(\"conferencia ok\");\n"))
            out.textContent = "Conferencia inserida na posicao do cursor.";
        }]] },
    { id: "historico", ico: "H", name: "Historico e versoes", cat: "Arquivos",
      desc: "Salva fotos do arquivo no navegador e restaura qualquer versao guardada.",
      actions: [
        ["Salvar versao", function (out) {
          var all = loadHistory();
          all.unshift({ name: api.getName(), at: new Date().toLocaleString("pt-BR"), code: api.getCode() });
          saveHistory(all.slice(0, 30));
          out.textContent = "Versao salva: " + api.getName() + " (" + all[0].at + "). Total guardado: " + Math.min(all.length, 30) + ".";
        }],
        ["Listar e restaurar", function (out) {
          var all = loadHistory();
          out.innerHTML = "";
          if (!all.length) { out.textContent = "Nenhuma versao salva ainda."; return; }
          all.forEach(function (v, i) {
            var b = document.createElement("button");
            b.type = "button"; b.className = "plg-chip"; b.style.margin = "0 6px 6px 0";
            b.textContent = v.name + " · " + v.at;
            b.addEventListener("click", function () {
              if (api.setCode(v.code)) api.log("[plugin historico] versao restaurada: " + v.name + " (" + v.at + ")");
            });
            out.appendChild(b);
            void i;
          });
        }]] },
    { id: "github", ico: "GH", name: "GitHub", cat: "Projetos",
      desc: "Envia tudo para o GitHub direto pela IDE (API oficial), exporta o projeto em ZIP e prepara o repositorio. O envio real pede confirmacao e o seu token na hora; o token nao e guardado e e apagado do campo ao terminar.",
      extra: '<div class="plg-row"><input class="plg-input" data-gh-owner placeholder="usuario GitHub" autocomplete="off"><input class="plg-input" data-gh-repo placeholder="repositorio" autocomplete="off"></div>' +
             '<div class="plg-row"><input class="plg-input" data-gh-branch placeholder="branch" value="main"><input class="plg-input" data-gh-message placeholder="mensagem do commit" value="Projeto GloFy"></div>' +
             '<input class="plg-input" data-gh-token type="password" placeholder="token do GitHub (nao fica guardado)" autocomplete="off">' +
             '<label style="display:flex;gap:8px;align-items:center;color:#a9a9b6;font-size:13px;margin-top:8px"><input type="checkbox" data-gh-private> repositorio privado (se precisar criar)</label>',
      actions: [
        ["Enviar tudo pro GitHub", function (out, card) { sendToGitHub(out, card); }],
        ["Exportar projeto .zip", function (out) {
          var entries = projectEntries();
          var blob = zipBlob(entries);
          var a = document.createElement("a");
          a.href = URL.createObjectURL(blob); a.download = "projeto-glofy.zip"; a.click();
          setTimeout(function () { URL.revokeObjectURL(a.href); }, 500);
          out.textContent = "Projeto exportado: projeto-glofy.zip com " + entries.length + " arquivos (" +
            entries.map(function (e) { return e.name; }).join(", ") + ").";
        }],
        ["Preparar repositorio", function (out) { out.textContent = githubCommands(); }],
        ["Copiar comandos Git", function (out) { copyText(githubCommands(), out, "Comandos Git"); }],
        ["Baixar README.md", function (out) {
          var readme = projectEntries().filter(function (e) { return e.name === "README.md"; })[0];
          download("README.md", readme.text, "text/markdown");
          out.textContent = "README.md baixado.";
        }]] },
    { id: "acessibilidade", ico: "A", name: "Acessibilidade e leitura", cat: "Aparencia",
      desc: "Fonte maior ou menor e quebra de linha no editor, sem mexer no codigo.",
      actions: [
        ["Fonte +", function () { setFont(1); }],
        ["Fonte -", function () { setFont(-1); }],
        ["Quebra de linha liga/desliga", function (out) {
          var on = api.root.classList.toggle("wrap-on");
          out.textContent = "Quebra de linha " + (on ? "ligada" : "desligada") + ".";
          api.paint();
        }]] },
    { id: "previa", ico: "◧", name: "Previa ao vivo", cat: "Visualizacao",
      desc: "Visualiza o projeto na hora, como uma pagina web ao lado do editor: resultado, estrutura e erros, atualizando ao editar, trocar de arquivo e executar. Larguras de tela cheia, tablet e celular, e abertura da pagina em nova aba.",
      actions: [
        ["Abrir previa ao lado", function (out) {
          if (window.GloFyIDEPreview) { window.GloFyIDEPreview.open(); out.textContent = "Previa aberta ao lado do editor. Edite o codigo e veja a pagina mudar."; }
          else out.textContent = "Previa indisponivel nesta pagina.";
        }],
        ["Atualizar agora", function (out) {
          if (window.GloFyIDEPreview) { window.GloFyIDEPreview.open(); window.GloFyIDEPreview.refresh("plugin"); out.textContent = "Previa atualizada com o arquivo aberto."; }
        }],
        ["Fechar previa", function (out) {
          if (window.GloFyIDEPreview) window.GloFyIDEPreview.close();
          out.textContent = "Previa fechada.";
        }]] },
    { id: "autocompletar", ico: "K", name: "Autocompletar", cat: "Codigo",
      desc: "Sugere palavras da linguagem e nomes ja usados no arquivo; clique para inserir.",
      actions: [["Sugerir", function (out) {
        var words = {};
        (stripCode(api.getCode()).match(/\b[A-Za-z_][\w]{2,}\b/g) || []).forEach(function (w) { words[w] = true; });
        var all = KEYWORDS.concat(Object.keys(words).sort()).filter(function (w, i, arr) { return arr.indexOf(w) === i; });
        out.innerHTML = "";
        all.slice(0, 60).forEach(function (w) {
          var b = document.createElement("button");
          b.type = "button"; b.className = "plg-chip"; b.style.margin = "0 6px 6px 0"; b.textContent = w;
          b.addEventListener("click", function () { api.insert(w); });
          out.appendChild(b);
        });
      }]] }
  ];

  function setTheme(name) {
    if (name === "prata") api.root.removeAttribute("data-ide-theme");
    else api.root.setAttribute("data-ide-theme", name);
    try { localStorage.setItem("glofy-ide-tema", name); } catch (e) {}
    api.log("[plugin temas] tema aplicado: " + name);
  }
  var fontSize = 14;
  try { fontSize = parseInt(localStorage.getItem("glofy-ide-fonte") || "14", 10) || 14; } catch (e) {}
  function applyFont() {
    [api.editor, api.highlight, api.gutter].forEach(function (el) {
      el.style.fontSize = fontSize + "px";
    });
    api.paint();
  }
  function setFont(delta) {
    fontSize = Math.max(11, Math.min(22, fontSize + delta));
    try { localStorage.setItem("glofy-ide-fonte", String(fontSize)); } catch (e) {}
    applyFont();
    api.log("[plugin acessibilidade] fonte do editor: " + fontSize + "px");
  }
  function jumpToLine(line) {
    var lines = api.getCode().split("\n"), pos = 0;
    for (var i = 0; i < line - 1 && i < lines.length; i++) pos += lines[i].length + 1;
    api.editor.focus();
    api.editor.setSelectionRange(pos, pos + (lines[line - 1] || "").length);
    api.editor.scrollTop = Math.max(0, (line - 4) * fontSize * 1.65);
    api.editor.dispatchEvent(new Event("scroll"));
  }
  function loadHistory() {
    try { return JSON.parse(localStorage.getItem("glofy-ide-historico") || "[]"); } catch (e) { return []; }
  }
  function saveHistory(all) {
    try { localStorage.setItem("glofy-ide-historico", JSON.stringify(all)); } catch (e) {}
  }

  /* ---------- painel ---------- */
  function render(filter) {
    var q = (filter || "").toLowerCase();
    var shown = PLUGINS.filter(function (p) {
      return !q || (p.name + " " + p.desc + " " + p.cat).toLowerCase().indexOf(q) >= 0;
    });
    var onCount = PLUGINS.filter(function (p) { return isOn(p.id); }).length;
    host.innerHTML =
      '<input class="plg-search" type="search" placeholder="Buscar plugin..." aria-label="Buscar plugin" value="' + esc(filter || "") + '">' +
      '<p class="plg-count">' + onCount + " de " + PLUGINS.length + " plugins ativos · conjunto completo da GloFy IDE</p>" +
      shown.map(function (p) {
        var on = isOn(p.id);
        return '<article class="plg-card' + (on ? "" : " off") + '" data-plg-card="' + p.id + '">' +
          '<div class="plg-head"><span class="plg-ico">' + p.ico + '</span><div><h5>' + esc(p.name) + "</h5><p>" + esc(p.desc) + "</p>" +
          '<div class="plg-meta">' + esc(p.cat) + " · " + (on ? "ativo" : "desativado") + "</div></div>" +
          '<button type="button" class="plg-switch" role="switch" aria-checked="' + on + '" aria-label="Ativar ou desativar ' + esc(p.name) + '" data-plg-toggle="' + p.id + '"></button></div>' +
          (p.extra || "") +
          '<div class="plg-actions">' + p.actions.map(function (a, i) {
            return '<button type="button" data-plg-action="' + p.id + ":" + i + '"' + (on ? "" : " disabled") + ">" + esc(a[0]) + "</button>";
          }).join("") + "</div>" +
          '<div class="plg-out" data-plg-out="' + p.id + '" aria-live="polite"></div></article>';
      }).join("") +
      (shown.length ? "" : '<p class="plg-count">Nenhum plugin com esse nome.</p>');

    var search = host.querySelector(".plg-search");
    search.addEventListener("input", function () {
      var v = search.value, pos = search.selectionStart;
      render(v);
      var again = host.querySelector(".plg-search");
      again.focus(); again.setSelectionRange(pos, pos);
    });
    host.querySelectorAll("[data-plg-toggle]").forEach(function (sw) {
      sw.addEventListener("click", function () {
        var id = sw.getAttribute("data-plg-toggle");
        enabled[id] = !isOn(id);
        saveEnabled();
        if (!enabled[id] && id === "temas") setTheme("prata");
        if (!enabled[id] && id === "previa" && window.GloFyIDEPreview) window.GloFyIDEPreview.close();
        if (!enabled[id] && id === "acessibilidade") {
          fontSize = 14; applyFont(); api.root.classList.remove("wrap-on");
        }
        api.log("[plugins] " + id + " " + (enabled[id] ? "ativado" : "desativado"));
        render(search.value);
      });
    });
    host.querySelectorAll("[data-plg-action]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var parts = btn.getAttribute("data-plg-action").split(":");
        var plugin = PLUGINS.filter(function (p) { return p.id === parts[0]; })[0];
        var card = host.querySelector('[data-plg-card="' + plugin.id + '"]');
        var out = card.querySelector("[data-plg-out]");
        try {
          plugin.actions[parseInt(parts[1], 10)][1](out, card);
        } catch (err) {
          out.textContent = "[erro do plugin] " + err.message;
        }
      });
    });
  }

  try {
    var tema = localStorage.getItem("glofy-ide-tema");
    if (tema && tema !== "prata" && isOn("temas")) api.root.setAttribute("data-ide-theme", tema);
  } catch (e) {}
  if (fontSize !== 14 && isOn("acessibilidade")) applyFont();
  render("");
  api.log("[plugins] conjunto completo carregado: " + PLUGINS.length + " plugins. Abra o painel Plugins no trilho esquerdo.");
  window.GloFyIDEPlugins = { list: PLUGINS.map(function (p) { return p.id; }), render: render };
})();
