# GloFy VM

GloFy VM, nosso próprio sistema de máquina virtual, escrita **somente na
linguagem GloFy** (`glofy-vm.glofy`, ~730 linhas). Nada de outra
linguagem no código da VM: CPU, memória, disco, tela, teclado,
snapshot e o montador (assembler) do convidado são todos `.glofy`.

## O que a máquina tem

| Peça | Como funciona |
|---|---|
| CPU virtual | 8 registradores `R0..R7`, `PC`, `SP`, flags `Z`/`N`, pilha na RAM, execução ciclo a ciclo (`passo()`) |
| RAM virtual | células numéricas endereçáveis (demo: 256), `LOAD`/`STORE`, zerada ao ligar |
| Disco virtual | setores × 64 células (demo: 8 setores), `DREAD`/`DWRITE`, **persiste desligando e ligando** |
| Tela de texto | `OUT` (caractere), `OUTNUM` (número), `OUTNL`, `OUTS "texto"` |
| Teclado virtual | fila de teclas (`tecla(valor)`), instrução `IN` lê (sem tecla: `-1`) |
| Energia | `ligar()` / `desligar()` / `pausar()` / `retomar()` / `reiniciar()` |
| Snapshot | `criar_snapshot()` guarda CPU + RAM + disco + tela + teclado; `restaurar_snapshot()` volta ao ponto exato, quantas vezes quiser |
| Montador | programa convidado em texto `.gvm` com rótulos (`loop:`), comentários `//`, operandos `R0`, número, `'H'` ou rótulo |
| Traps | divisão por zero, `LOAD`/`STORE` fora da RAM, disco fora dos setores, pilha cheia/vazia, PC fora do programa: a máquina para com `[TRAP ...]` na tela |

## Instruções do convidado

```text
NOP
LOADI Rd, imm        MOV Rd, Rs
ADD|SUB|MUL|DIV|MOD|AND|OR Rd, Ra, Rb
INC Rd               DEC Rd
LOAD Rd, [Ra]        STORE [Ra], Rs
PUSH Rs              POP Rd
JMP|JZ|JNZ|JL rotulo CALL rotulo    RET
CMP Ra, Rb
IN Rd                OUT Rs         OUTNUM Rs      OUTNL
DREAD Rd, Rsetor, Rdesloc           DWRITE Rsetor, Rdesloc, Rs
HALT
OUTS "texto na tela"   (pseudo-instrução do montador, usa R7)
```

Exemplo de convidado (`guests/soma.gvm`):

```text
LOADI R0, 0
LOADI R1, 1
LOADI R2, 101
loop:
CMP R1, R2
JZ fim
ADD R0, R0, R1
INC R1
JMP loop
fim:
OUTS "SOMA 1..100 = "
OUTNUM R0
OUTNL
HALT
```

## Como rodar

```bash
# demonstração completa com provas (boot, cálculo, pausa, snapshot,
# fibonacci recursivo, teclado, RAM, disco persistente)
~/workspace/glofy-lang/target/release/glofy run glofy-vm.glofy

# pelo compilador escrito em GloFy
~/workspace/glofy-lang/target/release/glofy self glofy-vm.glofy

# binário nativo (backend nativo da GloFy) — já compilado: ./glofy-vm
~/workspace/glofy-lang/target/release/glofy native glofy-vm.glofy -o glofy-vm
./glofy-vm                          # demonstração
./glofy-vm guests/boot.gvm run      # roda um convidado
./glofy-vm guests/fibonacci.gvm run
./glofy-vm guests/disco.gvm run
```

Convidados prontos em `guests/`: `boot.gvm`, `soma.gvm`,
`fibonacci.gvm` (recursivo, `CALL`/`RET` + pilha), `disco.gvm`.

## Interface visual da GloFy VM

`interface/` — lista de máquinas, Ligar/Pausar/Retomar/Snapshot/
Restaurar/Reiniciar/Desligar, tela da máquina, CPU (R0–R7, PC, SP,
flags, ciclos), RAM e disco. Não é decorativa: cada botão executa o
binário nativo real da VM (modo de sessão `// GLOFYVM-SESSION` no
`main` do `glofy-vm.glofy`, com orçamento de ciclos, pausa e
snapshot/restaurar reais) e mostra o painel que ela imprime.

```bash
cd interface && python3 servidor.py   # http://127.0.0.1:8798/
```

## Provas executadas (2026-12-29)

- Simulador: 8 `PASS` — boot (`GLOFY VM BOOT OK`), pausar sem
  executar ciclo, soma 1..100 = 5050, snapshot/restaurar com a
  mesma tela e mesmos 536 ciclos, Fibonacci(10) = 55 em 1701
  ciclos, teclado 30 + 12 = 42, `RAM[100] = 42`, disco 777 lido
  depois de desligar e ligar.
- Compilador em GloFy (`glofy self`): mesmos 8 `PASS`.
- Binário nativo ELF x86-64 (`./glofy-vm`): demonstração completa
  e convidados externos `fibonacci.gvm`/`disco.gvm` rodando.

## Limites honestos

- É uma **máquina virtual em software** (emulador interpretado
  ciclo a ciclo), não um hipervisor de hardware: não usa
  VT-x/AMD-V. A CPU virtual própria roda o programa escrito para
  ela; a camada x86 (abaixo) boota setor de boot e ISO El Torito
  em modo real, e sistema de terceiros só roda se o boot loader
  dele usar o subconjunto suportado.
- RAM/disco são células numéricas (decimal exato da GloFy), não
  bytes; a tela é texto, sem modo gráfico; sem rede virtual,
  USB, áudio ou pastas compartilhadas ainda.
- O disco persiste entre desligar/ligar dentro da mesma execução;
  ainda não grava em arquivo `.vdi` no disco real.
- Um snapshot por máquina por vez (restaurável várias vezes);
  sem árvore de snapshots ainda.
- Caminho futuro: disco em arquivo, tela gráfica, rede virtual,
  interrupções/timer, e só depois hipervisor de hardware.

## Camada x86 — computador real isolado dentro da VM

`glofy-x86.glofy` (~1.970 linhas, somente GloFy) é um sistema novo
e isolado dentro da GloFy VM, diferente da CPU virtual própria: o
convidado só enxerga CPU x86 em modo real de 16 bits, BIOS,
memória paginada esparsa, VGA texto, teclado e disco virtuais.
Não há caminho do convidado para o hospedeiro.

- CPU x86 modo real: `AX..DI`, `ES/CS/SS/DS`, `IP`, flags
  `CF/ZF/SF/OF/DF/IF/PF/AF`, pilha, ModRM 16 bits, MOV/ALU/Jcc/
  CALL/RET/PUSH/POP/strings com REP/deslocamentos/MUL/DIV e os
  grupos comuns de boot loader. Opcode fora do conjunto = trap.
- BIOS: `int 10h` vídeo, `int 13h` disco (CHS `AH=02h` e LBA
  estendido `AH=42h`), `int 16h` teclado, `int 1Ah` relógio.
- VGA texto 80x25 em `B8000h` (escrita direta), teclado virtual
  + portas `60h/64h`, console de depuração `0E9h`.
- Boot como BIOS real: valida `55AAh`, carrega em `0000:7C00h`,
  `DL` = unidade de boot. Disquete/HD (setor 512) e ISO9660 +
  El Torito (setor 2048, sem emulação, catálogo com checksum).
- Leveza: RAM convidada de 1 MiB paginada esparsa (páginas de
  4 KiB sob demanda). Boot ISO completo: **2 páginas de 256**
  alocadas, 582 instruções; binário nativo 248 KB, bateria em
  ~23 ms, pico ~11,6 MiB de RSS medidos no hospedeiro.

```bash
~/workspace/glofy-lang/target/release/glofy run glofy-x86.glofy
~/workspace/glofy-lang/target/release/glofy self glofy-x86.glofy
~/workspace/glofy-lang/target/release/glofy native glofy-x86.glofy -o glofy-x86
./glofy-x86
```

Provas (2026-12-30, iguais no simulador, no compilador em GloFy
e no binário nativo, 6 PASS): ISO9660/El Torito gerada e validada
em GloFy (45.056 bytes, boot LBA 20); boot ISO completo — setor
de boot imprime via BIOS, lê o segundo estágio via `int 13h
AH=42h`, escreve direto na VGA, lê a tecla `G`, `BOOT ISO OK`;
leveza (2/256 páginas); boot disquete/HD; isolamento (setor sem
`55AAh` recusado, opcode desconhecido vira trap). A ISO de teste
`guests/glofy-teste.iso`, gerada pela própria camada, também foi
reconhecida fora da VM como `ISO 9660 CD-ROM filesystem data
'GLOFY_VM_X86' (bootable)`.

Limites honestos da camada x86: modo real 16 bits apenas (sem
modo protegido, paginação x86, FPU/SSE), subconjunto de
instruções comum de boot loaders (não é 100% do x86), vídeo
texto sem modo gráfico, sem rede/USB/áudio, sem hipervisor de
hardware. ISO de terceiros só boota se o boot loader dela usar
este subconjunto. Emulação em software, contida e isolada.
