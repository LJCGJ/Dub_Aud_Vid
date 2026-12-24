# Contexto do projeto Dub

Fonte única de verdade para a equipe de IAs. Quem atualiza é o Claude.

## O que é

O Dub transcreve o áudio de um vídeo em inglês, traduz e dubla em português
do Brasil, mantendo a música e os efeitos do original. Roda offline, em
Windows, macOS e Linux, como CLI (`dub`) e como app de desktop (Tauri).
Código aberto: github.com/LJCGJ/Dub_Aud_Vid. O `README.md` descreve cada
recurso em detalhe e é a referência de comportamento.

O objetivo do dono é dublar **gameplays de jogos sem dublagem em português**
e publicá-los, com qualidade próxima à dublagem automática do YouTube.

## Como está organizado

Workspace Cargo em `crates/`:

- `dub-core`: tipos (Segment, AudioBuffer), traits das engines, pipeline
  (`prepare` ouve o vídeo; `finish` traduz, sintetiza, ajusta e mixa).
- `dub-native`: whisper.cpp (transcrição por blocos de fala), Piper e Kokoro
  (voz), CTranslate2 (tradução), MDX-Net (separa voz e fundo), WeSpeaker
  (identifica falantes). Tudo via ONNX Runtime, menos whisper e tradução.
- `dub-runtime`: monta as engines, roda o job, projeto de dublagem
  (personagens, falas, cache de áudio), níveis de qualidade, recomendações.
- `dub-media`: ffmpeg e yt-dlp. `dub-input-video`: entrada e saída de mídia.
- `dub-cli`: comando `dub`. `app/`: app Tauri (Rust em `app/src`, tela em
  `app/ui`). `dub-engines-py` e `py/`: engines opcionais em Python.

## Restrições que não mudam

- Offline e gratuito: nada de serviço pago ou nuvem como requisito.
- Rust e C++ no núcleo. Python só como opção.
- Tem que rodar sem placa de vídeo dedicada. GPU acelera, não é exigida.
- **Sem clonagem de voz.** As vozes são sintéticas, escolhidas por gênero e
  tom. Todo arquivo dublado leva o aviso de IA nos metadados.
- Correção vale para os três sistemas. CI roda nos três a cada push.
- Textos da CLI, do app, do README e dos comentários em português.
- Só entra número medido. O que não foi medido é dito como não medido.

## Como a equipe roda

O Claude, líder técnico, grava uma tarefa por arquivo em `equipe/entrada/`.
O `equipe.ps1` executa conforme o sufixo e grava a resposta em
`equipe/respostas/`:

- `.codex.md` e `.gemini.md`: leitura (revisão, opinião)
- `.codex-escreve.md` e `.gemini-escreve.md`: escrita, numa branch local
  `equipe/<nome>`; o resultado sai também como `<nome>.patch`
- `.sync.md`: `git pull --ff-only`, para a pasta ter o que está no `main`

O executor nunca faz push. O Claude lê cada patch, aplica no ambiente dele,
compila, roda os testes e só então publica no `main`; o que não passa volta
como nova tarefa. As decisões ficam registradas em "Decisões".

## Estado atual (18/12/2026)

No `main`, aguardando a tag `v0.6.0`:

- Uma voz por personagem, com decisão de incerteza do falante.
- Projeto por vídeo e redublagem só das falas que mudaram.
- Transcrição por blocos de fala, com nova tentativa onde falta texto.
- Níveis de qualidade (Mínimo, Médio, Alto, Ultra) escolhidos pela máquina.
- Aviso de IA nos metadados. Entrada só de áudio (música, podcast).

Limites conhecidos:

- A voz dublada não se parece com a original (vozes prontas; sem clonagem).
- Só uma voz feminina em português.
- A voz é falada, não cantada: em música ela entra no ritmo dos versos.
- Nunca testado com três ou mais personagens, gritos ou sussurros.
- O nível Ultra e as GPUs dedicadas nunca foram medidos.
- A tela do app só foi conferida em navegador, não no app aberto.

Próximo passo planejado: entrada por pasta de áudios extraídos de um jogo.

## Decisões

- 18/12/2026 — Leonardo pediu a equipe de IAs neste projeto, como no
  AutoClique: Claude lidera, Codex revisa código, Gemini opina sobre produto.
- 18/12/2026 — Leonardo liberou a escrita para todos e definiu o Claude como
  líder técnico. Codex e Gemini escrevem em branches próprias; nada entra no
  `main` sem o Claude compilar e testar.
- 18/12/2026 — Rodada 1. O Codex revisou transcrição, projeto e níveis de
  qualidade (17 achados). Acatados: o Claude corrigiu os de transcrição, cache
  e CLI (palavra repetida na borda da segunda tentativa, fim de palavra do
  lado errado da pausa, fala curta descartada, áudio sem voz indo ao whisper,
  velocidade arredondada na assinatura, modelo só de inglês com outro idioma,
  rótulo do nível personalizado); os de projeto foram para o Codex como
  tarefa de escrita (020).
- 18/12/2026 — Rodada 1, Gemini (uso por quem grava gameplay). Acatado como
  prioridade: baixar os modelos do nível recomendado em vez do conjunto fixo;
  tempo decorrido e estimativa na dublagem; ouvir a fala original e a dublada
  na revisão; busca, filtro e juntar personagens; explicar no app o que muda
  em cada nível; reorganizar o README para quem não programa.
- 18/12/2026 — Rodada 2. O Codex escreveu a tarefa 020 (projeto robusto) e
  o Gemini a 030 (README para quem usa; o conteúdo técnico foi para `docs/`).
  As duas entraram no `main` depois de conferidas. O Gemini listou trechos
  desatualizados da documentação (Kokoro marcado como Python, diagrama com
  demucs e pyannote, conjunto padrão de modelos, menções a clonagem): ficam
  com o Claude para corrigir.
- 18/12/2026 — Rodada 3. CI: ações atualizadas para Node 24 e macOS fixo em
  `macos-26` (o Windows já estava em `windows-2022`); `release.yml` e
  `models.yml` receberam as mesmas versões e só serão exercitados na próxima
  tag. Documentação desatualizada corrigida pelo Claude. Tarefas abertas:
  040 (Codex: baixar os modelos do nível, tempo decorrido no app) e 041
  (Gemini: textos dos níveis e do assistente). Decisão: o app não mostra
  estimativa de tempo restante enquanto não houver base medida.
  As duas tarefas entraram no `main` depois de conferidas: 109 testes, app
  compilado, e a tela testada em navegador sem interface com o backend
  simulado (botão por nível, relógio, duração por etapa). O Claude trocou
  "cerca de Nx" por "leva até Nx" nos níveis: os tempos foram medidos em 2
  núcleos, o pior caso, e o Alto nem roda em máquina assim. O CI do Linux
  ganhou alternativas para o ffmpeg (o BtbN responde 404 enquanto recria a
  release diária).
- 19/12/2026 — O dono publicou no `main` o comparador de áudio e o ajuste
  vocal (`dub compare`, `dub project tune`, aba "Comparar áudio"), escritos
  com o ChatGPT. O Claude corrigiu o lint e testou num projeto real. Decisão
  do dono: o comparador é a régua de um ciclo automático — o Dub testa opções
  de voz, mede contra a original e fica com a mais parecida, sem ajuste
  manual; depois a nota é mostrada ao usuário. Primeira peça entregue:
  `dub compare --project P --characters` e o botão "Medir semelhança" (nota
  por personagem com teto e piso medidos no vídeo). Linha de base: `pm_santa`
  com ajuste automático fica em 23% do caminho até a original; `tune --apply`
  piorou para 12%. O `tune` não é o caminho para a fidelidade; a voz por
  descrição (Qwen3-TTS VoiceDesign) chegou a 0,48 de nota em teste isolado.
- 19/12/2026 (noite) — Voz por descrição (Qwen3-TTS), medido no Borderlands:
  a mesma descrição gera uma voz diferente a cada fala (0,33 a 0,57 entre
  falas), então não serve direto. Caminho que funcionou: inventar a voz uma
  vez (VoiceDesign, 4,3 GB) e gerar todas as falas a partir dessa voz fixa
  (Base 0.6B, 2,4 GB): 0,79 a 0,93 entre falas. No vídeo inteiro a
  proximidade foi de 23% (`pm_santa`) para 42%, mas só com o ajuste
  automático de voz desligado; com ele ligado cai para 27%. Ainda é teste de
  bancada (áudio posto no cache à mão), não está no Dub. Revisões 053 (Codex)
  e 054 (Gemini) recebidas; pendentes: trava por projeto, publicar
  `voice_dubbed.wav` só após exportar, medir cada fala depois do encaixe,
  medidor de tom único com confiança, cartão de resumo em português simples.
- 20/12/2026 — Veredito do dono, de ouvido, no trecho do Borderlands: a voz
  inventada fixa (Qwen) ficou robotizada e distante, e a transferência da
  melodia da fala original (WORLD) ficou pior que a `pm_santa` pura. Decisão:
  `pm_santa` como o Dub faz hoje continua o padrão; não mexer na voz depois de
  pronta e não escolher voz só pela nota de timbre. Não repetir: `tune --apply`
  como caminho de fidelidade, voz inventada com o modelo Base 0.6B, melodia
  transferida. Não há medida automática de naturalidade (duas tentativas não
  rodaram com segurança). Feito a partir da revisão 053: trava por projeto
  (`project.lock`), trilha da voz publicada junto com o projeto, nota medida
  até onde a fala encaixada termina, recusa sem separação ou com edição
  pendente. Feito a partir da 054: `dub tone` e o resumo de tom em linguagem de
  leigo no `dub compare` (um medidor só, no núcleo). Pendente: o cartão de tom
  na aba do app (ainda usa o medidor em JavaScript), a segunda YIN de
  `audio.rs`, e a nota de semelhança com mais de um personagem.
- 20/12/2026 (tarde) — Segundo teste fixo: 130 s de "Tears of Steel" (Blender
  Foundation, CC-BY), com uma mulher e três homens. Mostrou o que o Borderlands
  escondia: homem exaltado com voz feminina, tradução em português de
  Portugal, gênero errado no texto ("assustada" para um homem), frase cortada
  entre personagens, trecho sem reconhecimento (1:10–1:33) e 9 de 16 falas
  sem certeza do falante. Meta confirmada pelo dono: voz de mulher sai mulher,
  voz de homem sai homem, troca automática a cada fala (exemplo dele: Lúcia e
  Jason no GTA 6), com o máximo de semelhança possível. Feito: gênero pelo
  timbre (eixo no espaço do WeSpeaker, 40 pessoas reais do LibriSpeech + 54
  vozes do Kokoro; 38/40 deixando uma de fora). No teste, os quatro
  personagens saíram com o gênero certo e o Borderlands não mudou. Eixo só
  com vozes sintéticas não serve (35/40 em pessoas reais). Próximos:
  tradução brasileira com concordância, não cortar frase na troca de
  falante, mais vozes em português.
- 20/12/2026 (fim da tarde) — Dois defeitos antigos achados com o teste de
  quatro personagens. (1) O tradutor recebia o prefixo `>>por_BR<<`, que não
  existe no vocabulário do opus-mt-tc-big-en-pt (os tokens são `>>pob<<` e
  `>>por<<`): toda tradução do Dub saía sem variante definida, misturando
  português de Portugal. Agora o prefixo é conferido no vocabulário e o
  pacote publicado segue valendo sem reconverter. (2) O ajuste automático de
  tom corria atrás da emoção do original: +4 semitons numa voz masculina e
  na feminina da mesma cena. O dono ouviu e reprovou ("vozes finas e difíceis
  de distinguir"). Agora a voz nunca anda na direção do outro gênero e anda
  no máximo 2 semitons na do seu; no Borderlands o ajuste já era ~0. Também:
  concordância da primeira pessoa com o gênero de quem fala ("obrigado/a",
  "estou assustado/a"); a quem a fala se dirige continua como o tradutor deixa.
- 20/12/2026 (noite) — O dono achou o áudio do teste de quatro personagens
  fora de sincronia. Medido: a trilha inteira não está deslocada (fundo a
  0 ms do original). O que havia: (1) uma fala dublada 12 s antes da hora —
  o reconhecimento esticou "I heard you" para trás e cortou a frase em duas;
  agora o trecho sem voz na própria janela encosta no seguinte e a frase é
  juntada antes de traduzir; (2) falas dubladas que acabam bem antes da
  original; a síntese passa a ser pedida até 10% mais devagar quando a
  tradução encolhe (ajuda pouco: no Borderlands 10 de 21 falas ainda acabam
  mais de 0,5 s antes); (3) personagem sem tom medido caía em gênero por
  palpite — agora o timbre decide. Script de medida: começo e fim de cada
  fala dublada contra a voz original (por ora fora do repositório).
  Pendente: fala de 1:10–1:33 não reconhecida; preencher a duração da fala
  original (pausas internas); concordância de quem ouve.
- 20/12/2026 (noite, 2) — O dono achou a v3 ainda mais fora de sincronia,
  embora a medida dissesse o contrário: a medida usava as janelas do próprio
  Dub como referência e não enxergava erro de janela. Medida nova,
  independente: blocos de fala da voz original contra os da voz dublada
  (boca parada com dublagem falando, boca mexendo com dublagem calada,
  atraso do começo). Retirado: pedir síntese mais devagar (a fala passava a
  terminar depois de a boca parar). Feito: fronteira entre duas falas coladas
  vai para a pausa da voz (o reconhecimento erra a fronteira em até ~1 s;
  "I'm freaked out" começava 0,7 s atrasado). Regra: nenhuma medida de
  sincronia vale como aprovação; quem aprova é o dono, vendo o vídeo.
- 21/12/2026 — O dono gravou a tela tocando a v4. Na gravação, som e imagem
  estão juntos (diferença de 0,03 s): o arquivo e o player não estão
  deslocados. A falta de sincronia era a dublagem contra a boca do ator, nos
  primeiros 15 s: a fala da Celia começava 0,5 s antes de ela abrir a boca,
  emendada na fala do Thom. Três defeitos em `snap_to_voice`: o início
  procurava "a primeira voz desde 0,6 s antes" e pegava o fim da fala do
  personagem anterior; o fim incluía o primeiro quadro da fala seguinte; e
  as fronteiras só iam para a pausa depois que o primeiro ajuste já tinha
  descolado as falas. Corrigidos. Medida independente no trecho: ator calado
  com dublagem falando 5,0 → 4,1 s; Borderlands 8,5 → 7,4 s. Ainda errado:
  falas que acabam antes ou depois do ator, e fronteira sem pausa clara (a
  fala "Estou tendo pesadelos" começa 0,8 s atrasada). Próximo passo provável:
  usar os tempos por palavra do reconhecimento para achar a fronteira.
- 21/12: ondas (`dub compare --project P --wave ondas.html`, `dub-runtime/src/wave.rs`
  + `wave.html`). Ideia do Leonardo: ver a voz do ator e a dublagem lado a lado
  em vez de confiar numa nota. Envelope RMS a cada 40 ms, desencaixe = só um
  dos dois acima de 8% por pelo menos 0,16 s. Trecho de quatro personagens:
  9,0 s (v4) → 7,9 s (v5). Falta a mesma vista no aplicativo e arrastar a fala
  para acertar o tempo.
- 21/12 (tarde): três correções de sincronia achadas com as ondas. (1) Encaixe:
  dublagem maior que a fala do ator acelera (até o limite) para terminar com
  ele, com 0,25 s de tolerância, antes de usar o silêncio seguinte; antes
  ficava em 1,0 e falava com a boca fechada. (2) Fronteira entre duas frases:
  pausa de 0,2 s já vale quando a primeira fecha com ponto e o silêncio é de
  verdade (5% do pico); no meio de frase continua 0,35 s. (3) Silêncio que vai
  até o fim da segunda fala não é pausa entre as duas. Trecho de quatro
  personagens: 7,9 → 4,7 s com só um falando; Borderlands 26,6 → 26,0 s.
  `RUST_LOG=dub_core=debug` mostra as marcas de tempo depois de cada etapa.
  Ondas no aplicativo: botão "Ver ondas" (`project_wave`), mesmo `wave.js` da
  página. Aberto só num navegador com o Tauri simulado, não no app real.
  Em aberto: o reconhecimento repete "We're done." e a primeira cópia cai em
  cima do "Oh, God!" de outro personagem; falas com pausas internas.
- 21/12 (personagens): o Leonardo ouviu o v6 e aprovou a sincronia ("perfeito");
  reclamou que a dupla do fim do trecho saía com as mesmas vozes do começo.
  Causa: falas com semelhança 0,10–0,22 ficavam com o personagem mais parecido.
  Ele não aceita personagem mudando de voz no meio da fala. Regra nova em
  `speaker.rs::decide`: voz nova com uma fala só entra se a semelhança for
  < 0,25 (< 0,20 de 0,8 a 1 s), a fala não continuar a frase anterior e não
  estiver a menos de 2 s de outra do mesmo personagem. Limites medidos em 40
  locutores do LibriSpeech. Vozes `pf_bela` e `pf_isa` (misturas de pf_dora)
  como reserva do elenco. No trecho: 2 das 3 falas do fim viraram personagem;
  a de 1:56 (0,22 em 0,9 s) fica abaixo do que a medida sustenta. Borderlands
  segue com um personagem só.
  DECIDIDO pelo Leonardo, ainda por fazer: opção Manual/Automático como a do
  Claude. Manual: o Dub abre uma caixa e pergunta nas decisões incertas
  (personagem novo ou o mesmo, gênero incerto). Automático: decide sozinho.
  Vale para o aplicativo e para a CLI.
- 21/12 (volume): o Leonardo pediu para comparar original e dublado em
  decibéis e frequência. Medido no trecho de quatro personagens: o diálogo
  dublado saía 6,7 dB abaixo do original e com todas as falas no mesmo nível
  (o grito "I'm freaked out" a −15,9 dB saía a −28,5). Causa: a regra "voz
  6 dB acima da música" ABAIXAVA a voz quando ela já estava mais alta.
  Correções em `fit_and_mix`: (1) cada fala segue o volume da fala do ator
  (−6 a +9 dB em torno da mediana, depois do compressor); (2) a voz dublada
  nunca fica abaixo do nível médio da voz do ator. Resultado: −6,7 → −2,1 dB,
  variação entre falas 2,2 → 0,9 dB.
  Medido e NÃO serve para escolher voz: a impressão de voz (WeSpeaker) entre
  ator em inglês e voz sintética em português fica entre −0,1 e 0,3, no nível
  do ruído (o Thom deu 0,24 com a pf_dora). O que separa de verdade é o tom:
  os atores falam muito acima das vozes prontas (Celia 314–356 Hz contra 180
  da pf_dora; fala de 1:37 a 200 Hz dublada com pm_santa a ~147) e o ajuste
  automático só sobe/desce 2 semitons porque mais que isso deixou a voz fina.
  `typical_f0` usa o estimador do pipeline, não o do `dub tone`: os dois dão
  números diferentes e a tabela não deve ser "corrigida" com o `dub tone`.
- 21/12 (elenco): o Leonardo confirmou que o problema das duas últimas vozes
  era soarem mais artificiais. Vozes do Piper (cadu, jeff) e misturas viraram
  reserva: personagem novo usa primeiro pm_alex e pm_santa. As duas vozes
  escolhidas para o trabalho (faber e pf_dora por padrão) nunca são reserva.
  Fala sem voz do ator é descartada (`drop_silent_lines`): o "Thank you."
  inventado em 1:10–1:33 virava "Obrigado." e um personagem falso que gastava
  uma voz. Só vale para falas de 2 s ou mais (no Borderlands um "you did?"
  de 0,46 s dito baixo caía na regra). Elenco do trecho agora: pf_dora,
  faber, pm_santa (1:37), pm_alex (1:51).
- 22/12 (modo Manual): o Leonardo aprovou o automático ("pra uma versão
  automática está bom") e pediu Manual/Automático como no Claude, com áudio
  também na CLI. Feito: `dub-runtime/src/doubts.rs` lista as dúvidas (de quem
  é a fala, quando não se parece com ninguém; voz de homem ou mulher, quando a
  leitura fica na margem; fala repetida colada) e grava as respostas; a
  redublagem refaz só o que mudou. CLI: `dub video --decisions manual`,
  `dub project ask` (interativo, `--list`, `--json`, `--answer id=resposta`),
  opção no assistente. O áudio na CLI usa o tocador do sistema (PowerShell
  SoundPlayer, afplay, paplay/pw-play/aplay/ffplay), sem biblioteca nova, com
  o tocador padrão como reserva. Aplicativo: seletor na tela de dublar
  (guardado nas configurações), caixa de perguntas (`app/ui/doubts.js`) e
  botão "Responder dúvidas". Testado: núcleo por testes; CLI num
  pseudo-terminal com tocador falso, até a redublagem; aplicativo num
  navegador com o Tauri simulado. NÃO testado: som de verdade (meu ambiente
  não tem saída de áudio) e o aplicativo real. Docs: `docs/modo-manual.md`.
- 22/12 (0.6.0 publicada; revisão 056/057 → 0.6.1): a tag v0.6.0 foi criada
  pelo PowerShell do Leonardo (o ambiente do Claude não cria tags). A release
  falhou uma vez porque o piper-tts 1.9 renomeou o pacote; fixado em 1.8.0.
  Depois de publicar, Codex (056) e Gemini (057) revisaram. Do Codex,
  confirmados e corrigidos: candidatas a voz nova se seguravam umas às outras
  (`speaker.rs`); ganho por fala dobrado em janelas sobrepostas (agora uma
  curva única); trocar o gênero não refazia a concordância; trecho mono
  limitado a 15 s no ffmpeg (agora 60 s); tirar fala repetida não marcava
  pendência (`meta.pending_changes`, `Project::has_pending`) e apagava
  personagens vazios criados à mão; número da legenda diferente do número da
  fala (a legenda usa `index + 1`, e os índices são refeitos depois dos
  descartes); linha 510 do estilo do Kokoro fora da tabela e tamanho errado só
  com aviso; frase partida sem limite de tempo (12 s); piso de volume do ator
  só com fundo audível; cada fala descartada agora é registrada. Do Gemini,
  aceito: aviso com botão no lugar da caixa automática, "Nenhuma dúvida" dito,
  contagem no botão, rótulo do personagem com voz e fala, fala anterior como
  contexto, ordem (repetidas → gênero de quem tem várias falas → de quem é →
  gênero de quem tem uma), menu da CLI separado em [Ouvir] / → / ×, textos sem
  jargão, seletor "Decidir sozinho" / "Me perguntar no final". ADIADO: teto de
  perguntas por vídeo e "mesma resposta para as parecidas" (medir antes num
  vídeo longo). Em aberto da 053: perfil de `tune` sem vínculo com a voz, dois
  YIN, medianas de `voice_fit` em conjuntos diferentes. Versão do workspace
  passou a 0.6.1 (`dub --version` mostrava 0.1.1). A release só copia
  `Dub_*.AppImage` (duas ferramentas do linuxdeploy subiram na 0.6.0).
- 22/12 (0.6.1 instalada limpa no PC da T2M, só a CLI): máquina limpa da
  0.1.0/0.4.0 e CLI 0.6.1 em `D:\dub-teste`; `dub doctor` recomenda Alto
  (8 núcleos, 5,1 GB livres, Iris Xe). PRIMEIRO DA FILA PARA A 0.6.2:
  `dub doctor` lista em "Modelos instalados" só `whisper`, `voices` e
  `translate` (lista fixa em `dub-cli/src/main.rs`); faltam `separate`,
  `kokoro` e `speaker`, que estavam instalados e não apareceram. Listar todos
  os tipos do catálogo, e conferir se o aplicativo tem a mesma falha.
- 22/12 (plano da 0.7.0, desenhado com o Leonardo; NADA implementado ainda):
  a correção do `dub doctor` acima passa a ser o primeiro item da 0.7.0.
  Motivo da versão: o Dub não apaga nada depois de dublar (cerca de 50 MB por
  minuto de vídeo em `dub_work/<título>`, mais o vídeo baixado) e não mede o
  disco. Itens, sempre na CLI e no aplicativo com o mesmo núcleo:
  (1) `dub doctor` lista todos os tipos de modelo. (2) Tela "Armazenamento":
  projetos do maior para o menor, total, espaço livre do disco, seta que abre
  os quatro grupos de cada projeto (vídeo dublado / necessário para ajustar /
  áudios que podem ser refeitos / vídeo original baixado). (3) Janela
  "Liberar espaço" só com opções que apagam: manter só o necessário para
  ajustar (recomendado), ficar só com o vídeo dublado, apagar tudo inclusive
  o vídeo dublado (só num projeto por vez, com confirmação a mais e Lixeira).
  "Liberar em todos": lista com caixas, sem a opção de apagar os vídeos
  dublados; pula projeto em uso e deixa desmarcado o que tem dúvidas
  pendentes. Opções prontas, não caixas por tipo de arquivo. (4) Configuração
  "Ao terminar cada vídeo": não apagar nada (padrão) / só o necessário / só o
  vídeo; no modo Manual a limpeza roda depois das dúvidas. (5) CLI: `dub` sem
  argumentos abre um menu inicial; lista única com → para detalhes e Enter
  para liberar; rodapé com as teclas; oferta de limpeza ao terminar; para
  scripts `dub project list [--details|--json]` e
  `dub project clean [PROJETO|--all] --keep adjust|video|none [--yes]`,
  `dub video --cleanup`. (6) Antes de baixar/dublar: pedir o tamanho ao
  yt-dlp, estimar o trabalho e comparar com o livre; se nem o vídeo cabe, sem
  "continuar mesmo assim"; saídas: liberar espaço, salvar em outra pasta,
  cancelar. (7) Disco cheio no meio: mensagem em português, apagar o download
  incompleto, retomar de onde parou. A MEDIR ANTES DE IMPLEMENTAR: quais
  arquivos a redublagem e as dúvidas realmente usam (a divisão dos grupos é
  estimativa); se a retomada depois de falha funciona; registro de onde está
  cada projeto, porque `dub_work` nasce na pasta em que o comando rodou.
- 22/12 (0.7.0, medição dos arquivos do projeto; trecho de 130 s, pasta de
  109 MB, cinco cópias redubladas sem nada mudado):
  NUNCA LIDOS DEPOIS / REFEITOS PELA PRÓPRIA REDUBLAGEM (57 MB, 52%):
  `vocals_44k.wav` (22, só gravado), `dub_mix.wav` (22), `voice_dubbed.wav`
  (11; "Ver ondas", nota e `tune` leem, a redublagem recria), `tts/` (1,3),
  legendas. Sem eles a mixagem saiu idêntica (mesmo md5).
  NECESSÁRIOS: `source_44k.wav` (sem ele a redublagem roda mas a mixagem
  muda: é a referência de volume e o áudio das dúvidas), `voice_16k.wav`
  (sem ele roda e muda, SEM ERRO: defeito a corrigir, tem de falhar com
  mensagem), `background_44k.wav`, `source_16k.wav`, `audio_cache/` (sem ele
  13 de 14 falas são sintetizadas de novo e o resultado não é idêntico: a
  síntese não é determinística), os três JSON e o vídeo (`job.rs` exige
  `project.video()` para montar o vídeo final).
  FLAC sem perda nos quatro WAV necessários: 54 MB → 25 MB, ida e volta
  idêntica (md5 do PCM). O vídeo de um arquivo local é do usuário e fica
  fora da pasta: nunca é apagado; só o baixado (`source` na pasta) entra na
  limpeza.
- 22/12 (0.7.0, primeira fatia do núcleo, no main): escopo fechado com o
  Leonardo durante o desenho — entram também remover modelos, `dub uninstall`
  / "Remover todos os dados", modo claro e escuro no aplicativo (Seguir o
  sistema / Claro / Escuro em Configurações › Aparência; azul #185FA5 no
  claro e #378ADD no escuro para ligado/selecionado, vermelho só para o que
  apaga sem volta) e a seção "Espaço em disco" das Configurações com controle
  em cada linha. "Armazenamento" é um item próprio do menu lateral. A janela
  de limpeza não tem "Manter tudo" (é o Cancelar). Decidido pelo Claude, por
  segurança: "manter só o necessário" NÃO apaga o vídeo baixado (a
  redublagem precisa dele); tirar a imagem do vídeo dublado fica para depois.
  FEITO: `dub-runtime/src/storage.rs` (`measure`, `clean` com
  `Keep::{Adjust,Video,None}`, `restore`/`ready`, `missing`, `human`);
  `Ffmpeg::{to_flac,from_flac,pcm_md5}`; `dub project size [--json]` e
  `dub project clean [--keep adjust|video|none] [--yes]`
  (`dub-cli/src/storage_cmd.rs`); `ready` antes de ler áudio em redublagem,
  ondas, nota, `tune`, dúvidas e comparação; a redublagem falha com a lista
  do que falta; `dub doctor` lista todos os tipos de modelo. MEDIDO no
  trecho de 130 s: 124 MB → 42 MB com "manter o necessário", e a redublagem
  depois da limpeza deu o mesmo md5 da mixagem. FALTA: Lixeira para o vídeo
  dublado (hoje `Keep::None` apaga direto); recompactar depois de redublar
  um projeto compactado (os WAV voltam e ficam); registro de onde estão os
  projetos e `dub project list`; menu inicial; "Liberar em todos"; medir o
  disco antes de baixar; disco cheio no meio; `--cleanup` e a configuração
  "ao terminar"; remover modelos; `dub uninstall`; tudo do aplicativo; tema.
- 22/12 (0.7.0, desenho da manutenção, fechado com o Leonardo; nada disto
  implementado): PRIMEIRA TELA "Manutenção do Dub" com três opções e o
  espaço à direita — Reparar o Dub (—), Remover modelos e projetos (soma dos
  dois), Desinstalar o Dub (peso do programa) — e a barra programa / modelos
  / projetos no topo. SEGUNDA TELA (desinstalar ou remover): duas linhas,
  "modelos e vozes" e "projetos", cada uma com caixa de três estados e seta
  que abre a lista de itens com tamanho; marcar o pai marca todos, escolha
  parcial mostra o traço, clicar no traço marca todos; tudo desmarcado de
  início; rodapé com o total. Em "Desinstalar", primeira linha fixa "Programa
  Dub" já contada. Em "Remover modelos e projetos" não se fala em
  desinstalar. Os vídeos dublados nunca saem por aqui. REPARO: confere
  programa e modelos por impressão digital; modelo ruim é baixado de novo;
  arquivo do programa ruim → executa o instalador GUARDADO NA PASTA do Dub
  (decisão do Leonardo; o tamanho dele conta como programa, ~570 MB no
  Windows); se não estiver lá ou estiver alterado, baixa o da mesma versão
  do GitHub e guarda; só se o download falhar aparece a tela de último caso,
  com o motivo (sem internet / GitHub não respondeu / versão não existe
  mais), o que está a salvo, o que continua com defeito e os botões Tentar
  de novo, Fechar e — no caso do GitHub — "Ver a situação do GitHub", que
  abre a página de status no navegador (o Leonardo preferiu assim: o
  navegador traduz). Mesma coisa na CLI (`dub maintenance`, `dub uninstall`)
  e nos três sistemas; no Windows tentar abrir esta tela pelo desinstalador
  do sistema; macOS sem teste real. A CONFIRMAR: o NSIS copiar o instalador
  para a pasta; pkexec no .deb; o Dub.app ir para o Lixo sozinho.
- 22/12 (0.7.0, segunda fatia do núcleo, no main): lista de projetos em
  `projects.json` na pasta do Dub no perfil (`paths::user_cache_dir`, agora
  pública; `DUB_PROJECTS_FILE` troca o arquivo); `storage::remember` ao
  dublar, redublar e medir; `storage::projects()` junta a lista com o
  `dub_work` da pasta atual, tira o que sumiu e ordena do maior para o
  menor; `dub project list [--details|--json]`. Reparo sem espaço em disco:
  quarto motivo da tela de último caso (precisa de X, livre Y), com o botão
  "Liberar espaço". Os modelos no macOS ficam em `~/.cache/dub`, como no
  Linux (`paths.rs`), não em `~/Library/Caches`.
- 22/12 (desenho de instalação, atualização e reparo, fechado com o
  Leonardo; nada implementado): ATUALIZAÇÃO — ao abrir, o aplicativo
  consulta o GitHub; havendo versão nova aparece na tela principal o botão
  "Atualizar para a X" (invisível sem versão nova; sempre propõe a mais
  atual); o clique abre uma caixa no meio da tela com a barra verde do
  download e, no fim, o aviso de reinício (no Windows o aplicativo fecha
  sozinho para instalar e reabre). Mecanismo: tauri-plugin-updater, com
  `latest.json` na release; a assinatura é obrigatória (par de chaves do
  Tauri, a privada como segredo do repositório — passo do Leonardo); só vale
  de quem já tem a versão com o mecanismo em diante; no Linux cobre o
  AppImage, o `.deb` leva à página de download. CLI: aviso no máximo uma vez
  por dia, nunca em script, e `dub update`. REPARO — procura primeiro o
  instalador da versão instalada (na pasta, depois no GitHub); se essa
  versão não existir mais, usa a mais atual, avisando que vai atualizar;
  roda em modo automático; confere pelo SHA256SUMS, sem depender das chaves.
  INSTALADOR DO WINDOWS em etapas (modelo NSIS próprio): 1 pasta (com o
  espaço necessário e o livre), 2 atalhos (ícone na área de trabalho e menu
  Iniciar, com caixa), 3 resumo; o botão é "Próximo" e vira "Instalar" na
  última. DESINSTALADOR em etapas: 1 as três opções, 2 as caixas; o último
  botão é "Desinstalar" / "Apagar X" / "Reparar"; o ícone da área de
  trabalho e o atalho saem sempre, sem pergunta. macOS e Linux não têm
  instalador de telas: vale a manutenção por dentro do Dub.
- 22/12 (numeração e ritmo, decididos com o Leonardo): a família 0.7 cobre
  a "casa" do Dub, uma versão por assunto, publicada e testada por ele antes
  da seguinte — 0.7.0 espaço em disco (medir, limpar, lista, "liberar em
  todos", menu inicial da CLI, aviso de disco cheio); 0.7.1 remover modelos
  e a aba "Armazenamento" completa; 0.7.2 modo claro e escuro; 0.7.3
  instalador do Windows em etapas; 0.7.4 desinstalador em etapas e
  manutenção; 0.7.5 reparo; 0.7.6 botão de atualização e `dub update`;
  0.7.7–0.7.9 reserva para correções (o 9 é teto de planejamento, não
  técnico). 0.8.0 fica para a próxima rodada de vozes e dublagem; 1.0.0 para
  os arquivos de áudio dos jogos. Todas as versões antigas ficam publicadas
  (13 releases, 0.1.0 a 0.6.1, conferidas hoje). Só pedir a tag com a
  verificação verde nos três sistemas. EXIGÊNCIA: cada sistema tem de se
  comportar como um programa profissional daquele sistema (Lixo no macOS,
  lixeira e gerenciador de pacotes no Linux, desinstalador e atalhos no
  Windows), não uma adaptação do Windows. O Leonardo vai testar o macOS no
  computador de um amigo; até lá, macOS só com os testes automáticos.
- 22/12 (0.6.2, pedida pelo Leonardo para testar a limpeza já): só a CLI —
  `dub doctor` com todos os modelos e `dub project size | clean | list`. O
  aplicativo é o da 0.6.1. Nesta versão `--keep none` apaga o vídeo dublado
  direto (a Lixeira entra na 0.7.0) e um projeto compactado volta ao tamanho
  cheio depois de redublado (a recompactação também é da 0.7.0). O trabalho
  da 0.7.0 em andamento ficou guardado fora desta versão.
- 22/12 (documentação das versões): as 13 releases tinham só o texto de
  instalação e o link de comparação, sem dizer o que mudou. Criado o
  `CHANGELOG.md` ("Histórico de versões"), com uma seção por versão, da
  0.1.0 à 0.6.2, escrito a partir dos commits de cada intervalo de tags; o
  README aponta para ele. REGRA DAQUI EM DIANTE: toda versão entra no
  CHANGELOG antes da tag. A FAZER: as notas de cada release no GitHub
  repetirem a seção do CHANGELOG (a sessão do Claude não edita releases: ou
  o workflow passa a fazer isso, ou o Leonardo roda um script).
- 23/12 (0.6.2 publicada e conferida): tag `v0.6.2` em `65cc06b`, criada pelo
  Leonardo; release com os 8 arquivos (o macOS só montou na terceira
  tentativa: o GitHub cancela o job depois de 15 min sem máquina `macos-26`).
  CLI do Linux baixada e conferida (`dub 0.6.2`, checksum certo). No PC da
  T2M (Windows): instalada em `D:\dub-teste\cli`, `dub doctor` mostra os seis
  tipos de modelo, `dub project list` vazio diz que não há projetos. FALTA
  no Windows: medir, limpar e redublar um projeto de verdade, e o teste do
  modo Manual com som, pendente desde a 0.6.1. As notas das releases 0.1.0 a
  0.6.1 ganharam a seção "O que mudou" (script do Leonardo a partir do
  `CHANGELOG.md`); a da 0.6.2 ainda não. A NUMERAÇÃO da família 0.7 de 22/12
  vale com este ajuste: medir, limpar e listar pela CLI e o `dub doctor` já
  saíram na 0.6.2; a 0.7.0 entrega o resto do espaço em disco (Lixeira,
  recompactar depois de redublar, liberar em todos, menu inicial, aviso de
  disco cheio) E a aba "Armazenamento" no aplicativo — a aba não fica para a
  0.7.1, que passa a ser só a remoção de modelos. Código da 0.7.0 em
  andamento, sem commit, na árvore de trabalho do Claude (`storage.rs`,
  `storage_cmd.rs`, `main.rs`, `youtube.rs`, dependências `fs4` e `trash`).
- 23/12 (DEFEITO GRAVE NO LINUX, achado ao rodar a CLI publicada 0.6.2 no
  ambiente do Claude; nunca tinha sido rodada uma dublagem com o binário de
  release do Linux, só `--version`): em máquina com `libvulkan` instalada e
  NENHUM driver Vulkan (servidor, contêiner, VM, `icd.d` vazio) o `dub video`
  aborta em "carregando engines…" com "fatal runtime error: Rust cannot
  catch foreign exceptions", com qualquer modelo e mesmo com `--device cpu`.
  Pilha (gdb): `whisper_init_with_params_no_state` → `ggml_backend_dev_count`
  → `ggml_backend_vk_get_device_count` → `ggml_vk_instance_init` lança
  exceção C++ que atravessa o Rust. Vale para todo release do Linux com
  Vulkan (desde a 0.1.2). Instalar `mesa-vulkan-drivers` (lavapipe) contorna:
  com ele o trecho de 130 s dublou em 4m56s no nível Médio (2 núcleos).
  CORRIGIR ANTES DE QUALQUER OUTRA COISA DA 0.7.0: não deixar a exceção
  escapar (sondar o Vulkan fora do processo, ou envolver a inicialização num
  `try/catch` em C++ e cair para a CPU) e ter um teste no CI do Linux que
  rode uma dublagem curta com o binário de release sem driver Vulkan.
  Também visto: quando o YouTube recusa o download ("Sign in to confirm
  you're not a bot" / 403), o Dub mostra o erro cru do yt-dlp em inglês,
  rotulado como "erro de mídia (ffmpeg)": trocar por mensagem em português.
- 23/12 (0.6.3, correção do aborto sem driver Vulkan): o ggml marca
  `vk_instance_initialized = true` ANTES de `vk::createInstance`, então basta
  provocar a falha uma vez dentro de um `try/catch`: daí em diante ele
  responde zero placas sem lançar. Feito em
  `native/vulkan_probe/vulkan_probe.cpp` (`dub_vulkan_device_count`),
  compilado só com a feature `whisper-vulkan` (`dub-native/build.rs`, `cc`), e
  chamado uma vez por `vulkan_probe()` em `WhisperTranscriber::load_with_backend`
  antes de criar o contexto. Vale para a CLI e o aplicativo (mesmo crate), no
  Linux e no Windows. CONFERIDO no ambiente do Claude com build
  `--features native-vulkan`: com `VK_DRIVER_FILES=/nao/existe` (reproduz o
  aborto no binário 0.6.2) a dublagem de um trecho de 25 s vai até o fim com
  o aviso "nenhum driver respondeu"; com o driver de software, igual a antes.
  Teste novo `sem_driver_vulkan_a_sonda_nao_derruba_o_programa` e passo novo
  no CI (Windows e Linux) que o roda com a feature. NÃO conferido: o binário
  de release montado pelo GitHub (só depois da tag) e o Windows sem driver.
- 23/12 (0.6.3, CI): o passo novo da sonda falhou no Windows do GitHub com
  `STATUS_DLL_NOT_FOUND` — o executável de teste compilado com Vulkan não
  abre porque a máquina não tem `vulkan-1.dll`. Não é a correção: o build
  `--features native-vulkan,native-directml` da CLI passou no mesmo job. O
  passo ficou só no Linux. (O commit `daf6f31` diz "estourava o tempo do
  job": estava errado, o job levou 10 minutos; o motivo certo é este.)
  A CONFERIR depois: o que acontece com o Dub publicado num Windows sem
  `vulkan-1.dll` (sem driver de vídeo nenhum) — se o pacote não leva a DLL,
  o programa nem abre, antes de chegar à sonda.
- 23/12 (primeiro vídeo longo do Leonardo na 0.6.2, GTA 6 de 16 min, nível
  Alto, `--device gpu --performance max`, Iris Xe): pronto em 96m24s (6,1x);
  77 min foram separação + transcrição. ACHADOS: (1) o plano diz
  "transcrição (whisper) → DirectML" mas o motor carregou "em Vulkan": rótulo
  errado na tela. (2) 27 falantes e 186 de 290 falas "sem certeza do
  falante" (64%): a camada de incerteza marca a maioria num vídeo longo com
  muitos personagens; no modo Manual seriam perguntas demais — o teto de
  perguntas deixou de ser opcional. (3) 8 falantes com gênero incerto.
  (4) 91 de 286 falas aceleradas acima de 1,25x. (5) o terminal recebeu 180
  linhas de WARN, uma por fala: tem de virar só o resumo. (6) as barras de
  progresso se repetem dezenas de vezes quando a linha dos falantes passa
  da largura do terminal. (7) a lista de tempos do resumo tem 185 itens e
  sai duas vezes: cortar em alguns e "mais N". Falta o Leonardo dizer como
  ficou de ouvir.
- 23/12 (GTA 6, comparação placa × processador e leitura do resultado; o
  Leonardo mandou o original e o dublado): os 3 primeiros minutos dublados
  no ambiente do Claude com a CLI 0.6.2 publicada, `--device cpu`, nível
  Alto, 2 núcleos: 14m22s (4,8x). No PC dele o vídeo inteiro na placa (Iris
  Xe, Vulkan) levou 6,1x com 8 núcleos: a placa integrada não compensou.
  RESULTADO IGUAL nos dois: 51 falas nos 3 minutos em ambos, 47 começando no
  mesmo instante, 32 com o mesmo texto. MEDIDO no dublado dele (legenda
  embutida): 286 falas; 65 com janela menor que 0,7 s (várias de 0,3 s com
  uma frase inteira, ex. 12:44 "Droga, temos que perdê-la." em 0,3 s); 66
  falas acima de 25 caracteres por segundo; volume da faixa dublada −23,8
  LUFS contra −24,2 da original. DEFEITO DE ORIGEM visto no texto
  reconhecido: em diálogo rápido o whisper medium devolve trechos longos em
  minúsculas e sem pontuação (12 de 51 falas começam em minúscula, 5 longas
  sem nenhuma pontuação), então a fala de duas pessoas vira uma linha só,
  cortada a cada 5–6 s no meio da frase, traduzida ao pé da letra ("relaxar
  mano", "dizer uau a qualquer um") e dita por uma voz só. É o ponto de
  partida da 0.8.0: sem frases bem cortadas não há falante nem sincronia.
- 23/12 (voz "parece o Google Tradutor lendo" — veredito do Leonardo no GTA 6;
  testes de ouvido no trecho 0:43–1:01, feitos à mão no ambiente do Claude):
  (a) só reescrevendo o texto das três falas em português natural e pontuado,
  com a mesma voz: "tá melhor do que estava". (b) ACHADO: o vídeo de
  gameplay tem a LEGENDA DO PRÓPRIO JOGO na tela, com o texto exato, a
  pontuação e quem fala (rótulo "Stranger:" em verde e em roxo; falas sem
  rótulo em branco). Lida quadro a quadro, a cena é: verde "Listen, bro.
  It's your lucky day." / roxo "Oh, really? How so?" / verde "It's actually
  not my car. I actually stole it." / roxo "You stole it? Thought you said
  this was your mom's car?" / branco "Wow." / branco "You're in no position
  to say "wow" to anybody." / verde "Just follow my lead and we'll be outta
  this shit, okay?" / branco "Shut up." O whisper tinha juntado tudo em três
  blocos sem pontuação e trocado palavras ("I stole it from my mother relax
  homie" não existe na cena); a reescrita (a) do Claude, feita sobre esse
  texto, também errou o sentido ("mandar ninguém parar" em vez de "dizer
  uau"). (c) cena refeita no projeto editando `segments.json` e
  `characters.json` à mão: 8 falas no lugar de 3, cortadas nas pausas da voz
  do ator (silencedetect na `voice_16k.wav`), três vozes (pf_dora, pm_santa,
  pm_alex — a distribuição por pessoa é palpite), texto traduzido da legenda
  do jogo; redublagem refez só as 8. Enviada ao Leonardo
  (`8_cena_refeita_video.mp4`). CAMINHO PARA A 0.8.0 se ele aprovar de
  ouvido: em vídeo de jogo com legenda na tela, ler a legenda (OCR) e usá-la
  como texto, pontuação e pista de quem fala, com o whisper só para os
  tempos; cortar as falas nas pausas reais; tradução com o contexto da cena.
  A interpretação (voz que atua) continua dependendo de um segundo motor em
  placa dedicada.
- 23/12 (cena do GTA, correção do Leonardo): são DUAS pessoas, não três — a
  Lucia e um homem — e na versão de três vozes a Lucia saiu com voz de homem
  e de mulher na mesma frase. As falas sem rótulo (brancas) não são um
  terceiro personagem: "You're in no position…" é da Lucia (o tom medido,
  172–211 Hz, é o mesmo das falas de rótulo verde) e "Wow." e "Shut up." são
  do homem (rótulo roxo, 128 Hz). LIÇÃO para ler a legenda do jogo: a cor do
  rótulo não basta para dizer quem fala; fala sem rótulo tem de ser atribuída
  pela voz. Ele gostou de o vídeo já trazer a legenda. Refeito com
  `dub project assign` (três falas) e enviado (`9_cena_duas_pessoas_video.mp4`).

## Conferência da transcrição com a legenda do jogo (23/12/2026)

Pedido do usuário: como o vídeo do GTA 6 já traz legenda na tela, usar a legenda para conferir a transcrição.
Experimento nos 3 primeiros minutos (fora do Dub, script de teste): 2,5 quadros/s, faixa inferior do vídeo, tesseract.

- 51 legendas lidas contra 51 falas do whisper medium.
- A leitura saiu limpa em 42 das 51; 9 vieram com letras trocadas (fundo claro atrás do texto). Leitura simples, sem tratar cor nem votar entre quadros.
- A legenda corrigiu 8 erros de sentido do whisper: "sold" (stole), "place" (plates), "put it on you" (pull in here), "We'll see ya" (Lucia), "You're all so crazy" (And also crazy), "oh so" (How so), "abuelan" (abuela), "You're fucking crazy" (She's).
- A legenda dá pontuação e o corte de cada fala com horário, justamente no trecho 0:43–1:28 onde o whisper devolveu tudo emendado e em minúsculas.
- A legenda dá rótulos: "Cop:", "Stranger:", e depois "Jason:" e "Lucia:" quando os nomes aparecem.
- O whisper ouviu falas que a legenda não mostra ("Shit!", "Idiot.", "shut up", "I said that's enough"). Então um confere o outro: nenhum dos dois substitui o outro.

Regra para a 0.8.0: quando houver legenda na tela, o texto dela vale; o whisper fica com o horário e com as falas sem legenda; onde os dois discordam e a leitura da legenda está duvidosa, a fala vira dúvida para o usuário. Cor do rótulo não identifica quem fala (ver correção anterior).

### Correção da conferência com a legenda (23/12/2026, mesma data)

A primeira leitura cortava a faixa da legenda baixo demais e perdia parte do texto. Relida com a faixa inteira (duas linhas):

- As 9 legendas "com letras trocadas" eram corte errado da imagem, não fundo claro. Com a faixa inteira todas as falas dos 3 minutos saíram legíveis.
- A legenda TEM as falas curtas que eu disse que faltavam ("Ah, shit.", "Idiot.", "Wow.", "Shut up.", "What?", "That's enough.", "Hang tight."): aparecem numa segunda linha, cinza e sem rótulo, embaixo da fala principal. É a fala de outra pessoa ao mesmo tempo.
- A cor do rótulo identifica quem fala, sim, neste jogo: verde = Lucia, roxo = Jason, verde-água = policial, do começo ao fim, e bate com os nomes quando "Jason:" e "Lucia:" aparecem. O erro anterior (terceira pessoa) veio de eu tratar a linha cinza como rótulo branco. A regra "cor não basta" fica trocada por: rótulo colorido identifica; linha cinza sem rótulo é de outra pessoa e precisa da voz ou do contexto.
- O tom da voz NÃO separa os dois nesta cena: a Lucia fala baixo (124–167 Hz) de 0:43 a 0:57, na mesma faixa do Jason. A medida que usei antes para justificar a divisão não sustentava a conclusão.
- Pela legenda, "Shut up." (1:00) é da Lucia e o "Wow." antes dele é do Jason (rótulo roxo). Na versão anterior estava invertido e o usuário não notou.
- Horário: a legenda aparece até 1 s antes ou depois da fala; o corte das falas emendadas foi feito pelo volume da faixa de voz, à mão.

Teste entregue: 3 minutos refeitos à mão (62 falas, 3 vozes: pf_dora, pm_santa, pm_alex), arquivo 10. Atribuições que são palpite: "Ah, shit." (0:33) para a Lucia; horários de "Quê?" (1:20) e "Já chega." (1:23).

## 0.6.3 publicada (23/12/2026)

Release v0.6.3 com os 8 arquivos. O job do macOS foi cancelado na fila 4 vezes antes de rodar (run 51340948023, tentativa 6 passou).
Conferido no binário publicado da CLI do Linux (soma SHA256 confere): com `VK_DRIVER_FILES=/nao/existe`, um trecho de 25 s foi dublado até o fim em 3m27s, com o aviso "o Vulkan está instalado mas nenhum driver respondeu: a transcrição roda na CPU". Na 0.6.2 o mesmo caso derrubava o programa.
SHA256 do zip da CLI do Windows 0.6.3: 2efc3d622f768e96e7ea2e82b8f13a0cb2afad22d7e2d2565c9fb2f79eedf1f6
Falta: o Leonardo rodar o script das notas para a 0.6.2 e a 0.6.3.

## Legenda da tela: decisão e primeiro pedaço (24/12/2026)

Decisão do Leonardo: sempre que o vídeo tiver legenda na tela, o Dub compara a legenda com a transcrição, e a legenda tem prioridade (é a que acerta mais).
Trabalho na branch `legenda-do-jogo`. A numeração da versão fica para a hora de publicar (o plano dizia 0.7.x para disco/instalador e 0.8.0 para vozes; isto passou na frente por pedido dele).

Motor escolhido: reconhecedor do PP-OCRv3 em ONNX (`ch_PP-OCRv3_rec_infer.onnx`, 10 MB, Apache-2.0, a lista de caracteres vem no metadado `character` do próprio arquivo), no mesmo ONNX Runtime das vozes. Sem dependência nova.
- O detector de texto da mesma família é lento demais: 928 s para 450 quadros em 2 núcleos. Não é usado.
- No lugar dele, `find_lines` acha as linhas por imagem (pixel claro em traço fino; sequência clara com mais de 22 px é cenário) e só se lê o quadro cuja tinta mudou (`ink_signature`/`same_ink`).

Feito: `crates/dub-native/src/screen_text.rs` (`Rgb`, `find_lines`, `ink_signature`, `TextReader::read_line/read_band`), `ModelKind::ScreenText` (pasta `screen-text`), exemplo `screen_text_dump`, 5 testes.
Medido com o exemplo nos 3 primeiros minutos do GTA 6 (450 quadros, binário de depuração, 2 núcleos): 41 s; 61 das 62 falas lidas sem erro de letra, com confiança de 0,89 a 0,99; o lixo lido do cenário ficou em 0,16–0,34 (corte em 0,6 separa). Falha conhecida: "Cop: You okay, miss?" (1:04), com cenário claro atrás, não foi achada.

Falta, nesta ordem: (1) entrada do modelo no catálogo, com endereço estável para baixar; (2) tirar os quadros do vídeo pelo ffmpeg dentro do Dub; (3) juntar as leituras em falas (início, fim, rótulo, cor do rótulo, linha cinza de outra pessoa); (4) casar com as falas do whisper: texto da legenda, horário da voz, dúvida quando discordam; (5) opção na CLI e no aplicativo; (6) achar sozinho onde fica a legenda (hoje a faixa é fixa: 80% da largura, de 83,5% a 97,5% da altura); (7) testar em outros jogos.

Catálogo (24/12/2026): o leitor entrou no catálogo como modelo padrão (`ch_PP-OCRv3_rec_infer`, tipo `screen-text`), baixado da nossa release `models-v1`. O `models.yml` ganhou o job `screen-text`, que tira o arquivo do pacote `rapidocr-onnxruntime==1.2.3` do PyPI e confere as duas somas SHA256. **O arquivo ainda não está na release**: antes de juntar esta branch ao `main`, o Leonardo precisa rodar o workflow Models (a partir do `main` com este job), senão `dub models download` falha nesse item. O job não foi executado; só o YAML foi validado e a extração conferida à mão aqui.

## Legenda da tela: do vídeo às falas (24/12/2026)

Feito na branch `legenda-do-jogo`:
- `dub-media`: `Ffmpeg::region_frames` (parte do quadro em RGB cru, pelo ffmpeg) e `MediaInfo::video_size`.
- `dub-core/src/screen_subs.rs`: `LineRead`, `FrameRead`, `ScreenLine`, `split_label`, `consolidate`, `similarity`, `to_srt`. Regras: `Nome:` abre a fala; linha clara sem rótulo continua a de cima; linha 45 pontos mais apagada, sem rótulo, é de outra pessoa (`aside`); a mesma fala em quadros seguidos é uma só e fica o texto mais visto; um quadro sem leitura não parte a fala; fala vista num quadro só precisa de confiança ≥ 0,9.
- `dub-native/screen_text.rs`: a tinta agora tem dois tipos (sem cor e colorida). As fileiras são achadas pela tinta sem cor e o limiar sobe com o fundo (3× a mediana), porque enfeite do cenário juntava tudo numa mancha (foi o que escondia "Cop: You okay, miss?"). O rótulo colorido entra na linha pela esquerda. A cor do rótulo é o matiz mais comum só na fração da linha onde o rótulo está.
- `dub-runtime/src/screen_subs.rs`: `read(ffmpeg, vídeo, opções)`, 2,5 quadros por segundo, faixa fixa `BOTTOM_BAND`.
- CLI: `dub screen-text <vídeo> [--start s] [--duration s] [-o falas.srt] [--json]` (em teste).

Medido (binário de depuração, 2 núcleos):
- 3 primeiros minutos: 62 de 62 falas, sem erro de letra, confiança mínima 0,88, 44 s.
- Vídeo inteiro (16 min): 316 falas em 4m36s; só 2 com confiança abaixo de 0,8 (uma delas é lixo: "aaosunool"). O whisper tinha dado 290 falas em 77 min de separação e transcrição na GPU do PC da T2M.
- Cores nos 3 minutos: verde (66/78) em todas as falas da Lucia, roxo (294/306) em todas as do Jason, verde-água (150/162) no policial. Bate com a divisão feita à mão.

Achados para o passo seguinte (casar com a voz):
- O matiz sai em faixas de 12°; a mesma cor cai em duas faixas vizinhas (66 e 78). Agrupar com folga.
- Quando o nome aparece, a cor muda: "Stranger" roxo vira "Jason" amarelo-esverdeado (66), "Stranger" verde vira "Lucia" azul (186). Então cor só vale dentro do mesmo rótulo; ligar "Stranger roxo" a "Jason" depende da voz.
- Muitos personagens secundários usam a mesma cor laranja (24–42): "CO Wilson", "Cop", "Stefanie", "Local". Ali quem separa é o nome.
- O mesmo nome sai com caixa diferente ("CO Wilson" / "Co Wilson") e em forma longa e curta ("Stefanie Gates" / "Stefanie").
- Instruções do jogo entram como fala ("Press to threaten the teller"). Não têm voz: caem quando não casarem com a transcrição.
- O horário da legenda não é o da voz (até 1 s de diferença). O plano é alinhar as palavras da legenda com as palavras cronometradas do whisper (`Word` em `whisper.rs`, hoje interno), o que pede levar as palavras até o pipeline.

Falta: casar com a transcrição; opção na dublagem (CLI e aplicativo); achar a posição da legenda sozinho; outros jogos; rodar o workflow Models.

## Legenda da tela dentro da dublagem (24/12/2026)

Pergunta do Leonardo: o Dub compara a transcrição com a legenda para ficar mais completo, e com a legenda tira sozinho as dúvidas de voz? Sim; foi o que entrou agora na branch `legenda-do-jogo`.

- `Transcriber::words()` (novo, padrão vazio): palavras cronometradas da última transcrição. O whisper nativo entrega; legenda pronta e whisper em Python, não.
- `Segment.screen: Option<ScreenCue>` (rótulo, cor, linha apagada, se foi ouvida).
- `screen_subs::reconcile(falas, palavras, legenda)`: alinha as palavras das duas em ordem (Needleman-Wunsch), e uma palavra só casa com fala que estava na tela a até 2,5 s. Texto e divisão vêm da legenda; início e fim, da primeira e da última palavra casada. Fala rotulada ou apagada sem palavra casada fica com o horário da tela (`heard: false`); linha sem rótulo e sem voz sai (aviso do jogo); fala da transcrição fora da legenda fica.
- `screen_subs::apply_cues(falas)`, depois da identificação pela voz: cada (rótulo, cor) é um personagem; falas rotuladas saem confirmadas. Dois rótulos diferentes viram a mesma pessoa só se a voz aponta o mesmo falante nos dois (2+ falas, 60%+) e um aparece depois que o outro some. Cor rara num rótulo (menos de 2 falas ou de 20%) é leitura errada e vai para a cor principal. Fala apagada vai, em dúvida, para o último personagem diferente que falou.
- `merge_fragments` não junta falas da legenda de pessoas diferentes.
- `JobRequest.screen_text` (padrão ligado), `--no-screen-text` na CLI; o aplicativo usa o padrão. A leitura roda antes do pipeline e grava `screen_lines.json` no projeto. Com menos de 5 falas lidas, ou com legenda pronta (arquivo ou YouTube), não entra.
- Exemplos para medir: `whisper_words` (dub-native), `reconcile_dump` (dub-core).

Medido nos 3 primeiros minutos do GTA 6, dublagem completa (binário de depuração, 2 núcleos, 30 min):
- Transcrição: 49 falas. Com a legenda: 62 falas, todas com o texto da legenda; 23 tinham texto diferente; 3 sem palavra casada ("Wow." duas vezes e "Lucia."); nenhuma só da voz.
- Quem fala, só pela voz: 61 falas, 30 confirmadas, 31 em dúvida. Com a legenda: 6 em dúvida (as linhas cinza), 25 confirmadas pela legenda, 3 trocadas. Verde 23 falas, roxo 22, policial 5: igual à divisão conferida à mão.

Limites conhecidos:
- No trecho de 3 minutos "Jason" e "Lucia" aparecem em 1 e 2 falas no fim: pouco para ligar ao "Stranger" roxo e verde, e viram personagens à parte. No vídeo inteiro há 10 e 74 falas com esses nomes; não medido ainda.
- A tradução continua a mesma (Marian, fala por fala): "change the plates" virou "troque os pratos". A legenda corrige o inglês, não o português.
- A cor do rótulo ainda erra quando o cenário atrás do nome é colorido (Lucia saiu laranja em 13 de 87 falas no vídeo inteiro).
- Aviso do jogo colado na fala entra no texto ("Hands up! Use R to aim at the…").
- Nomes em forma longa e curta ("Stefanie Gates"/"Stefanie") são tratados como pessoas diferentes.
- A posição da legenda é fixa; no aplicativo não há chave para desligar (só o padrão ligado).

Segunda rodada da dublagem dos 3 minutos (24/12/2026), com a regra da fala apagada: 5 personagens (Stranger roxo 24 falas, Stranger verde 27, Cop 7, Jason 1, Lucia 2), 8 falas em dúvida (todas as apagadas), 27m42s. Arquivo 12 enviado ao Leonardo, sem retoque.
Defeitos vistos nessa rodada:
- O policial recebeu voz feminina (`pf_bela`): a estimativa de gênero pelo tom errou com ele gritando (190–219 Hz). É da estimativa de gênero, não da legenda.
- "Idiot." (0:36) foi para o policial; devia ser da Lucia. Causa: a fala principal "junto" era escolhida pelo horário da voz, que a colou na fala seguinte. Corrigido depois dessa rodada: a fala apagada guarda com qual fala dividiu a tela (`ScreenCue.beside`). Não rodei a dublagem de novo.
- Mesmo com a correção, a regra "último personagem diferente" erra quando há três pessoas na cena (previsto: "What?" de 1:21 e "I said that's enough" de 1:30). Por isso essas falas ficam em dúvida.

## Vozes sobrepostas (24/12/2026)

O Leonardo ouviu o arquivo 12 e apontou voz sobreposta. Medido: 7 das 61 falas terminavam depois de a seguinte começar (0,07 a 0,45 s). O planejador já acelera até 1,35x e usa o silêncio seguinte; o que sobra (`overflow`) era mixado em cima da próxima fala. Com a legenda as falas ficaram mais curtas e mais numerosas, e o defeito apareceu mais.

Correção: `timing::place(inícios, durações finais)`, chamada em `fit_and_mix` depois de esticar todas as falas. A fala que não cabe recua para o silêncio anterior (até 0,6 s); se ainda invadir, a seguinte espera (até 0,8 s); pausa mínima de 0,08 s entre falas. Acima dos limites sobra sobreposição, de propósito, para a voz não se afastar da boca. Vale para qualquer vídeo, com ou sem legenda.
Mesmo projeto remixado (`dub project redub`, 1m06s, nenhuma fala gerada de novo): 0 sobreposições; 13 falas mudaram de lugar, a maior em 0,53 s. Arquivo 12 reenviado só com essa mudança.

## "A Lucia parece falar inglês de 0 a 29 s" e pedido de tom mais parecido (24/12/2026)

Leonardo, sobre o arquivo 12: em alguns trechos de 0 a 29 s parece que a Lucia fala em inglês; pediu a tonalidade das vozes um pouco mais parecida com a original.

Inglês: não achei pela medição. No trecho (12–41 s do original) o fundo separado não acompanha a voz (correlação de envoltória 0,09 a 0,28, sem tom de voz feminina), o whisper small só tirou "Oh, good." e "Bye." do fundo, e a mixagem só tem as falas em português. Não dá para concluir sem o ouvido dele: enviados dois áudios do trecho, só o fundo (A) e só a dublagem (B), para ele dizer em qual ouve.

Tom: `dub project tune` já mede original x síntese. Neste trecho: Lucia 186,0 Hz x 181,8 Hz (tom já igual; a diferença que se ouve é timbre e interpretação); Jason 175,8 x 145,5 Hz com a voz faber (+3,28 semitons), e 163,3 Hz com a pm_santa (+1,28); policial 190,5 x 134,5 Hz com pm_alex (+4,00, ele grita; não apliquei).
Arquivo 13 = arquivo 12 com correções feitas à mão pelos comandos do Dub: Jason com pm_santa, policial com pm_alex (era voz feminina), "I'm Jason"/"Lucia"/"Let's go have some fun" juntados ao roxo e ao verde, "Idiot." para a Lucia, e `tune --apply` no Jason e na Lucia. 33 falas refeitas.

Pendências que isto mostra:
- O primeiro personagem masculino ainda recebe a voz faber (Piper) por padrão; a decisão de 21/12 era pm_alex e pm_santa primeiro, Piper de reserva. Conferir de onde vem.
- O perfil de tom não é aplicado sozinho no fim do trabalho; hoje é `tune --apply`, personagem por personagem.
- Gênero pelo tom erra com quem grita (policial).

## Tradução: o que é o "inglês" e teste de um modelo de linguagem pequeno (24/12/2026)

O "inglês" que o Leonardo ouvia de 0 a 29 s era a fala do policial "Ei, espere aí." (15,4–16,6 s do áudio só da dublagem): português, mas "Ei" soa como "Hey", e no arquivo 12 o policial estava com voz de mulher. A faixa dublada inteira foi conferida com reconhecedor de fala em português: só as falas previstas. Não há voz original vazando.

Tradutor atual: `opus-mt-tc-big-en-pt` (Marian), fala por fala, sem contexto. Erros nos 3 minutos: registro formal ("Vá se foder", "Não se mexa"), gênero ("Não me chame de louco" dito à Lucia), sentido ("troque os pratos", "mate o motor", "sair do seu cabelo", "siga minha pista"), e corta pedaços ("Listen, bro." some).

Teste fora do Dub: Gemma 3 4B (GGUF Q4_K_M, 2,5 GB, licença Gemma, não Apache) via llama-cpp-python, 2 núcleos, sem GPU.
- Fala por fala com contexto: ruim. Em ~10 de 61 traduziu a fala vizinha; inventou gíria; amaciou palavrão.
- Bloco numerado de 8 falas, com 3 anteriores de contexto: bem melhor. Registro natural ("A gente tava brigando", "Beleza, entra aqui", "desliga o motor"), gênero certo ("louca"), "placa" certo. 4,2 s por fala (257 s para 61). Falhas: um bloco saiu deslocado de uma fala; palavra em inglês deixada ("miss", "Okay"); alguns sentidos errados ("Você vai morrer!", "Fica quieta" para "Fuck you").
- Guarda automática que funcionou: descartar tradução com palavra em inglês, igual a uma fala anterior de outro texto, ou mais parecida com a tradução Marian da vizinha do que com a própria; bloco com 2+ avisos é refeito em blocos de 4 (corrigiu o deslocamento).
- Tamanho: pedir limite de letras na própria tradução piorou tudo (mais inglês, frases sem sentido). Pedir depois para encurtar só as que não cabem corta demais ("Pra sua mãe?" no lugar de "Você roubou? Não era o carro da sua mãe?"). O modelo de 4B não controla tamanho.
- As traduções naturais são mais longas: sem escolher por tamanho, 35 de 61 falas passaram de 1,25x e 5 se sobrepuseram (até 1,65 s, acima dos limites do `timing::place`). Escolhendo por fala a melhor versão que cabe (14 letras por segundo de janela + silêncio): 40 do modelo, 9 encurtadas, 12 do Marian; 0 sobreposições; 26 aceleradas acima de 1,25x.

Conclusão: modelo pequeno em CPU melhora o registro e o gênero, mas não é confiável sozinho; precisa da guarda e do Marian de reserva, e não resolve o tamanho. Arquivo 14 enviado para o Leonardo ouvir (mesmas vozes do 13). Não há nada disso no código do Dub ainda.
A decidir: integrar um modelo de linguagem (llama.cpp em Rust, download de 2,5 GB, só nos níveis Alto/Ultra) ou testar antes outros modelos e licenças (Phi-4-mini MIT, Qwen 2.5 7B Apache).

## Voz sem emoção: teste de um segundo motor no processador (24/12/2026)

Leonardo achou o arquivo 14 (tradução nova) "bem melhor" que o 13 e pediu solução para a voz robotizada, sem emoção.

Testado fora do Dub: Chatterbox Multilingual (Resemble AI, 0,5 B, licença MIT, 23 idiomas com português, controle de intensidade da emoção `exaggeration`, marca-d'água de IA Perth embutida na saída; existe exportação ONNX de terceiros; a página do modelo cita um ajuste próprio para português do Brasil, não testado). Pacote `chatterbox-tts` 0.1.7, torch CPU, 2 núcleos, sem GPU.
- Funciona no processador: 6 falas, de 1,6 a 5,1 s de áudio, em 22 a 42 s cada: 8 a 14 vezes mais lento que o tempo real aqui. 61 falas ≈ 30 min; o vídeo de 16 min (316 falas) ≈ 2,5 h neste ambiente. No PC dele (8 threads) deve ser mais rápido; não medido.
- As 6 falas foram entendidas por um reconhecedor em português (uma virou pergunta: "Você está morto?").
- Voz de referência usada: trechos das vozes do próprio Dub (pf_dora e pm_santa), não a voz dos atores. Ou seja, sem clonagem; o timbre fica o das vozes atuais e o motor só dá a interpretação.
- Intensidade usada: 0,4 a 1,0 por fala, escolhida à mão. No Dub viria da fala original (volume e tom em relação ao normal do personagem).
- A medida de variação de tom não separou os motores; quem decide é o ouvido dele. Enviado `teste_voz_com_emocao.mp3`.
Pendências se ele aprovar: decidir a referência (vozes do Dub ou a voz original de cada personagem, que é clonagem e ele tinha decidido evitar); rodar em ONNX dentro do Dub (o Dub não usa Python); download de alguns GB; só nos níveis Alto/Ultra.
Instalação teve um tropeço: o componente da marca-d'água (`perth`) precisa de `setuptools<81` no Python 3.13.

## Entonação guiada pela fala original (24/12/2026)

Leonardo ouviu a amostra do segundo motor ("muito melhor") e pediu a entonação mais próxima do vídeo original, mantendo esse padrão de voz com emoção.

Teste (fora do Dub, Chatterbox Multilingual, CPU): o motor recebe três condições separadas, e dá para misturar as fontes:
- timbre (`speaker_emb` e a referência do decodificador `s3gen`): das vozes do Dub (pf_dora, pm_santa). A voz do ator não vai para a saída.
- estilo (`cond_prompt_speech_tokens`): da fala ORIGINAL daquela linha (completada com outras falas do mesmo personagem até ~4 s, a linha por último).
- intensidade (`emotion_adv`): calculada da fala original: 0,55 + 0,2·z, com z = 0,6·(volume em relação ao normal do personagem) + 0,4·(tom em relação ao normal), limitada a 0,3–1,0.
Nas 6 falas: Lucia "You're fucking dead!" (tom +13 semitons acima do normal dela) → 0,88; "Don't you call me crazy" (+5,5) → 0,75; Jason ficou entre 0,50 e 0,54. Todas entendidas por reconhecedor em português ("Você tá morto!" de novo virou pergunta). 21 a 36 s por fala em 2 núcleos.
Enviado `teste_original_e_dublagem_guiada.mp3`: cada fala original seguida da dublada. Se a entonação acompanha, quem diz é o ouvido dele; eu não medi isso.

## Cena inteira com o segundo motor (24/12/2026)

Leonardo aprovou a amostra guiada ("muito melhor mesmo, as vozes estão ficando incríveis"). O inglês que ele ouviu no teste anterior era a fala original que eu tinha posto antes de cada dublada; as dubladas, conferidas à parte, só têm português.

Arquivo 15: os 3 minutos com as 61 falas no Chatterbox, texto do arquivo 14, mixado pelo próprio Dub (áudios trocados em `audio_cache/<audio_hash>.wav` de uma cópia do projeto e `dub project redub`; trocar só em `tts/` não vale, o redub repõe a partir do cache).
- Geração: 41 min para 61 falas em 2 núcleos (segunda tentativa com `cfg_weight` 0,8 quando a fala não cabia), mais ~17 min refazendo 13 falas.
- Defeito do motor: em falas curtas ele às vezes gera áudio longo demais (4,0 s para "Por quê?", 4,3 s para "Sim, só estou brincando."). Regra que resolveu: refazer quando a duração passa de 0,11 s por letra + 0,5 s ou de 1,6x o tempo disponível; tentar de novo com a guia, depois sem a guia (só a voz do Dub como estilo); cortar pausas internas acima de 0,22 s; ficar com a menor. 10 das 13 melhoraram; 7 ficaram sem a guia. No fim, 54 de 61 falas seguem a fala original.
- Encaixe: 0 sobreposições, maior deslocamento 0,52 s, mas 32 de 61 falas aceleradas acima de 1,25x. O motor fala mais devagar que o original e o esticador compensa; é o que mais tira naturalidade agora.
- Reconhecedor em português na faixa dublada final: 60 de 61 falas encontradas (faltou "Cala a boca.", 1:00).
- Emoção calculada: de 0,30 a 0,91, mediana 0,55.
- O perfil de tom por personagem (`tune`) continua sendo aplicado por cima.
Para entrar no Dub falta: rodar o motor em ONNX no Rust, a regra de refazer falas longas, um jeito de fazê-lo falar no ritmo do original (menos aceleração), e decidir os níveis de máquina.
