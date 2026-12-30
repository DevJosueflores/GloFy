/* Servidor da GloFy IDE: conta, projetos, colaboracao, loja, compilacao real.
   Nucleo de regras em ide-server-core.glofy; aqui e a casca visual. */
(function () {
  "use strict";
  var root = document.getElementById("glofy-ide");
  if (!root) return;
  var style = document.createElement("style");
  style.textContent =
    ".ide-main.server-open #ide-tree,.ide-main.server-open #ide-plugins,.ide-main.server-open .ide-pro-panel{display:none!important}" +
    "#ide-server{display:none}.ide-main.server-open #ide-server{display:block}" +
    ".ide-main.server-open{grid-template-columns:52px 360px minmax(0,1fr)}" +
    ".srv-card{border:1px solid #2b2b35;background:#111117;border-radius:14px;padding:12px;margin:0 0 10px;color:#d6d6de}" +
    ".srv-card h5{margin:0 0 6px;font-size:15px;color:#fff}.srv-card p{margin:4px 0;color:#a9a9b6;font-size:13px;line-height:1.45}" +
    ".srv-in{width:100%;box-sizing:border-box;background:#08080a;color:#fff;border:1px solid #34343f;border-radius:9px;padding:9px;margin-top:8px}" +
    ".srv-btns{display:flex;flex-wrap:wrap;gap:7px;margin-top:10px}" +
    ".srv-btns button{border:1px solid #3a3a46;background:#1a1a21;color:#fff;border-radius:9px;padding:8px 10px;font-weight:800;cursor:pointer;font-size:13px}" +
    ".srv-btns button:hover{background:#fff;color:#000}" +
    ".srv-out{white-space:pre-wrap;word-break:break-word;background:#070709;border:1px solid #26262f;border-radius:10px;padding:10px;margin-top:10px;color:#d6d6de;font:12px/1.55 ui-monospace,Consolas,monospace;max-height:280px;overflow:auto}" +
    ".srv-out:empty{display:none}.srv-row{display:block;width:100%;text-align:left;background:#0b0b0f;border:1px solid #2b2b35;color:#d6d6de;border-radius:10px;padding:8px 10px;margin:6px 0 0;cursor:pointer;font-size:13px}" +
    ".srv-row:hover{background:#1a1a21;color:#fff}";
  document.head.appendChild(style);

  var rail = root.querySelector(".ide-rail");
  var side = root.querySelector(".ide-side");
  var btn = document.createElement("button");
  btn.type = "button"; btn.textContent = "☁";
  btn.title = "Servidor: conta, projetos, colaboração, loja, compilar";
  btn.setAttribute("aria-label", "Servidor da IDE");
  rail.appendChild(btn);
  var panel = document.createElement("div");
  panel.id = "ide-server";
  panel.innerHTML =
    '<div class="srv-card"><h5>Servidor da IDE</h5><p id="srv-status">verificando…</p>' +
    '<input class="srv-in" id="srv-user" placeholder="usuário" autocomplete="username">' +
    '<input class="srv-in" id="srv-pass" type="password" placeholder="senha" autocomplete="current-password">' +
    '<div class="srv-btns"><button id="srv-login">Entrar</button><button id="srv-register">Criar conta</button><button id="srv-logout">Sair</button></div></div>' +
    '<div class="srv-card"><h5>Meus projetos (salvos no servidor)</h5>' +
    '<div class="srv-btns"><button id="srv-save">Salvar arquivo aberto</button><button id="srv-list">Listar</button></div>' +
    '<div id="srv-projects"></div></div>' +
    '<div class="srv-card"><h5>Compilar de verdade (compilador real)</h5>' +
    '<p>Qualquer programa, inclusive componentes e biblioteca. Linux roda na hora; Windows gera o .exe para baixar.</p>' +
    '<div class="srv-btns"><button data-srv-compile="run">Executar</button><button data-srv-compile="check">Checar</button>' +
    '<button data-srv-compile="native">Linux ELF</button><button data-srv-compile="windows">Windows .exe</button></div>' +
    '<pre class="srv-out" id="srv-compile-out"></pre></div>' +
    '<div class="srv-card"><h5>Colaboração entre computadores</h5>' +
    '<input class="srv-in" id="srv-room" placeholder="nome da sala (ex.: projeto-joe)">' +
    '<div class="srv-btns"><button id="srv-join">Entrar na sala</button><button id="srv-push">Enviar meu código</button><button id="srv-pull">Puxar código</button></div>' +
    '<p id="srv-presence"></p><input class="srv-in" id="srv-comment" placeholder="comentário para a sala">' +
    '<div class="srv-btns"><button id="srv-send-comment">Comentar</button></div><div id="srv-comments"></div></div>' +
    '<div class="srv-card"><h5>Loja de plugins (servidor local)</h5>' +
    '<input class="srv-in" id="srv-plugin-name" placeholder="nome do plugin">' +
    '<input class="srv-in" id="srv-plugin-desc" placeholder="descrição curta">' +
    '<div class="srv-btns"><button id="srv-publish">Publicar arquivo aberto</button><button id="srv-store">Ver loja</button></div>' +
    '<div id="srv-store-list"></div></div>' +
    '<p style="color:#8b8b98;font-size:12px">Servidor local no PC, rede da casa. Nada publicado na internet sem aprovação. Núcleo em <code>ide-server-core.glofy</code>.</p>';
  side.appendChild(panel);

  var main = root.querySelector(".ide-main");
  function openPanel() {
    main.classList.add("server-open"); main.classList.remove("plugins-open", "pro-open");
    side.classList.add("show");
    document.getElementById("ide-side-title").textContent = "Servidor";
    rail.querySelectorAll("button").forEach(function (b) { b.classList.toggle("active", b === btn); });
    health();
  }
  btn.addEventListener("click", openPanel);
  rail.querySelectorAll("[data-ide-panel]").forEach(function (b) {
    b.addEventListener("click", function () { main.classList.remove("server-open"); });
  });

  function $(id) { return document.getElementById(id); }
  function token() { return localStorage.getItem("glofy-ide-token") || ""; }
  function api(path, opts) {
    opts = opts || {};
    opts.headers = Object.assign({ "Content-Type": "application/json" },
      token() ? { Authorization: "Bearer " + token() } : {});
    return fetch(path, opts).then(function (r) {
      return r.json().then(function (j) { if (!r.ok) throw new Error(j.erro || r.status); return j; });
    });
  }
  function post(path, data) { return api(path, { method: "POST", body: JSON.stringify(data) }); }
  function editor() { return $("ide-editor"); }
  function currentName() {
    return (window.GloFyIDE && window.GloFyIDE.getName()) || "meu-programa.glofy";
  }
  function setCode(code, name) {
    if (window.GloFyIDE && window.GloFyIDE.newFile) window.GloFyIDE.newFile(name, code);
    else { editor().value = code; editor().dispatchEvent(new Event("input", { bubbles: true })); }
  }
  function health() {
    api("/api/health").then(function (h) {
      $("srv-status").textContent = "conectado ao servidor local · compilador " +
        (h.compilador ? "pronto" : "ausente") + (localStorage.getItem("glofy-ide-user") ?
        " · conta: " + localStorage.getItem("glofy-ide-user") : " · sem conta");
    }).catch(function () {
      $("srv-status").textContent = "servidor offline: abra a IDE pelo servidor local (porta 8800).";
    });
  }
  function auth(path) {
    post(path, { user: $("srv-user").value, password: $("srv-pass").value }).then(function (j) {
      localStorage.setItem("glofy-ide-token", j.token);
      localStorage.setItem("glofy-ide-user", j.user);
      $("srv-pass").value = ""; health(); listProjects();
    }).catch(function (e) { $("srv-status").textContent = "erro: " + e.message; });
  }
  $("srv-login").onclick = function () { auth("/api/login"); };
  $("srv-register").onclick = function () { auth("/api/register"); };
  $("srv-logout").onclick = function () {
    post("/api/logout", {}).finally(function () {
      localStorage.removeItem("glofy-ide-token"); localStorage.removeItem("glofy-ide-user"); health();
    });
  };
  $("srv-save").onclick = function () {
    post("/api/projects", { name: currentName(), code: editor().value })
      .then(function () { health(); listProjects(); })
      .catch(function (e) { alert(e.message); });
  };
  function listProjects() {
    api("/api/projects").then(function (j) {
      var box = $("srv-projects"); box.innerHTML = "";
      if (!j.projects.length) box.innerHTML = "<p>Nenhum projeto salvo ainda.</p>";
      j.projects.forEach(function (p) {
        var b = document.createElement("button"); b.className = "srv-row";
        b.textContent = p.name + " · " + new Date(p.updated * 1000).toLocaleString();
        b.onclick = function () { setCode(p.code, p.name); };
        box.appendChild(b);
      });
    }).catch(function (e) { $("srv-projects").innerHTML = "<p>" + e.message + "</p>"; });
  }
  $("srv-list").onclick = listProjects;

  root.querySelectorAll("[data-srv-compile]").forEach(function (b) {
    b.onclick = function () {
      var alvo = b.getAttribute("data-srv-compile"), out = $("srv-compile-out");
      out.textContent = "compilando com o compilador real…";
      post("/api/compile", { target: alvo, name: currentName(), code: editor().value })
        .then(function (j) {
          var txt = "$ " + j.command + "\n" + (j.stdout || "") + (j.stderr || "");
          if (j.run_stdout !== undefined) txt += "\n— executável rodou:\n" + j.run_stdout;
          txt += "\n[saiu com código " + j.exit + "]";
          out.textContent = txt;
          var con = $("ide-console");
          if (con) con.textContent += "\n[servidor] " + j.command + "\n" + (j.run_stdout || j.stdout || j.stderr || "");
          if (j.artifact_b64) {
            var bin = atob(j.artifact_b64), arr = new Uint8Array(bin.length);
            for (var i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
            var a = document.createElement("a");
            a.href = URL.createObjectURL(new Blob([arr], { type: "application/octet-stream" }));
            a.download = j.artifact_name; a.textContent = "Baixar " + j.artifact_name + " (" + j.artifact_bytes + " bytes)";
            a.style.cssText = "display:block;margin-top:8px;color:#fff;font-weight:800";
            out.parentNode.appendChild(a);
          }
        }).catch(function (e) { out.textContent = "erro: " + e.message; });
    };
  });

  var roomVersion = 0, poll = null;
  function who() { return localStorage.getItem("glofy-ide-user") || "visitante"; }
  function showRoom(j) {
    roomVersion = j.version;
    $("srv-presence").textContent = "na sala: " + (j.presence || []).join(", ") + " · versão " + j.version;
    var box = $("srv-comments"); box.innerHTML = "";
    (j.comments || []).forEach(function (c) {
      var d = document.createElement("div"); d.className = "srv-row";
      d.textContent = c.who + ": " + c.text; box.appendChild(d);
    });
  }
  $("srv-join").onclick = function () {
    post("/api/room/join", { room: $("srv-room").value, who: who(), code: editor().value })
      .then(function (j) {
        showRoom(j); setCode(j.code, currentName());
        clearInterval(poll);
        poll = setInterval(function () {
          api("/api/room?room=" + encodeURIComponent($("srv-room").value))
            .then(showRoom).catch(function () {});
        }, 4000);
      }).catch(function (e) { alert(e.message); });
  };
  $("srv-push").onclick = function () {
    post("/api/room/update", { room: $("srv-room").value, who: who(),
      code: editor().value, base_version: roomVersion })
      .then(function (j) { roomVersion = j.version; $("srv-presence").textContent = "código enviado · versão " + j.version; })
      .catch(function (e) { alert(e.message + " — puxe o código antes de enviar."); });
  };
  $("srv-pull").onclick = function () {
    api("/api/room?room=" + encodeURIComponent($("srv-room").value))
      .then(function (j) { showRoom(j); setCode(j.code, currentName()); })
      .catch(function (e) { alert(e.message); });
  };
  $("srv-send-comment").onclick = function () {
    post("/api/room/comment", { room: $("srv-room").value, who: who(), text: $("srv-comment").value })
      .then(function () { $("srv-comment").value = ""; $("srv-pull").click(); })
      .catch(function (e) { alert(e.message); });
  };

  $("srv-publish").onclick = function () {
    post("/api/store/publish", { name: $("srv-plugin-name").value,
      desc: $("srv-plugin-desc").value, code: editor().value })
      .then(listStore).catch(function (e) { alert(e.message); });
  };
  function listStore() {
    api("/api/store").then(function (j) {
      var box = $("srv-store-list"); box.innerHTML = "";
      if (!j.plugins.length) box.innerHTML = "<p>Loja vazia: publique o primeiro plugin.</p>";
      j.plugins.forEach(function (p) {
        var b = document.createElement("button"); b.className = "srv-row";
        b.textContent = p.name + " — " + (p.desc || "") + " · por " + p.owner + " · " + p.installs + " instalações";
        b.onclick = function () {
          post("/api/store/install", { name: p.name }).then(function (r) {
            setCode(r.plugin.code, p.name + ".glofy"); listStore();
          });
        };
        box.appendChild(b);
      });
    }).catch(function (e) { $("srv-store-list").innerHTML = "<p>" + e.message + "</p>"; });
  }
  $("srv-store").onclick = listStore;
  health();
})();
