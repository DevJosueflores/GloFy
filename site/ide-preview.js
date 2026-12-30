/* Plugin Previa ao vivo da GloFy IDE: visualiza o projeto na hora,
   como uma pagina web ao lado do editor. Atualiza ao editar (com
   pequena espera), ao trocar de arquivo e ao executar. O nucleo da
   linguagem roda de verdade no navegador; programa completo mostra
   estrutura e a rota honesta do compilador, sem fingir saida. */
(function () {
  "use strict";
  var api = window.GloFyIDE;
  var pane = document.getElementById("ide-preview");
  if (!api || !pane) return;
  var frame = document.getElementById("ide-preview-frame");
  var urlEl = document.getElementById("ide-preview-url");
  var stateEl = document.getElementById("ide-preview-state");
  var autoEl = document.getElementById("ide-preview-auto");
  var main = api.root.querySelector(".ide-main");
  var timer = null, lastHtml = "", lastName = "";

  function esc(s) {
    return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  }
  function fullOnly(src) { return /\b(component|app|use\s+glofy::|Store|Parcel|Receipt)\b/.test(src); }
  function symbols(src) {
    var found = [];
    src.split("\n").forEach(function (line, i) {
      var m;
      if ((m = line.match(/^\s*component\s+([A-Za-z_][\w]*)/))) found.push(["componente", m[1], i + 1]);
      else if ((m = line.match(/^\s*app\s+(\w+)\s+([A-Za-z_][\w]*)/))) found.push(["app " + m[1], m[2], i + 1]);
      else if ((m = line.match(/^\s*fn\s+([A-Za-z_][\w]*)/))) found.push(["função", m[1], i + 1]);
      else if ((m = line.match(/^\s*method\s+([A-Za-z_][\w]*)/))) found.push(["método", m[1], i + 1]);
      else if ((m = line.match(/^\s*event\s+([A-Za-z_][\w]*)/))) found.push(["evento", m[1], i + 1]);
      else if (/^\s*main\s*\{/.test(line)) found.push(["entrada", "main", i + 1]);
    });
    return found;
  }
  function pageHtml() {
    var src = api.getCode(), name = api.getName();
    var title = name.replace(/\.glofy$/, "").replace(/[-_]/g, " ");
    var comment = (src.match(/^\s*\/\/\s*(.+)$/m) || [])[1] || "Projeto escrito na linguagem GloFy.";
    var problems = api.check(src);
    var output = "", error = "", note = "";
    if (problems.length) {
      error = problems.join("\n");
    } else if (fullOnly(src)) {
      note = "Programa completo (componentes/biblioteca/recursos): a prévia mostra a estrutura ao vivo. " +
        "Para executar: glofy run " + name + " · glofy native " + name + " · glofy windows " + name.replace(/\.glofy$/, "") + ".exe";
      var prints = src.split("\n").map(function (l) { return l.trim(); })
        .filter(function (l) { return /^print\s*\(/.test(l); });
      output = prints.length ? "Saídas declaradas no código:\n" + prints.join("\n") : "";
    } else if (window.GloFyPlayground) {
      var r = window.GloFyPlayground.run(src);
      output = r.output || "";
      if (!r.ok) error = r.error || "erro de execução";
    }
    var syms = symbols(src);
    var lines = src.split("\n").length;
    var outCards = output ? output.split("\n").filter(Boolean).map(function (l) {
      return '<div class="out">' + esc(l) + "</div>";
    }).join("") : '<div class="out muted">(sem saída ainda — use print(...) no código)</div>';
    var symCards = syms.length ? syms.map(function (s) {
      return '<div class="card"><span>' + esc(s[0]) + "</span><b>" + esc(s[1]) + "</b><small>linha " + s[2] + "</small></div>";
    }).join("") : '<div class="card"><span>estrutura</span><b>main</b><small>programa direto</small></div>';
    return "<!doctype html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\">" +
      "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>" + esc(title) + " — GloFy</title><style>" +
      "*{box-sizing:border-box}body{margin:0;font-family:Inter,system-ui,Arial,sans-serif;background:radial-gradient(900px 500px at 80% -10%,#2a2a35,#08080a 60%);color:#f4f4f8;min-height:100vh}" +
      "header{display:flex;justify-content:space-between;align-items:center;padding:18px 24px;border-bottom:1px solid #26262f}" +
      ".logo{font-weight:950;letter-spacing:.04em}.logo i{display:inline-grid;place-items:center;width:30px;height:30px;border-radius:9px;background:linear-gradient(180deg,#fff,#9a9daa);color:#000;font-style:normal;margin-right:9px}" +
      "nav{color:#a9a9b6;font-size:13px}main{max-width:920px;margin:0 auto;padding:42px 24px 56px}" +
      ".tag{display:inline-block;border:1px solid #3a3a46;border-radius:999px;padding:6px 12px;color:#c9ccd6;font-size:12px;font-weight:800;letter-spacing:.08em;text-transform:uppercase}" +
      "h1{font-size:clamp(34px,6vw,58px);line-height:1.02;margin:18px 0 12px;text-transform:capitalize}p.lead{color:#b9b9c6;font-size:18px;line-height:1.55;max-width:680px}" +
      "h2{margin:34px 0 12px;font-size:20px}.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(170px,1fr));gap:12px}" +
      ".card{border:1px solid #2b2b35;background:rgba(255,255,255,.04);border-radius:16px;padding:16px}.card span{display:block;color:#8b8b98;font-size:11px;font-weight:900;letter-spacing:.1em;text-transform:uppercase}" +
      ".card b{display:block;font-size:20px;margin:7px 0 3px;word-break:break-word}.card small{color:#8b8b98}" +
      ".out{border:1px solid #2b2b35;background:#0d0d12;border-radius:14px;padding:14px 16px;margin:0 0 10px;font:15px/1.55 ui-monospace,Consolas,monospace;white-space:pre-wrap;word-break:break-word}" +
      ".out.muted{color:#8b8b98}.err{border-color:#7f1d1d;background:#1c0b0b;color:#fecaca}.note{border:1px solid #3a3a46;background:rgba(255,255,255,.05);border-radius:14px;padding:14px 16px;color:#d6d6de;line-height:1.55}" +
      "footer{padding:20px 24px;border-top:1px solid #26262f;color:#777784;font-size:13px;display:flex;justify-content:space-between;gap:12px;flex-wrap:wrap}" +
      "</style></head><body><header><div class=\"logo\"><i>G</i>GloFy</div><nav>" + esc(name) + " · prévia ao vivo</nav></header><main>" +
      "<span class=\"tag\">Projeto GloFy · " + lines + " linhas</span><h1>" + esc(title) + "</h1><p class=\"lead\">" + esc(comment) + "</p>" +
      (error ? "<h2>Confira o código</h2><div class=\"out err\">" + esc(error) + "</div>" : "") +
      "<h2>Resultado</h2>" + outCards +
      (note ? "<div class=\"note\">" + esc(note) + "</div>" : "") +
      "<h2>Estrutura do projeto</h2><div class=\"grid\">" + symCards + "</div>" +
      "</main><footer><span>Criada pelo Desenvolvedor Josué Flores no dia 29/12/2026.</span><span>Atualiza ao editar e ao executar</span></footer></body></html>";
  }
  function refresh(reason) {
    lastHtml = pageHtml();
    lastName = api.getName();
    frame.srcdoc = lastHtml;
    urlEl.textContent = "glofy://previa/" + lastName.replace(/\.glofy$/, "");
    stateEl.textContent = "atualizada " + new Date().toLocaleTimeString("pt-BR") + (reason ? " · " + reason : "");
  }
  function schedule(reason) {
    if (!main.classList.contains("preview-open")) return;
    if (autoEl && !autoEl.checked && reason === "edição") return;
    clearTimeout(timer);
    timer = setTimeout(function () { refresh(reason); }, reason === "edição" ? 450 : 60);
  }
  function open() {
    main.classList.add("preview-open");
    pane.hidden = false;
    document.querySelectorAll("[data-ide-preview-toggle]").forEach(function (b) { b.classList.add("active"); });
    refresh("aberta");
    api.log("[plugin prévia] prévia ao vivo aberta ao lado do editor: " + api.getName());
  }
  function close() {
    main.classList.remove("preview-open");
    pane.hidden = true;
    document.querySelectorAll("[data-ide-preview-toggle]").forEach(function (b) { b.classList.remove("active"); });
  }
  function toggle() { main.classList.contains("preview-open") ? close() : open(); }

  document.querySelectorAll("[data-ide-preview-toggle]").forEach(function (b) {
    b.addEventListener("click", toggle);
  });
  document.getElementById("ide-preview-close").addEventListener("click", close);
  document.getElementById("ide-preview-refresh").addEventListener("click", function () { refresh("manual"); });
  document.getElementById("ide-preview-open-tab").addEventListener("click", function () {
    if (!lastHtml) refresh("nova aba");
    var blob = new Blob([lastHtml], { type: "text/html;charset=utf-8" });
    var url = URL.createObjectURL(blob);
    window.open(url, "_blank");
    setTimeout(function () { URL.revokeObjectURL(url); }, 30000);
    api.log("[plugin prévia] página da prévia aberta em nova aba.");
  });
  pane.querySelectorAll("[data-preview-width]").forEach(function (b) {
    b.addEventListener("click", function () {
      pane.setAttribute("data-width", b.getAttribute("data-preview-width"));
      pane.querySelectorAll("[data-preview-width]").forEach(function (x) { x.classList.toggle("active", x === b); });
    });
  });
  api.editor.addEventListener("input", function () { schedule("edição"); });
  var runBtn = document.getElementById("ide-run");
  if (runBtn) runBtn.addEventListener("click", function () { schedule("execução"); });
  var compileBtn = document.getElementById("ide-compile");
  if (compileBtn) compileBtn.addEventListener("click", function () { schedule("compilação"); });
  api.root.addEventListener("click", function (ev) {
    if (ev.target.closest && ev.target.closest("[data-ide-file],[data-ide-tab]")) schedule("arquivo");
  });
  if (autoEl) autoEl.addEventListener("change", function () {
    stateEl.textContent = autoEl.checked ? "atualização automática ligada" : "atualização automática desligada";
    if (autoEl.checked) refresh("automática ligada");
  });

  window.GloFyIDEPreview = { open: open, close: close, toggle: toggle, refresh: refresh,
    isOpen: function () { return main.classList.contains("preview-open"); } };
  api.log("[plugin prévia] prévia ao vivo pronta: botão Prévia no topo ou no trilho esquerdo.");
})();
