#!/usr/bin/env python3
"""Interface visual da GloFy VM, nosso próprio sistema.

A VM em si e 100% GloFy (../glofy-vm.glofy, binario nativo ../glofy-vm).
Este servidor e so a casca da interface: cada botao executa o binario
real da VM com um arquivo de sessao e mostra o painel real que ela
imprime (estado, PC, ciclos, registradores, tela). Nada decorativo.
"""
import json
import os
import re
import subprocess
import tempfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BASE = os.path.dirname(os.path.abspath(__file__))
VM_BIN = os.path.join(BASE, "..", "glofy-vm")
PORT = 8798

MAQUINAS = [
    {"id": "boot", "nome": "GloFyBox-1", "programa": "boot",
     "descricao": "Boot da maquina", "passo": 15},
    {"id": "soma", "nome": "GloFyBox-Soma", "programa": "soma",
     "descricao": "Soma 1..100 com laco", "passo": 45},
    {"id": "fibonacci", "nome": "GloFyBox-Fibonacci", "programa": "fibonacci",
     "descricao": "Fibonacci recursivo, pilha", "passo": 140},
    {"id": "teclado", "nome": "GloFyBox-Teclado", "programa": "teclado",
     "descricao": "Teclado virtual 30 + 12", "passo": 4},
    {"id": "memoria", "nome": "GloFyBox-Memoria", "programa": "memoria",
     "descricao": "RAM virtual LOAD/STORE", "passo": 4},
    {"id": "disco", "nome": "GloFyBox-Disco", "programa": "disco",
     "descricao": "Disco persistente 777", "passo": 10},
]

# estado da sessao por maquina (a execucao e deterministica: cada acao
# roda a VM real ate o orcamento de ciclos da sessao)
SESSAO = {m["id"]: {"ciclos": 0, "snapshot_em": None, "restaurado": False,
                    "ligada": False, "pausada": False} for m in MAQUINAS}


def rodar_vm(maquina, sessao, modo):
    if sessao["restaurado"] and sessao["snapshot_em"] is not None \
            and modo in ("executando", "pausado"):
        modo_vm = "restaurar"
        ciclos = max(0, sessao["ciclos"] - sessao["snapshot_em"])
    else:
        modo_vm = modo
        ciclos = sessao["ciclos"]
    snap = sessao["snapshot_em"] if sessao["snapshot_em"] is not None else -1
    texto = ("// GLOFYVM-SESSION\n"
             f"nome={maquina['nome']}\n"
             f"programa={maquina['programa']}\n"
             f"ciclos={ciclos}\n"
             f"snapshot_em={snap}\n"
             f"modo={modo_vm}\n")
    with tempfile.NamedTemporaryFile("w", suffix=".gvm", delete=False) as f:
        f.write(texto)
        caminho = f.name
    try:
        saida = subprocess.run([VM_BIN, caminho, "run"], capture_output=True,
                               text=True, timeout=30).stdout
    finally:
        os.unlink(caminho)
    return analisar(saida)


def analisar(saida):
    estado = {"bruto": saida}
    m = re.search(r"estado: (\w+) \| RAM: (\d+) celulas \| disco: (\d+) "
                  r"setores \| programa: (\d+) instrucoes", saida)
    if m:
        estado.update(estado=m.group(1), ram=int(m.group(2)),
                      disco_setores=int(m.group(3)),
                      instrucoes=int(m.group(4)))
    m = re.search(r"PC: (\d+) SP: (\d+) Z: (\d+) N: (\d+) ciclos: (\d+)", saida)
    if m:
        estado.update(pc=int(m.group(1)), sp=int(m.group(2)),
                      flag_z=int(m.group(3)), flag_n=int(m.group(4)),
                      ciclos=int(m.group(5)))
    m = re.search(r"R0: (-?[\d.]+) R1: (-?[\d.]+) R2: (-?[\d.]+) "
                  r"R3: (-?[\d.]+) R4: (-?[\d.]+) R5: (-?[\d.]+) "
                  r"R6: (-?[\d.]+) R7: (-?[\d.]+)", saida)
    if m:
        estado["registradores"] = [float(g) if "." in g else int(g)
                                   for g in m.groups()]
    m = re.search(r"--- tela da maquina ---\n(.*?)\n------------------------",
                  saida, re.S)
    estado["tela"] = m.group(1) if m else ""
    estado["eventos"] = re.findall(r"^event .*$", saida, re.M)
    return estado


def acao(maquina_id, nome_acao):
    maquina = next(m for m in MAQUINAS if m["id"] == maquina_id)
    s = SESSAO[maquina_id]
    if nome_acao == "ligar" or nome_acao == "reiniciar":
        s.update(ciclos=maquina["passo"], snapshot_em=None,
                 restaurado=False, ligada=True, pausada=False)
        modo = "executando"
    elif nome_acao == "passo":
        s["ciclos"] += maquina["passo"]
        modo = "executando"
    elif nome_acao == "pausar":
        s["pausada"] = True
        modo = "pausado"
    elif nome_acao == "retomar":
        s["pausada"] = False
        modo = "executando"
    elif nome_acao == "snapshot":
        s["snapshot_em"] = s["ciclos"]
        s["restaurado"] = False
        modo = "pausado" if s["pausada"] else "executando"
    elif nome_acao == "restaurar":
        if s["snapshot_em"] is None:
            return {"erro": "nenhum snapshot existe"}
        s["ciclos"] = s["snapshot_em"]
        s["restaurado"] = True
        s["ligada"] = True
        s["pausada"] = False
        modo = "executando"
    elif nome_acao == "desligar":
        s["ligada"] = False
        s["pausada"] = False
        modo = "desligada"
    elif nome_acao == "estado":
        if not s["ligada"]:
            modo = "desligada"
        elif s["pausada"]:
            modo = "pausado"
        else:
            modo = "executando"
    else:
        return {"erro": "acao desconhecida"}
    estado = rodar_vm(maquina, s, modo)
    estado.update(maquina=maquina, snapshot_em=s["snapshot_em"],
                  ligada=s["ligada"], pausada=s["pausada"])
    return estado


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def responder(self, corpo, tipo="application/json"):
        dados = corpo if isinstance(corpo, bytes) else corpo.encode()
        self.send_response(200)
        self.send_header("Content-Type", tipo)
        self.send_header("Content-Length", str(len(dados)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(dados)

    def do_GET(self):
        caminho = self.path.split("?")[0]
        if caminho in ("/", "/index.html"):
            with open(os.path.join(BASE, "index.html"), "rb") as f:
                self.responder(f.read(), "text/html; charset=utf-8")
        elif caminho == "/api/maquinas":
            self.responder(json.dumps(MAQUINAS))
        else:
            self.send_error(404)

    def do_POST(self):
        if self.path != "/api/acao":
            self.send_error(404)
            return
        tamanho = int(self.headers.get("Content-Length", 0))
        pedido = json.loads(self.rfile.read(tamanho) or b"{}")
        resultado = acao(pedido.get("maquina", "boot"),
                         pedido.get("acao", "estado"))
        self.responder(json.dumps(resultado))


if __name__ == "__main__":
    print(f"GloFy VM interface em http://127.0.0.1:{PORT}/")
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
