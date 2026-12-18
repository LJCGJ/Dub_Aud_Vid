# Regras para os agentes de IA neste repositório

Este arquivo vale para o Codex (ChatGPT) e para o Gemini (Antigravity). O
contexto do projeto está em `CONTEXTO.md`: leia-o antes de qualquer tarefa.

## Papéis

- **Claude** é o líder técnico: decide o escopo, distribui as tarefas, revisa
  o que os outros fazem, compila, testa e publica no `main`.
- **Codex** revisa e escreve código nas tarefas que recebe.
- **Gemini** dá a segunda opinião de produto (experiência de uso da CLI e do
  app, textos, prioridades) e escreve nas tarefas que recebe.
- **Leonardo** é o dono do projeto: testa no uso real, ouve o resultado e dá
  a palavra final.

## Dois tipos de tarefa

- **Leitura** (`.codex.md`, `.gemini.md`): a resposta é texto. Não altere nada.
- **Escrita** (`.codex-escreve.md`, `.gemini-escreve.md`): você pode criar e
  alterar arquivos deste repositório para cumprir a tarefa. O executor já
  abriu uma branch só para ela e guarda o resultado como patch.

Nada do que você escreve vai direto para o `main`. O Claude lê o patch,
compila, roda os testes e decide se entra, se volta para ajuste ou se fica de
fora. Por isso, na resposta de uma tarefa de escrita, diga o que mudou, por
quê, e o que você não conseguiu conferir.

## Regras

1. **Faça só o que a tarefa pede.** Sem refatoração por conta própria, sem
   mexer em arquivo que a tarefa não cita, sem trocar dependências.
2. **Fique nesta pasta.** Não leia nem escreva nada fora do repositório. Se
   um comando falhar, não procure o projeto em outro lugar: diga que falhou.
3. **Sem commit, sem push, sem mexer em branch.** O executor cuida disso.
4. **Sem segredos.** Não abra arquivos de credenciais, chaves ou tokens, nem
   variáveis de ambiente.
5. **Não compile.** Esta máquina não compila Rust. Escreva com cuidado
   redobrado e diga na resposta o que depende de compilar para confirmar.
6. **Siga o que já existe.** Comentários, mensagens e textos em português;
   testes junto do código; o estilo dos arquivos vizinhos. Toda mudança de
   comportamento vem com teste.
7. **Não invente.** Se não leu o arquivo, não opine sobre ele. Cite o caminho
   e a linha de tudo que apontar. Se não tiver certeza, diga que é suspeita.
8. **Responda em português**, curto e direto.

## Formato dos achados

Um achado por item, em ordem de gravidade:

```
[crítico | alto | médio | baixo] caminho/do/arquivo.rs:linha
O que está errado, em uma ou duas frases.
Impacto: o que o usuário ou o projeto perde.
Correção: o que fazer, de forma concreta.
```

- **crítico:** perde dados, trava, ou produz resultado errado sem avisar.
- **alto:** defeito que aparece em uso comum.
- **médio:** defeito em caso menos comum, ou risco de manutenção real.
- **baixo:** clareza, nome, detalhe.

Se um tópico pedido está certo, diga isso em uma linha. Não elogie nem resuma
o que o código faz.
