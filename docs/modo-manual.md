# Modo Manual: o Dub pergunta quando não tem certeza

Em algumas decisões o Dub não tem certeza. No modo **Automático** (o padrão)
ele decide sozinho e entrega o vídeo. No modo **Manual** ele dubla do mesmo
jeito e depois pergunta o que ficou em dúvida, deixando ouvir cada trecho.
Só as falas que as respostas mudarem são refeitas; o vídeo não é dublado de
novo.

## O que ele pergunta

| Pergunta | Quando aparece |
|---|---|
| De quem é esta fala? | A fala não se parece com nenhum personagem. |
| A voz é de homem ou de mulher? | A leitura da voz do personagem ficou no meio da escala. |
| O ator diz esta fala duas vezes? | Duas falas iguais seguidas (o reconhecimento às vezes repete uma por engano). |

Falas em que o Dub só ficou "sem certeza", mas achou um personagem parecido,
não viram pergunta: são muitas e quase sempre estão certas. Elas continuam na
lista de revisão do projeto. Um vídeo sem dúvidas não gera nenhuma pergunta.

Cada pergunta mostra o que o Dub escolheu. Fechar a caixa, ou escolher
"Deixar o Dub decidir o resto", mantém essas escolhas.

## No aplicativo

Na tela de dublar, escolha **Manual** em "Quando o Dub não tiver certeza". Ao
terminar a dublagem, a caixa de perguntas abre sozinha. O botão **Responder
dúvidas**, em "Personagens e falas", abre as perguntas de um projeto a
qualquer momento.

## Na CLI

```bash
dub video "gameplay.mp4" --decisions manual
```

Depois da dublagem, cada pergunta aparece como um menu (setas e Enter). As
linhas "♪ Ouvir" tocam o trecho pela saída de som do computador, com o
tocador do próprio sistema; se não der para tocar no terminal, o trecho abre
no tocador padrão e o caminho do arquivo é mostrado (pasta `duvidas/` do
projeto). `DUB_PLAYER` troca o comando usado para tocar.

Para um projeto já dublado:

```bash
dub project ask "pasta-do-projeto"            # pergunta e redubla o que mudar
dub project ask "pasta-do-projeto" --list     # só mostra as perguntas
dub project ask "pasta-do-projeto" --json     # o mesmo, em JSON
dub project ask "pasta-do-projeto" --answer speaker:SEG_0015=new --answer gender:CHAR_003=female
```

Sem terminal interativo (um script, por exemplo), `--decisions manual` mantém
as decisões do Dub e avisa como responder depois.
