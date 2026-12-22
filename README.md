# Dub_Aud_Vid

[![CI](https://github.com/LJCGJ/Dub_Aud_Vid/actions/workflows/ci.yml/badge.svg)](https://github.com/LJCGJ/Dub_Aud_Vid/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/LJCGJ/Dub_Aud_Vid?include_prereleases)](https://github.com/LJCGJ/Dub_Aud_Vid/releases)

O Dub traduz e dubla vídeos de gameplay em inglês para português do Brasil direto no seu computador, de graça e sem depender de nuvem. Ele mantém a música e os efeitos sonoros do jogo, dá uma voz diferente para cada personagem e entrega o vídeo pronto com a faixa dublada, o áudio original como segunda faixa e legendas embutidas — como no YouTube. Funciona com vídeos salvos no PC, arquivos só de áudio e links do YouTube.

## Baixar e usar em 3 passos

1. **Baixe e instale o Dub:** acesse a [página de releases](https://github.com/LJCGJ/Dub_Aud_Vid/releases) e baixe o instalador do seu sistema (no Windows, `Dub_*_x64-setup.exe`). O instalador do Windows já traz tudo incluído — ffmpeg, yt-dlp, onnxruntime e os dados do espeak-ng — e não precisa de Python.
2. **Baixe os modelos uma única vez:** abra o Dub, vá em *Modelos* → *Baixar modelos do nível* e aguarde o download terminar. Depois disso, a dublagem roda 100% offline.
3. **Escolha o vídeo e clique em Dublar:** selecione um arquivo do seu computador ou cole o link de um vídeo do YouTube e clique em **Dublar**.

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

Como num jogo, o Dub escolhe sozinho o nível mais alto que a sua máquina aguenta (*Qualidade → Automático* no app). Você também pode trocar o nível à mão quando quiser.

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

Em todos os níveis as vozes e a imagem do vídeo são as mesmas: o nível muda a precisão do texto ouvido, se o som do jogo fica limpo e o tempo de espera.

**Internet:** só para baixar os modelos (uma vez) e vídeos do YouTube. A dublagem em si é 100% offline.

## Como usar

**Som do jogo mantido:** nos níveis Médio, Alto e Ultra, o Dub separa a voz original da trilha do jogo. A dublagem entra por cima da música e dos efeitos sonoros, que continuam limpos no fundo. No nível Mínimo (ou com a separação desligada), o áudio original inteiro fica no fundo e abaixa de volume apenas enquanto a voz dublada fala.

**Uma voz por personagem:** o Dub identifica quem está falando em cada trecho, escolhe uma voz do mesmo gênero (masculina ou feminina) para cada personagem e mantém essa voz até o fim do vídeo. Quando há dúvida sobre quem falou, o programa evita trocar a voz sem motivo e marca a fala para você revisar.

**Revisar e redublar só o que mudou:** ao fim de cada dublagem, o app abre **Personagens e falas** (também acessível em *Abrir projeto…*). Ali você vê quantas falas cada personagem tem, pode renomear personagens, trocar a voz de alguém, conferir as falas em dúvida em destaque e editar a tradução de qualquer fala. Ao clicar em **Redublar**, o Dub refaz apenas as falas que mudaram, sem precisar ouvir nem traduzir o vídeo inteiro de novo.

**Música e áudio:** por padrão, o Dub dubla tudo no vídeo — inclusive trechos cantados, que saem falados no ritmo dos versos sobre o instrumental. Em clipes ou cenas musicais, também é possível manter o cantor original e deixar a tradução só na legenda (trilha alta sob diálogo de jogo continua sendo dublada normalmente). O Dub aceita ainda arquivos só de áudio, como músicas ou podcasts.

**Aviso de IA ao publicar:** todo vídeo dublado sai com o aviso "Dublagem gerada por inteligência artificial" nos metadados (campos de comentário e descrição) e com a faixa de áudio nomeada "Dublado (voz gerada por IA)". Isso não é uma marca-d'água: o aviso some se o vídeo for recodificado por outro programa ou enviado a um site que descarta metadados. Por isso, ao publicar, marque também a opção de conteúdo alterado ou sintético da plataforma. O Dub não clona a voz original: as vozes são sintéticas, escolhidas por gênero e tom.

## Linha de comando

<details>
<summary>Ver exemplos e opções do comando <code>dub</code></summary>

### Exemplos rápidos

```
dub                                                 # assistente: menus com as setas (fonte, CPU/GPU, modelo, voz, saída)
dub models download                                 # os modelos do nível de qualidade recomendado para esta máquina
dub video "https://www.youtube.com/watch?v=..."     # 100% nativo: whisper.cpp → CTranslate2 → Piper → remux
dub video aula.mp4 --whisper-model large-v3-turbo-q5_0 --voice pt_BR-edresson-low
dub video aula.mp4 --voice pf_dora                  # voz feminina (Kokoro, nativa)
dub doctor
```

### Opções de `dub video`

```
dub video <arquivo|url> [opções]

  --out <arquivo>          saída (padrão: <título>.dub.pt-BR.mp4)
  --from en --to pt-BR     idiomas
  --cpu                    força CPU
  --quality auto           auto (o mais alto que a máquina aguenta) | minimo | medio | alto | ultra
  --transcriber auto       auto | native | python
  --whisper-model <nome>   padrão: o do nível de qualidade. tiny | base | small | medium | large-v3 | caminho ggml-*.bin
  --translator auto        auto | native | python
  --translator-model <x>   nativo: pasta CT2 (padrão opus-mt-tc-big-en-pt-ct2-int8); python: marian | nllb
  --tts piper              piper | kokoro | xtts
  --tts-impl auto          auto | native | python (só piper)
  --ffmpeg-stretch         atempo do ffmpeg em vez do WSOLA nativo
  --no-separate            desliga a separação voz/instrumental
  --separator-model NOME   Kim_Vocal_2 (padrão) | UVR-MDX-NET-Inst_HQ_3 | arquivo.onnx | demucs
  --no-diarize             desliga a identificação de falantes
  --no-original-track      não manter o áudio original
  --no-subtitles           não embutir SRT
  --background-gain 0.9    volume do fundo
  --max-speed 1.35         aceleração máxima da fala
  --content speech         speech (dubla tudo) | auto (mantém o canto) | music (só legenda na música)
  --subs legenda.srt       legenda SRT/VTT no idioma original, no lugar do whisper
  --no-online-subs         não buscar a legenda do próprio vídeo no YouTube
  --voice auto             auto (uma voz por personagem, ♂/♀ pelo tom) | pt_BR-faber-medium… ou arquivo .onnx (Piper) | pf_dora, pf_bela, pf_isa, pm_alex, pm_santa (Kokoro)
  --voice-male / --voice-female   vozes usadas pelo modo auto (padrão: faber / pf_dora)
  --device auto            auto | cpu | gpu | split (onde cada etapa roda)
  --performance balanced   eco | balanced | max (quanto do hardware usar)
  -v / -vv                 logs
```

Para arquivos só de áudio:

```
dub video musica.mp3 -o musica_pt.mp3
```

### Comandos de projeto (`dub project`)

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
dub project ask    <pasta>                        # pergunta o que ficou em dúvida e refaz o que mudar
```

A pasta de cada projeto guarda o áudio de todas as etapas (perto de 50 MB por
minuto de vídeo) para poder redublar só o que mudar. Quando o vídeo estiver
aprovado, dá para liberar esse espaço:

```
dub project list                                  # todos os projetos, do maior para o menor
dub project list --details                        # ... abertos por tipo de arquivo
dub project size   <pasta>                        # quanto um projeto ocupa
dub project clean  <pasta>                        # pergunta o que apagar
dub project clean  <pasta> --keep adjust          # mantém o necessário para ajustar, sem perda
dub project clean  <pasta> --keep video           # fica só o vídeo dublado
dub project clean  <pasta> --keep none --yes      # apaga tudo, inclusive o vídeo dublado
```

`--keep adjust` guarda os áudios necessários compactados sem perda: a
redublagem depois da limpeza dá o mesmo resultado. `--keep none` apaga o
vídeo dublado direto, sem passar pela Lixeira. O vídeo original, quando é um
arquivo seu e não um download do Dub, nunca é apagado.

</details>

## Limites conhecidos

- A voz dublada não se parece com a voz original: o Dub usa vozes prontas e não faz clonagem de voz.
- Por enquanto existe apenas uma voz feminina em português.
- A voz dublada é falada, não cantada: em música, ela entra no ritmo dos versos.
- Ainda não foi testado com três ou mais personagens, gritos ou sussurros.
- O nível **Ultra** e o desempenho em placas de vídeo dedicadas nunca foram medidos.
- A tela do app só foi conferida em navegador, ainda não no app aberto.

## Documentação técnica

- [Histórico de versões](CHANGELOG.md) — o que mudou em cada versão, da 0.1.0 até a atual.
- [Modo Manual](docs/modo-manual.md) — `--decisions manual`: o Dub dubla e depois pergunta o que ficou em dúvida, deixando ouvir cada trecho.
- [Como funciona por dentro](docs/como-funciona.md) — pipeline, arquitetura, crates, modelos, uso de hardware e detalhes técnicos (identificação de falantes, transcrição por blocos, gênero pelo tom, mixagem e cache do projeto).
- [Desenvolvimento e compilação](docs/desenvolvimento.md) — como compilar do código-fonte, dependências de build, variáveis de ambiente, engines em Python, CI, releases e roadmap.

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
