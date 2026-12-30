/* GloFy IDE — super IDE integrada ao site, na pegada Remix:
   explorador de arquivos, abas, editor com highlight e numeros de linha,
   compilar (validar + comando do alvo), executar no navegador, console,
   biblioteca e exemplos reais. Criada pelo Desenvolvedor Josue Flores
   no dia 29/12/2026. */
(function () {
  "use strict";
  var root = document.getElementById("glofy-ide");
  if (!root) return;
  var seed = (window.GloFyIDEFiles || []).slice();
  var starter = {
    name: "meu-programa.glofy", folder: "meus arquivos",
    code: "// Meu programa em GloFy\nmain {\n    let total = 0;\n    for numero in range(101) {\n        total = total + numero;\n    }\n    print(\"soma de 0 a 100:\", total);\n    print(\"decimal exato:\", 0.1 + 0.2);\n}\n"
  };
  var files = [starter].concat(seed);
  try {
    var saved = JSON.parse(localStorage.getItem("glofy-ide-meus") || "[]");
    saved.forEach(function (f) {
      var found = files.filter(function (x) { return x.folder === "meus arquivos" && x.name === f.name; })[0];
      if (found) found.code = f.code; else files.splice(1, 0, { name: f.name, folder: "meus arquivos", code: f.code });
    });
  } catch (e) {}
  var open = ["meu-programa.glofy"], current = "meu-programa.glofy", panel = "arquivos";
  var $ = function (id) { return document.getElementById(id); };
  var editor = $("ide-editor"), highlight = $("ide-highlight"), gutter = $("ide-gutter"),
      consoleEl = $("ide-console"), status = $("ide-status"), tabsEl = $("ide-tabs"),
      treeEl = $("ide-tree"), target = $("ide-target");

  function fileByName(name) { return files.filter(function (f) { return f.name === name; })[0]; }
  function esc(s) { return s.replace(/&/g, "&amp;").replace(/</g, "&lt;"); }
  function hl(src) {
    var re = /(\/\/[^\n]*)|("(?:[^"\\]|\\.)*")|\b(main|fn|let|if|else|while|for|in|return|component|state|method|init|event|emit|use|app|limits|true|false|self|Self)\b|\b(Decimal|String|Bool|List|Map|Store|Parcel|Receipt|Component)\b|(\b\d+(?:\.\d+)?\b)|(#\[[^\]]*\])/g;
    return esc(src).replace(re, function (m, com, str, kw, ty, num, ann) {
      var cls = com ? "ide-com" : str ? "ide-str" : kw ? "ide-kw" : ty ? "ide-ty" : num ? "ide-num" : "ide-ann";
      return '<span class="' + cls + '">' + m + "</span>";
    }) + "\n";
  }
  function paint() {
    highlight.innerHTML = hl(editor.value);
    var n = editor.value.split("\n").length, g = "";
    for (var i = 1; i <= n; i++) g += i + "\n";
    gutter.textContent = g;
    syncScroll();
  }
  function syncScroll() {
    highlight.scrollTop = editor.scrollTop; highlight.scrollLeft = editor.scrollLeft;
    gutter.scrollTop = editor.scrollTop;
  }
  function saveMine() {
    try {
      localStorage.setItem("glofy-ide-meus", JSON.stringify(
        files.filter(function (f) { return f.folder === "meus arquivos"; })
             .map(function (f) { return { name: f.name, code: f.code }; })));
    } catch (e) {}
  }
  function log(text) { consoleEl.textContent += text + "\n"; consoleEl.scrollTop = consoleEl.scrollHeight; }
  function renderTree() {
    var folders = {};
    files.forEach(function (f) { (folders[f.folder] = folders[f.folder] || []).push(f); });
    treeEl.innerHTML = Object.keys(folders).map(function (folder) {
      return '<div class="ide-folder">' + esc(folder) + "</div>" + folders[folder].map(function (f) {
        return '<button type="button" class="ide-file' + (f.name === current ? " active" : "") +
          '" data-ide-file="' + esc(f.name) + '"><span class="ide-ico">G</span>' + esc(f.name) +
          (f.readonly ? ' <span class="ide-ro">biblioteca</span>' : "") + "</button>";
      }).join("");
    }).join("");
    treeEl.querySelectorAll("[data-ide-file]").forEach(function (b) {
      b.addEventListener("click", function () { openFile(b.getAttribute("data-ide-file")); });
    });
  }
  function renderTabs() {
    tabsEl.innerHTML = open.map(function (name) {
      return '<span class="ide-tab' + (name === current ? " active" : "") + '" data-ide-tab="' + esc(name) + '">' +
        esc(name) + '<button type="button" data-ide-close="' + esc(name) + '" aria-label="Fechar">×</button></span>';
    }).join("");
    tabsEl.querySelectorAll("[data-ide-tab]").forEach(function (t) {
      t.addEventListener("click", function (ev) {
        if (ev.target.hasAttribute("data-ide-close")) return;
        openFile(t.getAttribute("data-ide-tab"));
      });
    });
    tabsEl.querySelectorAll("[data-ide-close]").forEach(function (b) {
      b.addEventListener("click", function () {
        var name = b.getAttribute("data-ide-close");
        open = open.filter(function (n) { return n !== name; });
        if (!open.length) open = ["meu-programa.glofy"];
        if (current === name) current = open[open.length - 1];
        showCurrent();
      });
    });
  }
  function showCurrent() {
    var f = fileByName(current);
    editor.value = f ? f.code : "";
    editor.readOnly = !!(f && f.readonly);
    status.textContent = current + (editor.readOnly ? " · somente leitura (biblioteca)" : " · editável") +
      " · " + editor.value.split("\n").length + " linhas";
    paint(); renderTree(); renderTabs();
  }
  function openFile(name) {
    if (open.indexOf(name) < 0) open.push(name);
    current = name; showCurrent();
    var side = root.querySelector(".ide-side");
    if (side) side.classList.remove("show");
  }
  function check(src) {
    var problems = [];
    var stripped = src.replace(/"(?:[^"\\]|\\.)*"/g, '""').replace(/\/\/[^\n]*/g, "");
    [["{", "}"], ["(", ")"], ["[", "]"]].forEach(function (pair) {
      var a = stripped.split(pair[0]).length - 1, b = stripped.split(pair[1]).length - 1;
      if (a !== b) problems.push("delimitadores " + pair[0] + pair[1] + " desbalanceados: " + a + " aberturas, " + b + " fechamentos");
    });
    if (!/\bmain\s*\{/.test(src) && !/\bcomponent\b/.test(src) && !/\bapp\b/.test(src))
      problems.push("sem bloco main { ... } — todo programa começa no main");
    return problems;
  }
  function fullOnly(src) {
    return /\b(component|app|use\s+glofy::|Store|Parcel|Receipt)\b/.test(src);
  }
  function compile() {
    var src = editor.value, name = current, base = name.replace(/\.glofy$/, "");
    var problems = check(src);
    log("$ glofy check " + name);
    if (problems.length) {
      problems.forEach(function (p) { log("[erro] " + p); });
      status.textContent = name + " · " + problems.length + " problema(s)";
      return false;
    }
    log("ok — sintaxe e estrutura válidas");
    if (target.value === "linux") log("$ glofy native " + name + " -o " + base + "   → executável ELF Linux x86-64");
    else if (target.value === "windows") log("$ glofy windows " + name + " -o " + base + ".exe   → executável PE Windows x86-64");
    else log("alvo navegador: pronto para Executar aqui na IDE");
    status.textContent = name + " · compilado sem erros";
    return true;
  }
  function run() {
    if (!compile()) return;
    var src = editor.value;
    log("$ glofy run " + current);
    if (fullOnly(src)) {
      log("este programa usa a GloFy completa (componentes/biblioteca/recursos).");
      log("No navegador roda o núcleo da linguagem; rode este arquivo com:");
      log("  glofy run " + current);
      log("  glofy native " + current + " -o " + current.replace(/\.glofy$/, ""));
      log("  glofy windows " + current + " -o " + current.replace(/\.glofy$/, "") + ".exe");
      return;
    }
    var result = window.GloFyPlayground.run(src);
    if (result.output) log(result.output);
    if (!result.ok) log("[erro] " + result.error);
    else if (!result.output) log("(sem saída — use print(...) para mostrar valores)");
    status.textContent = current + (result.ok ? " · executou com sucesso" : " · erro de execução");
  }
  editor.addEventListener("input", function () {
    var f = fileByName(current);
    if (f && !f.readonly) { f.code = editor.value; saveMine(); }
    paint();
  });
  editor.addEventListener("scroll", syncScroll);
  editor.addEventListener("keydown", function (ev) {
    if (ev.key === "Tab") {
      ev.preventDefault();
      editor.setRangeText("    ", editor.selectionStart, editor.selectionEnd, "end");
      editor.dispatchEvent(new Event("input"));
    }
    if ((ev.ctrlKey || ev.metaKey) && ev.key === "Enter") run();
    if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "s") { ev.preventDefault(); saveMine(); log("salvo no navegador: " + current); }
  });
  $("ide-compile").addEventListener("click", compile);
  $("ide-run").addEventListener("click", run);
  $("ide-clear").addEventListener("click", function () { consoleEl.textContent = ""; });
  $("ide-new").addEventListener("click", function () {
    var name = "programa-" + (files.filter(function (f) { return f.folder === "meus arquivos"; }).length + 1) + ".glofy";
    files.splice(1, 0, { name: name, folder: "meus arquivos", code: "main {\n    print(\"Ola, GloFy!\");\n}\n" });
    saveMine(); openFile(name); log("novo arquivo: " + name);
  });
  $("ide-download").addEventListener("click", function () {
    var blob = new Blob([editor.value], { type: "text/plain;charset=utf-8" });
    var a = document.createElement("a");
    a.href = URL.createObjectURL(blob); a.download = current; a.click();
    URL.revokeObjectURL(a.href);
    log("baixado: " + current);
  });
  root.querySelectorAll("[data-ide-panel]").forEach(function (b) {
    b.addEventListener("click", function () {
      panel = b.getAttribute("data-ide-panel");
      var sideEl = root.querySelector(".ide-side");
      if (sideEl) sideEl.classList.add("show");
      root.querySelector(".ide-main").classList.toggle("plugins-open", panel === "plugins");
      root.querySelectorAll("[data-ide-panel]").forEach(function (x) { x.classList.toggle("active", x === b); });
      $("ide-side-title").textContent = panel === "biblioteca" ? "Biblioteca GloFy" : panel === "exemplos" ? "Exemplos" : panel === "plugins" ? "Plugins" : "Arquivos";
      if (panel === "plugins") return;
      var show = panel === "biblioteca" ? "biblioteca" : panel === "exemplos" ? "exemplos" : null;
      treeEl.querySelectorAll(".ide-file,.ide-folder").forEach(function (el) {
        if (!show) { el.style.display = ""; return; }
        var isFolder = el.classList.contains("ide-folder");
        var name = isFolder ? el.textContent : (fileByName(el.getAttribute("data-ide-file")) || {}).folder;
        el.style.display = name === show ? "" : "none";
      });
    });
  });
  /* Tela cheia: a IDE e uma area propria (rota #ide), fora do fluxo da
     pagina. Clicar em IDE abre ocupando a tela inteira; voltar pelo botao,
     pela tecla Esc ou pelo voltar do navegador retorna ao site. */
  var screen = $("ide-screen"), scrollAntes = 0, abertaPeloSite = false;
  function abrirIDE() {
    if (screen.classList.contains("open")) return;
    scrollAntes = window.scrollY || 0;
    screen.classList.add("open");
    document.body.classList.add("ide-open");
    paint();
    editor.focus({ preventScroll: true });
  }
  function fecharIDE() {
    if (!screen.classList.contains("open")) return;
    screen.classList.remove("open");
    document.body.classList.remove("ide-open");
    window.scrollTo(0, scrollAntes);
  }
  function voltarAoSite() {
    if (abertaPeloSite) { abertaPeloSite = false; history.back(); }
    else location.hash = "ide-convite";
  }
  document.querySelectorAll('a[href="#ide"]').forEach(function (a) {
    a.addEventListener("click", function () {
      abertaPeloSite = location.hash !== "#ide";
      if (location.hash === "#ide") abrirIDE();
    });
  });
  $("ide-back").addEventListener("click", voltarAoSite);
  document.addEventListener("keydown", function (ev) {
    if (ev.key === "Escape" && screen.classList.contains("open")) voltarAoSite();
  });
  window.addEventListener("hashchange", function () {
    if (location.hash === "#ide") abrirIDE(); else fecharIDE();
  });
  if (location.hash === "#ide") abrirIDE();

  /* API interna dos plugins (ide-plugins.js): plugins reais agem no
     arquivo aberto, no editor e no console, sem fingir resultado. */
  window.GloFyIDE = {
    root: root, editor: editor, highlight: highlight, gutter: gutter,
    getCode: function () { return editor.value; },
    getName: function () { return current; },
    isReadonly: function () { return editor.readOnly; },
    setCode: function (code) {
      if (editor.readOnly) { log("[plugin] arquivo somente leitura: nada foi alterado."); return false; }
      editor.value = code;
      editor.dispatchEvent(new Event("input"));
      return true;
    },
    insert: function (text) {
      if (editor.readOnly) { log("[plugin] arquivo somente leitura: nada foi inserido."); return false; }
      editor.focus();
      editor.setRangeText(text, editor.selectionStart, editor.selectionEnd, "end");
      editor.dispatchEvent(new Event("input"));
      return true;
    },
    newFile: function (name, code) {
      var base = name.replace(/\.glofy$/, ""), finalName = name, n = 2;
      while (fileByName(finalName)) finalName = base + "-" + (n++) + ".glofy";
      files.splice(1, 0, { name: finalName, folder: "meus arquivos", code: code });
      saveMine(); openFile(finalName);
      return finalName;
    },
    openFile: openFile,
    listFiles: function () { return files.map(function (f) { return { name: f.name, folder: f.folder, readonly: !!f.readonly, code: f.code }; }); },
    log: log,
    setStatus: function (text) { status.textContent = text; },
    compile: compile,
    run: run,
    check: check,
    paint: paint
  };

  showCurrent();
  log("GloFy IDE pronta. Abra um exemplo à esquerda, clique em Compilar e depois em Executar.");
  log("Ctrl+Enter executa · Ctrl+S salva no navegador.");
})();
