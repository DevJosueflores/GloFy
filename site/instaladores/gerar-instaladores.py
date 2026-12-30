#!/usr/bin/env python3
"""Gera os instaladores da GloFy IDE (Windows .exe e Linux .sh/.tar.gz).

Pacote: site + servidor + compilador real + biblioteca std.
Nao publica nada: so grava em ../downloads/.
"""
import os, shutil, struct, subprocess, sys, tarfile, zipfile
from pathlib import Path

SITE = Path(__file__).resolve().parent.parent
LANG = SITE.parent
OUT = SITE / "downloads"
STAGE = Path(os.environ.get("TMPDIR", "/tmp")) / "glofy-ide-instalador"
APP_FILES = ["index.html","ide.js","ide-files.js","ide-plugins.js","ide-preview.js",
             "ide-pro.js","ide-server.js","playground.js","servidor-ide.py",
             "ide-pro-core.glofy","ide-server-core.glofy"]
ASSETS = ["glofy-simbolo-hd.png","glofy-logo-completo-hd.png"]

LAUNCHER_WIN = """@echo off
cd /d "%~dp0app"
where python >nul 2>nul
if %errorlevel%==0 (
  start "" http://127.0.0.1:8800/#ide
  python servidor-ide.py 8800
) else (
  echo Python nao encontrado: abrindo a IDE direto no navegador.
  echo Para conta, projetos salvos e compilacao completa, instale o Python 3.
  start "" "%~dp0app\\index.html#ide"
)
"""

LAUNCHER_LINUX = """#!/bin/sh
cd "$(dirname "$0")/app" || exit 1
if command -v python3 >/dev/null 2>&1; then
  (sleep 1; xdg-open http://127.0.0.1:8800/#ide >/dev/null 2>&1) &
  exec python3 servidor-ide.py 8800
else
  echo "Python 3 nao encontrado: abrindo a IDE direto no navegador."
  xdg-open ./index.html
fi
"""

README = """GloFy IDE
Criada pelo Desenvolvedor Josue Flores no dia 29/12/2026.

Windows: execute GloFy-IDE-Setup-Windows-x86_64.exe (instala em
%LOCALAPPDATA%\\GloFyIDE e cria o atalho na Area de Trabalho).
Linux: execute ./GloFy-IDE-Setup-Linux-x86_64.sh (instala em
~/.local/share/glofy-ide e cria o atalho no menu de aplicativos).

A IDE abre no navegador. Com Python 3 instalado, o servidor local sobe
junto: conta, projetos salvos, colaboracao, loja e compilacao de
qualquer programa (Linux ELF e Windows .exe) dentro da IDE.
Sem Python, a IDE abre direto do arquivo (editor, plugins e previa).
"""

INSTALL_LINUX = """#!/bin/sh
# Instalador da GloFy IDE para Linux x86-64 (autoextraivel).
set -e
DEST="${XDG_DATA_HOME:-$HOME/.local/share}/glofy-ide"
mkdir -p "$DEST"
# o pacote tar.gz vem anexado depois da linha __PACOTE__
LINHA=$(awk '/^__PACOTE__$/{print NR+1; exit}' "$0")
tail -n +"$LINHA" "$0" | tar -xzf - -C "$DEST"
chmod +x "$DEST/glofy-ide" "$DEST/app/compilador/glofy" 2>/dev/null || true
mkdir -p "$HOME/.local/share/applications" "$HOME/.local/bin"
ln -sf "$DEST/glofy-ide" "$HOME/.local/bin/glofy-ide"
cat > "$HOME/.local/share/applications/glofy-ide.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=GloFy IDE
Comment=Ambiente de desenvolvimento da linguagem GloFy
Exec=$DEST/glofy-ide
Icon=$DEST/app/assets/glofy-simbolo-hd.png
Terminal=true
Categories=Development;IDE;
EOF
echo "GloFy IDE instalada em: $DEST"
echo "Abra pelo menu de aplicativos ou pelo comando: glofy-ide"
exit 0
__PACOTE__
"""

def stage_app(dest: Path, windows: bool):
    app = dest / "app"
    (app / "assets").mkdir(parents=True)
    for f in APP_FILES:
        shutil.copy2(SITE / f, app / f)
    for a in ASSETS:
        shutil.copy2(SITE / "assets" / a, app / "assets" / a)
    comp = app / "compilador"
    (comp / "std").mkdir(parents=True)
    for s in (LANG / "std").glob("*.glofy"):
        shutil.copy2(s, comp / "std" / s.name)
    if windows:
        shutil.copy2(LANG / "generated/windows/glofy-compiler.exe", comp / "glofy.exe")
        (dest / "GloFy-IDE.bat").write_text(LAUNCHER_WIN)
    else:
        shutil.copy2(LANG / "target/release/glofy", comp / "glofy")
        subprocess.run(["strip", str(comp / "glofy")], check=False)
        os.chmod(comp / "glofy", 0o755)
        (dest / "glofy-ide").write_text(LAUNCHER_LINUX)
        os.chmod(dest / "glofy-ide", 0o755)
    (dest / "LEIA-ME.txt").write_text(README)

def build_linux():
    root = STAGE / "linux"
    if root.exists(): shutil.rmtree(root)
    root.mkdir(parents=True)
    stage_app(root, windows=False)
    tar_path = OUT / "GloFy-IDE-Linux-x86_64.tar.gz"
    with tarfile.open(tar_path, "w:gz") as tar:
        for p in sorted(root.rglob("*")):
            if p.is_file():
                tar.add(p, arcname=str(p.relative_to(root)))
    sh_path = OUT / "GloFy-IDE-Setup-Linux-x86_64.sh"
    with open(sh_path, "wb") as out:
        out.write(INSTALL_LINUX.encode())
        out.write(tar_path.read_bytes())
    os.chmod(sh_path, 0o755)
    return sh_path, tar_path

def build_windows():
    root = STAGE / "windows"
    if root.exists(): shutil.rmtree(root)
    root.mkdir(parents=True)
    stage_app(root, windows=True)
    # pacote ZIP stored (o instalador PE extrai sem biblioteca)
    zip_path = STAGE / "pacote-windows.zip"
    with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_STORED) as z:
        for p in sorted(root.rglob("*")):
            if p.is_file():
                z.write(p, str(p.relative_to(root)))
    # compila o instalador PE (kernel32 apenas)
    work = STAGE / "build-win"; work.mkdir(exist_ok=True)
    obj = work / "instalador.obj"
    subprocess.run(["clang","--target=x86_64-pc-windows-msvc","-O2","-fno-stack-protector",
                    "-c","-o",str(obj),str(SITE/"instaladores/instalador-windows.c")], check=True)
    exports = ["CreateFileA","ReadFile","WriteFile","CloseHandle","GetFileSize",
               "SetFilePointer","CreateDirectoryA","GetEnvironmentVariableA",
               "GetModuleFileNameA","GetStdHandle","ExitProcess","VirtualAlloc"]
    (work/"kernel32.def").write_text("LIBRARY kernel32.dll\nEXPORTS\n" +
                                     "".join(f"    {e}\n" for e in exports))
    dlltool = work / "llvm-dlltool"
    if not dlltool.exists():
        dlltool.symlink_to(shutil.which("llvm-ar"))
    subprocess.run([str(dlltool),"-m","i386:x86-64","-d",str(work/"kernel32.def"),
                    "-l",str(work/"kernel32.lib")], check=True)
    exe = OUT / "GloFy-IDE-Setup-Windows-x86_64.exe"
    base = work / "instalador-base.exe"
    subprocess.run(["ld.lld","-flavor","link","/subsystem:console",
                    "/entry:mainCRTStartup",f"/out:{base}",str(obj),
                    str(work/"kernel32.lib")], check=True)
    payload = zip_path.read_bytes()
    base_bytes = base.read_bytes()
    with open(exe, "wb") as out:
        out.write(base_bytes)
        out.write(payload)
        out.write(b"GLOFYIDE" + struct.pack("<II", len(base_bytes), len(payload)))
    # tambem o pacote .zip para quem prefere extrair na mao
    zip_out = OUT / "GloFy-IDE-Windows-x86_64.zip"
    with zipfile.ZipFile(zip_out, "w", zipfile.ZIP_DEFLATED) as z:
        for p in sorted(root.rglob("*")):
            if p.is_file():
                z.write(p, "GloFyIDE/" + str(p.relative_to(root)))
    return exe, zip_out

if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    for p in build_linux() + build_windows():
        print(p.name, p.stat().st_size)
