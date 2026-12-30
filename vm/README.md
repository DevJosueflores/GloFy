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
  VT-x/AMD-V e ainda não roda sistema operacional de terceiros
  (Windows/Linux). O convidado roda o programa escrito para esta
  CPU virtual.
- RAM/disco são células numéricas (decimal exato da GloFy), não
  bytes; a tela é texto, sem modo gráfico; sem rede virtual,
  USB, áudio ou pastas compartilhadas ainda.
- O disco persiste entre desligar/ligar dentro da mesma execução;
  ainda não grava em arquivo `.vdi` no disco real.
- Um snapshot por máquina por vez (restaurável várias vezes);
  sem árvore de snapshots ainda.
- Caminho futuro: disco em arquivo, tela gráfica, rede virtual,
  interrupções/timer, e só depois hipervisor de hardware.
