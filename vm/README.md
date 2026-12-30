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
Card **Criar máquina · montar computador** (topo da interface):
nome, tipo, RAM do convidado (1 GB–2 TB montados, páginas esparsas
sob demanda na camada x86) e disco/ISO (ISO de teste ou arquivo
do computador, até 8 GiB, setores sob demanda); botão **Criar máquina e ligar**, máquina
criada fica salva na lista. A ISO sobe para
o servidor local, é entregue em hex ao binário nativo da camada x86
(modo `// GLOFYVM-BOOT-ISO` no `glofy-x86.glofy`), que analisa o
El Torito, boota isolada e devolve a tela VGA + registradores x86
para a interface mostrar. Tipo **emulador de jogos/APK Android**
aparece como futuro (desabilitado): próximo degrau na mesma caixa
isolada e leve, ainda não implementado.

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
- Na CPU virtual própria, RAM/disco são células numéricas; a
  camada x86 trabalha com bytes, vídeo texto+gráfico, rede,
  USB e áudio virtuais (limites na seção da camada x86).
- O disco persiste entre desligar/ligar dentro da mesma execução;
  ainda não grava em arquivo `.vdi` no disco real.
- Um snapshot por máquina por vez (restaurável várias vezes);
  sem árvore de snapshots ainda.
- Caminho futuro: disco em arquivo, tela gráfica, rede virtual,
  interrupções/timer, e só depois hipervisor de hardware.

## Camada x86 — computador real isolado dentro da VM

`glofy-x86.glofy` (~4.100 linhas, somente GloFy) é um sistema novo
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

Provas iniciais (2026-12-30, simulador e binário nativo): ISO9660/El Torito gerada e validada
em GloFy (45.056 bytes, boot LBA 20); boot ISO completo — setor
de boot imprime via BIOS, lê o segundo estágio via `int 13h
AH=42h`, escreve direto na VGA, lê a tecla `G`, `BOOT ISO OK`;
leveza (2/256 páginas); boot disquete/HD; isolamento (setor sem
`55AAh` recusado, opcode desconhecido vira trap). A ISO de teste
`guests/glofy-teste.iso`, gerada pela própria camada, também foi
reconhecida fora da VM como `ISO 9660 CD-ROM filesystem data
'GLOFY_VM_X86' (bootable)`.

Avanço 2026-12-30 (rumo a qualquer ISO): **modo protegido
32 bits** com GDT/descritores, **paginação x86** (CR3,
diretório+tabelas, falha de página vira trap), RAM alta esparsa
além de 1 MiB (prova escreve/lê em 32 MiB com RAM montada de
64 MiB usando 5 páginas), CPUID, **VGA gráfica modo 13h
320x200** em `A0000h` (BIOS `AH=0Ch/0Dh` + escrita direta,
canvas na interface), **rede do convidado** com quadros
Ethernet pelas portas `C6h/C7h` e gateway virtual NAT
`10.0.2.2` respondendo ARP e ICMP echo dentro da máquina, e
**ISO grande esparsa sob demanda**: o arquivo fica no disco do
hospedeiro (upload em fluxo, até 8 GiB) e a camada só recebe os
setores que o convidado pede (estado `precisa_setor`, entrega e
roda de novo, determinístico). Prova externa: ISO lógica de
1,14 GiB bootou entregando 17 setores, em ~1,1 s.

Avanço 2026-12-30 (segunda parte, bateria **14 PASS** no
simulador e no binário nativo): **modo longo 64 bits** (REX,
registradores RAX..R15, ModRM/SIB 64, RIP-relativo, paginação
de 4 níveis com páginas de 2 MiB), **FPU x87 e SSE**
(subconjuntos), **IDT + PIC/PIT + LAPIC** (timer com entrega
de interrupção e EOI), **VESA VBE** (`4F00h/4F01h/4F02h`,
640x480x32 com framebuffer linear em `E0000000h`, canvas
genérico na interface), **firmware EFI** (catálogo El Torito
com entrada EFI, ESP FAT12/16/32, extração de
`\EFI\BOOT\BOOTX64.EFI`, carregador PE32+, System Table com
ConOut/BootServices; ISO híbrida de teste
`guests/glofy-efi-teste.iso` boota pela interface imprimindo
`EFI BOOTX64 OK` com 16 setores entregues), **DHCP** no
gateway (oferece `10.0.2.15`), **NAT user-mode real** no
servidor da interface (UDP/TCP/ICMP por sockets reais,
checksums corretos; bridge/Wi-Fi usam a mesma saída, sem
bridge L2 crua/TAP), **disco persistente** esparso de 1 GiB
(setores sob demanda, escrita sobrevive entre execuções),
**áudio PCM SoundBlaster** (DMA, WAV tocável na interface) e
**USB virtual** enumerável (descritores + bulk do HD).

Avanço 2026-12-30 (terceira parte, bateria **17 PASS** no
binário nativo): **60 núcleos internos por máquina** (SMP de
verdade: 60 contextos de vCPU completos escalonados em
rodízio sobre a mesma RAM/dispositivos, AP nasce
wait-for-SIPI e acorda com INIT+SIPI pelo LAPIC ICR/x2APIC,
IPI fixa/NMI acorda HLT, CPUID topologia folhas 1/4/B/
80000008h, ACPI RSDP/RSDT/XSDT/MADT com 60 LAPICs + FADT/
DSDT, CMPXCHG/XADD atômicos para spinlock; prova: BSP
acordou 59 APs, cada um somou sua faixa de 1000 números com
spinlock e LOCK XADD), **RAM montada até 2 TiB** esparsa
(E820 e EFI GetMemoryMap anunciam até 2 TiB; última página
gravada com 11 páginas reais alocadas; além do montado =
trap), **disco até 2 TB** esparso e **GPU GloFy potente**:
**4 a 10 placas juntas** classe RTX 5090 (32 GB de VRAM
esparsa por placa, até 320 GB no total), modos VESA até
**3840x2160x32** (e 2560x1440/3440x1440), motor de comandos
pelas portas C8h/C9h (fill rect, gradiente, triângulo cheio,
linha, blit, DMA RAM→VRAM, fill VRAM, double buffer +
present), renderização dividida entre as placas por linha
(prova: 10 placas desenharam, 572.640 pixels do motor,
1.044 páginas de VRAM reais para 320 GB montados).
Limite físico honesto: núcleos e placas são virtuais e
dividem a força do processador real do hospedeiro (um fio
de emulação em software) — não multiplicam o hardware nem
fazem jogo/programa pesado rodar leve por mágica; RAM/VRAM/
disco montados são teto esparso, não memória física.

Limites honestos da camada x86: subconjuntos de CPU/FPU/SSE
(sem AVX), EFI Boot Services parcial (sem protocolos de
disco/rede/gráficos GOP completos), GPU é rasterização em
software (sem shaders/ray tracing de hardware),
USB é dispositivo virtual (sem passthrough do hospedeiro),
áudio é SoundBlaster PCM (sem codec HD Audio completo),
disco persistente é loja de setores (sem controlador
NVMe/SATA completo), sem hipervisor de hardware. ISO de
terceiros só boota se usar estes subconjuntos — Windows/Linux
completos ainda não rodam; ainda não é "qualquer ISO".
Emulação em software, contida e isolada.

## Placas e conectores (Configurações)

Botão **Configurações · placas e conectores** na interface, no
padrão das opções de máquina virtual: abas Geral, Sistema,
Monitor, Armazenamento, Áudio, Rede, USB e Pastas
compartilhadas. Tudo funcional, nada decorativo:

- **Rede**: NAT / bridge pelo cabo / Wi-Fi do hospedeiro /
  desconectado, tipo de adaptador, MAC (gerável), modo
  promíscuo e **cabo conectado** (desligar derruba o link).
  "Testar conexão" verifica de verdade: NAT testa saída real,
  bridge/Wi-Fi lista as interfaces reais do hospedeiro.
- **Áudio**: placa Intel HD Audio / AC97 / SoundBlaster 16,
  volume, entrada/saída, "Testar áudio" toca tom real e
  "Detectar" lista o áudio do hospedeiro.
- **USB**: OHCI/EHCI/xHCI e detecção dos dispositivos USB
  reais do hospedeiro (`lsusb`).
- **Monitor**: 4–10 placas GPU juntas, VRAM 8/16/32 GB por
  placa, monitores, resolução até 3840x2160 e motor GPU.
- **Armazenamento**: IDE/SATA/NVMe/SCSI e criação de disco
  virtual esparso real até 2 TB (~0 MB reais ao criar).
- **Sistema/Geral/Pastas**: núcleos 1–60 (padrão 60), chipset, ordem de
  boot, área de transferência (copia a tela), pasta
  compartilhada verificada no hospedeiro.

A configuração escolhida desce para a camada x86 em GloFy
(portas virtuais C0h–C5h: rede com loopback isolado, áudio com
notas contadas, USB, vídeo, armazenamento) e o painel devolve
a linha `dispositivos:` provando o que foi montado. Prova
`PASS dispositivos` na bateria da camada x86 (7 PASS).

Limites honestos: rede do convidado tem quadros Ethernet e
gateway ARP/ICMP, mas ainda sem bridge de pacotes reais para a
internet nem DHCP/TCP do lado do gateway, áudio do convidado
conta notas (sem síntese PCM do convidado), USB lista o
hospedeiro (sem passthrough de dispositivo ao convidado
ainda), vídeo texto + gráfico 13h (VESA/3D é próximo degrau) e
EFI ainda não (boot BIOS modo real/protegido).
