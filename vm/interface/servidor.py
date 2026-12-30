#!/usr/bin/env python3
"""Interface visual da GloFy VM, nosso próprio sistema.

A VM em si e 100% GloFy (../glofy-vm.glofy, binario nativo ../glofy-vm).
Este servidor e so a casca da interface: cada botao executa o binario
real da VM com um arquivo de sessao e mostra o painel real que ela
imprime (estado, PC, ciclos, registradores, tela). Nada decorativo.
"""
import base64
import hashlib
import io
import ipaddress
import json
import os
import re
import select
import struct
import subprocess
import socket
import tempfile
import time
import wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BASE = os.path.dirname(os.path.abspath(__file__))
VM_BIN = os.path.join(BASE, "..", "glofy-vm")
X86_BIN = os.path.join(BASE, "..", "glofy-x86")
ISO_TESTE = os.path.join(BASE, "..", "guests", "glofy-teste.iso")
PORT = 8798
# ISO grande esparsa sob demanda: o arquivo fica no disco do
# hospedeiro (upload em fluxo) e a camada x86 em GloFy so recebe
# os setores que o convidado pede (estado precisa_setor).
ISO_MAX = 16 * 1024 * 1024 * 1024
# Limites sãos do loop determinístico (rerun a cada entrada nova):
# quadros/respostas de rede, setores de HD sob demanda e áudio.
REDE_MAX_QUADROS = 256
REDE_MAX_RESPOSTAS = 256
HD_MAX_SETORES_FORNECIDOS = 2048
HD_SETOR_BYTES = 512
DISCO_PERSISTENTE_BYTES = 1024 * 1024 * 1024       # 1 GiB esparso
DISCO_PERSISTENTE_MAX = 2 * 1024 ** 4              # ate 2 TiB esparso
AUDIO_PCM_MAX = 2 * 1024 * 1024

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


def _tokens_cfg(cfg):
    cfg = cfg or {}
    rede = {"desconectado": 0, "nat": 1, "bridge": 2, "wifi": 3}.get(
        str(cfg.get("rede_modo", "nat")).lower(), 1)
    return (f"rede={rede} cabo={1 if cfg.get('rede_cabo', True) else 0} "
            f"audio={1 if cfg.get('audio', True) else 0} "
            f"volume={int(cfg.get('audio_volume', 80))} "
            f"usb={1 if cfg.get('usb', True) else 0} "
            f"video_mb={max(16, min(32768, int(cfg.get('video_mb', 32768))))} "
            f"gpus={max(1, min(10, int(cfg.get('gpus', 4))))} "
            f"nucleos={max(1, min(60, int(cfg.get('nucleos', 60))))}")


# ------------------------------------------------------------------
# Rede NAT user-mode (bridge/wifi usam a mesma saída NAT: sem TAP nem
# privilégio não existe bridge L2 crua; o convidado fica isolado e
# só sai por sockets reais do hospedeiro). Protocolo com o núcleo
# GloFy: painel emite `rede_saida_hex: <hex>` por quadro externo e a
# sessão recebe respostas como linhas `R <hex>`.
# ------------------------------------------------------------------

def _checksum(dados):
    if len(dados) % 2:
        dados += b"\0"
    soma = sum(struct.unpack("!%dH" % (len(dados) // 2), dados))
    while soma >> 16:
        soma = (soma & 0xFFFF) + (soma >> 16)
    return (~soma) & 0xFFFF


def _mac_bytes(mac):
    if isinstance(mac, (bytes, bytearray)):
        return bytes(mac).ljust(6, b"\0")[:6]
    return bytes(int(p, 16) for p in str(mac).split(":"))


def montar_quadro_ethernet(mac_dst, mac_src, ethertype, payload):
    quadro = _mac_bytes(mac_dst) + _mac_bytes(mac_src) + \
        struct.pack("!H", ethertype) + payload
    return quadro.ljust(60, b"\0")   # mínimo Ethernet


def montar_ipv4(src, dst, proto, payload, ident=0, ttl=64):
    total = 20 + len(payload)
    cab = struct.pack("!BBHHHBBH", 0x45, 0, total, ident & 0xFFFF,
                      0x4000, ttl, proto, 0) + \
        socket.inet_aton(src) + socket.inet_aton(dst)
    cab = cab[:10] + struct.pack("!H", _checksum(cab)) + cab[12:]
    return cab + payload


def _pseudo_checksum(src, dst, proto, segmento):
    pseudo = socket.inet_aton(src) + socket.inet_aton(dst) + \
        struct.pack("!BBH", 0, proto, len(segmento))
    return _checksum(pseudo + segmento)


def construir_quadro_udp(mac_src, mac_dst, src, sport, dst, dport,
                         payload, ident=0):
    segmento = struct.pack("!HHHH", sport, dport, 8 + len(payload), 0) \
        + payload
    soma = _pseudo_checksum(src, dst, 17, segmento) or 0xFFFF
    segmento = segmento[:6] + struct.pack("!H", soma) + segmento[8:]
    return montar_quadro_ethernet(
        mac_dst, mac_src, 0x0800,
        montar_ipv4(src, dst, 17, segmento, ident))


def analisar_quadro(quadro):
    """Parse Ethernet (+VLAN) / ARP / IPv4. None se não reconhecer."""
    if len(quadro) < 14:
        return None
    mac_dst, mac_src = quadro[0:6], quadro[6:12]
    ethertype = struct.unpack("!H", quadro[12:14])[0]
    desloc = 14
    if ethertype == 0x8100 and len(quadro) >= 18:      # VLAN 802.1Q
        ethertype = struct.unpack("!H", quadro[16:18])[0]
        desloc = 18
    info = {"mac_dst": mac_dst, "mac_src": mac_src,
            "ethertype": ethertype, "payload": quadro[desloc:]}
    if ethertype == 0x0806:
        info["tipo"] = "arp"
        return info
    if ethertype != 0x0800:
        info["tipo"] = "outro"
        return info
    ip = info["payload"]
    if len(ip) < 20 or ip[0] >> 4 != 4:
        return None
    ihl = (ip[0] & 0x0F) * 4
    if ihl < 20 or len(ip) < ihl:
        return None
    total = struct.unpack("!H", ip[2:4])[0]
    frag = struct.unpack("!H", ip[6:8])[0]
    info.update(tipo="ipv4", proto=ip[9],
                src=socket.inet_ntoa(ip[12:16]),
                dst=socket.inet_ntoa(ip[16:20]),
                fragmentado=bool(frag & 0x3FFF),
                ip_payload=ip[ihl:total] if 20 <= total <= len(ip)
                else ip[ihl:])
    return info


class NatUsuario:
    """NAT user-mode real: UDP/TCP/ICMP por sockets do hospedeiro,
    ARP do gateway e DHCP mínimo (10.0.2.15/24, gateway 10.0.2.2,
    DNS 10.0.2.3 — convenção slirp; 10.0.2.2 aponta para o
    hospedeiro 127.0.0.1 e 10.0.2.3:53 para o resolvedor real)."""

    MAC_GATEWAY = bytes.fromhex("525400123502")

    def __init__(self, cfg=None):
        cfg = cfg or {}
        self.modo = str(cfg.get("rede_modo", "nat")).lower()
        self.cabo = bool(cfg.get("rede_cabo", True))
        self.ativo = self.cabo and self.modo != "desconectado"
        self.stats = {"udp": 0, "tcp": 0, "icmp": 0, "arp": 0,
                      "dhcp": 0, "respostas": 0, "descartados": 0,
                      "erros": 0}
        self.detalhes = []
        self.tcp = {}          # chave -> conexão (socket real)
        self._ident = 0

    def _detalhe(self, texto):
        if len(self.detalhes) < 50:
            self.detalhes.append(texto)

    def _proximo_ident(self):
        self._ident = (self._ident + 1) & 0xFFFF
        return self._ident

    def _mac_gateway(self, info):
        if info["mac_dst"] not in (b"\xff" * 6, b"\0" * 6):
            return info["mac_dst"]
        return self.MAC_GATEWAY

    def _dns_real(self):
        try:
            with open("/etc/resolv.conf") as f:
                for linha in f:
                    partes = linha.split()
                    if len(partes) >= 2 and partes[0] == "nameserver":
                        ipaddress.IPv4Address(partes[1])
                        return partes[1]
        except Exception:
            pass
        return "1.1.1.1"

    def _destino_real(self, dst, dport=None):
        try:
            ip = ipaddress.ip_address(dst)
        except ValueError:
            return None
        if ip.is_multicast or dst in ("0.0.0.0", "255.255.255.255"):
            return None
        if dst.startswith("10.0.2."):
            return self._dns_real() if dport == 53 else "127.0.0.1"
        return dst

    def processar(self, quadro):
        """Um quadro externo do convidado -> lista de quadros R."""
        if not self.ativo:
            self.stats["descartados"] += 1
            return []
        info = analisar_quadro(quadro)
        if info is None:
            self.stats["descartados"] += 1
            return []
        try:
            if info["tipo"] == "arp":
                respostas = self._arp(info)
            elif info["tipo"] == "ipv4" and not info["fragmentado"]:
                if info["proto"] == 17:
                    respostas = self._udp(info)
                elif info["proto"] == 6:
                    respostas = self._tcp(info)
                elif info["proto"] == 1:
                    respostas = self._icmp(info)
                else:
                    self.stats["descartados"] += 1
                    respostas = []
            else:
                self.stats["descartados"] += 1
                respostas = []
        except Exception:
            self.stats["erros"] += 1
            respostas = []
        self.stats["respostas"] += len(respostas)
        return respostas

    # -- ARP: responde pelo gateway/qualquer IP externo ----------
    def _arp(self, info):
        p = info["payload"]
        if len(p) < 28:
            self.stats["descartados"] += 1
            return []
        oper = struct.unpack("!H", p[6:8])[0]
        mac_remetente, ip_remetente = p[8:14], socket.inet_ntoa(p[14:18])
        ip_alvo = socket.inet_ntoa(p[24:28])
        if oper != 1 or ip_alvo == ip_remetente:
            self.stats["descartados"] += 1
            return []
        self.stats["arp"] += 1
        mac_gw = self._mac_gateway(info)
        resposta = struct.pack("!HHBBH", 1, 0x0800, 6, 4, 2) + mac_gw + \
            socket.inet_aton(ip_alvo) + mac_remetente + \
            socket.inet_aton(ip_remetente)
        self._detalhe(f"ARP quem é {ip_alvo} -> gateway responde")
        return [montar_quadro_ethernet(mac_remetente, mac_gw,
                                       0x0806, resposta)]

    # -- UDP ------------------------------------------------------
    def _udp(self, info):
        seg = info["ip_payload"]
        if len(seg) < 8:
            self.stats["descartados"] += 1
            return []
        sport, dport, comp = struct.unpack("!HHH", seg[:6])
        dados = seg[8:comp] if 8 <= comp <= len(seg) else seg[8:]
        if sport == 68 and dport == 67:
            return self._dhcp(info, dados)
        destino = self._destino_real(info["dst"], dport)
        if destino is None:
            self.stats["descartados"] += 1
            return []
        self.stats["udp"] += 1
        self._detalhe(f"UDP {info['src']}:{sport} -> "
                      f"{info['dst']}:{dport} ({len(dados)}B)")
        respostas = []
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            sock.settimeout(0.8)
            sock.connect((destino, dport))   # só aceita resposta dele
            sock.send(dados)
            while len(respostas) < 4:
                try:
                    recebido = sock.recv(65535)
                except socket.timeout:
                    break
                respostas.append(construir_quadro_udp(
                    self._mac_gateway(info), info["mac_src"],
                    info["dst"], dport, info["src"], sport, recebido,
                    self._proximo_ident()))
                sock.settimeout(0.05)   # drena respostas extras
        except OSError:
            self.stats["erros"] += 1
        finally:
            sock.close()
        return respostas

    def _dhcp(self, info, dados):
        if len(dados) < 240 or dados[236:240] != b"\x63\x82\x53\x63":
            self.stats["descartados"] += 1
            return []
        tipo_msg = None
        i = 240
        while i < len(dados) and dados[i] != 255:
            if dados[i] == 0:
                i += 1
                continue
            if i + 1 >= len(dados):
                break
            if dados[i] == 53 and dados[i + 1] >= 1:
                tipo_msg = dados[i + 2]
            i += 2 + dados[i + 1]
        if tipo_msg not in (1, 3):     # DISCOVER / REQUEST
            self.stats["descartados"] += 1
            return []
        self.stats["dhcp"] += 1
        chaddr = dados[28:34]
        bootp = bytearray(236)
        bootp[0], bootp[1], bootp[2] = 2, 1, 6
        bootp[4:8] = dados[4:8]                       # xid
        bootp[16:20] = socket.inet_aton("10.0.2.15")  # yiaddr
        bootp[20:24] = socket.inet_aton("10.0.2.2")   # siaddr
        bootp[28:34] = chaddr
        opcoes = bytes([53, 1, 2 if tipo_msg == 1 else 5,
                        54, 4]) + socket.inet_aton("10.0.2.2") + \
            bytes([51, 4]) + struct.pack("!I", 86400) + \
            bytes([1, 4]) + socket.inet_aton("255.255.255.0") + \
            bytes([3, 4]) + socket.inet_aton("10.0.2.2") + \
            bytes([6, 4]) + socket.inet_aton("10.0.2.3") + bytes([255])
        payload = bytes(bootp) + b"\x63\x82\x53\x63" + opcoes
        sem_ip = info["src"] == "0.0.0.0"
        self._detalhe("DHCP " + ("OFFER" if tipo_msg == 1 else "ACK") +
                      " 10.0.2.15")
        return [construir_quadro_udp(
            self._mac_gateway(info),
            b"\xff" * 6 if sem_ip else chaddr,
            "10.0.2.2", 67,
            "255.255.255.255" if sem_ip else "10.0.2.15", 68,
            payload, self._proximo_ident())]

    # -- ICMP echo -------------------------------------------------
    def _icmp(self, info):
        seg = info["ip_payload"]
        if len(seg) < 8 or seg[0] != 8:      # só echo request
            self.stats["descartados"] += 1
            return []
        destino = self._destino_real(info["dst"])
        if destino is None:
            self.stats["descartados"] += 1
            return []
        self.stats["icmp"] += 1
        ident, seq = struct.unpack("!HH", seg[4:8])
        corpo = seg[8:]
        self._detalhe(f"ICMP echo -> {info['dst']}")
        vivo = False
        try:    # ping socket (sem privilégio no Linux moderno)
            sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM,
                                 socket.IPPROTO_ICMP)
            try:
                sock.settimeout(1.0)
                pacote = struct.pack("!BBHHH", 8, 0, 0, ident, seq) + corpo
                pacote = pacote[:2] + \
                    struct.pack("!H", _checksum(pacote)) + pacote[4:]
                sock.connect((destino, 0))
                sock.send(pacote)
                while True:
                    recebido = sock.recv(65535)
                    if recebido and recebido[0] == 0:
                        vivo = True
                        break
            finally:
                sock.close()
        except OSError:
            try:    # reserva: ping do sistema, sem shell
                proc = subprocess.run(
                    ["ping", "-n", "-c", "1", "-W", "1", destino],
                    capture_output=True, timeout=3)
                vivo = proc.returncode == 0
            except Exception:
                vivo = False
        if not vivo and info["dst"].startswith("10.0.2."):
            # gateway/hospedeiro virtual: quem responde somos nós,
            # e o hospedeiro está vivo por definição. IP externo
            # sem permissão de ICMP fica sem resposta (sem fingir).
            vivo = True
            self._detalhe("ICMP gateway virtual respondeu")
        if not vivo:
            return []
        resposta = struct.pack("!BBHHH", 0, 0, 0, ident, seq) + corpo
        resposta = resposta[:2] + \
            struct.pack("!H", _checksum(resposta)) + resposta[4:]
        return [montar_quadro_ethernet(
            info["mac_src"], self._mac_gateway(info), 0x0800,
            montar_ipv4(info["dst"], info["src"], 1, resposta,
                        self._proximo_ident()))]

    # -- TCP básico ------------------------------------------------
    def _quadro_tcp(self, mac_dst, mac_src, src, sport, dst, dport,
                    seq, ack, flags, payload=b""):
        cab = struct.pack("!HHIIBBHHH", sport, dport,
                          seq & 0xFFFFFFFF, ack & 0xFFFFFFFF,
                          5 << 4, flags, 65535, 0, 0)
        soma = _pseudo_checksum(src, dst, 6, cab + payload)
        cab = cab[:16] + struct.pack("!H", soma) + cab[18:]
        return montar_quadro_ethernet(
            mac_dst, mac_src, 0x0800,
            montar_ipv4(src, dst, 6, cab + payload,
                        self._proximo_ident()))

    @staticmethod
    def _diff_seq(a, b):
        return ((a - b + 0x80000000) & 0xFFFFFFFF) - 0x80000000

    def _fechar_tcp(self, chave):
        conn = self.tcp.pop(chave, None)
        if conn:
            try:
                conn["sock"].close()
            except OSError:
                pass

    def _receber_tcp(self, conn, espera):
        """Lê do socket real e devolve quadros PSH+ACK/FIN+ACK."""
        quadros = []
        total = 0
        sock = conn["sock"]
        while total < 65536:
            sock.settimeout(espera if total == 0 else 0.05)
            try:
                dados = sock.recv(1460)
            except socket.timeout:
                break
            except OSError:
                dados = b""
            if not dados:                       # remoto fechou
                if not conn["fin_enviado"]:
                    quadros.append(self._quadro_tcp(
                        conn["mac_guest"], conn["mac_gateway"],
                        conn["ip_dest"], conn["dport"],
                        conn["ip_guest"], conn["sport"],
                        conn["seq_ours"], conn["ack_guest"], 0x11))
                    conn["seq_ours"] = (conn["seq_ours"] + 1) & 0xFFFFFFFF
                    conn["fin_enviado"] = True
                break
            quadros.append(self._quadro_tcp(
                conn["mac_guest"], conn["mac_gateway"],
                conn["ip_dest"], conn["dport"],
                conn["ip_guest"], conn["sport"],
                conn["seq_ours"], conn["ack_guest"], 0x18, dados))
            conn["seq_ours"] = (conn["seq_ours"] + len(dados)) & 0xFFFFFFFF
            total += len(dados)
        return quadros

    def _tcp(self, info):
        seg = info["ip_payload"]
        if len(seg) < 20:
            self.stats["descartados"] += 1
            return []
        sport, dport, seq, ack = struct.unpack("!HHII", seg[:12])
        desloc = (seg[12] >> 4) * 4
        flags = seg[13]
        dados = seg[desloc:] if 20 <= desloc <= len(seg) else b""
        FIN, SYN, RST, PSH, ACK = 0x01, 0x02, 0x04, 0x08, 0x10
        chave = (info["src"], sport, info["dst"], dport)
        mac_gw = self._mac_gateway(info)
        self.stats["tcp"] += 1

        if flags & RST:
            self._fechar_tcp(chave)
            return []

        if (flags & SYN) and not (flags & ACK):
            conn = self.tcp.get(chave)
            if conn and conn["ack_guest"] == (seq + 1) & 0xFFFFFFFF:
                # retransmissão do mesmo SYN: repete o SYN+ACK
                return [self._quadro_tcp(
                    info["mac_src"], mac_gw, info["dst"], dport,
                    info["src"], sport, conn["isn_ours"],
                    conn["ack_guest"], SYN | ACK)]
            self._fechar_tcp(chave)
            destino = self._destino_real(info["dst"], dport)
            if destino is None:
                self.stats["descartados"] += 1
                return []
            self._detalhe(f"TCP SYN {info['src']}:{sport} -> "
                          f"{info['dst']}:{dport}")
            try:
                sock = socket.create_connection((destino, dport),
                                                timeout=3)
            except OSError:
                self.stats["erros"] += 1
                return [self._quadro_tcp(
                    info["mac_src"], mac_gw, info["dst"], dport,
                    info["src"], sport, 0, (seq + 1) & 0xFFFFFFFF,
                    RST | ACK)]
            isn = int.from_bytes(hashlib.sha256(
                repr((chave, seq)).encode()).digest()[:4], "big")
            conn = {"sock": sock, "mac_guest": info["mac_src"],
                    "mac_gateway": mac_gw, "ip_guest": info["src"],
                    "ip_dest": info["dst"], "sport": sport,
                    "dport": dport, "isn_ours": isn,
                    "seq_ours": (isn + 1) & 0xFFFFFFFF,
                    "ack_guest": (seq + 1) & 0xFFFFFFFF,
                    "fin_enviado": False}
            self.tcp[chave] = conn
            return [self._quadro_tcp(
                info["mac_src"], mac_gw, info["dst"], dport,
                info["src"], sport, isn, conn["ack_guest"], SYN | ACK)]

        conn = self.tcp.get(chave)
        if conn is None:
            ack_rst = (seq + len(dados) +
                       (1 if flags & (SYN | FIN) else 0)) & 0xFFFFFFFF
            return [self._quadro_tcp(
                info["mac_src"], mac_gw, info["dst"], dport,
                info["src"], sport, ack if flags & ACK else 0,
                ack_rst, RST | ACK)]
        conn["mac_guest"], conn["mac_gateway"] = info["mac_src"], mac_gw
        fim = (seq + len(dados)) & 0xFFFFFFFF
        if dados:
            try:
                conn["sock"].sendall(dados)
            except OSError:
                self.stats["erros"] += 1
                self._fechar_tcp(chave)
                return [self._quadro_tcp(
                    info["mac_src"], mac_gw, info["dst"], dport,
                    info["src"], sport, conn["seq_ours"], fim, RST | ACK)]
            if self._diff_seq(fim, conn["ack_guest"]) > 0:
                conn["ack_guest"] = fim
        if flags & FIN:
            fim_fin = (fim + 1) & 0xFFFFFFFF
            if self._diff_seq(fim_fin, conn["ack_guest"]) > 0:
                conn["ack_guest"] = fim_fin
            try:
                conn["sock"].shutdown(socket.SHUT_WR)
            except OSError:
                pass
        espera = 0.8 if (dados or flags & FIN) else 0.3
        quadros = self._receber_tcp(conn, espera)
        if not quadros and (dados or flags & FIN):
            quadros = [self._quadro_tcp(
                info["mac_src"], mac_gw, info["dst"], dport,
                info["src"], sport, conn["seq_ours"],
                conn["ack_guest"], ACK)]
        if conn["fin_enviado"] and flags & FIN:
            self._fechar_tcp(chave)
        return quadros

    def poll_tcp(self, espera=0.25):
        """Dados que chegaram sem quadro novo do convidado."""
        abertos = [(c, conn) for c, conn in list(self.tcp.items())
                   if not conn["fin_enviado"]]
        if not abertos:
            return []
        try:
            prontos, _, _ = select.select(
                [conn["sock"] for _, conn in abertos], [], [], espera)
        except (OSError, ValueError):
            return []
        quadros = []
        for chave, conn in abertos:
            if conn["sock"] in prontos:
                quadros += self._receber_tcp(conn, 0.05)
        self.stats["respostas"] += len(quadros)
        return quadros

    def tem_tcp_aberto(self):
        return any(not c["fin_enviado"] for c in self.tcp.values())

    def fechar(self):
        for chave in list(self.tcp):
            self._fechar_tcp(chave)


# ------------------------------------------------------------------
# Disco persistente: interface/discos/<nome>.img esparso (1 GiB ao
# criar). Setores só sob demanda (`precisa_setor_hd:` -> linha
# `H <lba> <hex512>`); escritas do painel (`disco_escrita:`) são
# aplicadas no arquivo, deduplicadas entre reruns determinísticos.
# ------------------------------------------------------------------

def _nome_disco_seguro(nome):
    nome = os.path.basename(str(nome or "").strip())
    for sufixo in (".img", ".glofy-vdi"):
        if nome.lower().endswith(sufixo):
            nome = nome[:-len(sufixo)]
    nome = re.sub(r"[^A-Za-z0-9_-]", "_", nome)[:40].strip("_-")
    return nome or None


def garantir_disco_persistente(nome, gb=1, crescer=False):
    seguro = _nome_disco_seguro(nome)
    if not seguro:
        return None
    pasta = os.path.join(BASE, "discos")
    os.makedirs(pasta, exist_ok=True)
    caminho = os.path.join(pasta, seguro + ".img")
    alvo = DISCO_PERSISTENTE_BYTES
    if crescer:
        alvo = max(alvo, min(2048, int(gb or 1)) * 1024 ** 3)
    if not os.path.exists(caminho):
        with open(caminho, "wb") as f:
            f.truncate(alvo)            # esparso: não pesa no disco
    elif crescer and os.path.getsize(caminho) < alvo:
        with open(caminho, "r+b") as f:  # só cresce, preserva dados
            f.truncate(alvo)
    return {"nome": seguro, "arquivo": os.path.basename(caminho),
            "caminho": caminho, "bytes": os.path.getsize(caminho)}


def ler_setor_hd(caminho, lba):
    with open(caminho, "rb") as f:
        f.seek(int(lba) * HD_SETOR_BYTES)
        return f.read(HD_SETOR_BYTES).ljust(HD_SETOR_BYTES, b"\0")


def aplicar_escrita_hd(caminho, lba, dados):
    dados = bytes(dados)[:HD_SETOR_BYTES].ljust(HD_SETOR_BYTES, b"\0")
    fim = (int(lba) + 1) * HD_SETOR_BYTES
    if lba < 0 or fim > DISCO_PERSISTENTE_MAX:
        return False
    with open(caminho, "r+b") as f:
        if os.fstat(f.fileno()).st_size < fim:
            f.truncate(fim)             # estende esparso sob demanda
        f.seek(int(lba) * HD_SETOR_BYTES)
        f.write(dados)
    return True


def gerar_wav_base64(pcm, taxa):
    taxa = max(4000, min(96000, int(taxa or 22050)))
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(1)               # PCM 8-bit unsigned mono
        w.setframerate(taxa)
        w.writeframes(pcm)
    return base64.b64encode(buf.getvalue()).decode()


def _analisar_painel_extra(saida, estado):
    """Linhas novas do painel: gráfico genérico/VESA, EFI,
    registradores 64-bit e áudio PCM (painel antigo não as tem)."""
    graficos = re.findall(
        r"^grafico: (\d+)x(\d+)(?: (\S+))? pixels_nao_zero=(\d+) "
        r"checksum=(\d+)", saida, re.M)
    if graficos:
        larg, alt, modo, pixels, soma = graficos[-1]
        estado.update(grafico_largura=int(larg), grafico_altura=int(alt),
                      grafico_modo=modo or "vesa",
                      grafico_pixels=int(pixels),
                      grafico_checksum=int(soma))
    amostras = re.findall(r"amostra=(\d+)x(\d+)", saida)
    if amostras:
        estado.update(grafico_amostra_largura=int(amostras[-1][0]),
                      grafico_amostra_altura=int(amostras[-1][1]))
    smps = re.findall(
        r"^smp: nucleos=(\d+) rodando=(\d+) wait_sipi=(\d+) "
        r"hlt=(\d+) ipi=(\d+)", saida, re.M)
    if smps:
        n_, rod_, wait_, hlt_, ipi_ = smps[-1]
        estado.update(smp_nucleos=int(n_), smp_rodando=int(rod_),
                      smp_wait_sipi=int(wait_), smp_hlt=int(hlt_),
                      smp_ipi=int(ipi_))
    gpus = re.findall(
        r"^gpu: GloFy GPU placas=(\d+) vram_mb_por_placa=(\d+) "
        r"vram_total_mb=(\d+) vram_paginas=(\d+).*?"
        r"comandos=(\d+) pixels_motor=(\d+)", saida, re.M)
    if gpus:
        pl_, vpp_, vt_, vp_, cmd_, px_ = gpus[-1]
        estado.update(gpu_placas=int(pl_), gpu_vram_mb=int(vpp_),
                      gpu_vram_total_mb=int(vt_),
                      gpu_vram_paginas=int(vp_),
                      gpu_comandos=int(cmd_), gpu_pixels=int(px_))
    rles = re.findall(r"^grafico_rle: ([0-9A-Fa-fx:,]+)$", saida, re.M)
    if rles:
        estado["grafico_rle"] = rles[-1]
    efis = re.findall(r"^efi: (.*)$", saida, re.M)
    if efis:
        estado["efi"] = "\n".join(efis)
    m = re.search(r"RAX: (\w+) RBX: (\w+) RCX: (\w+) RDX: (\w+) "
                  r"RSP: (\w+) RIP: (\w+)", saida)
    if m:
        estado["registradores_64"] = list(m.groups())
    hexes = re.findall(r"^audio_pcm_hex: ([0-9A-Fa-f]+)$", saida, re.M)
    if hexes:
        try:
            pcm = b"".join(bytes.fromhex(h) for h in hexes
                           if len(h) % 2 == 0)[:AUDIO_PCM_MAX]
        except ValueError:
            pcm = b""
        if pcm:
            taxas = re.findall(r"^audio_pcm_taxa: (\d+)$", saida, re.M)
            taxa = int(taxas[-1]) if taxas else 22050
            estado.update(audio_pcm_bytes=len(pcm), audio_pcm_taxa=taxa,
                          audio_wav_base64=gerar_wav_base64(pcm, taxa))
    return estado


PASTAS_ISO = [os.path.expanduser(p) for p in
              ("~/Downloads", "~/Documentos", "~/Área de trabalho",
               "~/Desktop", "~", "~/Projetos/glofy-vm/isos",
               "~/workspace/glofy-vm/isos")]


def isos_locais():
    """ISOs ja no computador do hospedeiro: o seletor de arquivo
    do navegador (Flatpak/portal) pode nao abrir; esta lista
    permite montar a ISO direto do disco, sem upload."""
    achadas = []
    vistos = set()
    for pasta in PASTAS_ISO:
        try:
            nomes = sorted(os.listdir(pasta))
        except OSError:
            continue
        for nome in nomes:
            if not nome.lower().endswith((".iso", ".img")):
                continue
            caminho = os.path.join(pasta, nome)
            real = os.path.realpath(caminho)
            if real in vistos or not os.path.isfile(real):
                continue
            vistos.add(real)
            achadas.append({"nome": nome, "caminho": real,
                            "bytes": os.path.getsize(real)})
    return achadas


def iso_local_valida(caminho):
    real = os.path.realpath(caminho or "")
    return real if any(i["caminho"] == real
                       for i in isos_locais()) else None

def bootar_iso_arquivo(caminho, nome, ram_paginas=256, maquina=None,
                       ram_gb=16, cfg=None):
    """Boota ISO de qualquer tamanho (ate 16 GiB) entregando a
    camada x86 em GloFy somente os setores pedidos pelo
    convidado. Quem analisa El Torito e boota e a GloFy; esta
    casca so le setores do arquivo sob demanda."""
    total = os.path.getsize(caminho)
    if total == 0:
        return {"erro": "arquivo vazio"}
    if total > ISO_MAX:
        return {"erro": "ISO maior que 16 GiB (teto atual da interface)"}
    ram_gb = max(1, min(2048, int(ram_gb or 2048)))
    # RAM montada em GB vira limite de paginas esparsas de 4 KiB
    ram_paginas = min(536870912, ram_gb * 262144)
    setor = 2048
    fornecidos = {}
    with open(caminho, "rb") as f:
        for lba in range(16, 32):
            if (lba + 1) * setor <= total:
                f.seek(lba * setor)
                fornecidos[lba] = f.read(setor)
    cfg = cfg or {}
    disco = garantir_disco_persistente(cfg.get("disco_persistente")) \
        if cfg.get("disco_persistente") else None
    nat = NatUsuario(cfg)
    respostas_rede = []        # quadros R acumulados, em ordem
    hd_fornecidos = {}         # lba -> setor H pré-carregado
    hashes_processados = []    # dedup de rede_saida_hex por índice
    ultimo_escrito = {}        # lba -> conteúdo já aplicado no .img
    quadros_externos = 0
    quadros_processados = 0
    escritas_total = 0
    escritas_aplicadas = 0
    escritas_sem_disco = 0
    precisa_hd_final = None
    limite_atingido = False
    polls_tcp = 0
    saida = ""
    iteracoes = 0
    try:
        while iteracoes < 500:
            iteracoes += 1
            linhas = [f"S {lba} {dados.hex()}"
                      for lba, dados in sorted(fornecidos.items())]
            linhas += [f"R {q.hex()}" for q in respostas_rede]
            linhas += [f"H {lba} {dados.hex()}"
                       for lba, dados in sorted(hd_fornecidos.items())]
            texto = (f"// GLOFYVM-BOOT-ISO-ESPARSA total_bytes={total} "
                     f"setor={setor} ram_paginas={ram_paginas} "
                     f"orcamento=20000000 {_tokens_cfg(cfg)}\n"
                     + "\n".join(linhas))
            with tempfile.NamedTemporaryFile("w", suffix=".gvm",
                                             delete=False) as f:
                f.write(texto)
                caminho_sessao = f.name
            try:
                proc = subprocess.run([X86_BIN, caminho_sessao, "run"],
                                      capture_output=True, text=True,
                                      timeout=180)
                saida = proc.stdout + proc.stderr
            except subprocess.TimeoutExpired:
                return {"erro": "boot passou do tempo limite da interface"}
            finally:
                os.unlink(caminho_sessao)
            entrada_nova = False

            # Rede: só quadros novos (prefixo comum com o rerun
            # anterior já foi encaminhado; divergência = caminho novo)
            hexes = re.findall(r"^rede_saida_hex: ([0-9A-Fa-f]+)$",
                               saida, re.M)
            quadros_externos = len(hexes)
            hashes = [hashlib.sha256(h.lower().encode()).hexdigest()
                      for h in hexes]
            comum = 0
            while comum < min(len(hashes), len(hashes_processados)) \
                    and hashes[comum] == hashes_processados[comum]:
                comum += 1
            novos = hexes[comum:]
            if quadros_processados + len(novos) > REDE_MAX_QUADROS:
                novos = novos[:max(0, REDE_MAX_QUADROS
                                   - quadros_processados)]
                limite_atingido = True
            for h in novos:
                if len(h) % 2:
                    nat.stats["descartados"] += 1
                    continue
                for resposta in nat.processar(bytes.fromhex(h)):
                    if len(respostas_rede) < REDE_MAX_RESPOSTAS:
                        respostas_rede.append(resposta)
                        entrada_nova = True
                    else:
                        limite_atingido = True
            quadros_processados += len(novos)
            hashes_processados = hashes[:comum + len(novos)]

            # HD persistente: aplicar escritas deduplicando por
            # lba+conteúdo (rerun repete a lista; A->B->A no mesmo
            # run continua aplicando na ordem, estado final certo)
            escritas = re.findall(
                r"^disco_escrita: (\d+) ([0-9A-Fa-f]+)$", saida, re.M)
            escritas_total = len(escritas)
            for lba_txt, hex_dados in escritas:
                if len(hex_dados) % 2:
                    continue
                dados = bytes.fromhex(hex_dados)[:HD_SETOR_BYTES] \
                    .ljust(HD_SETOR_BYTES, b"\0")
                lba_hd = int(lba_txt)
                if ultimo_escrito.get(lba_hd) == dados:
                    continue
                if disco and aplicar_escrita_hd(disco["caminho"],
                                                lba_hd, dados):
                    ultimo_escrito[lba_hd] = dados
                    escritas_aplicadas += 1
                elif not disco:
                    escritas_sem_disco += 1
                    ultimo_escrito[lba_hd] = dados

            # Setor de ISO sob demanda (comportamento original)
            m = re.search(r"^precisa_setor: (\d+)$", saida, re.M)
            if m:
                lba = int(m.group(1))
                if lba not in fornecidos and lba * setor < total:
                    # prefetch contiguo: ISO de SO pede milhares de
                    # setores em sequencia; entregar 512 de uma vez
                    # evita rerun quadratico setor a setor
                    with open(caminho, "rb") as f:
                        for extra in range(lba, lba + 512):
                            if extra * setor >= total:
                                break
                            if extra in fornecidos:
                                continue
                            f.seek(extra * setor)
                            dados = f.read(setor)
                            fornecidos[extra] = dados.ljust(
                                setor, b"\0")
                    entrada_nova = True

            # Setor de HD sob demanda: lê do .img e injeta linha H
            precisa_hd_final = None
            m = re.search(r"^precisa_setor_hd: (\d+)$", saida, re.M)
            if m:
                lba_hd = int(m.group(1))
                if disco and lba_hd not in hd_fornecidos and \
                        (lba_hd + 1) * HD_SETOR_BYTES \
                        <= DISCO_PERSISTENTE_MAX:
                    if len(hd_fornecidos) < HD_MAX_SETORES_FORNECIDOS:
                        hd_fornecidos[lba_hd] = ler_setor_hd(
                            disco["caminho"], lba_hd)
                        entrada_nova = True
                    else:
                        limite_atingido = True
                        precisa_hd_final = lba_hd
                elif lba_hd not in hd_fornecidos:
                    precisa_hd_final = lba_hd

            if entrada_nova:
                continue
            # Sem entrada nova o rerun seria idêntico; só vale
            # esperar um pouco por dado TCP que chegue atrasado.
            if nat.tem_tcp_aberto() and polls_tcp < 6:
                polls_tcp += 1
                chegadas = nat.poll_tcp()
                if chegadas:
                    for resposta in chegadas:
                        if len(respostas_rede) < REDE_MAX_RESPOSTAS:
                            respostas_rede.append(resposta)
                    continue
            break
    finally:
        nat.fechar()
    if disco:
        disco["bytes"] = os.path.getsize(disco["caminho"])
    estado = {"iso": True, "nome_iso": nome, "bytes_iso": total,
              "ram_paginas": ram_paginas, "maquina_nome": maquina,
              "ram_gb": ram_gb, "setores_fornecidos": len(fornecidos),
              "iteracoes_setor": iteracoes, "bruto": saida,
              "rede_modo": nat.modo, "rede_nat_ativo": nat.ativo,
              "rede_quadros_externos": quadros_externos,
              "rede_quadros_processados": quadros_processados,
              "rede_respostas": len(respostas_rede),
              "rede_udp": nat.stats["udp"], "rede_tcp": nat.stats["tcp"],
              "rede_icmp": nat.stats["icmp"],
              "rede_arp": nat.stats["arp"],
              "rede_dhcp": nat.stats["dhcp"],
              "rede_descartados": nat.stats["descartados"],
              "rede_erros": nat.stats["erros"],
              "rede_detalhes": nat.detalhes,
              "rede_limite_atingido": limite_atingido,
              "disco_persistente": disco["nome"] if disco else None,
              "disco_persistente_arquivo":
                  disco["arquivo"] if disco else None,
              "disco_persistente_bytes":
                  disco["bytes"] if disco else None,
              "disco_setores_hd_fornecidos": len(hd_fornecidos),
              "disco_escritas_total": escritas_total,
              "disco_escritas_aplicadas": escritas_aplicadas,
              "disco_escritas_sem_disco": escritas_sem_disco,
              "precisa_setor_hd": precisa_hd_final}
    m = re.search(r"estado: (\w+) \| instrucoes: (\d+) \| paginas RAM "
                  r"alocadas: (\d+)", saida)
    if m:
        estado.update(estado=m.group(1), instrucoes=int(m.group(2)),
                      paginas=int(m.group(3)))
    elif "estado: recusada" in saida:
        estado["estado"] = "recusada"
    m = re.search(r"AX: (\w+) BX: (\w+) CX: (\w+) DX: (\w+) SP: (\w+) "
                  r"BP: (\w+) SI: (\w+) DI: (\w+)", saida)
    if m:
        estado["registradores_x86"] = list(m.groups())
    m = re.search(r"EAX: (\w+) EBX: (\w+) ECX: (\w+) EDX: (\w+) "
                  r"ESP: (\w+) EIP: (\w+) \| CR0: (\w+) CR3: (\w+)",
                  saida)
    if m:
        estado["registradores_pm"] = list(m.groups())
        estado["modo_protegido"] = True
    m = re.search(r"CS:IP (\S+) DS: (\S+) ES: (\S+) SS: (\S+)", saida)
    if m:
        estado["segmentos"] = list(m.groups())
    m = re.search(r"boot El Torito: LBA (\d+) \| setores de boot: (\d+)",
                  saida)
    if m:
        estado.update(lba_boot=int(m.group(1)),
                      setores_boot=int(m.group(2)))
    m = re.search(r"^dispositivos: (.*)$", saida, re.M)
    if m:
        estado["dispositivos"] = m.group(1)
    _analisar_painel_extra(saida, estado)
    estado["config"] = cfg
    m = re.search(r"^armadilha: (.*)$", saida, re.M)
    if m:
        estado["armadilha"] = m.group(1)
    m = re.search(r"--- tela VGA 80x25 ---\n(.*?)\n----------------------",
                  saida, re.S)
    estado["tela"] = m.group(1) if m else saida
    estado["eventos"] = re.findall(r"^event .*$", saida, re.M)
    return estado


def bootar_iso(dados, nome, ram_paginas=256, maquina=None, ram_gb=16,
               cfg=None):
    with tempfile.NamedTemporaryFile("wb", suffix=".iso",
                                     delete=False) as f:
        f.write(dados)
        caminho = f.name
    try:
        return bootar_iso_arquivo(caminho, nome, ram_paginas, maquina,
                                  ram_gb, cfg)
    finally:
        os.unlink(caminho)


def interfaces_host():
    """Interfaces reais do hospedeiro (cabo/Wi-Fi) via /sys + ip."""
    lista = []
    base = "/sys/class/net"
    try:
        nomes = sorted(os.listdir(base))
    except OSError:
        nomes = []
    for nome in nomes:
        if nome == "lo":
            continue
        tipo = "cabo"
        if os.path.isdir(os.path.join(base, nome, "wireless")) or \
                nome.startswith(("wl", "wlan")):
            tipo = "wifi"
        estado = "?"
        try:
            with open(os.path.join(base, nome, "operstate")) as f:
                estado = f.read().strip()
        except OSError:
            pass
        ip = ""
        try:
            saida = subprocess.run(["ip", "-4", "-o", "addr", "show", nome],
                                   capture_output=True, text=True,
                                   timeout=3).stdout
            m = re.search(r"inet ([\d.]+)", saida)
            if m:
                ip = m.group(1)
        except Exception:
            pass
        lista.append({"nome": nome, "tipo": tipo, "estado": estado,
                      "ip": ip})
    return lista


def usb_host():
    try:
        saida = subprocess.run(["lsusb"], capture_output=True, text=True,
                               timeout=5).stdout.strip()
        return [l for l in saida.splitlines() if l.strip()]
    except Exception:
        return []


def audio_host():
    for cmd in (["pactl", "list", "short", "sinks"],
                ["aplay", "-l"]):
        try:
            saida = subprocess.run(cmd, capture_output=True, text=True,
                                   timeout=5).stdout.strip()
            if saida:
                return saida.splitlines()[:8]
        except Exception:
            continue
    return []


def testar_rede(modo, cabo):
    if not cabo or modo == "desconectado":
        return {"link": False,
                "mensagem": "Cabo desconectado: sem link, como no "
                            "VirtualBox com 'Cable Connected' desligado."}
    ifaces = interfaces_host()
    if modo in ("bridge", "wifi"):
        quer = "wifi" if modo == "wifi" else "cabo"
        achou = [i for i in ifaces if i["tipo"] == quer]
        if not achou:
            return {"link": False, "interfaces": ifaces,
                    "mensagem": f"Nenhuma interface de {quer} no hospedeiro."}
        i = achou[0]
        return {"link": i["estado"] == "up", "interfaces": ifaces,
                "mensagem": f"{'Wi-Fi' if quer=='wifi' else 'Cabo'}: "
                            f"{i['nome']} ({i['estado']}) IP {i['ip'] or '-'}"}
    # NAT: teste real de saida (DNS/TCP curto)
    inicio = time.time()
    try:
        with socket.create_connection(("1.1.1.1", 53), timeout=3):
            ms = int((time.time() - inicio) * 1000)
        return {"link": True, "interfaces": ifaces,
                "mensagem": f"NAT com saida real: conexao em {ms} ms. "
                            "O convidado usa a rede do hospedeiro isolado."}
    except OSError as e:
        return {"link": False, "interfaces": ifaces,
                "mensagem": f"NAT sem saida agora: {e}"}


def criar_disco(nome, gb):
    gb = max(1, min(2048, int(gb or 2048)))
    seguro = re.sub(r"[^A-Za-z0-9_-]", "_", nome or "disco")[:40]
    pasta = os.path.join(BASE, "discos")
    os.makedirs(pasta, exist_ok=True)
    caminho = os.path.join(pasta, seguro + ".glofy-vdi")
    with open(caminho, "wb") as f:
        f.truncate(gb * 1024 * 1024 * 1024)  # esparso: nao pesa
    real = os.path.getsize(caminho)
    blocos = os.stat(caminho).st_blocks * 512
    # O mesmo nome vira o HD persistente (.img) usado no boot: criado
    # esparso ou só estendido, sem apagar setores já escritos.
    persistente = garantir_disco_persistente(seguro, gb, crescer=True)
    return {"arquivo": os.path.basename(caminho), "gb": gb,
            "bytes_logicos": real, "bytes_reais_no_disco": blocos,
            "disco_persistente": persistente["nome"],
            "persistente_arquivo": persistente["arquivo"],
            "persistente_bytes": persistente["bytes"]}


def pasta_compartilhada(caminho):
    caminho = os.path.expanduser(caminho or "")
    if not os.path.isdir(caminho):
        return {"ok": False, "mensagem": "Pasta nao existe no hospedeiro."}
    itens = sorted(os.listdir(caminho))[:50]
    return {"ok": True, "caminho": caminho, "itens": itens,
            "total": len(os.listdir(caminho))}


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
        elif caminho == "/api/isos-locais":
            self.responder(json.dumps(isos_locais()))
        else:
            self.send_error(404)

    def config_headers(self):
        bruto = self.headers.get("X-Config", "")
        try:
            return json.loads(bruto) if bruto else {}
        except ValueError:
            return {}

    def do_POST(self):
        tamanho = int(self.headers.get("Content-Length", 0))
        if self.path == "/api/iso":
            # upload em fluxo para arquivo temporario (ISO grande
            # nao fica na memoria); teto 16 GiB
            nome = self.headers.get("X-Filename", "imagem.iso")
            if tamanho > ISO_MAX:
                self.responder(json.dumps(
                    {"erro": "ISO maior que 16 GiB (teto atual)"}))
                return
            with tempfile.NamedTemporaryFile("wb", suffix=".iso",
                                             delete=False) as f:
                caminho = f.name
                restante = tamanho
                while restante > 0:
                    bloco = self.rfile.read(min(1024 * 1024, restante))
                    if not bloco:
                        break
                    f.write(bloco)
                    restante -= len(bloco)
            try:
                resultado = bootar_iso_arquivo(
                    caminho, nome,
                    self.headers.get("X-Ram-Paginas", 256),
                    self.headers.get("X-Maquina"),
                    self.headers.get("X-Ram-GB", 16),
                    self.config_headers())
            finally:
                os.unlink(caminho)
            self.responder(json.dumps(resultado))
            return
        if self.path == "/api/iso-local":
            pedido = json.loads(self.rfile.read(tamanho) or b"{}")
            caminho_iso = iso_local_valida(pedido.get("caminho"))
            if not caminho_iso:
                self.responder(json.dumps(
                    {"erro": "ISO local nao encontrada nas pastas "
                             "Downloads/Documentos/area de trabalho"}))
                return
            self.responder(json.dumps(bootar_iso_arquivo(
                caminho_iso, os.path.basename(caminho_iso),
                self.headers.get("X-Ram-Paginas", 256),
                self.headers.get("X-Maquina"),
                self.headers.get("X-Ram-GB", 16),
                self.config_headers())))
            return
        if self.path == "/api/iso-teste":
            self.rfile.read(tamanho)
            self.responder(json.dumps(bootar_iso_arquivo(
                ISO_TESTE, "glofy-teste.iso",
                self.headers.get("X-Ram-Paginas", 256),
                self.headers.get("X-Maquina"),
                self.headers.get("X-Ram-GB", 16),
                self.config_headers())))
            return
        if self.path in ("/api/rede-teste", "/api/disco-criar",
                         "/api/pasta", "/api/dispositivos"):
            pedido = json.loads(self.rfile.read(tamanho) or b"{}")
            if self.path == "/api/rede-teste":
                r = testar_rede(pedido.get("modo", "nat"),
                                bool(pedido.get("cabo", True)))
            elif self.path == "/api/disco-criar":
                r = criar_disco(pedido.get("nome"), pedido.get("gb"))
            elif self.path == "/api/pasta":
                r = pasta_compartilhada(pedido.get("caminho"))
            else:
                r = {"interfaces": interfaces_host(), "usb": usb_host(),
                     "audio": audio_host()}
            self.responder(json.dumps(r))
            return
        if self.path != "/api/acao":
            self.send_error(404)
            return
        pedido = json.loads(self.rfile.read(tamanho) or b"{}")
        resultado = acao(pedido.get("maquina", "boot"),
                         pedido.get("acao", "estado"))
        self.responder(json.dumps(resultado))


if __name__ == "__main__":
    print(f"GloFy VM interface em http://127.0.0.1:{PORT}/")
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
