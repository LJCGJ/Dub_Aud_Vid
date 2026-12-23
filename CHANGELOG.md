# Histórico de versões

O que mudou em cada versão do Dub, da mais nova para a mais antiga. Todas
continuam disponíveis em
[Releases](https://github.com/LJCGJ/Dub_Aud_Vid/releases), com o instalador
do Windows, os pacotes de macOS e Linux e a CLI dos três sistemas.

As decisões por trás de cada mudança, com o que foi medido e o que ficou em
aberto, estão em [`CONTEXTO.md`](CONTEXTO.md).

## 0.6.3 — 23/12/2026

Correção para Linux e Windows sem driver de vídeo.

- O Dub fechava com erro fatal em "carregando engines…" em máquinas com o
  Vulkan instalado e nenhum driver de vídeo: servidores, contêineres,
  máquinas virtuais e algumas sessões remotas. Acontecia com qualquer modelo
  e mesmo pedindo para usar só o processador. Agora ele avisa e faz a
  transcrição no processador.
- O defeito existia nas versões para Linux e Windows desde a 0.1.2. Quem tem
  placa de vídeo com driver instalado não era afetado.

## 0.6.2 — 22/12/2026

Espaço em disco, só na CLI. O aplicativo é o mesmo da 0.6.1.

- `dub project size <pasta>` mostra quanto um projeto ocupa, por tipo de
  arquivo.
- `dub project clean <pasta>` libera espaço: manter só o necessário para
  ajustar, ficar só com o vídeo dublado ou apagar tudo. Pergunta com as
  setas, ou recebe `--keep adjust|video|none`.
- "Manter só o necessário" guarda os áudios compactados sem perda. A
  redublagem depois da limpeza dá o mesmo áudio de antes dela.
- `dub project list` lista todos os projetos, do maior para o menor.
- A redublagem para e diz qual arquivo falta, em vez de entregar um
  resultado diferente sem avisar.
- `dub doctor` lista todos os tipos de modelo instalados (faltavam a
  separação, o Kokoro e a identificação de falantes).

Limites desta versão: apagar tudo remove o vídeo dublado direto, sem
Lixeira; um projeto compactado volta ao tamanho cheio depois de redublado.

## 0.6.1 — 22/12/2026

Correções apontadas pela revisão do Codex e do Gemini na 0.6.0.

- Personagem novo com falas seguidas passa a ganhar a própria voz.
- Volume das falas sobrepostas sem ganho dobrado.
- Trocar o gênero de um personagem refaz a concordância das falas dele.
- O trecho de áudio para ouvir uma dúvida pode ter até 60 s.
- Tirar uma fala repetida marca o vídeo como desatualizado.
- O número da legenda é o mesmo número da fala.
- Modo Manual: aviso com botão no lugar da caixa automática, contagem de
  dúvidas, textos sem jargão, fala anterior como contexto.
- `dub --version` mostra a versão certa.

## 0.6.0 — 22/12/2026

Estúdio de dublagem: personagens, revisão e modo Manual.

- Cadastro de personagens por vídeo, com projeto guardado na pasta de
  trabalho e redublagem só do que mudou (`dub project`, tela de personagens
  e falas no aplicativo).
- Identificação de falantes nativa: uma voz por personagem. Na dúvida, a voz
  não troca; uma voz nova nunca entra no meio de uma fala.
- Gênero do personagem pelo timbre da voz, e voz de homem para homem, de
  mulher para mulher, escolhida sozinha.
- Modo Manual: o Dub dubla e depois pergunta o que decidiu sem ter certeza,
  deixando ouvir cada trecho. Na CLI e no aplicativo.
- Sincronia: cada fala começa quando o ator abre a boca e termina com ele.
- Volume: cada fala dublada segue o volume da fala do ator.
- "Ver ondas": a voz do ator e a dublagem lado a lado.
- Comparação de áudio A/B e ajuste vocal por personagem; `dub tone`.
- Níveis de qualidade (Mínimo, Médio, Alto, Ultra), com os modelos de cada
  um e os requisitos no README.
- Tradução em português do Brasil, com a concordância de quem fala.
- Transcrição por blocos de fala, com nova tentativa onde falta texto.
- Aceita arquivo só de áudio.
- Aviso de conteúdo gerado por IA nos metadados do vídeo dublado.

## 0.5.0 — 12/11/2026

- Sincronia: silêncios removidos antes da transcrição, trechos cortados nas
  pausas reais e tradução mais concisa.
- Uma voz por personagem mesmo sem identificação de falantes.
- Dublar tudo passa a ser o padrão; jogo ou filme com trilha alta não é mais
  tratado como canto.
- A voz dublada fica acima da música; as marcações da legenda são limpas.

## 0.4.0 — 09/11/2026

- Modo música.
- Legenda do próprio vídeo do YouTube como fonte do texto, no lugar da
  transcrição por áudio.
- Mixagem revista e quebra de trechos longos.

## 0.3.0 — 09/11/2026

- Uma voz por falante, afinada à voz original.
- Mixagem em estéreo e frases alinhadas à voz isolada.

## 0.2.3 — 06/11/2026

- Assistente da CLI: as opções são cortadas na largura do terminal (o menu
  apagava as linhas de cima).

## 0.2.2 — 06/11/2026

- Placa de vídeo integrada: a separação de voz e fundo roda sempre no
  processador, e a memória é conferida pela RAM compartilhada.

## 0.2.1 — 06/11/2026

- Quando a placa de vídeo falha, o Dub passa para o processador sozinho.
- O Kokoro deixa de usar o DirectML.

## 0.2.0 — 06/11/2026

- Separação nativa de voz e fundo: a música e os efeitos do original ficam,
  só a fala é dublada.
- Voz feminina (Kokoro, `pf_dora`) e escolha automática de voz masculina ou
  feminina.
- Opções marcadas como "(recomendado)" calculadas pela máquina, na CLI, no
  assistente e no aplicativo.

## 0.1.3 — 05/11/2026

- Corrige o travamento no fim da dublagem.
- O arquivo de saída ganha `.mp4` quando o nome vem sem extensão.

## 0.1.2 — 05/11/2026

- Modo de dispositivo: automático, só processador, só placa de vídeo ou
  dividido.
- Assistente interativo na CLI, com menus pelas setas.
- Vulkan no Linux.
- O fundo abaixa durante a fala; a transcrição mostra a porcentagem.

## 0.1.1 — 05/11/2026

- Placa de vídeo usada automaticamente quando existe (Vulkan e DirectML no
  Windows), sem ser obrigatória.
- Download de modelos com os certificados do sistema, para funcionar atrás
  de proxy de empresa.
- Preparação para a assinatura de código.

## 0.1.0 — 04/11/2026

Primeira versão publicada.

- Transcreve o áudio em inglês, traduz para português do Brasil e dubla.
- CLI (`dub video`) e aplicativo de desktop, com instaladores para Windows,
  macOS e Linux.
- Transcrição, tradução e voz rodam no próprio computador, sem Python.
- `dub models download` baixa os modelos.
