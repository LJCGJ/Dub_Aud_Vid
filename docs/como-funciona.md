# Como o Dub funciona

Detalhes técnicos sobre o pipeline, a arquitetura, os modelos, o uso de hardware e a calibração das etapas de dublagem. Para baixar e usar o app, veja o [README.md](../README.md). Para compilar do código-fonte e contribuir, veja [desenvolvimento.md](desenvolvimento.md).

## Pipeline

```
 vídeo ─► áudio ─► [separação] ─► voz ─► [whisper] ─► [falantes] ─► segmentos
                          │                                            │
                        fundo                             tradução (CPU) ║ síntese (GPU)
                          │                                            │
                          └─────────────► time-fit + mixagem ◄─────────┘
                                                   │
                                        remux: vídeo + dub + original + SRT
```

- **Tradução e síntese rodam em paralelo**: a CPU traduz o lote N enquanto a
  GPU sintetiza o N-1. Sem GPU, tudo roda em CPU automaticamente.
- **Time-fit**: português costuma ficar 15–30% mais longo que inglês. Cada fala
  é acelerada só o necessário (máx. 1.35x por padrão, preservando o tom com
  o WSOLA nativo), usando o silêncio seguinte como folga antes de acelerar.
- **Sobreposição de falas**: trechos onde dois falantes se cruzam têm a
  dublagem com volume reduzido para não brigar com a trilha.

## Arquitetura

| Crate | Linguagem | Papel |
|---|---|---|
| `dub-core` | Rust | Tipos, traits das engines, `Backend` (GPU/CPU), pipeline paralelo, time-fit |
| `dub-media` | Rust | ffmpeg/ffprobe/yt-dlp: extração, remux, exportação só de áudio, aviso de IA nos metadados |
| `dub-engines-py` | Rust | Sobe engines Python como processos e fala JSON-lines com elas |
| `dub-input-video` | Rust | Adaptador vídeo/YouTube (`prepare` → pipeline → `finish`) |
| `dub-native` | Rust + C++ | Engines nativas: WSOLA (C++ via `cxx`), whisper.cpp, CTranslate2 e, no ONNX Runtime, Piper (+ espeak-ng), Kokoro, MDX-Net (separação) e WeSpeaker (falantes) |
| `dub-models` | Rust | Catálogo e download de modelos (`dub models`) |
| `dub-runtime` | Rust | Compartilhado por CLI e app: resolução de engines (nativa → Python), execução do job com eventos, níveis de qualidade, projeto de dublagem (personagens, falas, redublagem), diagnóstico |
| `dub-cli` | Rust | Comando `dub` |
| `app/` | Rust + HTML/JS | App de desktop (Tauri 2): dublar, progresso por etapa, personagens e falas, modelos, configurações |
| `py/dub_engines` | Python | Engines opcionais, fora do fluxo padrão: faster-whisper, Marian/NLLB, Piper, Kokoro, XTTS, Demucs, pyannote |
| `native/timestretch` | C++ | Time-stretch WSOLA (preserva o tom), usado pelo `dub-native` |

O core em Rust **não depende de Python** para compilar ou rodar. Toda engine
fica atrás dos traits `Transcriber`, `Translator`, `Synthesizer`, `Separator` e
`Diarizer`. A CLI resolve cada papel assim:

| Papel | Nativa (Rust/C++), o padrão | Python (opcional) |
|---|---|---|
| Transcrição | whisper.cpp (modelo ggml) | faster-whisper |
| Tradução | CTranslate2 (Marian int8) | Marian / NLLB (transformers) |
| Síntese | Piper e Kokoro via ONNX Runtime | Piper / Kokoro / XTTS |
| Separação voz/fundo | MDX-Net (UVR) via ONNX Runtime | Demucs |
| Diarização | WeSpeaker (ONNX Runtime) + agrupamento | pyannote |
| Time-stretch | WSOLA em C++ | ffmpeg `atempo` (`--ffmpeg-stretch`) |

`--transcriber`, `--translator` e `--tts-impl` aceitam `native | python | auto` para forçar um lado.

## Níveis de qualidade e uso de hardware

Como num jogo, o Dub tem níveis de qualidade e escolhe sozinho o mais alto que
a máquina aguenta (`--quality auto`, o padrão; *Qualidade → Automático* no
app). `dub doctor` mostra o nível recomendado e, para cada nível acima, o que
falta. Dá para forçar um nível (`--quality minimo|medio|alto|ultra`) e trocar
qualquer escolha dele à mão (`--whisper-model`, `--no-separate`).

Em todos os níveis as vozes são as mesmas (Piper e Kokoro), com identificação
de falantes e uma voz por personagem. Clonagem do timbre original ainda não
faz parte de nenhum nível.

- **CPU:** x86-64 com **AVX2** (Intel a partir de 2013 / AMD Ryzen). Os binários da release são compilados nesse nível (`native/cmake/ggml-portable.cmake`); quem compila localmente ganha otimização para a própria CPU.
- **Placa de vídeo: não é necessária.** Tudo roda na CPU. Se houver uma, o instalador do Windows a usa **automaticamente**, sem instalar CUDA: whisper via Vulkan e voz via DirectML — NVIDIA, AMD ou Intel, inclusive placas modestas como uma GT 1030. Se o modelo não couber na VRAM com 20 % de folga, aquela etapa fica na CPU e o app avisa (use `medium-q5_0` ou `small` em placas de 2 GB). Quem compila localmente com NVIDIA pode usar `native-cuda` para o máximo de desempenho.
- **GPU integrada (Intel Iris/UHD, AMD APU):** o whisper roda *mais devagar* nela do que na CPU (ela divide a RAM e tem pouca força de cálculo), então no modo automático a transcrição fica na CPU e só a voz vai para a GPU. Medido numa Iris Xe: whisper `medium` levou 12 min para 3 min de áudio via Vulkan, contra ~2 min na CPU.
- **Onde processar (`--device` na CLI, "Onde processar" no app):** `auto` decide pelo hardware (GPU dedicada faz tudo; integrada só a voz); `split` divide — transcrição na CPU e voz na GPU, em paralelo; `gpu` manda tudo para a GPU; `cpu` ignora a GPU. A tela do trabalho e o `dub doctor` mostram **onde cada etapa roda e por quê**. A tradução fica sempre na CPU.
- **Recomendações calculadas, não fixas:** o assistente da CLI (`dub`) e o app marcam "(recomendado)" em *onde processar*, *uso do hardware*, *modelo do whisper* e *voz* a partir do que foi detectado nesta máquina — GPU integrada ou dedicada, VRAM, RAM livre e núcleos — com o motivo ao lado. `dub doctor` mostra o mesmo.
- **Uso do hardware:** o modo *Equilibrado* (padrão) deixa um núcleo livre e roda com prioridade abaixo do normal, para o PC continuar respondendo; *Econômico* usa metade dos núcleos e nenhuma GPU; *Máximo* usa tudo. Se a RAM livre não comporta o modelo com folga, o app troca por um modelo menor já instalado (e avisa) em vez de deixar a máquina entrar em swap. Nenhum ajuste de clock ou voltagem é feito — a GPU é usada pelas mesmas APIs de um jogo, e o driver controla temperatura e consumo.
- **Internet:** só para baixar modelos (uma vez) e vídeos do YouTube. A dublagem em si é 100% offline.

## Modelos e pacotes de voz

`dub models list` mostra o catálogo; `dub models download [nomes]` baixa para a
primeira pasta gravável entre `DUB_MODELS_DIR`, `<exe>/models` (layout portátil
do zip) e `~/.cache/dub` (`%LOCALAPPDATA%\dub` no Windows):

```
models/
├── whisper/ggml-medium.bin                       # huggingface.co/ggerganov/whisper.cpp
├── voices/pt_BR-faber-medium.onnx(.json)         # vozes Piper (faber, cadu, jeff)
├── kokoro/kokoro-v1.0.fp16.onnx, voices-v1.0.bin # vozes Kokoro (pf_dora, pm_alex, pm_santa)
├── translate/opus-mt-tc-big-en-pt-ct2-int8/      # release models-v1 deste repositório
├── separate/Kim_Vocal_2.onnx                     # separação voz/instrumental
└── speaker/wespeaker_en_voxceleb_resnet34.onnx   # identificação de falantes
```

Sobre a conversão de modelos de tradução (`models.yml`) e variáveis de ambiente, veja [desenvolvimento.md](desenvolvimento.md).

- **Piper** (padrão, nativo): `--voice pt_BR-faber-medium` (masc.) ou
  `pt_BR-edresson-low`. Um pacote de voz = `.onnx` + `.onnx.json`.
  Precisa da `onnxruntime` (DLL ao lado do exe, `DUB_ORT_LIB`, ou a do pacote
  Python `onnxruntime`) e da pasta `espeak-ng-data` (ao lado do exe,
  `DUB_ESPEAK_DATA`, ou a do pacote Python `piper-tts` até a versão 1.8; as
  seguintes não trazem mais a pasta). O `dub doctor` mostra
  o que foi encontrado.
- **Kokoro** (nativo, no mesmo ONNX Runtime): `--voice pf_dora` (fem.) / `pm_alex`, `pm_santa`. `pf_bela` e `pf_isa` são misturas de `pf_dora` com o timbre de outra voz do pacote: no modo automático só entram quando há mais de uma personagem feminina. Com `--voice auto` entra sozinho no elenco.
- **XTTS** (engine Python opcional, `--tts xtts`): fora do fluxo padrão e de todos os níveis de qualidade. O Dub não clona vozes; além disso, a licença do modelo é não comercial.

## Arquivos intermediários

Arquivos intermediários ficam em `dub_work/<título>/` (áudio extraído, voz e
fundo separados, cada segmento sintetizado, `dub_mix.wav`, e duas legendas:
`dub.srt` com a tradução e `dub.src.srt` com o texto reconhecido no idioma
original — útil para ver se um erro nasceu no ouvido ou na tradução).

## Vozes, tom e gênero

**Uma voz por falante, parecida com a original (padrão):** com `--voice auto`
o pipeline agrupa os trechos por falante (diarização, ou — sem ela — por faixa
de tom), escolhe entre as vozes disponíveis a do mesmo gênero com o tom mais
próximo (pf_dora ♀ ≈ 188 Hz; pm_alex ≈ 130, pm_santa ≈ 135, faber ≈ 188 ♂),
e ainda aproxima a voz da original com **um ajuste só por personagem**:
desloca o tom até o f0 medido nas falas dele (até ±4 semitons, com o WSOLA) e
inclina o espectro na direção do brilho original. O ajuste por fala foi
abandonado porque fazia a mesma pessoa soar com dois tons.
Não é clonagem — é uma aproximação, como a dublagem automática do YouTube.
A mixagem preserva o estéreo do instrumental, com a dublagem no centro, e o
início/fim de cada frase é alinhado ao instante em que a voz original soa.

**Voz masculina ou feminina, automaticamente:** as quatro vozes
pt-BR do Piper são masculinas; a voz feminina vem do **Kokoro** (82M, ONNX, no
mesmo ONNX Runtime — `pf_dora`; também `pm_alex`/`pm_santa`). Com
`--voice auto`, o pipeline estima o tom (f0, método YIN) na voz isolada e
decide por falante, para a voz não trocar no meio de uma fala (regra no
parágrafo seguinte). Só sem identificação de falantes a decisão é por trecho:
abaixo de 165 Hz masculino, acima feminino. O modelo Kokoro
(197 MB) é baixado junto com os modelos de qualquer nível.

**Gênero pelo timbre da voz.** Com a identificação de falantes ligada, o
gênero de cada personagem vem da impressão de voz dele inteira (todas as falas
juntas), projetada num eixo masculino–feminino calculado com 40 pessoas reais
e as 54 vozes do Kokoro. O tom sozinho engana: um homem exaltado fala tão
agudo quanto uma mulher, e recebia voz feminina. O tom só se impõe nos
extremos (piso abaixo de 105 Hz ou acima de 240 Hz). Leitura perto de zero
gera um aviso de gênero incerto. Deixando uma pessoa de fora, o eixo acerta 38
de 40 vozes reais: não é infalível, e a tela de personagens permite trocar a
voz. Sem identificação de falantes vale a regra antiga, a seguir.

**Gênero pelo piso do tom.** A voz masculina ou feminina de cada falante é
decidida pelo 10º percentil do tom de todas as falas dele, não pela mediana:
um homem contando uma história sobe a mediana para 150–170 Hz, em cima do
corte, mas continua descendo abaixo de 130 Hz em parte do tempo.

**Sem diarização, no máximo duas vozes:** uma masculina e uma feminina, e a
segunda só aparece se tiver ao menos 3 trechos e 20% do tempo — um único
personagem não troca de voz no meio do vídeo.

## Identificação de falantes (diarização)

**Uma voz por personagem (identificação de falantes, padrão):** cada trecho
da voz isolada vira uma "impressão de voz" (modelo WeSpeaker ResNet34 em ONNX,
26 MB, no mesmo ONNX Runtime) e os trechos são agrupados por semelhança. Cada
falante recebe uma voz do elenco — as vozes Piper pt_BR instaladas mais as do
Kokoro — do mesmo gênero e de tom mais próximo, e a mantém até o fim; duas
pessoas só dividem uma voz quando o elenco acaba. Num teste com narrador →
personagem de jogo → narrador, os dois foram separados e cada um ficou com a
sua voz. `--no-diarize` desliga.

**Na dúvida, a voz não troca:** depois do agrupamento, cada fala é comparada
com a voz média de cada personagem e sai como *confirmada* (parecida com um e
longe dos outros), *incerta* (parecida, mas sem folga) ou *desconhecida* (não
se parece com ninguém, ou é curta demais para medir). Um grupo só vira
personagem — e ganha voz própria — com duas falas ou 4 s de fala; um grito ou
sussurro isolado continua com o personagem mais parecido.

**Voz nova com uma fala só:** uma fala vira personagem novo sozinha quando
não se parece com ninguém (semelhança abaixo de 0,25; abaixo de 0,20 se tiver
entre 0,8 e 1 s), não continua a frase da fala anterior e não está a menos de
2 s de outra fala do personagem com que ficaria. Assim a voz nunca muda no
meio de uma fala do mesmo personagem. A fala que continua uma frase aberta
fica com quem a começou. Os limites foram medidos em 40 locutores reais
(LibriSpeech dev-clean): com 1 s ou mais, a mesma pessoa fica abaixo de 0,25
em 1 a 2% das falas, e outra pessoa do mesmo sexo em 85%. Essas falas saem
marcadas para revisão. As falas não
confirmadas são listadas no fim (`⚠ N falas sem certeza do falante`) com o
minuto de cada uma. Os limites (0,50 de semelhança, 0,15 de folga) foram
calibrados com 51 falas de três vozes; no teste narrador → personagem →
narrador, a única fala marcada foi a que atravessa a troca de voz.

## Separação voz/instrumental, música e origem só de áudio

**Separação voz/instrumental (padrão):** o modelo MDX-Net `Kim_Vocal_2` (do
Ultimate Vocal Remover, em ONNX, no mesmo ONNX Runtime do Piper — CPU ou GPU)
isola a voz original; a dublagem entra por cima do **instrumental**, então
música, efeitos e ambiente ficam intactos — é o que permite dublar músicas e
jogos. O whisper também ouve a voz isolada, o que melhora a transcrição com
música alta. O modelo vem com os níveis Médio, Alto e Ultra (`dub models download`,
64 MB); `--separator-model` troca o modelo (`UVR-MDX-NET-Inst_HQ_3`, um
`.onnx` próprio, ou `demucs` para a engine Python). Sem modelo instalado ou
com `--no-separate`, o original inteiro entra como fundo e é abaixado só
enquanto a voz dublada fala.

**Música e clipes (`--content`):** o padrão, `speech`, dubla tudo — fala e
canto recebem a voz em português por cima do instrumental (o canto sai falado
no ritmo da letra, não cantado). `--content auto` mantém o cantor: com a voz e
o instrumental separados, o vídeo é tratado como musical quando a própria voz
canta (notas sustentadas) e a música está alta; nesses trechos a voz original
volta na mix e a tradução vai só para a legenda. Trilha alta sob diálogo (jogo,
filme) não conta como canto. `--content music` força esse modo. O resumo no
fim informa quantos trechos foram tratados como canto.

**Origem só de áudio.** `dub video` também aceita um arquivo de áudio (uma
música, um podcast): `dub video musica.mp3 -o musica_pt.mp3`. Sem imagem, a
dublagem sai como áudio no formato da extensão pedida (mp3, m4a, ogg, flac ou
wav; mp3 se o nome pedido for de vídeo), e a legenda fica na pasta do projeto.
A voz dublada é falada, não cantada: numa música, ela entra no ritmo dos
versos sobre o instrumental.

## Transcrição por blocos de fala e legendas

**Transcrição por blocos de fala.** Antes de ir para o whisper, o áudio é
dividido em blocos que começam numa fala e cabem numa janela de 30 s (até
24 s de voz; depois de 14 s o bloco fecha na primeira pausa de 0,8 s). Num
áudio longo o whisper avança sozinho de janela em janela e às vezes devolve
uma janela quase vazia: num vídeo de teste com troca de voz, 32 s de fala
viraram 4 palavras, e os mesmos 32 s decodificados sozinhos renderam 62. As
pausas de até 1,2 s ficam como são (coladas, as falas perdiam palavras) e
nenhum bloco começa em silêncio (aí o whisper escreve texto onde não há voz).
Dentro de cada bloco, um trecho com 3 s ou mais de voz e menos de 0,8 palavra
por segundo ganha uma segunda tentativa só para ele; ela só substitui o que
havia se trouxer mais palavras, sem laços de repetição e com confiança média
dos tokens de pelo menos 0,4. O que continuar com voz e quase sem texto é
avisado no fim (`⚠ há voz, mas quase nenhum texto foi reconhecido em …`).
Medido contra a transcrição de cada trecho decodificado sozinho (referência
do próprio whisper, não humana): no vídeo com troca de voz, WER de 0,35 para
0,07 e cobertura de 66% para 99%; num vídeo de um falante só, WER de 0,15
para 0,11 e cobertura de 86% para 93%. O tempo de transcrição não mudou de
forma mensurável (2m25s e 2m31s contra 2m28s antes, em 90 s de vídeo).

**Legenda do próprio vídeo:** para links do YouTube, o Dub tenta antes a
legenda do vídeo no idioma original (a enviada pelo autor e, se não houver, a
automática do YouTube) e a usa no lugar da transcrição por áudio — em música e
em vídeos com legenda oficial o texto é muito mais fiel do que o whisper
ouvindo canto em cima da batida. `--subs arquivo.srt` usa uma legenda local;
`--no-online-subs` força o whisper.

## Mixagem

**Mixagem:** com separação, o instrumental cede espaço (−6 dB) só enquanto a
dublagem toca e volta ao normal fora dela; o volume final é casado com o do
áudio original (mesmo RMS), e um limitador suave segura os picos sem abaixar o
vídeo inteiro. Com a voz do ator isolada, cada fala dublada segue o volume
da fala dele (o grito sai mais alto, o sussurro mais baixo, entre −6 e +9 dB
em torno da mediana) e o diálogo dublado nunca fica abaixo do nível médio da
voz original. Trechos de transcrição mais longos que 8 s são quebrados antes
da tradução (pontuação → vírgulas → palavras), para qualquer transcritor; com
`-v` cada trecho aparece no log com janela, duração do TTS, velocidade e
transbordo — é por aí que se descobre por que um cue saiu mudo ou corrido.

## Projeto e assinatura do cache

**Projeto: revisar e redublar só o que mudou.** Toda dublagem deixa, na pasta
de trabalho (`dub_work/<título>` ou `--work-dir`), um projeto com três coisas
separadas: os **personagens** (`characters.json`: nome e voz de cada um), as
**falas** (`segments.json`: tempo, texto, tradução e personagem) e o **áudio
de cada fala** (`audio_cache/`). As vozes continuam sendo o catálogo
instalado; o projeto só aponta para elas, então o mesmo personagem pode ter
uma voz num vídeo e outra em outro.

```
dub project show   <pasta>                        # personagens, vozes e falas a revisar
dub project rename <pasta> CHAR_001 "Marcus"      # não refaz áudio
dub project voice  <pasta> Marcus pm_alex         # refaz só as falas do Marcus
dub project assign <pasta> 6 Marcus               # fala 6 é do Marcus: refaz só ela
dub project text   <pasta> 12 "Nova tradução."    # refaz só a fala 12
dub project confirm <pasta> 6                     # a fala em dúvida estava certa
dub project add    <pasta> "Claptrap" --voice pf_dora
dub project voices                                # vozes instaladas
dub project redub  <pasta>                        # gera o vídeo de novo
```

A redublagem não separa, não transcreve, não identifica falantes e não
traduz: parte das trilhas e das falas guardadas. Cada fala tem uma
**assinatura** feita de texto, idioma, velocidade, voz, arquivo do modelo de
voz e revisão do código de síntese; o áudio só é gerado se não houver no
cache um arquivo com essa assinatura. Por isso trocar o nome não refaz nada,
trocar a voz de um personagem refaz só as falas dele, e atualizar um pacote de
voz invalida só os áudios que dependiam dele. No teste com dois personagens
(17 falas), a dublagem completa levou 6m27s e cada redublagem, cerca de 20 s:
0 falas refeitas sem alterações, 3 ao trocar a voz de um personagem, 1 ao
corrigir uma fala e 1 ao trocar uma tradução. Os arquivos são JSON e podem ser
editados à mão; o Dub confere a consistência ao abrir.

No app de desktop, o mesmo cadastro aparece em **Personagens e falas** ao fim
de cada dublagem (ou em *Abrir projeto…*): nome e voz de cada personagem,
quantas falas ele tem, as falas que esperam revisão em destaque, a tradução de
cada fala editável e o botão **Redublar**.

## Aviso de IA no arquivo

**Aviso de IA no arquivo.** Todo vídeo dublado sai com o aviso "Dublagem
gerada por inteligência artificial" nos metadados (campos de comentário e
descrição) e com a faixa de áudio nomeada "Dublado (voz gerada por IA)". Não é
uma marca-d'água: o aviso some se o vídeo for recodificado por outro programa
ou enviado a um site que descarta metadados. Por isso, ao publicar, marque
também a opção de conteúdo alterado ou sintético da plataforma. O Dub não
clona a voz original: as vozes são sintéticas, escolhidas por gênero e tom.
