# Política de privacidade — Extensão GloFy IDE

Criada pelo Desenvolvedor Josué Flores. Última atualização: 2026-12-30.

A extensão **GloFy IDE não coleta, não envia e não vende nenhum dado
pessoal**. Não há conta, não há servidor da extensão, não há
rastreadores nem análise de uso.

## O que fica guardado, e onde

- Os arquivos que você cria ou salva na IDE e o estado do editor ficam
  **só no armazenamento local do seu navegador**, na área da própria
  extensão. Nada disso sai do seu computador.
- Se você usar "Abrir seleção na GloFy IDE" no menu de contexto, o
  texto selecionado é guardado temporariamente no armazenamento local
  da extensão apenas para ser entregue ao editor, e é apagado em
  seguida (no máximo em 5 minutos).

## Rede

A IDE e o compilador rodam inteiros dentro do pacote da extensão
(WebAssembly), inclusive a biblioteca padrão. A extensão não faz
chamadas de rede por conta própria. Os únicos endereços que ela abre
são os que você clicar no popup: o site da linguagem e o repositório
no GitHub.

## Permissões

- `contextMenus`: mostrar "Abrir a GloFy IDE" e "Abrir seleção na
  GloFy IDE" no botão direito.
- `storage`: guardar seus arquivos/estado localmente e entregar o
  texto selecionado ao editor.

A extensão não pede acesso aos sites que você visita.

## Código aberto

A extensão é código aberto sob a Apache License 2.0, no repositório
https://github.com/DevJosueflores/GloFy (pasta `extensao/`).
