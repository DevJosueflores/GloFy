# Benchmark da camada de otimização

Programa: laço de 20 milhões (`total = total + i % 7`) + `fib(28)`
recursivo. Mesma máquina, 5 rodadas, menor tempo. Fontes:
`bench.glofy`, `bench.rs`, `bench.c` (a referência interpretada
roda o mesmo algoritmo; a fonte dela fica fora do projeto para
não quebrar a identidade da linguagem).

| Versão | Tempo | Resultado |
| --- | ---: | --- |
| GloFy antes da camada | 4,604s | **sem memória** (célula alocada por operação) |
| GloFy depois da camada | **0,081s** | `loop: 59999997`, `fib: 317811` |
| Referência compilada otimizada A (`-O`) | 0,042s | idem |
| Referência compilada otimizada B (`-O2`) | 0,037s | idem |
| Referência interpretada | 2,860s | idem |

Leitura honesta: a camada tirou a GloFy de estourar a memória
para cerca de 35× mais rápida que a referência interpretada e
cerca de 2× atrás das compiladas pesadas nesse laço. Ainda não
igualou as compiladas pesadas; o próximo passo declarado é o
espelho completo do código sem caixa no compilador escrito em
GloFy (hoje ele já emite o runtime otimizado e o cache de
literais; o sem-caixa completo está no backend do hospedeiro).

O que a camada faz:

- Funções e laços só numéricos compilam **sem caixa**: mantissa
  e escala em registradores/pilha, sem alocar célula.
- Locais inteiros em registradores; escala zero conhecida pula
  os testes de alinhamento decimal.
- Comparação vira salto direto; resto por constante vira
  multiplicação mágica, sem a instrução lenta de divisão.
- Dobra de constantes em tempo de compilação; literais
  imutáveis construídos uma vez e reutilizados.
- Runtime: inteiros pequenos (-64..8192) e `true/false/none`
  são células únicas compartilhadas; operação entre inteiros
  não chama o alinhamento decimal; tabela de potências de 10.

Semântica preservada e testada: decimal exato (`0.1 + 0.2 =
0.3`), divisão com escala 12, sinal do resto, erro bilíngue de
divisão por zero — saída idêntica à do simulador.

## Rodada seguinte: especialização inteira + laço contado

Mesma máquina e mesmo programa, 21 rodadas intercaladas
(ordem girando, saída conferida em toda execução;
GloFy nativo, Rust `-O`, C `-O2`). Antes desta rodada, na mesma
sessão: GloFy 81,9 ms, Rust 32,2 ms, C 32,3 ms (melhor de 15).

| Versão | Melhor | Mediana | RSS máx. (mediana) |
| --- | ---: | ---: | ---: |
| **GloFy** | **17,9 ms** | **18,5 ms** | 8.812 KiB |
| Rust `-O` | 31,4 ms | 32,2 ms | 8.812 KiB |
| C `-O2` | 31,6 ms | 32,7 ms | 8.812 KiB |

Saída idêntica nos três: `loop: 59999997`, `fib: 317811`.
O RSS medido é o mesmo nos três (piso do ambiente: até
`/bin/true` mede ~7,5 MiB pelo mesmo método); o binário GloFy
tem 30,9 KiB, contra 16,0 KiB do C e 4,5 MiB do Rust. O laço e
o `fib` não alocam célula alguma; só o `print` aloca.

O que entrou nesta rodada (só no backend nativo do hospedeiro):

- **Especialização inteira**: função numérica cujo corpo nunca
  cria escala (literais inteiros, `+ - * %`, chamadas a outras
  assim) ganha uma versão com mantissas em registradores de
  argumento, sem escala e sem frame quando os locais cabem nos
  registradores. Argumento com escala continua no caminho
  decimal exato (checagem em tempo de execução na entrada).
  Recursão de cauda vira salto (pilha constante).
- **Laço contado**: `while (i < limite)` com passo constante é
  desenrolado ×8 com guarda + laço de resto; quando `i` só é
  usado como `i % d`, um registrador acompanha o resto de forma
  incremental (redução de força), com fallback para o laço comum
  se `i` começa negativo.
- **Resto por constante exato e sem branches** (mágica de
  Hacker's Delight, sem correções), operandos simples sem
  tráfego de pilha, comparação direta registrador×imediato,
  laços rotacionados e alinhamento do corpo do laço.

Semântica conferida contra o simulador: decimal exato
(`0.1 + 0.2 = 0.3`), `fib` com argumento escalado, resto
negativo/potência de dois/divisor grande/variável, divisão por
zero bilíngue e laços contados nas bordas (início negativo,
passo 3, limite inclusivo, uso após o incremento).

## GloFy × Java (mesmo programa)

Mesmo programa de referência (laço de 20 milhões + `fib(28)`),
mesma máquina, 21 rodadas intercaladas com ordem alternada,
saída conferida em toda execução, tempo do processo inteiro.
Fontes: `bench.glofy` (executável nativo Linux) e `Bench.java`
(compilado com `javac`, rodado com `java` sem flags extras,
Temurin OpenJDK 17.0.21.1).

| Versão | Melhor | Mediana | RSS máx. (mediana) |
| --- | ---: | ---: | ---: |
| **GloFy** | **17,1 ms** | **17,5 ms** | 8.452 KiB |
| Java (Temurin 17) | 101,2 ms | 107,5 ms | 36.884 KiB |

Saída idêntica nos dois: `loop: 59999997`, `fib: 317811`.
Neste programa curto, processo inteiro, a GloFy foi cerca de
**5,9× mais rápida** (melhor contra melhor; 6,2× nas medianas)
e usou cerca de 4,4× menos memória residente máxima.

Leitura honesta: o tempo do Java inclui a partida da JVM e o
aquecimento do JIT, que pesam num programa curto como este;
num programa longo, com a JVM já aquecida, a diferença tende
a ser outra e não foi medida aqui. É um programa de
referência, não lei geral para todo código.
