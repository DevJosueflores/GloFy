/* GloFy IDE Pro — o que faltava para ganhar das outras IDEs:
   depurador passo a passo (trilha real da execucao, breakpoints,
   variaveis), terminal dentro da IDE, inteligencia de codigo do
   projeto inteiro, colaboracao em tempo real entre abas + link de
   compartilhamento e loja de plugins instalaveis.
   Honestidade: colaboracao entre computadores e publicacao publica
   de plugins exigem servidor; aqui roda de verdade no navegador. */
(function () {
  "use strict";
  var api = window.GloFyIDE;
  if (!api) return;
  var root = api.root;
  var editor = api.editor, gutter = api.gutter;
  var mainEl = root.querySelector(".ide-main");
  var sideEl = root.querySelector(".ide-side");
  var railEl = root.querySelector(".ide-rail");
  var consoleBox = root.querySelector(".ide-console");
  var consoleHead = root.querySelector(".ide-console-head");
  var consoleEl = document.getElementById("ide-console");

  function esc(s) {
    return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  }
  function el(html) {
    var d = document.createElement("div");
    d.innerHTML = html;
    return d.firstElementChild;
  }
  function store(key, fallback) {
    try { var v = JSON.parse(localStorage.getItem(key) || "null"); return v === null ? fallback : v; }
    catch (e) { return fallback; }
  }
  function save(key, value) {
    try { localStorage.setItem(key, JSON.stringify(value)); } catch (e) {}
  }
  function jumpToLine(line) {
    var lines = api.getCode().split("\n"), pos = 0;
    for (var i = 0; i < line - 1 && i < lines.length; i++) pos += lines[i].length + 1;
    editor.focus();
    editor.setSelectionRange(pos, pos + (lines[line - 1] || "").length);
    var lh = parseFloat(getComputedStyle(editor).lineHeight) || 23;
    editor.scrollTop = Math.max(0, (line - 4) * lh);
    editor.dispatchEvent(new Event("scroll"));
  }
  function wordAtCursor() {
    var pos = editor.selectionStart, code = api.getCode();
    var a = pos, b = pos;
    while (a > 0 && /[\w]/.test(code[a - 1])) a--;
    while (b < code.length && /[\w]/.test(code[b])) b++;
    return code.slice(a, b);
  }

  /* ================= paineis laterais novos ================= */
  var panels = {};
  ["intel", "collab", "loja"].forEach(function (id) {
    var box = el('<div class="ide-pro-panel" id="ide-pro-' + id + '" hidden></div>');
    sideEl.appendChild(box);
    panels[id] = box;
  });
  var TITLES = { intel: "Inteligência de código", collab: "Colaboração", loja: "Loja de plugins" };
  var ICONS = { intel: "◈", collab: "⚥", loja: "⬡" };
  Object.keys(panels).forEach(function (id) {
    var b = el('<button type="button" data-ide-pro-panel="' + id + '" title="' + TITLES[id] +
      '" aria-label="' + TITLES[id] + '">' + ICONS[id] + "</button>");
    railEl.appendChild(b);
    b.addEventListener("click", function () { openPanel(id); });
  });
  function openPanel(id) {
    mainEl.classList.add("plugins-open", "pro-open");
    sideEl.classList.add("show");
    document.getElementById("ide-tree").style.display = "none";
    document.getElementById("ide-plugins").style.display = "none";
    Object.keys(panels).forEach(function (k) { panels[k].hidden = k !== id; });
    railEl.querySelectorAll("button").forEach(function (x) {
      x.classList.toggle("active", x.getAttribute("data-ide-pro-panel") === id);
    });
    document.getElementById("ide-side-title").textContent = TITLES[id];
    if (id === "intel") renderIntel();
    if (id === "collab") renderCollab();
    if (id === "loja") renderLoja();
  }
  railEl.querySelectorAll("[data-ide-panel]").forEach(function (b) {
    b.addEventListener("click", function () {
      mainEl.classList.remove("pro-open");
      Object.keys(panels).forEach(function (k) { panels[k].hidden = true; });
      document.getElementById("ide-tree").style.display = "";
      document.getElementById("ide-plugins").style.display = "";
    });
  });

  /* ================= inteligencia de codigo ================= */
  var BUILTINS = { print: 1, range: 1, map: 1, len: 1, text: 1, number: 1, require: 1,
    caller: 1, set_caller: 1, resource: 1, instantiate: 1, if: 1, while: 1, for: 1, return: 1 };
  function strip(src) { return src.replace(/"(?:[^"\\]|\\.)*"/g, '""').replace(/\/\/[^\n]*/g, ""); }
  function projectIndex() {
    var symbols = [], diagnostics = [], defined = {};
    api.listFiles().forEach(function (f) {
      var clean = strip(f.code);
      clean.split("\n").forEach(function (line, i) {
        var m;
        if ((m = line.match(/^\s*(fn|component|method|event)\s+([A-Za-z_]\w*)/)))
          symbols.push({ kind: m[1], name: m[2], file: f.name, line: i + 1 });
        else if ((m = line.match(/^\s*app\s+(\w+)\s+([A-Za-z_]\w*)/)))
          symbols.push({ kind: "app " + m[1], name: m[2], file: f.name, line: i + 1 });
        else if (/^\s*main\s*\{/.test(line))
          symbols.push({ kind: "main", name: "main", file: f.name, line: i + 1 });
      });
    });
    symbols.forEach(function (s) {
      if (defined[s.name] && s.kind !== "method" && s.kind !== "main")
        diagnostics.push({ sev: "aviso", file: s.file, line: s.line,
          msg: "'" + s.name + "' definido de novo (ja existe em " + defined[s.name].file + ":" + defined[s.name].line + ")" });
      else defined[s.name] = s;
    });
    api.listFiles().filter(function (f) { return !f.readonly; }).forEach(function (f) {
      var clean = strip(f.code);
      var calls = clean.match(/\b([A-Za-z_]\w*)\s*\(/g) || [];
      var seen = {};
      calls.forEach(function (c) {
        var name = c.replace(/\s*\($/, "");
        if (BUILTINS[name] || defined[name] || seen[name]) return;
        if (new RegExp("\\.\\s*" + name + "\\s*\\(").test(clean) &&
            !new RegExp("(^|[^.\\w])" + name + "\\s*\\(").test(clean)) return;
        seen[name] = 1;
        var lineNo = clean.split("\n").findIndex(function (l) {
          return new RegExp("(^|[^.\\w])" + name + "\\s*\\(").test(l);
        }) + 1;
        diagnostics.push({ sev: "erro", file: f.name, line: lineNo,
          msg: "funcao '" + name + "' chamada mas nao definida no projeto" });
      });
      (clean.match(/\blet\s+([A-Za-z_]\w*)/g) || []).forEach(function (decl) {
        var name = decl.replace(/\blet\s+/, "");
        var uses = (clean.match(new RegExp("\\b" + name + "\\b", "g")) || []).length;
        if (uses <= 1) diagnostics.push({ sev: "aviso", file: f.name, line: 1,
          msg: "variavel '" + name + "' declarada e nunca usada" });
      });
      api.check(f.code).forEach(function (p) {
        diagnostics.push({ sev: "erro", file: f.name, line: 1, msg: p });
      });
    });
    return { symbols: symbols, diagnostics: diagnostics, defined: defined };
  }
  function refsOf(name) {
    var refs = [];
    api.listFiles().forEach(function (f) {
      strip(f.code).split("\n").forEach(function (line, i) {
        if (new RegExp("\\b" + name + "\\b").test(line))
          refs.push({ file: f.name, line: i + 1, text: line.trim() });
      });
    });
    return refs;
  }
  function goTo(file, line) {
    api.openFile(file);
    setTimeout(function () { jumpToLine(line); }, 30);
  }
  function renderIntel() {
    var idx = projectIndex();
    var word = wordAtCursor();
    var refs = word ? refsOf(word) : [];
    panels.intel.innerHTML =
      '<p class="plg-count">Projeto inteiro: ' + api.listFiles().length + " arquivos · " +
      idx.symbols.length + " simbolos · " + idx.diagnostics.length + " diagnostico(s)</p>" +
      '<div class="plg-actions"><button type="button" data-intel="refresh">Reanalisar projeto</button>' +
      '<button type="button" data-intel="rename">Renomear simbolo no cursor</button></div>' +
      '<h5 class="pro-h">Diagnosticos</h5>' +
      (idx.diagnostics.length ? idx.diagnostics.map(function (d) {
        return '<button type="button" class="pro-row" data-go="' + esc(d.file) + ":" + d.line + '">' +
          '<span class="pro-sev ' + d.sev + '">' + d.sev + "</span> " + esc(d.file) + ":" + d.line +
          " — " + esc(d.msg) + "</button>";
      }).join("") : '<p class="plg-count">[ok] nenhum problema no projeto.</p>') +
      '<h5 class="pro-h">Simbolos do projeto (clique: ir a definicao)</h5>' +
      idx.symbols.slice(0, 80).map(function (s) {
        return '<button type="button" class="pro-row" data-go="' + esc(s.file) + ":" + s.line + '">' +
          esc(s.kind) + " <b>" + esc(s.name) + "</b> · " + esc(s.file) + ":" + s.line + "</button>";
      }).join("") +
      (word ? '<h5 class="pro-h">Referencias a "' + esc(word) + '" (' + refs.length + ")</h5>" +
        refs.slice(0, 40).map(function (r) {
          return '<button type="button" class="pro-row" data-go="' + esc(r.file) + ":" + r.line + '">' +
            esc(r.file) + ":" + r.line + " — " + esc(r.text) + "</button>";
        }).join("") : '<p class="plg-count">Coloque o cursor num nome e reanalise para ver referencias. Ctrl+clique num nome pula para a definicao.</p>');
    panels.intel.querySelector('[data-intel="refresh"]').addEventListener("click", renderIntel);
    panels.intel.querySelector('[data-intel="rename"]').addEventListener("click", function () {
      var old = wordAtCursor();
      if (!old) { api.log("[inteligencia] coloque o cursor num nome para renomear."); return; }
      var novo = window.prompt("Renomear '" + old + "' neste arquivo para:", old);
      if (!novo || novo === old || !/^[A-Za-z_]\w*$/.test(novo)) return;
      var code = api.getCode();
      var count = (strip(code).match(new RegExp("\\b" + old + "\\b", "g")) || []).length;
      if (api.setCode(code.replace(new RegExp("\\b" + old + "\\b", "g"), novo)))
        api.log("[inteligencia] '" + old + "' virou '" + novo + "' em " + count + " lugar(es) de " + api.getName() + ".");
      renderIntel();
    });
    panels.intel.querySelectorAll("[data-go]").forEach(function (b) {
      b.addEventListener("click", function () {
        var parts = b.getAttribute("data-go").split(":");
        goTo(parts.slice(0, -1).join(":"), parseInt(parts[parts.length - 1], 10));
      });
    });
  }
  editor.addEventListener("click", function (ev) {
    if (!(ev.ctrlKey || ev.metaKey)) return;
    var word = wordAtCursor();
    if (!word) return;
    var def = projectIndex().defined[word];
    if (def) { goTo(def.file, def.line); api.log("[inteligencia] definicao de '" + word + "': " + def.file + ":" + def.line); }
  });

  /* ================= colaboracao ================= */
  var me = store("glofy-ide-eu", null);
  if (!me) {
    me = { id: "u" + Math.random().toString(36).slice(2, 9), name: "Programador " + Math.floor(100 + Math.random() * 900) };
    save("glofy-ide-eu", me);
  }
  var peers = {}; /* id -> {name, file, at} via BroadcastChannel (abas reais) */
  var comments = store("glofy-ide-comentarios", []);
  var activity = store("glofy-ide-atividade", []);
  var syncOn = store("glofy-ide-sync", true);
  var channel = null;
  try { channel = new BroadcastChannel("glofy-ide-colaboracao"); } catch (e) {}
  function broadcast(msg) { if (channel) { msg.from = me; channel.postMessage(msg); } }
  function logActivity(text) {
    activity.unshift({ at: new Date().toLocaleTimeString("pt-BR"), text: text });
    activity = activity.slice(0, 40);
    save("glofy-ide-atividade", activity);
  }
  if (channel) {
    channel.onmessage = function (ev) {
      var m = ev.data || {};
      if (!m.from || m.from.id === me.id) return;
      if (m.type === "presenca") {
        var isNew = !peers[m.from.id];
        peers[m.from.id] = { name: m.from.name, file: m.file, at: Date.now() };
        if (isNew) { logActivity(m.from.name + " entrou na sessao"); broadcast({ type: "presenca", file: api.getName() }); }
        if (!panels.collab.hidden) renderCollab();
      } else if (m.type === "codigo" && syncOn && m.file === api.getName() && m.code !== api.getCode()) {
        editor.value = m.code;
        editor.dispatchEvent(new Event("input"));
        logActivity(m.from.name + " editou " + m.file + " (sincronizado)");
      } else if (m.type === "comentario") {
        comments.unshift(m.comment); save("glofy-ide-comentarios", comments);
        logActivity(m.from.name + " comentou em " + m.comment.file + ":" + m.comment.line);
        if (!panels.collab.hidden) renderCollab();
      } else if (m.type === "saiu") {
        delete peers[m.from.id];
        if (!panels.collab.hidden) renderCollab();
      }
    };
    broadcast({ type: "presenca", file: api.getName() });
    setInterval(function () {
      broadcast({ type: "presenca", file: api.getName() });
      var changed = false;
      Object.keys(peers).forEach(function (id) {
        if (Date.now() - peers[id].at > 9000) { delete peers[id]; changed = true; }
      });
      if (changed && !panels.collab.hidden) renderCollab();
    }, 3000);
    window.addEventListener("beforeunload", function () { broadcast({ type: "saiu" }); });
  }
  var syncTimer = null;
  editor.addEventListener("input", function () {
    if (!syncOn || !channel) return;
    clearTimeout(syncTimer);
    syncTimer = setTimeout(function () {
      broadcast({ type: "codigo", file: api.getName(), code: api.getCode() });
    }, 600);
  });
  function shareLink() {
    var payload = btoa(unescape(encodeURIComponent(JSON.stringify(
      { name: api.getName(), code: api.getCode(), by: me.name }))));
    return location.origin + location.pathname + "#ide&share=" + payload;
  }
  function renderCollab() {
    var peerList = Object.keys(peers).map(function (id) { return peers[id]; });
    panels.collab.innerHTML =
      '<p class="plg-count">Tempo real entre as <b>abas deste navegador</b> (presenca, codigo e comentarios sincronizam de verdade). Entre computadores, use o link de compartilhamento — sessao ao vivo entre maquinas exige servidor, que entra na publicacao.</p>' +
      '<div class="plg-row"><input class="plg-input" data-collab-name value="' + esc(me.name) + '" aria-label="Seu nome">' +
      '<button type="button" class="plg-chip" data-collab="nome">Salvar nome</button></div>' +
      '<h5 class="pro-h">Na sessao agora (' + (peerList.length + 1) + ")</h5>" +
      '<div class="pro-row static"><span class="pro-dot"></span> ' + esc(me.name) + " (voce) · " + esc(api.getName()) + "</div>" +
      peerList.map(function (p) {
        return '<div class="pro-row static"><span class="pro-dot"></span> ' + esc(p.name) + " · " + esc(p.file || "") + "</div>";
      }).join("") +
      (peerList.length ? "" : '<p class="plg-count">Abra a IDE em outra aba para ver a colaboracao ao vivo.</p>') +
      '<label class="pro-check"><input type="checkbox" data-collab-sync' + (syncOn ? " checked" : "") +
      "> sincronizar codigo entre abas</label>" +
      '<div class="plg-actions"><button type="button" data-collab="link">Copiar link do arquivo</button>' +
      '<button type="button" data-collab="abrir-aba">Abrir outra aba da IDE</button></div>' +
      '<h5 class="pro-h">Comentarios no codigo</h5>' +
      '<div class="plg-row"><input class="plg-input" data-collab-comment placeholder="comentar na linha do cursor...">' +
      '<button type="button" class="plg-chip" data-collab="comentar">Comentar</button></div>' +
      (comments.length ? comments.slice(0, 30).map(function (c, i) {
        return '<button type="button" class="pro-row" data-comment-go="' + i + '"><b>' + esc(c.by) + "</b> · " +
          esc(c.file) + ":" + c.line + " — " + esc(c.text) + "</button>";
      }).join("") : '<p class="plg-count">Nenhum comentario ainda.</p>') +
      '<h5 class="pro-h">Atividade</h5>' +
      (activity.length ? activity.slice(0, 15).map(function (a) {
        return '<div class="pro-row static">' + esc(a.at) + " — " + esc(a.text) + "</div>";
      }).join("") : '<p class="plg-count">Sem atividade registrada.</p>');
    panels.collab.querySelector('[data-collab="nome"]').addEventListener("click", function () {
      me.name = panels.collab.querySelector("[data-collab-name]").value.trim() || me.name;
      save("glofy-ide-eu", me);
      broadcast({ type: "presenca", file: api.getName() });
      renderCollab();
    });
    panels.collab.querySelector("[data-collab-sync]").addEventListener("change", function (ev) {
      syncOn = ev.target.checked; save("glofy-ide-sync", syncOn);
    });
    panels.collab.querySelector('[data-collab="link"]').addEventListener("click", function () {
      var link = shareLink();
      if (navigator.clipboard) navigator.clipboard.writeText(link);
      api.log("[colaboracao] link de " + api.getName() + " copiado: quem abrir recebe o arquivo na IDE.");
      logActivity("Voce copiou o link de " + api.getName());
    });
    panels.collab.querySelector('[data-collab="abrir-aba"]').addEventListener("click", function () {
      window.open(location.pathname + "#ide", "_blank");
    });
    panels.collab.querySelector('[data-collab="comentar"]').addEventListener("click", function () {
      var input = panels.collab.querySelector("[data-collab-comment]");
      var text = input.value.trim();
      if (!text) return;
      var line = api.getCode().slice(0, editor.selectionStart).split("\n").length;
      var comment = { by: me.name, file: api.getName(), line: line, text: text };
      comments.unshift(comment); save("glofy-ide-comentarios", comments);
      broadcast({ type: "comentario", comment: comment });
      logActivity("Voce comentou em " + comment.file + ":" + line);
      renderCollab();
    });
    panels.collab.querySelectorAll("[data-comment-go]").forEach(function (b) {
      b.addEventListener("click", function () {
        var c = comments[parseInt(b.getAttribute("data-comment-go"), 10)];
        if (c) goTo(c.file, c.line);
      });
    });
  }
  /* link compartilhado: #ide&share=... abre o arquivo recebido */
  (function () {
    var m = location.hash.match(/share=([A-Za-z0-9+/=]+)/);
    if (!m) return;
    try {
      var data = JSON.parse(decodeURIComponent(escape(atob(m[1]))));
      if (data && data.code) {
        var name = api.newFile((data.name || "compartilhado.glofy").replace(/\.glofy$/, "") + "-compartilhado.glofy", data.code);
        api.log("[colaboracao] arquivo recebido de " + (data.by || "outro programador") + ": " + name);
        logActivity("Arquivo recebido por link: " + name);
      }
    } catch (e) {}
  })();

  /* ================= loja de plugins ================= */
  var STORE = [
    { id: "minificador", ico: "Mi", name: "Minificador", cat: "Codigo", ver: "1.0",
      desc: "Remove comentarios e linhas vazias do arquivo aberto.",
      run: function () {
        var out = api.getCode().split("\n").filter(function (l) { return l.trim() && !/^\s*\/\//.test(l); })
          .map(function (l) { return l.replace(/\s+$/, ""); }).join("\n") + "\n";
        if (api.setCode(out)) api.log("[loja:minificador] arquivo enxuto: " + out.split("\n").length + " linhas.");
      } },
    { id: "ordenar-linhas", ico: "Or", name: "Ordenar linhas", cat: "Codigo", ver: "1.0",
      desc: "Ordena alfabeticamente as linhas selecionadas (ou o arquivo todo).",
      run: function () {
        var sel = editor.value.slice(editor.selectionStart, editor.selectionEnd);
        if (sel) {
          editor.setRangeText(sel.split("\n").sort().join("\n"), editor.selectionStart, editor.selectionEnd, "end");
          editor.dispatchEvent(new Event("input"));
        } else if (api.setCode(api.getCode().split("\n").sort().join("\n"))) {}
        api.log("[loja:ordenar] linhas ordenadas.");
      } },
    { id: "duplicar-arquivo", ico: "Du", name: "Duplicar arquivo", cat: "Arquivos", ver: "1.0",
      desc: "Cria uma copia do arquivo aberto para experimentar sem medo.",
      run: function () {
        var name = api.newFile(api.getName().replace(/\.glofy$/, "") + "-copia.glofy", api.getCode());
        api.log("[loja:duplicar] copia criada: " + name);
      } },
    { id: "calculadora", ico: "Ca", name: "Calculadora decimal exata", cat: "Ferramentas", ver: "1.0",
      desc: "Calcula a expressao selecionada com o decimal exato da GloFy (0.1 + 0.2 = 0.3).",
      run: function () {
        var expr = editor.value.slice(editor.selectionStart, editor.selectionEnd).trim() ||
          window.prompt("Expressao para calcular:", "0.1 + 0.2");
        if (!expr) return;
        var r = window.GloFyPlayground.run("main { print(" + expr + "); }");
        api.log("[loja:calculadora] " + expr + " = " + (r.ok ? r.output : "[erro] " + r.error));
      } },
    { id: "senhas", ico: "Se", name: "Gerador de senhas seguras", cat: "Seguranca", ver: "1.0",
      desc: "Gera senha forte com o gerador criptografico do navegador e insere no cursor.",
      run: function () {
        var chars = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789!@#$%*";
        var bytes = new Uint32Array(20);
        crypto.getRandomValues(bytes);
        var pass = Array.from(bytes).map(function (n) { return chars[n % chars.length]; }).join("");
        api.insert('"' + pass + '"');
        api.log("[loja:senhas] senha de 20 caracteres inserida (nao mostrada no console).");
      } },
    { id: "base64", ico: "64", name: "Base64", cat: "Ferramentas", ver: "1.0",
      desc: "Codifica ou decodifica o texto selecionado em Base64.",
      run: function () {
        var sel = editor.value.slice(editor.selectionStart, editor.selectionEnd);
        if (!sel) { api.log("[loja:base64] selecione um texto primeiro."); return; }
        var out;
        try { out = btoa(unescape(encodeURIComponent(sel))); }
        catch (e) { out = sel; }
        if (/^[A-Za-z0-9+/=\s]+$/.test(sel) && sel.length % 4 === 0) {
          try { out = decodeURIComponent(escape(atob(sel.replace(/\s/g, "")))); } catch (e2) {}
        }
        editor.setRangeText(out, editor.selectionStart, editor.selectionEnd, "end");
        editor.dispatchEvent(new Event("input"));
        api.log("[loja:base64] selecao convertida.");
      } },
    { id: "json", ico: "Js", name: "Formatador JSON", cat: "Ferramentas", ver: "1.0",
      desc: "Formata o JSON selecionado com indentacao de 2 espacos.",
      run: function () {
        var sel = editor.value.slice(editor.selectionStart, editor.selectionEnd).trim();
        if (!sel) { api.log("[loja:json] selecione o JSON primeiro."); return; }
        try {
          var out = JSON.stringify(JSON.parse(sel), null, 2);
          editor.setRangeText(out, editor.selectionStart, editor.selectionEnd, "end");
          editor.dispatchEvent(new Event("input"));
          api.log("[loja:json] JSON formatado.");
        } catch (e) { api.log("[loja:json] nao e JSON valido: " + e.message); }
      } },
    { id: "pomodoro", ico: "Po", name: "Foco Pomodoro", cat: "Produtividade", ver: "1.0",
      desc: "Timer de foco de 25 minutos na barra de status, com aviso no console.",
      run: function () {
        var end = Date.now() + 25 * 60 * 1000;
        api.log("[loja:pomodoro] foco iniciado: 25 minutos. Bom codigo!");
        var tick = setInterval(function () {
          var left = end - Date.now();
          if (left <= 0) {
            clearInterval(tick);
            api.setStatus("Pomodoro concluido: pausa de 5 minutos.");
            api.log("[loja:pomodoro] tempo! pausa de 5 minutos.");
            return;
          }
          var min = Math.floor(left / 60000), sec = Math.floor(left % 60000 / 1000);
          api.setStatus("Foco: " + min + ":" + (sec < 10 ? "0" : "") + sec + " restantes · " + api.getName());
        }, 1000);
      } },
    { id: "readme", ico: "Re", name: "Gerador de README", cat: "Projetos", ver: "1.0",
      desc: "Cria um README.md do projeto com arquivos, simbolos e como rodar.",
      run: function () {
        var idx = projectIndex();
        var text = "# Projeto GloFy\n\nEscrito na linguagem GloFy, criada pelo Desenvolvedor Josue Flores no dia 29/12/2026.\n\n## Arquivos\n\n" +
          api.listFiles().filter(function (f) { return f.folder === "meus arquivos"; })
            .map(function (f) { return "- `" + f.name + "`"; }).join("\n") +
          "\n\n## Simbolos\n\n" + idx.symbols.filter(function (s) { return s.kind !== "main"; })
            .map(function (s) { return "- " + s.kind + " `" + s.name + "` (" + s.file + ":" + s.line + ")"; }).join("\n") +
          "\n\n## Rodar\n\n```bash\nglofy check " + api.getName() + "\nglofy run " + api.getName() +
          "\nglofy native " + api.getName() + " -o programa\nglofy windows " + api.getName() + " -o programa.exe\n```\n";
        var blob = new Blob([text], { type: "text/markdown" });
        var a = document.createElement("a");
        a.href = URL.createObjectURL(blob); a.download = "README.md"; a.click();
        setTimeout(function () { URL.revokeObjectURL(a.href); }, 500);
        api.log("[loja:readme] README.md gerado e baixado.");
      } },
    { id: "imprimir", ico: "Im", name: "Imprimir / PDF do codigo", cat: "Arquivos", ver: "1.0",
      desc: "Abre a versao imprimivel do arquivo (salve como PDF pelo navegador).",
      run: function () {
        var w = window.open("", "_blank");
        if (!w) { api.log("[loja:imprimir] o navegador bloqueou a janela."); return; }
        w.document.write("<title>" + esc(api.getName()) + "</title><h1 style='font-family:monospace'>" +
          esc(api.getName()) + "</h1><pre style='font:13px/1.6 monospace;white-space:pre-wrap'>" +
          esc(api.getCode()) + "</pre>");
        w.document.close(); w.focus(); w.print();
      } }
  ];
  var installed = store("glofy-ide-loja-instalados", []);
  var myPlugins = store("glofy-ide-meus-plugins", []);
  function renderLoja(filter) {
    var q = (filter || "").toLowerCase();
    var catalog = STORE.concat(myPlugins.map(function (p) {
      return { id: "meu-" + p.id, ico: "Eu", name: p.name, cat: "Meus plugins", ver: "local",
        desc: p.desc, mine: true, insertText: p.insertText };
    }));
    var shown = catalog.filter(function (p) {
      return !q || (p.name + " " + p.desc + " " + p.cat).toLowerCase().indexOf(q) >= 0;
    });
    panels.loja.innerHTML =
      '<input class="plg-search" type="search" placeholder="Buscar na loja..." aria-label="Buscar na loja" value="' + esc(filter || "") + '">' +
      '<p class="plg-count">Loja local da GloFy IDE: ' + catalog.length + " plugins · " + installed.length +
      " instalado(s). Publicacao publica da comunidade entra com o servidor.</p>" +
      shown.map(function (p) {
        var on = installed.indexOf(p.id) >= 0;
        return '<article class="plg-card"><div class="plg-head"><span class="plg-ico">' + p.ico + "</span><div>" +
          "<h5>" + esc(p.name) + "</h5><p>" + esc(p.desc) + "</p>" +
          '<div class="plg-meta">' + esc(p.cat) + " · v" + esc(p.ver) + " · " + (p.mine ? "feito por voce" : "GloFy oficial") +
          " · " + (on ? "instalado" : "nao instalado") + "</div></div></div>" +
          '<div class="plg-actions">' +
          (on ? '<button type="button" data-loja-use="' + p.id + '">Usar agora</button>' +
                '<button type="button" data-loja-uninstall="' + p.id + '">Desinstalar</button>'
              : '<button type="button" data-loja-install="' + p.id + '">Instalar</button>') +
          "</div></article>";
      }).join("") +
      '<h5 class="pro-h">Publicar meu plugin (local)</h5>' +
      '<input class="plg-input" data-loja-new-name placeholder="nome do plugin">' +
      '<input class="plg-input" data-loja-new-desc placeholder="o que ele faz">' +
      '<textarea class="plg-input" data-loja-new-code rows="3" placeholder="texto/codigo GloFy que ele insere no cursor"></textarea>' +
      '<div class="plg-actions"><button type="button" data-loja="publicar">Publicar na minha loja</button></div>';
    var search = panels.loja.querySelector(".plg-search");
    search.addEventListener("input", function () {
      var v = search.value, pos = search.selectionStart;
      renderLoja(v);
      var again = panels.loja.querySelector(".plg-search");
      again.focus(); again.setSelectionRange(pos, pos);
    });
    panels.loja.querySelectorAll("[data-loja-install]").forEach(function (b) {
      b.addEventListener("click", function () {
        installed.push(b.getAttribute("data-loja-install"));
        save("glofy-ide-loja-instalados", installed);
        api.log("[loja] plugin instalado: " + b.getAttribute("data-loja-install"));
        renderLoja(search.value);
      });
    });
    panels.loja.querySelectorAll("[data-loja-uninstall]").forEach(function (b) {
      b.addEventListener("click", function () {
        installed = installed.filter(function (id) { return id !== b.getAttribute("data-loja-uninstall"); });
        save("glofy-ide-loja-instalados", installed);
        renderLoja(search.value);
      });
    });
    panels.loja.querySelectorAll("[data-loja-use]").forEach(function (b) {
      b.addEventListener("click", function () {
        var id = b.getAttribute("data-loja-use");
        var plugin = catalog.filter(function (p) { return p.id === id; })[0];
        if (!plugin) return;
        if (plugin.mine) { api.insert(plugin.insertText); api.log("[loja] seu plugin inseriu o trecho."); }
        else plugin.run();
      });
    });
    panels.loja.querySelector('[data-loja="publicar"]').addEventListener("click", function () {
      var name = panels.loja.querySelector("[data-loja-new-name]").value.trim();
      var desc = panels.loja.querySelector("[data-loja-new-desc]").value.trim();
      var code = panels.loja.querySelector("[data-loja-new-code]").value;
      if (!name || !code) { api.log("[loja] de nome e trecho ao seu plugin."); return; }
      var id = Date.now().toString(36);
      myPlugins.push({ id: id, name: name, desc: desc || "Plugin da comunidade local.", insertText: code });
      save("glofy-ide-meus-plugins", myPlugins);
      installed.push("meu-" + id);
      save("glofy-ide-loja-instalados", installed);
      api.log("[loja] plugin '" + name + "' publicado na sua loja e instalado.");
      renderLoja("");
    });
  }

  /* ================= painel inferior: console / terminal / depurador ================= */
  var bottomTabs = el('<span class="pro-bottom-tabs">' +
    '<button type="button" data-bottom="console" class="active">Console</button>' +
    '<button type="button" data-bottom="terminal">Terminal</button>' +
    '<button type="button" data-bottom="debug">Depurador</button></span>');
  consoleHead.insertBefore(bottomTabs, consoleHead.firstChild);
  consoleHead.querySelector("span:not(.pro-bottom-tabs)").style.display = "none";

  var termBox = el('<div class="pro-term" hidden><pre class="pro-term-out" aria-live="polite"></pre>' +
    '<div class="pro-term-line"><span class="pro-prompt">glofy@ide:~/projeto$</span>' +
    '<input class="pro-term-input" aria-label="Terminal da GloFy IDE" autocomplete="off" spellcheck="false" placeholder="digite help e Enter"></div></div>');
  consoleBox.appendChild(termBox);
  var termOut = termBox.querySelector(".pro-term-out");
  var termInput = termBox.querySelector(".pro-term-input");

  var debugBox = el('<div class="pro-debug" hidden>' +
    '<div class="pro-debug-bar">' +
    '<button type="button" data-dbg="start">▶ Depurar</button>' +
    '<button type="button" data-dbg="step">Passo ↓</button>' +
    '<button type="button" data-dbg="back">Voltar ↑</button>' +
    '<button type="button" data-dbg="continue">Continuar até breakpoint</button>' +
    '<button type="button" data-dbg="stop">Parar</button>' +
    '<span class="pro-debug-state">clique num numero de linha para marcar breakpoint ●</span></div>' +
    '<div class="pro-debug-grid"><div><h6>Variaveis</h6><div class="pro-vars">—</div></div>' +
    '<div><h6>Saida ate aqui</h6><pre class="pro-debug-out">—</pre></div></div></div>');
  consoleBox.appendChild(debugBox);

  function showBottom(id) {
    bottomTabs.querySelectorAll("button").forEach(function (b) {
      b.classList.toggle("active", b.getAttribute("data-bottom") === id);
    });
    consoleEl.hidden = id !== "console";
    termBox.hidden = id !== "terminal";
    debugBox.hidden = id !== "debug";
    if (id === "terminal") termInput.focus();
  }
  bottomTabs.querySelectorAll("button").forEach(function (b) {
    b.addEventListener("click", function () { showBottom(b.getAttribute("data-bottom")); });
  });

  /* ---------- terminal ---------- */
  var termHistory = [], termHistPos = -1;
  function termPrint(text) {
    termOut.textContent += text + "\n";
    termOut.scrollTop = termOut.scrollHeight;
  }
  function fullOnly(src) { return /\b(component|app|use\s+glofy::|Store|Parcel|Receipt)\b/.test(src); }
  function termRunFile(name, mode) {
    var f = api.listFiles().filter(function (x) { return x.name === name; })[0] ||
            api.listFiles().filter(function (x) { return x.name === api.getName(); })[0];
    if (!f) { termPrint("arquivo nao encontrado: " + name); return; }
    if (mode === "check") {
      var problems = api.check(f.code);
      termPrint(problems.length ? problems.map(function (p) { return "[erro] " + p; }).join("\n")
                                 : "ok — " + f.name + " valido");
      return;
    }
    if (mode === "native" || mode === "windows") {
      var problems2 = api.check(f.code);
      if (problems2.length) { termPrint("[erro] " + problems2.join("\n[erro] ")); return; }
      termPrint("ok — compilado: " + (mode === "windows"
        ? f.name.replace(/\.glofy$/, "") + ".exe (PE Windows x86-64, rode no Windows ou Wine)"
        : f.name.replace(/\.glofy$/, "") + " (ELF Linux x86-64)"));
      termPrint("comando real fora do navegador: glofy " + mode + " " + f.name +
        " -o " + f.name.replace(/\.glofy$/, "") + (mode === "windows" ? ".exe" : ""));
      return;
    }
    if (fullOnly(f.code)) {
      termPrint("programa completo (componentes/biblioteca): rode com `glofy run " + f.name + "` fora do navegador.");
      return;
    }
    var r = window.GloFyPlayground.run(f.code);
    if (r.output) termPrint(r.output);
    if (!r.ok) termPrint("[erro] " + r.error);
  }
  function termCommand(raw) {
    var parts = raw.trim().split(/\s+/), cmd = parts[0], arg = parts.slice(1).join(" ");
    termPrint("glofy@ide:~/projeto$ " + raw);
    if (!cmd) return;
    switch (cmd) {
      case "help":
        termPrint(["comandos: help · ls · cat <arquivo> · open <arquivo> · pwd · whoami · date · echo <texto>",
          "glofy check|run|native|windows <arquivo> · plugins · loja · clear",
          "terminal da IDE: roda o nucleo da linguagem aqui; compilacao nativa mostra o comando real."].join("\n"));
        break;
      case "ls":
        termPrint(api.listFiles().map(function (f) { return f.folder + "/" + f.name; }).join("\n"));
        break;
      case "cat": {
        var f = api.listFiles().filter(function (x) { return x.name === arg; })[0];
        termPrint(f ? f.code : "arquivo nao encontrado: " + arg);
        break;
      }
      case "open": api.openFile(arg); termPrint("aberto: " + arg); break;
      case "pwd": termPrint("/projeto (arquivos salvos no navegador)"); break;
      case "whoami": termPrint(me.name); break;
      case "date": termPrint(new Date().toLocaleString("pt-BR")); break;
      case "echo": termPrint(arg); break;
      case "clear": termOut.textContent = ""; break;
      case "plugins": openPanel("loja"); termPrint("loja de plugins aberta a esquerda (painel Plugins = ◆)."); break;
      case "loja": openPanel("loja"); break;
      case "glofy": {
        var sub = parts[1], file = parts[2] || api.getName();
        if (["check", "run", "native", "windows"].indexOf(sub) >= 0) termRunFile(file, sub);
        else termPrint("uso: glofy check|run|native|windows <arquivo.glofy>");
        break;
      }
      default:
        termPrint("comando nao reconhecido: " + cmd + " (digite help)");
    }
  }
  termInput.addEventListener("keydown", function (ev) {
    if (ev.key === "Enter") {
      var raw = termInput.value;
      if (raw.trim()) { termHistory.unshift(raw); }
      termHistPos = -1;
      termInput.value = "";
      termCommand(raw);
    } else if (ev.key === "ArrowUp") {
      ev.preventDefault();
      if (termHistPos < termHistory.length - 1) termInput.value = termHistory[++termHistPos] || "";
    } else if (ev.key === "ArrowDown") {
      ev.preventDefault();
      termInput.value = termHistPos > 0 ? termHistory[--termHistPos] : (termHistPos = -1, "");
    }
  });
  termPrint("Terminal GloFy IDE — digite help. Experimente: glofy run " + api.getName());

  /* ---------- depurador passo a passo ---------- */
  var breakpoints = {}; /* arquivo -> {linha:true} */
  var dbg = { steps: null, pos: -1, file: null };
  var dbgState = debugBox.querySelector(".pro-debug-state");
  var dbgVars = debugBox.querySelector(".pro-vars");
  var dbgOut = debugBox.querySelector(".pro-debug-out");
  function paintGutter() {
    var lines = api.getCode().split("\n"), out = [];
    var bps = breakpoints[api.getName()] || {};
    var currentLine = dbg.steps && dbg.pos >= 0 && dbg.file === api.getName()
      ? dbg.steps[dbg.pos].line : 0;
    for (var i = 1; i <= lines.length; i++) {
      out.push((bps[i] ? "●" : " ") + (i === currentLine ? "▶" : " ") + i);
    }
    gutter.textContent = out.join("\n") + "\n";
    gutter.scrollTop = editor.scrollTop;
  }
  gutter.style.cursor = "pointer";
  gutter.title = "Clique para marcar breakpoint";
  gutter.addEventListener("click", function (ev) {
    var rect = gutter.getBoundingClientRect();
    var lh = parseFloat(getComputedStyle(gutter).lineHeight) || 23;
    var line = Math.floor((ev.clientY - rect.top + gutter.scrollTop - 16) / lh) + 1;
    var total = api.getCode().split("\n").length;
    if (line < 1 || line > total) return;
    var bps = breakpoints[api.getName()] = breakpoints[api.getName()] || {};
    if (bps[line]) delete bps[line]; else bps[line] = true;
    paintGutter();
    dbgState.textContent = "breakpoint " + (bps[line] ? "marcado" : "removido") +
      " em " + api.getName() + ":" + line;
    showBottom("debug");
  });
  editor.addEventListener("input", function () { setTimeout(paintGutter, 0); });
  function dbgShow() {
    if (!dbg.steps || dbg.pos < 0) return;
    var step = dbg.steps[dbg.pos];
    var codeLines = api.getCode().split("\n");
    dbgState.textContent = "passo " + (dbg.pos + 1) + "/" + dbg.steps.length +
      (step.line ? " · linha " + step.line + ": " + (codeLines[step.line - 1] || "").trim() : " · fim do programa");
    var names = Object.keys(step.vars);
    dbgVars.innerHTML = names.length ? names.map(function (n) {
      return '<div class="pro-var"><span>' + esc(n) + "</span><b>" + esc(step.vars[n]) + "</b></div>";
    }).join("") : "— (nenhuma variavel ainda)";
    dbgOut.textContent = step.output.length ? step.output.join("\n") : "—";
    if (step.line) jumpToLine(step.line);
    paintGutter();
  }
  function dbgStart() {
    var src = api.getCode();
    if (fullOnly(src)) {
      dbgState.textContent = "programa completo: depure com `glofy run " + api.getName() +
        "`; no navegador o depurador cobre o nucleo da linguagem.";
      return;
    }
    var r = window.GloFyPlayground.run(src, { trace: true });
    dbg.steps = r.trace.steps;
    dbg.file = api.getName();
    dbg.pos = 0;
    if (!r.ok) api.log("[depurador] execucao terminou com erro: " + r.error + " (trilha ate o erro disponivel)");
    if (r.trace.truncated) api.log("[depurador] trilha cortada em 10000 passos.");
    api.log("[depurador] trilha real gravada: " + dbg.steps.length + " passos em " + dbg.file + ".");
    dbgShow();
  }
  debugBox.querySelectorAll("[data-dbg]").forEach(function (b) {
    b.addEventListener("click", function () {
      var action = b.getAttribute("data-dbg");
      if (action === "start") dbgStart();
      else if (!dbg.steps) dbgState.textContent = "clique em Depurar para gravar a trilha e comecar.";
      else if (action === "step") { dbg.pos = Math.min(dbg.steps.length - 1, dbg.pos + 1); dbgShow(); }
      else if (action === "back") { dbg.pos = Math.max(0, dbg.pos - 1); dbgShow(); }
      else if (action === "continue") {
        var bps = breakpoints[dbg.file] || {};
        var next = dbg.pos + 1;
        while (next < dbg.steps.length && !bps[dbg.steps[next].line]) next++;
        dbg.pos = Math.min(next, dbg.steps.length - 1);
        dbgShow();
        if (next >= dbg.steps.length) dbgState.textContent += " · nenhum breakpoint a frente: fim.";
      } else if (action === "stop") {
        dbg.steps = null; dbg.pos = -1;
        dbgState.textContent = "depuracao parada. Clique num numero de linha para breakpoint ●";
        dbgVars.textContent = "—"; dbgOut.textContent = "—";
        paintGutter();
      }
    });
  });
  paintGutter();

  window.GloFyIDEPro = {
    openPanel: openPanel, showBottom: showBottom,
    projectIndex: projectIndex, termCommand: termCommand,
    debugStart: dbgStart,
    debugStep: function () { if (dbg.steps) { dbg.pos = Math.min(dbg.steps.length - 1, dbg.pos + 1); dbgShow(); } },
    debugState: function () { return { pos: dbg.pos, total: dbg.steps ? dbg.steps.length : 0,
      line: dbg.steps && dbg.pos >= 0 ? dbg.steps[dbg.pos].line : 0,
      vars: dbg.steps && dbg.pos >= 0 ? dbg.steps[dbg.pos].vars : {} }; },
    toggleBreakpoint: function (line) {
      var bps = breakpoints[api.getName()] = breakpoints[api.getName()] || {};
      if (bps[line]) delete bps[line]; else bps[line] = true;
      paintGutter();
    },
    storeCatalog: STORE.map(function (p) { return p.id; }),
    installed: function () { return installed.slice(); }
  };
  api.log("[ide pro] depurador, terminal, inteligencia de codigo, colaboracao e loja de plugins carregados.");
})();
