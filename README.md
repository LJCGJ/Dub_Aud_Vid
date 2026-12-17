# Dub_Aud_Vid

[![CI](https://github.com/LJCGJ/Dub_Aud_Vid/actions/workflows/ci.yml/badge.svg)](https://github.com/LJCGJ/Dub_Aud_Vid/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/LJCGJ/Dub_Aud_Vid?include_prereleases)](https://github.com/LJCGJ/Dub_Aud_Vid/releases)

Dublagem automática de vídeos com IA, 100% local. Recebe um vídeo (arquivo ou
URL do YouTube) em inglês e devolve o mesmo vídeo com uma faixa de áudio em
PT-BR — voz dublada por cima da trilha original, áudio original mantido como
segunda faixa e legenda embutida, como no YouTube.

```
dub                                                 # assistente: menus com as setas (fonte, CPU/GPU, modelo, voz, saída)
dub models download                                 # whisper medium + voz pt_BR-faber + tradutor en→pt (~1,8 GB)
dub video "https://www.youtube.com/watch?v=..."     # 100% nativo: whisper.cpp → CTranslate2 → Piper → remux
dub video aula.mp4 --whisper-model large-v3-turbo-q5_0 --voice pt_BR-edresson-low
dub video aula.mp4 --tts kokoro --voice pf_dora     # TTS via Python (opcional)
dub doctor
```

**Começo rápido (Windows):** baixe o instalador `Dub_*_x64-setup.exe` da
[última release](https://github.com/LJCGJ/Dub_Aud_Vid/releases), abra o Dub, vá em
*Modelos* → *Baixar conjunto padrão* (uma vez) e cole o link do vídeo. O instalador
já traz ffmpeg, yt-dlp, onnxruntime e os dados do espeak-ng — não precisa de Python.

![App](docs/app.png)

## Requisitos

| Sistema | Suporte | Observações |
|---|---|---|
| Windows 10 / 11 (x64) | ✔ instalador `.exe` | WebView2 já vem com o Windows. **Windows 7/8 não são suportados** (Rust, ONNX Runtime e WebView2 exigem Windows 10+). |
| macOS (Apple Silicon) | ✔ `.dmg` | Instale o ffmpeg: `brew install ffmpeg`. Macs Intel: compile localmente (`--target x86_64-apple-darwin`). |
| Linux x64 | ✔ `.deb` / `.AppImage` | Ubuntu 22.04+ / Debian 12+; precisa de `ffmpeg` e `webkit2gtk`. |

### Mínimo e recomendado

| | Mínimo | Recomendado |
|---|---|---|
| Sistema | Windows 10 (x64), macOS (Apple Silicon) ou Linux x64 | o mesmo |
| Processador | 2 núcleos, x86-64 com AVX2 (Intel de 2013 em diante, AMD Ryzen) | 6 núcleos ou mais |
| Memória | 4 GB (2 GB livres) | 16 GB |
| Placa de vídeo | não precisa | não precisa; dedicada com 4 GB ou mais libera o nível Ultra |
| Disco (modelos) | 1 GB | 3 GB |
| Nível de qualidade | Mínimo | Alto |
| O que esperar | dublagem em cerca de 1,3× a duração do vídeo; a música original fica abaixada sob a voz | transcrição mais precisa e voz separada do fundo |

### Níveis de qualidade

Como num jogo, o Dub tem níveis de qualidade e escolhe sozinho o mais alto que
a máquina aguenta (`--quality auto`, o padrão; *Qualidade → Automático* no
app). `dub doctor` mostra o nível recomendado e, para cada nível acima, o que
falta. Dá para forçar um nível (`--quality minimo|medio|alto|ultra`) e trocar
qualquer escolha dele à mão (`--whisper-model`, `--no-separate`).

| Nível | Transcrição | Voz e fundo | Pede | Tempo¹ | Pico de RAM¹ | Modelos |
|---|---|---|---|---|---|---|
| **Mínimo** | whisper `base.en` (só inglês) | sem separação: o áudio original fica abaixado sob a dublagem | 2 núcleos, 2 GB livres | 1,3× | 1,7 GB | 0,8 GB |
| **Médio** | whisper `small` | separados (MDX-Net) | 2 núcleos, 3,5 GB livres | 3,8× | 3,0 GB | 1,2 GB |
| **Alto** | whisper `medium` | separados | 6 núcleos, 5 GB livres | 7,4× em 2 núcleos² | 4,1 GB | 2,2 GB |
| **Ultra** | whisper `large-v3-turbo` | separados | GPU dedicada com 4 GB | não medido | não medido | 1,3 GB |

¹ Medido dublando um vídeo de 98 s numa máquina de 2 núcleos, 8 GB e sem placa
de vídeo, com o uso de hardware padrão. O tempo é em relação à duração do
vídeo: 3,8× quer dizer cerca de 6 minutos para esse vídeo.
² O Alto não é recomendado em 2 núcleos; com 6 ou mais o tempo cai, mas ainda
não foi medido. O Ultra ainda não foi medido em nenhuma máquina.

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

## Como funciona

```
 vídeo ─► áudio 16k ─► [demucs] ─► voz ─► [whisper] ─► [pyannote] ─► segmentos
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
  é acelerada só o necessário (máx. 1.35x por padrão, preservando o tom via
  ffmpeg `atempo`), usando o silêncio seguinte como folga antes de acelerar.
- **Sobreposição de falas**: trechos onde dois falantes se cruzam têm a
  dublagem com volume reduzido para não brigar com a trilha.

## Arquitetura

| Crate | Linguagem | Papel |
|---|---|---|
| `dub-core` | Rust | Tipos, traits das engines, `Backend` (GPU/CPU), pipeline paralelo, time-fit |
| `dub-media` | Rust | ffmpeg/ffprobe/yt-dlp: extração, atempo, remux |
| `dub-engines-py` | Rust | Sobe engines Python como processos e fala JSON-lines com elas |
| `dub-input-video` | Rust | Adaptador vídeo/YouTube (`prepare` → pipeline → `finish`) |
| `dub-native` | Rust + C++ | Engines nativas: WSOLA (C++ via `cxx`), whisper.cpp, CTranslate2, Piper via ONNX Runtime + espeak-ng |
| `dub-models` | Rust | Catálogo e download de modelos (`dub models`) |
| `dub-runtime` | Rust | Compartilhado por CLI e app: resolução de engines (nativa → Python), execução do job com eventos, diagnóstico |
| `dub-cli` | Rust | Comando `dub` |
| `app/` | Rust + HTML/JS | App de desktop (Tauri 2): dublar, progresso por etapa, modelos, configurações |
| `py/dub_engines` | Python | Engines: faster-whisper, Marian/NLLB, Piper, Kokoro, XTTS, Demucs, pyannote |
| `native/timestretch` | C++ | Time-stretch WSOLA (preserva o tom), usado pelo `dub-native` |

O core em Rust **não depende de Python** para compilar ou rodar. Toda engine
fica atrás dos traits `Transcriber`, `Translator`, `Synthesizer`, `Separator` e
`Diarizer`. A CLI resolve cada papel assim:

| Papel | Nativa (Rust/C++) | Python (fallback) |
|---|---|---|
| Transcrição | whisper.cpp (modelo ggml) | faster-whisper |
| Tradução | CTranslate2 (Marian int8) | Marian / NLLB (transformers) |
| Síntese | Piper via ONNX Runtime | Piper / Kokoro / XTTS |
| Separação voz/fundo | MDX-Net (UVR) via ONNX Runtime | Demucs |
| Diarização | WeSpeaker (ONNX Runtime) + agrupamento | pyannote |
| Time-stretch | WSOLA em C++ | ffmpeg `atempo` (`--ffmpeg-stretch`) |

`--transcriber`, `--translator` e `--tts-impl` aceitam `native | python | auto` para forçar um lado.

## Instalação

Requisitos: Rust 1.75+, **cmake + compilador C++** (Visual Studio Build Tools no
Windows) para as engines nativas, Python 3.10+, ffmpeg no PATH.

> **Máquina com Smart App Control / WDAC** (comum em PC corporativo): o cargo
> não consegue executar os build scripts que compila (`Acesso negado (os error 5)`)
> e nenhum `.exe` não assinado roda. Não há contorno local — compile em um PC
> sem essa política.

```bash
# 1. Build (escolha o backend de GPU da máquina de build)
cargo build --release                                   # CPU
cargo build --release --features native-cuda            # NVIDIA (CUDA Toolkit instalado)
cargo build --release --features native-vulkan          # AMD / Intel / NVIDIA via Vulkan SDK
cargo build --release --features native-directml        # Piper em GPU no Windows (qualquer fabricante)
cargo build --release --no-default-features             # sem engines nativas (só Python)

# 2. Ambiente Python das engines
cd py
python -m venv .venv
.venv/bin/pip install -e ".[basic,kokoro,youtube]"      # Linux/macOS
# .venv\Scripts\pip install -e ".[basic,kokoro,youtube]"  # Windows

# GPU NVIDIA: instale o torch com CUDA ANTES das engines
# .venv/bin/pip install torch --index-url https://download.pytorch.org/whl/cu124

# 3. Confere o que foi detectado
./target/release/dub doctor
```

Extras opcionais:

| Extra | Instala | Para quê |
|---|---|---|
| `separate` | demucs | separar voz do fundo (recomendado; GPU ajuda muito) |
| `diarize` | pyannote.audio | identificar falantes — exige `HF_TOKEN` e aceitar os termos do modelo no Hugging Face |
| `clone` | coqui-tts (XTTS v2) | clonar a voz do falante original (GPU recomendada; licença não comercial) |

## Modelos e pacotes de voz

`dub models list` mostra o catálogo; `dub models download [nomes]` baixa para a
primeira pasta gravável entre `DUB_MODELS_DIR`, `<exe>/models` (layout portátil
do zip) e `~/.cache/dub` (`%LOCALAPPDATA%\dub` no Windows):

```
models/
├── whisper/ggml-medium.bin                       # huggingface.co/ggerganov/whisper.cpp
├── voices/pt_BR-faber-medium.onnx(.json)         # huggingface.co/rhasspy/piper-voices
└── translate/opus-mt-tc-big-en-pt-ct2-int8/      # release models-v1 deste repositório
```

Os tradutores são modelos Marian do Helsinki-NLP convertidos para CTranslate2
int8 pelo workflow `models.yml` (`scripts/convert_translator.py`) e publicados
na release `models-v1`. Para adicionar um par de idiomas, inclua-o na matriz do
workflow e no catálogo (`crates/dub-models/src/catalog.rs`).

- **Piper** (padrão, nativo): `--voice pt_BR-faber-medium` (masc.) ou
  `pt_BR-edresson-low`. Um pacote de voz = `.onnx` + `.onnx.json`.
  Precisa da `onnxruntime` (DLL ao lado do exe, `DUB_ORT_LIB`, ou a do pacote
  Python `onnxruntime`) e da pasta `espeak-ng-data` (ao lado do exe,
  `DUB_ESPEAK_DATA`, ou a do pacote Python `piper-tts` até a versão 1.8; as
  seguintes não trazem mais a pasta). O `dub doctor` mostra
  o que foi encontrado.
- **Kokoro** (Python): `--tts kokoro --voice pf_dora` (fem.) / `pm_alex`, `pm_santa`.
- **XTTS** (Python, clonagem): `--tts xtts`. Usa o próprio trecho do falante como referência.

## Uso

```
dub video <arquivo|url> [opções]

  --out <arquivo>          saída (padrão: <título>.dub.pt-BR.mp4)
  --from en --to pt-BR     idiomas
  --cpu                    força CPU
  --transcriber auto       auto | native | python
  --whisper-model medium   tiny | base | small | medium | large-v3 | caminho ggml-*.bin
  --translator auto        auto | native | python
  --translator-model <x>   nativo: pasta CT2 (padrão opus-mt-tc-big-en-pt-ct2-int8); python: marian | nllb
  --tts piper              piper | kokoro | xtts
  --tts-impl auto          auto | native | python (só piper)
  --voice <nome|.onnx>     padrão: pt_BR-faber-medium
  --ffmpeg-stretch         atempo do ffmpeg em vez do WSOLA nativo
  --no-separate            desliga a separação voz/instrumental
  --separator-model NOME   Kim_Vocal_2 (padrão) | UVR-MDX-NET-Inst_HQ_3 | arquivo.onnx | demucs
  --no-diarize             desliga pyannote
  --no-original-track      não manter o áudio original
  --no-subtitles           não embutir SRT
  --background-gain 0.9    volume do fundo
  --max-speed 1.35         aceleração máxima da fala
  --content speech         speech (dubla tudo) | auto (mantém o canto) | music (só legenda na música)
  --subs legenda.srt       legenda SRT/VTT no idioma original, no lugar do whisper
  --no-online-subs         não buscar a legenda do próprio vídeo no YouTube
  --voice auto             auto (♂/♀ por trecho) | pt_BR-faber-medium… (Piper) | pf_dora, pm_alex, pm_santa (Kokoro)
  --voice-male / --voice-female   vozes usadas pelo modo auto (padrão: faber / pf_dora)
  --device auto            auto | cpu | gpu | split (onde cada etapa roda)
  --performance balanced   eco | balanced | max (quanto do hardware usar)
  -v / -vv                 logs
```

Arquivos intermediários ficam em `dub_work/<título>/` (áudio extraído, voz e
fundo separados, cada segmento sintetizado, `dub_mix.wav`, e duas legendas:
`dub.srt` com a tradução e `dub.src.srt` com o texto reconhecido no idioma
original — útil para ver se um erro nasceu no ouvido ou na tradução).

**Uma voz por falante, parecida com a original (padrão):** com `--voice auto`
o pipeline agrupa os trechos por falante (diarização, ou — sem ela — por faixa
de tom), escolhe entre as vozes disponíveis a do mesmo gênero com o tom mais
próximo (pf_dora ♀ ≈ 188 Hz; pm_alex ≈ 130, pm_santa ≈ 135, faber ≈ 188 ♂),
e ainda ajusta cada trecho à voz original: desloca o tom até o f0 medido (até
±4 semitons, com o WSOLA) e inclina o espectro na direção do brilho original.
Não é clonagem — é uma aproximação, como a dublagem automática do YouTube.
A mixagem preserva o estéreo do instrumental, com a dublagem no centro, e o
início/fim de cada frase é alinhado ao instante em que a voz original soa.

**Voz masculina ou feminina, automaticamente:** as quatro vozes
pt-BR do Piper são masculinas; a voz feminina vem do **Kokoro** (82M, ONNX, no
mesmo ONNX Runtime — `pf_dora`; também `pm_alex`/`pm_santa`). Com
`--voice auto`, o pipeline estima o tom (f0, método YIN) de cada trecho na voz
isolada — abaixo de 165 Hz masculino, acima feminino — e, com diarização, vota
por falante para a voz não trocar no meio de uma fala. O modelo Kokoro
(197 MB) faz parte do conjunto padrão.

**Separação voz/instrumental (padrão):** o modelo MDX-Net `Kim_Vocal_2` (do
Ultimate Vocal Remover, em ONNX, no mesmo ONNX Runtime do Piper — CPU ou GPU)
isola a voz original; a dublagem entra por cima do **instrumental**, então
música, efeitos e ambiente ficam intactos — é o que permite dublar músicas e
jogos. O whisper também ouve a voz isolada, o que melhora a transcrição com
música alta. O modelo faz parte do conjunto padrão (`dub models download`,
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
sussurro isolado continua com o personagem mais parecido. As falas não
confirmadas são listadas no fim (`⚠ N falas sem certeza do falante`) com o
minuto de cada uma. Os limites (0,50 de semelhança, 0,15 de folga) foram
calibrados com 51 falas de três vozes; no teste narrador → personagem →
narrador, a única fala marcada foi a que atravessa a troca de voz.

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

**Gênero pelo piso do tom.** A voz masculina ou feminina de cada falante é
decidida pelo 10º percentil do tom de todas as falas dele, não pela mediana:
um homem contando uma história sobe a mediana para 150–170 Hz, em cima do
corte, mas continua descendo abaixo de 130 Hz em parte do tempo.

**Origem só de áudio.** `dub video` também aceita um arquivo de áudio (uma
música, um podcast): `dub video musica.mp3 -o musica_pt.mp3`. Sem imagem, a
dublagem sai como áudio no formato da extensão pedida (mp3, m4a, ogg, flac ou
wav; mp3 se o nome pedido for de vídeo), e a legenda fica na pasta do projeto.
A voz dublada é falada, não cantada: numa música, ela entra no ritmo dos
versos sobre o instrumental.

**Aviso de IA no arquivo.** Todo vídeo dublado sai com o aviso "Dublagem
gerada por inteligência artificial" nos metadados (campos de comentário e
descrição) e com a faixa de áudio nomeada "Dublado (voz gerada por IA)". Não é
uma marca-d'água: o aviso some se o vídeo for recodificado por outro programa
ou enviado a um site que descarta metadados. Por isso, ao publicar, marque
também a opção de conteúdo alterado ou sintético da plataforma. O Dub não
clona a voz original: as vozes são sintéticas, escolhidas por gênero e tom.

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

**Sem diarização, no máximo duas vozes:** uma masculina e uma feminina, e a
segunda só aparece se tiver ao menos 3 trechos e 20% do tempo — um único
personagem não troca de voz no meio do vídeo.

**Legenda do próprio vídeo:** para links do YouTube, o Dub tenta antes a
legenda do vídeo no idioma original (a enviada pelo autor e, se não houver, a
automática do YouTube) e a usa no lugar da transcrição por áudio — em música e
em vídeos com legenda oficial o texto é muito mais fiel do que o whisper
ouvindo canto em cima da batida. `--subs arquivo.srt` usa uma legenda local;
`--no-online-subs` força o whisper.

**Mixagem:** com separação, o instrumental cede espaço (−6 dB) só enquanto a
dublagem toca e volta ao normal fora dela; o volume final é casado com o do
áudio original (mesmo RMS), e um limitador suave segura os picos sem abaixar o
vídeo inteiro. Trechos de transcrição mais longos que 8 s são quebrados antes
da tradução (pontuação → vírgulas → palavras), para qualquer transcritor; com
`-v` cada trecho aparece no log com janela, duração do TTS, velocidade e
transbordo — é por aí que se descobre por que um cue saiu mudo ou corrido.

## App de desktop

```bash
cargo run -p dub-app                 # desenvolvimento (precisa de webkit2gtk no Linux)
npm i -g @tauri-apps/cli && cd app && tauri build   # instalador (NSIS/dmg/deb/AppImage)
```

O app lê os recursos empacotados (`onnxruntime`, `espeak-ng-data`, `ffmpeg`,
`yt-dlp`) da pasta de instalação e os modelos de `%LOCALAPPDATA%\dub` /
`~/.cache/dub`. Preferências ficam em `settings.json` na pasta de configuração
do usuário. O frontend é HTML/CSS/JS puro (`app/ui/`), sem bundler.

## Desenvolvimento

```bash
cargo test --workspace        # inclui teste ponta a ponta com engines mock em Python
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
dub video teste.mp4 --mock    # roda o pipeline inteiro com engines falsas, sem modelos
```

CI (`.github/workflows/ci.yml`) roda testes, clippy e um smoke test da CLI em
Linux, Windows e macOS a cada push. `git tag v0.1.0 && git push --tags` dispara
`release.yml`, que publica zips por plataforma com `dub`, `onnxruntime` e
`espeak-ng-data`.

Para adicionar uma engine Python: crie a classe em `py/dub_engines/engines/`,
registre em `registry.py` e implemente os métodos do protocolo
(`py/dub_engines/protocol.py`). Nenhuma mudança em Rust é necessária.

## Roadmap

- [x] **Parte 1** — core, pipeline paralelo, engines Python, CLI, adaptador vídeo/YouTube
- [x] **Parte 2** — WSOLA em C++, whisper.cpp nativo, Piper nativo (ONNX Runtime + espeak-ng), fallback nativa → Python
- [x] **Parte 2b** — tradução nativa (CTranslate2), `dub models`, CI em 3 SOs, releases por tag, workflow de conversão de modelos. Fluxo principal 100% sem Python
- [x] **Parte 3** — app Tauri (dublar, progresso, modelos, configurações, diagnóstico), instalador Windows/macOS/Linux com ffmpeg + yt-dlp + onnxruntime + espeak-ng-data embutidos
- [x] **Parte 4** — separação voz/instrumental (MDX-Net), voz feminina (Kokoro) com ♂/♀ automático, recomendações por hardware
- [x] **Parte 5** — modo música (canto original mantido, tradução na legenda), legenda do YouTube como fonte, ducking sidechain + loudness do original, quebra de trechos longos
- [ ] **Depois** — voz por falante (exige diarização), separação (demucs.cpp) e diarização (sherpa-onnx) nativas, adaptador GameDub

## Política de assinatura de código

Os binários do Windows (`Dub_*_x64-setup.exe`, `dub-app.exe`, `dub.exe`) são
construídos exclusivamente pelo GitHub Actions a partir deste repositório
(`.github/workflows/release.yml`) e assinados pelo programa de código aberto do
SignPath. *Free code signing provided by [SignPath.io](https://signpath.io),
certificate by [SignPath Foundation](https://signpath.org).* Guia de
configuração: [docs/assinatura-de-codigo.md](docs/assinatura-de-codigo.md).

**Equipe e papéis**

| Papel | Membro |
|---|---|
| Committer / mantenedor | [@LJCGJ](https://github.com/LJCGJ) (Leonardo Gonzaga) |
| Revisor | [@LJCGJ](https://github.com/LJCGJ) |
| Aprovador de assinaturas | [@LJCGJ](https://github.com/LJCGJ) |

Contribuições externas (pull requests) são revisadas por um mantenedor antes de
entrar, incluindo mudanças em workflows e scripts de build.

**Privacidade**

O Dub não envia dados a nenhum servidor por conta própria e não coleta
telemetria. Acessos à rede acontecem apenas quando você pede: baixar modelos
(GitHub Releases deste repositório e Hugging Face) e baixar vídeos do YouTube
via yt-dlp. A dublagem roda inteiramente no seu computador. Componentes de
terceiros incluídos no instalador: ffmpeg/ffprobe (GPL), yt-dlp (Unlicense),
ONNX Runtime (MIT), espeak-ng-data (GPL) e vozes Piper (MIT) — cada um com sua
própria licença, e nenhum deles faz chamadas de rede por iniciativa própria.

## Licença

MIT. Modelos de terceiros têm licenças próprias (XTTS v2: CPML, não comercial).
