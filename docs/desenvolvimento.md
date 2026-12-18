# Desenvolvimento e compilação

Instruções para compilar o Dub do código-fonte, configurar o ambiente Python opcional, rodar testes, gerar releases e acompanhar o roadmap. Para baixar e usar o app, veja o [README.md](../README.md). Para arquitetura, modelos e detalhes das etapas, veja [como-funciona.md](como-funciona.md).

## Compilar do código-fonte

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

## App de desktop

```bash
cargo run -p dub-app                 # desenvolvimento (precisa de webkit2gtk no Linux)
npm i -g @tauri-apps/cli && cd app && tauri build   # instalador (NSIS/dmg/deb/AppImage)
```

O app lê os recursos empacotados (`onnxruntime`, `espeak-ng-data`, `ffmpeg`,
`yt-dlp`) da pasta de instalação e os modelos de `%LOCALAPPDATA%\dub` /
`~/.cache/dub`. Preferências ficam em `settings.json` na pasta de configuração
do usuário. O frontend é HTML/CSS/JS puro (`app/ui/`), sem bundler.

## Variáveis de ambiente

- `DUB_MODELS_DIR` — pasta de modelos; é a primeira pasta gravável verificada por `dub models download`, antes de `<exe>/models` (layout portátil do zip) e `~/.cache/dub` (`%LOCALAPPDATA%\dub` no Windows).
- `DUB_ORT_LIB` — caminho da biblioteca `onnxruntime` (alternativa à DLL ao lado do exe ou à do pacote Python `onnxruntime`).
- `DUB_ESPEAK_DATA` — caminho da pasta `espeak-ng-data` (alternativa à pasta ao lado do exe ou à do pacote Python `piper-tts` até a versão 1.8; as seguintes não trazem mais a pasta).
- `HF_TOKEN` — token do Hugging Face exigido pelo extra Python `diarize` (`pyannote.audio`), após aceitar os termos do modelo no Hugging Face.

## Conversão de modelos de tradução

Os tradutores são modelos Marian do Helsinki-NLP convertidos para CTranslate2
int8 pelo workflow `models.yml` (`scripts/convert_translator.py`) e publicados
na release `models-v1`. Para adicionar um par de idiomas, inclua-o na matriz do
workflow e no catálogo (`crates/dub-models/src/catalog.rs`).

## Testes, CI, releases e engines em Python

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

Guia de configuração da assinatura de código nas releases Windows: [assinatura-de-codigo.md](assinatura-de-codigo.md).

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
