#!/usr/bin/env python3
"""Servidor da GloFy IDE (casca). Regras em ide-server-core.glofy.

Conta, projetos salvos, colaboracao, loja de plugins e compilacao chamando
o compilador GloFy real. Protecoes (fechadas antes de publicar):
- estatico por lista branca: banco de dados, codigo do servidor e qualquer
  arquivo fora da lista NAO sao servidos (404);
- trava de tentativas de login (bloqueio temporario) + rate limit por IP;
- senha PBKDF2 600k, sessao com expiracao, banco 0600 em pasta 0700;
- compilar exige conta, roda isolado em bwrap (sem rede, sem acesso aos
  arquivos do servidor, ambiente limpo, limites de CPU/memoria/tempo);
  sem bwrap, compilar e recusado (fail-closed);
- headers de seguranca (CSP, nosniff, frame-ancestors, referrer, permissoes),
  erros genericos sem vazar excecao/caminho, cotas por conta.
Uso: python3 servidor-ide.py [porta]   (padrao 8800)
Env: GLOFY_BIN, GLOFY_STD, GLOFY_IDE_DATA, GLOFY_IDE_BIND (padrao 0.0.0.0;
     ao publicar, rodar atras de HTTPS e/ou bind 127.0.0.1 + proxy)
"""
import hashlib, hmac, json, os, re, resource, secrets, shutil, signal
import subprocess, sys, tempfile, threading, time
from collections import defaultdict, deque
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlparse, parse_qs, unquote

ROOT = Path(__file__).resolve().parent
DATA = Path(os.environ.get("GLOFY_IDE_DATA", ROOT / "dados-ide"))
DATA.mkdir(parents=True, exist_ok=True)
try: os.chmod(DATA, 0o700)
except OSError: pass
DB_FILE = DATA / "banco.json"
LOCK = threading.Lock()
GLOFY_BIN = os.environ.get("GLOFY_BIN", str(ROOT / "compilador" / "glofy"))
GLOFY_STD = os.environ.get("GLOFY_STD", str(ROOT / "compilador" / "std"))
GLOFY_TOOLS = str(Path(GLOFY_BIN).resolve().parent / "bin")
MAX_CODE = 512_000
PBKDF2_ITER = 600_000
SESSION_TTL = 7 * 24 * 3600
STATIC_OK = {"/", "/index.html", "/ide.js", "/ide-files.js", "/ide-plugins.js",
             "/ide-preview.js", "/ide-pro.js", "/ide-server.js", "/playground.js"}
STATIC_ASSET = re.compile(r"^/assets/[A-Za-z0-9._-]+\.(png|jpg|jpeg|svg|ico|webp)$")
STATIC_DOWNLOAD = re.compile(
    r"^/downloads/GloFy-IDE-(Setup-)?(Windows|Linux)-x86_64\.(exe|sh|zip|tar\.gz)$")
COMPILE_SLOTS = threading.BoundedSemaphore(2)

# --- rate limit / trava de login (memoria do processo) ---
_hits = defaultdict(deque)          # chave -> timestamps
_fails = defaultdict(list)          # (ip,usuario) -> timestamps de falha
_locked_until = {}
_rl_lock = threading.Lock()

def rate_ok(key, limit, window):
    now = time.time()
    with _rl_lock:
        q = _hits[key]
        while q and q[0] < now - window: q.popleft()
        if len(q) >= limit: return False
        q.append(now); return True

def login_locked(ip, name):
    with _rl_lock:
        return _locked_until.get((ip, name), 0) > time.time()

def login_failed(ip, name):
    now = time.time()
    with _rl_lock:
        f = [t for t in _fails[(ip, name)] if now - t < 900]
        f.append(now); _fails[(ip, name)] = f
        if len(f) >= 5:                      # 5 falhas -> trava 15 min
            _locked_until[(ip, name)] = now + 900
            _fails[(ip, name)] = []

def login_succeeded(ip, name):
    with _rl_lock:
        _fails.pop((ip, name), None); _locked_until.pop((ip, name), None)

def load():
    if DB_FILE.exists():
        try: return json.loads(DB_FILE.read_text())
        except Exception: pass
    return {"users": {}, "sessions": {}, "projects": {}, "store": {}, "rooms": {}}

def save(db):
    tmp = DB_FILE.with_suffix(".tmp")
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as fh:
        fh.write(json.dumps(db, ensure_ascii=False))
    tmp.replace(DB_FILE)
    try: os.chmod(DB_FILE, 0o600)
    except OSError: pass

def hash_pw(pw, salt, iters=PBKDF2_ITER):
    return hashlib.pbkdf2_hmac("sha256", pw.encode(), bytes.fromhex(salt), iters).hex()

def clean_name(s, maxlen=80):
    s = re.sub(r"[^\w .\-]", "", str(s or "")).strip()
    return s[:maxlen]

def sandbox_cmd(argv, td, cpu_s):
    """bwrap: sem rede, fs somente-leitura do sistema, so /work gravavel."""
    bwrap = shutil.which("bwrap")
    if not bwrap:
        if os.environ.get("GLOFY_IDE_ALLOW_UNSANDBOXED") == "1":
            return argv
        return None
    # ferramentas fora de /usr (ex.: clang/lld do usuario): monta so a pasta
    extra_dirs, path_parts = [], ["/tools"]
    for tool in ("clang", "lld", "llvm-ar"):
        found = shutil.which(tool)
        if found and not found.startswith("/usr/"):
            # monta a raiz da instalacao (bin+lib) p/ clang achar recursos
            d = str(Path(found).resolve().parent.parent)
            if d not in extra_dirs: extra_dirs.append(d)
    for i, d in enumerate(extra_dirs): path_parts.append(f"/xtools{i}/bin")
    path_parts += ["/usr/bin", "/bin"]
    cmd = [bwrap, "--die-with-parent", "--new-session", "--unshare-all",
           "--clearenv",
           "--setenv", "PATH", ":".join(path_parts),
           "--setenv", "HOME", "/work", "--setenv", "TMPDIR", "/work",
           "--setenv", "LANG", "C.UTF-8", "--setenv", "GLOFY_STD", "/std",
           "--ro-bind", "/usr", "/usr", "--dev", "/dev"]
    for p in ("/lib", "/lib64", "/bin", "/sbin"):
        if Path(p).is_symlink():
            cmd += ["--symlink", os.readlink(p), p]
        elif Path(p).exists():
            cmd += ["--ro-bind", p, p]
    for p in ("/etc/ld.so.cache", "/etc/alternatives"):
        if Path(p).exists(): cmd += ["--ro-bind", p, p]
    for i, d in enumerate(extra_dirs):
        cmd += ["--ro-bind", d, f"/xtools{i}"]
    if Path(GLOFY_BIN).exists():
        cmd += ["--ro-bind", str(Path(GLOFY_BIN).resolve()), "/compiler/glofy"]
    if Path(GLOFY_STD).exists():
        cmd += ["--ro-bind", str(Path(GLOFY_STD).resolve()), "/std"]
    if Path(GLOFY_TOOLS).is_dir():
        cmd += ["--dir", "/tools"]
        for f in Path(GLOFY_TOOLS).iterdir():   # resolve symlink p/ fora da caixa
            if f.resolve().exists():
                cmd += ["--ro-bind", str(f.resolve()), "/tools/" + f.name]
    cmd += ["--bind", td, "/work", "--chdir", "/work", "--"] + argv
    return cmd

def run_isolated(argv, td, timeout, cpu_s):
    cmd = sandbox_cmd(argv, td, cpu_s)
    if cmd is None: return None
    def limits():
        resource.setrlimit(resource.RLIMIT_CPU, (cpu_s, cpu_s + 5))
        # runtime GloFy reserva 4 GiB virtuais: teto acima disso
        resource.setrlimit(resource.RLIMIT_AS, (16 << 30, 16 << 30))
        resource.setrlimit(resource.RLIMIT_FSIZE, (64 << 20, 64 << 20))
        resource.setrlimit(resource.RLIMIT_NOFILE, (256, 256))
        resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                         text=True, stdin=subprocess.DEVNULL, cwd=td,
                         start_new_session=True, preexec_fn=limits,
                         env={"PATH": "/usr/bin:/bin"})
    try:
        out, err = p.communicate(timeout=timeout)
        return p.returncode, out, err
    except subprocess.TimeoutExpired:
        try: os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError: pass
        p.wait()
        raise

class Handler(SimpleHTTPRequestHandler):
    server_version = "GloFyIDE"
    sys_version = ""
    def __init__(self, *a, **kw):
        super().__init__(*a, directory=str(ROOT), **kw)
    def log_message(self, fmt, *args):
        sys.stderr.write("[ide] %s %s\n" % (self.client_address[0], fmt % args))
    def end_headers(self):
        self.send_header("Content-Security-Policy",
            "default-src 'self'; script-src 'self' 'unsafe-inline'; "
            "style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; "
            "connect-src 'self' https://api.github.com; "
            "frame-src 'self' blob: data:; object-src 'none'; "
            "base-uri 'self'; form-action 'self'; frame-ancestors 'self'")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "SAMEORIGIN")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Permissions-Policy",
            "camera=(), microphone=(), geolocation=(), payment=()")
        self.send_header("Cross-Origin-Opener-Policy", "same-origin")
        if (self.headers.get("X-Forwarded-Proto") or "").lower() == "https":
            self.send_header("Strict-Transport-Security",
                             "max-age=31536000; includeSubDomains")
        super().end_headers()
    def send_json(self, obj, code=200, extra=None):
        body = json.dumps(obj, ensure_ascii=False).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        for k, v in (extra or {}).items(): self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)
    def too_many(self):
        return self.send_json({"erro": "muitas tentativas, espera um pouco"},
                              429, {"Retry-After": "60"})
    def body_json(self):
        if "application/json" not in (self.headers.get("Content-Type") or ""):
            raise ValueError("content-type")
        n = int(self.headers.get("Content-Length") or 0)
        if n < 0 or n > MAX_CODE + 65536: raise ValueError("grande demais")
        return json.loads(self.rfile.read(n) or b"{}")
    def token(self):
        return (self.headers.get("Authorization") or "").removeprefix("Bearer ").strip()
    def user(self, db):
        rec = db["sessions"].get(self.token())
        if isinstance(rec, str):            # sessao antiga: expira na migracao
            rec = {"user": rec, "exp": time.time() + SESSION_TTL}
            db["sessions"][self.token()] = rec
        if not rec or rec.get("exp", 0) < time.time(): return None
        return rec["user"] if rec["user"] in db["users"] else None
    def origin_ok(self):
        origin = self.headers.get("Origin")
        if not origin: return True
        return urlparse(origin).netloc == (self.headers.get("Host") or "")

    def do_GET(self):
        ip = self.client_address[0]
        if not rate_ok(("get", ip), 600, 60): return self.too_many()
        u = urlparse(self.path)
        if u.path == "/api/health":
            return self.send_json({"ok": True, "servidor": "GloFy IDE",
                "compilador": Path(GLOFY_BIN).exists(),
                "isolamento": bool(shutil.which("bwrap")), "publicado": False})
        if u.path.startswith("/api/"):
            with LOCK:
                db = load(); me = self.user(db)
                if u.path == "/api/me":
                    return self.send_json({"user": me})
                if u.path == "/api/projects":
                    if not me: return self.send_json({"erro": "entre na conta"}, 401)
                    mine = [{k: v for k, v in p.items()} for p in db["projects"].values()
                            if p["owner"] == me]
                    return self.send_json({"projects": sorted(mine, key=lambda p: -p["updated"])})
                if u.path == "/api/store":
                    items = sorted(db["store"].values(), key=lambda p: -p["installs"])
                    return self.send_json({"plugins": items})
                if u.path == "/api/room":
                    room = clean_name(parse_qs(u.query).get("room", [""])[0])
                    r = db["rooms"].get(room)
                    if not r: return self.send_json({"erro": "sala nao encontrada"}, 404)
                    now = time.time()
                    r["presence"] = {k: v for k, v in r["presence"].items() if now - v < 20}
                    save(db)
                    return self.send_json({"room": room, "code": r["code"], "version": r["version"],
                        "presence": sorted(r["presence"]), "comments": r["comments"][-50:]})
            return self.send_json({"erro": "rota desconhecida"}, 404)
        path = unquote(u.path)
        if path in STATIC_OK or STATIC_ASSET.match(path) or STATIC_DOWNLOAD.match(path):
            self.path = "/index.html" if path == "/" else path
            return super().do_GET()
        return self.send_json({"erro": "nao encontrado"}, 404)

    def do_HEAD(self):
        path = unquote(urlparse(self.path).path)
        if path in STATIC_OK or STATIC_ASSET.match(path) or STATIC_DOWNLOAD.match(path):
            self.path = "/index.html" if path == "/" else path
            return super().do_HEAD()
        return self.send_json({"erro": "nao encontrado"}, 404)

    def do_POST(self):
        ip = self.client_address[0]
        if not self.origin_ok():
            return self.send_json({"erro": "origem nao permitida"}, 403)
        if not rate_ok(("post", ip), 300, 60): return self.too_many()
        u = urlparse(self.path)
        try: data = self.body_json()
        except Exception: return self.send_json({"erro": "pedido invalido"}, 400)
        if not isinstance(data, dict):
            return self.send_json({"erro": "pedido invalido"}, 400)
        if u.path == "/api/compile":   # fora do LOCK: nao trava o resto da API
            with LOCK:
                me = self.user(load())
            if not me: return self.send_json({"erro": "entre na conta para compilar"}, 401)
            if not rate_ok(("compile", ip, me), 30, 60): return self.too_many()
            return self.compile(data)
        with LOCK:
            db = load(); me = self.user(db)
            if u.path in ("/api/register", "/api/login"):
                if not rate_ok(("auth", ip), 20, 300): return self.too_many()
                name = clean_name(data.get("user"), 40).lower()
                pw = str(data.get("password") or "")
                if u.path == "/api/login" and login_locked(ip, name):
                    return self.send_json(
                        {"erro": "conta travada por tentativas, espera 15 minutos"},
                        429, {"Retry-After": "900"})
                if len(name) < 3 or len(pw) < 8 or len(pw) > 200:
                    return self.send_json({"erro": "usuario 3+ e senha 8+ caracteres"}, 400)
                if u.path == "/api/register":
                    if name in db["users"]: return self.send_json({"erro": "usuario ja existe"}, 409)
                    salt = secrets.token_hex(16)
                    db["users"][name] = {"salt": salt, "iter": PBKDF2_ITER,
                        "hash": hash_pw(pw, salt), "created": time.time()}
                else:
                    rec = db["users"].get(name)
                    ok = bool(rec) and hmac.compare_digest(
                        rec["hash"], hash_pw(pw, rec["salt"], rec.get("iter", 120_000)))
                    if not ok:
                        login_failed(ip, name)
                        return self.send_json({"erro": "usuario ou senha errados"}, 401)
                    login_succeeded(ip, name)
                tok = secrets.token_hex(32)
                db["sessions"] = {t: r for t, r in db["sessions"].items()
                                  if isinstance(r, dict) and r.get("exp", 0) > time.time()}
                db["sessions"][tok] = {"user": name, "exp": time.time() + SESSION_TTL}
                save(db)
                return self.send_json({"user": name, "token": tok})
            if u.path == "/api/logout":
                db["sessions"].pop(self.token(), None); save(db)
                return self.send_json({"ok": True})
            if u.path == "/api/projects":
                if not me: return self.send_json({"erro": "entre na conta"}, 401)
                name = clean_name(data.get("name")) or "sem-nome"
                pid = me + "/" + name
                if pid not in db["projects"] and \
                   sum(1 for p in db["projects"].values() if p["owner"] == me) >= 100:
                    return self.send_json({"erro": "limite de 100 projetos"}, 409)
                db["projects"][pid] = {"id": pid, "owner": me, "name": name,
                    "code": str(data.get("code") or "")[:MAX_CODE], "updated": time.time()}
                save(db)
                return self.send_json({"ok": True, "project": db["projects"][pid]})
            if u.path == "/api/projects/delete":
                if not me: return self.send_json({"erro": "entre na conta"}, 401)
                pid = str(data.get("id") or "")
                if pid in db["projects"] and db["projects"][pid]["owner"] == me:
                    del db["projects"][pid]; save(db)
                return self.send_json({"ok": True})
            if u.path == "/api/store/publish":
                if not me: return self.send_json({"erro": "entre na conta"}, 401)
                name = clean_name(data.get("name"), 60)
                if not name: return self.send_json({"erro": "nome do plugin"}, 400)
                if name in db["store"] and db["store"][name]["owner"] != me:
                    return self.send_json({"erro": "plugin ja existe de outro dono"}, 409)
                if name not in db["store"] and \
                   sum(1 for p in db["store"].values() if p["owner"] == me) >= 50:
                    return self.send_json({"erro": "limite de 50 plugins"}, 409)
                old = db["store"].get(name, {})
                db["store"][name] = {"name": name, "owner": me,
                    "desc": str(data.get("desc") or "")[:300],
                    "code": str(data.get("code") or "")[:MAX_CODE],
                    "installs": old.get("installs", 0), "updated": time.time()}
                save(db)
                return self.send_json({"ok": True, "plugin": db["store"][name]})
            if u.path == "/api/store/install":
                if not me: return self.send_json({"erro": "entre na conta"}, 401)
                name = clean_name(data.get("name"), 60)
                if name not in db["store"]: return self.send_json({"erro": "nao encontrado"}, 404)
                db["store"][name]["installs"] += 1; save(db)
                return self.send_json({"ok": True, "plugin": db["store"][name]})
            if u.path in ("/api/room/join", "/api/room/update", "/api/room/comment"):
                if not rate_ok(("room", ip), 120, 60): return self.too_many()
                room = clean_name(data.get("room"), 60)
                who = clean_name(data.get("who"), 40) or me or "visitante"
                if not room: return self.send_json({"erro": "nome da sala"}, 400)
                if u.path == "/api/room/join":
                    if room not in db["rooms"] and len(db["rooms"]) >= 200:
                        return self.send_json({"erro": "limite de salas"}, 409)
                    r = db["rooms"].setdefault(room, {
                        "code": str(data.get("code") or "")[:MAX_CODE],
                        "version": 1, "presence": {}, "comments": []})
                    if len(r["presence"]) < 50 or who in r["presence"]:
                        r["presence"][who] = time.time()
                    save(db)
                    return self.send_json({"ok": True, "room": room, "code": r["code"],
                        "version": r["version"], "presence": sorted(r["presence"])})
                r = db["rooms"].get(room)
                if not r: return self.send_json({"erro": "sala nao encontrada"}, 404)
                if u.path == "/api/room/update":
                    if int(data.get("base_version") or 0) != r["version"]:
                        return self.send_json({"erro": "conflito: codigo mudou",
                            "version": r["version"], "code": r["code"]}, 409)
                    r["code"] = str(data.get("code") or "")[:MAX_CODE]
                    r["version"] += 1; r["presence"][who] = time.time(); save(db)
                    return self.send_json({"ok": True, "version": r["version"]})
                r["comments"] = (r["comments"] + [{"who": who,
                    "text": str(data.get("text") or "")[:500], "at": time.time()}])[-200:]
                r["presence"][who] = time.time(); save(db)
                return self.send_json({"ok": True, "comments": r["comments"][-50:]})
        return self.send_json({"erro": "rota desconhecida"}, 404)

    def _deny(self):
        return self.send_json({"erro": "metodo nao permitido"}, 405)
    do_PUT = do_DELETE = do_PATCH = do_OPTIONS = _deny

    def compile(self, data):
        alvo = str(data.get("target") or "run")
        if alvo not in ("run", "check", "native", "windows"):
            return self.send_json({"erro": "alvo invalido"}, 400)
        code = str(data.get("code") or "")[:MAX_CODE]
        name = clean_name(data.get("name"), 60) or "programa"
        name = re.sub(r"[^A-Za-z0-9._-]", "_", name)
        if not name.endswith(".glofy"): name += ".glofy"
        if not Path(GLOFY_BIN).exists():
            return self.send_json({"erro": "compilador nao instalado no servidor"}, 503)
        if not COMPILE_SLOTS.acquire(blocking=False):
            return self.send_json({"erro": "servidor ocupado compilando, tenta de novo"},
                                  429, {"Retry-After": "10"})
        try:
            tmpbase = DATA / "tmp-compile"; tmpbase.mkdir(exist_ok=True)
            try: os.chmod(tmpbase, 0o700)
            except OSError: pass
            with tempfile.TemporaryDirectory(prefix="glofy-ide-", dir=tmpbase) as td:
                os.chmod(td, 0o700)
                src = Path(td) / name
                src.write_text(code)
                out_name = Path(name).stem + (".exe" if alvo == "windows" else "")
                argv = ["/compiler/glofy", alvo, "/work/" + name]
                if alvo in ("native", "windows"): argv += ["-o", "/work/" + out_name]
                try:
                    res = run_isolated(argv, td, timeout=60, cpu_s=30)
                except subprocess.TimeoutExpired:
                    return self.send_json({"erro": "tempo esgotado (60s)"}, 504)
                if res is None:
                    return self.send_json(
                        {"erro": "isolamento (bwrap) indisponivel: compilacao recusada"}, 503)
                rc, out, err = res
                result = {"ok": rc == 0, "exit": rc, "target": alvo,
                          "stdout": out[-20000:], "stderr": err[-20000:],
                          "command": "glofy " + alvo + " " + name, "isolado": True}
                out_path = Path(td) / out_name
                if alvo in ("native", "windows") and rc == 0 and out_path.exists():
                    import base64
                    result["artifact_name"] = out_name
                    result["artifact_b64"] = base64.b64encode(out_path.read_bytes()).decode()
                    result["artifact_bytes"] = out_path.stat().st_size
                    if alvo == "native":   # prova rodando, tambem isolado
                        try:
                            r = run_isolated(["/work/" + out_name], td, timeout=15, cpu_s=10)
                            if r:
                                result["run_stdout"] = r[1][-20000:]
                                result["run_stderr"] = r[2][-20000:]
                                result["run_exit"] = r[0]
                        except subprocess.TimeoutExpired:
                            result["run_stdout"] = "tempo esgotado ao rodar (15s)"
                            result["run_exit"] = -1
                return self.send_json(result)
        finally:
            COMPILE_SLOTS.release()

if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8800
    bind = os.environ.get("GLOFY_IDE_BIND", "0.0.0.0")
    print(f"GloFy IDE em http://{bind}:{port}/ compilador={GLOFY_BIN} dados={DATA} "
          f"isolamento={'bwrap' if shutil.which('bwrap') else 'AUSENTE (compile recusado)'}",
          flush=True)
    ThreadingHTTPServer((bind, port), Handler).serve_forever()
