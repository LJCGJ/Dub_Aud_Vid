# Comparação de áudio e ajuste de voz

## No desktop

Abra **Comparar áudio** e escolha dois arquivos. Se o vídeo exportado pelo Dub manteve o original, selecione o vídeo em B e use **Usar a 2ª faixa de B como original**. Escolha um intervalo de 0,05 a 15 segundos. Use **Analisar trecho** e alterne entre **Ouvir A** e **Ouvir B** durante a reprodução.

Para trabalhar por personagem, abra um projeto e clique em **Comparar** ao lado de uma fala. A aba seleciona a janela correspondente na última exportação. Escolha **Mixagem completa** para ouvir a cena final ou **Vozes isoladas** para reduzir a música e os efeitos. Esse segundo modo usa Kim_Vocal_2 em CPU. Sem o WeSpeaker, a escuta e o relatório acústico continuam disponíveis.

Em **Ajuste vocal por personagem**, use **Calcular ajustes**. Confira os valores antes de clicar em **Aplicar e redublar em novo arquivo**. Para voltar ao comportamento padrão, escolha **Restaurar automático** e aplique. A prévia é numérica.

## No terminal

Substitua os caminhos, a fala e o personagem pelos do seu projeto. Use aspas nos caminhos com espaços.

```powershell
dub compare "original.wav" "dublado.wav" --start 12 --duration 6
dub compare "cena.mp4" --embedded --html "cena-ab.html"
dub project show "dub_work/cena" --lines
dub compare --project "dub_work/cena" --line 7 --voices --html "fala-7.html"
dub compare --project "dub_work/cena" --line 7 --json
dub project tune "dub_work/cena" CHAR_001
dub project tune "dub_work/cena" CHAR_001 --json
dub project tune "dub_work/cena" CHAR_001 --apply
dub project tune "dub_work/cena" CHAR_001 --reset --apply
```

O terminal mostra a F0 mediana do núcleo do Dub, RMS, pico, brilho e diferenças. Com `--voices`, inclui o cosseno do WeSpeaker quando disponível. Use `--json` para automação. Medidas ausentes ficam como `null`. O resumo usa a mediana do detector de fala do núcleo. O relatório detalhado usa a média das janelas válidas do analisador da interface, então os números de F0 podem divergir.

O HTML funciona offline em um navegador com JavaScript, traz o mesmo analisador do desktop e **contém os dois trechos de áudio**. Escolha um nome de arquivo novo. Os gráficos usam a mesma escala. HNR, harmônicos e formantes são estimativas. Prefira uma vogal sustentada para comparar ressonâncias. Nenhum índice indica uma porcentagem de identidade vocal.

## O tom de uma faixa

```powershell
dub tone "gravacao.wav"
dub tone "musica.mp3" --start 30 --duration 15 --voices
dub tone "cena.mp4" --json
```

Responde em linguagem de leigo: `Voz média · 155 Hz (Ré♯3) · de 105 Hz (Sol♯2) a 195 Hz (Sol3)`, a variação em semitons e a confiança da leitura. A partir de 1.000 Hz o valor sai em kHz. Grave é abaixo de 140 Hz, aguda a partir de 220 Hz (limites de voz falada). A faixa vai dos 10% mais graves aos 10% mais agudos, sem picos isolados. `--voices` tira a música e os efeitos antes de medir, para canto e gameplay.

O medidor lê uma voz ou um instrumento solo entre 60 e 400 Hz. Com vários sons ao mesmo tempo, percussão ou silêncio, ele diz que não há um tom único em vez de inventar um número. É o mesmo detector do resumo de `dub compare`, que agora mostra essa linha para o original e para o dublado, e a diferença em semitons.

## Nota de semelhança por personagem

```powershell
dub compare --project "dub_work/cena" --characters
dub compare --project "dub_work/cena" --characters --json
```

No desktop, o botão **Medir semelhança** em *Personagens e falas* preenche a coluna *Semelhança*.

A nota junta todas as falas confirmadas do personagem (uma fala de poucos segundos oscila demais para servir de medida) e compara a voz original isolada com a trilha da voz dublada do projeto, já com os efeitos. Leva alguns segundos e não usa o separador. Três números dão a escala:

- **Nota:** semelhança entre a voz original e a dublada (cosseno das impressões de voz do WeSpeaker, de −1 a 1).
- **Teto:** a voz original contra ela mesma (metade das falas contra a outra metade). É o máximo alcançável naquele vídeo.
- **Piso:** a voz original contra a dos outros personagens do vídeo. Sem outro personagem, vale 0, marcado com `*`.

A **proximidade** é onde a nota cai entre o piso (0%) e o teto (100%). É uma posição nessa escala, não uma porcentagem de identidade vocal. Pede pelo menos 4 segundos de voz confirmada; abaixo disso a medida fica vazia, com o motivo.

A medida recusa dois casos em que o número enganaria: projeto dublado sem separar a voz do fundo (a música entraria na conta) e projeto com edições ainda não redubladas (a trilha medida não seria a do cadastro). Cada fala dublada é recortada até onde o áudio encaixado termina de verdade, sem entrar na fala seguinte; a referência original é a mesma entre uma tentativa de voz e outra.

Referência medida em 19/12/2026 (um personagem masculino, Borderlands, voz `pm_santa` com o ajuste automático): nota 0,21, teto 0,94, proximidade 23%. Depois de `tune --apply` no mesmo projeto: nota 0,12, proximidade 12%.

## Ondas: a dublagem encaixa na boca do ator?

```bash
dub compare --project "pasta-do-projeto" --wave ondas.html
```

Grava uma página que abre em qualquer navegador, sem internet. Em cima fica a
onda da voz do ator e embaixo a da dublagem: risco alto é som forte, linha reta
é silêncio. A faixa do meio marca os trechos em que só um dos dois fala, que é
onde a dublagem começa cedo, termina tarde ou fica muda enquanto o ator fala.

- Os botões `+` e `−` aproximam e afastam; "próximo desencaixe" leva ao
  seguinte.
- Passar o mouse mostra o instante, quem está falando e a fala.
- A tabela embaixo lista os desencaixes do maior para o menor; clicar leva até
  ele.

O terminal mostra o total e os cinco maiores. Trechos de menos de 0,16 s não
contam (respiração, consoantes). O total serve para comparar duas dublagens do
mesmo vídeo; ele não diz sozinho se a sincronia está boa. Isso se decide
assistindo.

Precisa da trilha da voz dublada, que o projeto ganha ao ser dublado ou
redublado nesta versão.

No aplicativo, a mesma vista abre com o botão **Ver ondas** em "Personagens e
falas". O desenho é um arquivo só (`app/ui/wave.js`), usado pelos dois.

## Como o ajuste afeta o projeto

A comparação escuta a última exportação. A sugestão usa como referência o áudio de voz do projeto e a síntese bruta em cache, antes do ajuste automático. Por isso o perfil é absoluto e substitui a correção automática daquele personagem. Se a separação ficou desligada, a música pode influenciar a sugestão.

O cálculo usa até oito falas elegíveis em ordem de projeto, de 0,4 a 15 segundos, sem canto, sobreposição marcada ou revisão pendente. Precisa de áudio em cache e altura detectável em ambos os lados. Se houver edições pendentes, reduble primeiro. O tom varia até quatro semitons, os graves até 3 dB em 160 Hz, a inclinação espectral entre −0,5 e +0,5 e a preferência de velocidade até 5% em relação ao encaixe normal. O encaixe limita a mudança para evitar transbordo adicional.

A aplicação usa o fluxo normal de redublagem, reaproveita a síntese em cache e escolhe outro nome, como `cena.ajuste-1.mp4`. O perfil é registrado em `characters.json` depois da exportação e vale nas próximas redublagens. Trocar a voz do personagem remove o perfil. Reabra o projeto ao alternar entre desktop e CLI. Enquanto um deles dubla, redubla ou grava uma edição, o outro recebe o aviso de que o projeto está em uso (arquivo `project.lock`, solto sozinho quando o programa termina).

## Verificação da integração

Rode os testes de interface com `node --test app/compare.test.cjs`. No ambiente de compilação, valide os testes de dub-core, dub-runtime, dub-cli e dub-media, o build do desktop e a execução com e sem os modelos. Confira se uma nova saída é criada, se a anterior foi preservada e se o perfil persiste após reabrir o projeto. Compare o mesmo trecho no aplicativo e no HTML.
