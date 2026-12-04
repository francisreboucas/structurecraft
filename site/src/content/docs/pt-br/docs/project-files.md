---
title: "Arquivos de projeto"
---

Um projeto é `nome.stcad`, um documento RON versionado com o modelo e seu histórico (quem mudou o
quê, e por quê). Ao lado dele podem existir:

| Arquivo | Conteúdo |
|---|---|
| `nome.stcad.proposals.json` | Propostas pendentes de agentes |
| `nome.stcad.journal` | Em projetos com histórico longo: o histórico, só acrescentado, uma transação por linha |

Copie-os juntos. O `stcad merge` combina duas cópias de um projeto: traz as transações da outra
cópia (autor, proponente e intenção preservados) e lista as que mexem em entidades alteradas nas
duas, que são ignoradas a menos que se use `--prefer theirs`.
