---
title: "Introdução"
---

Modelagem BIM, análise e dimensionamento estrutural **open-source** (aço e concreto) em Rust.
Aplicativo desktop (`structurecraft`), CLI (`stcad`) e servidor **MCP** para agentes de IA, todos sobre o mesmo núcleo.

> **Estágio inicial (v0.1).** As verificações de norma são subconjuntos com hipóteses declaradas e a série VS,
> a tabela ISMB e as séries de espessuras de chapa ainda são ilustrativas. **Não use em projeto real.**

## Um núcleo, três entradas

Toda alteração no modelo é um comando (JSON) que passa pelas mesmas etapas, venha de quem vier:
planejamento, validação, prévia ou proposta, gravação e registro no histórico do projeto, com o autor e o motivo.

| Entrada | Executável | Para que serve |
|---|---|---|
| Aplicativo desktop | `structurecraft` | Modelar em 3D, revisar verificações, resultados de análise, problemas, histórico e propostas de agentes |
| Linha de comando | `stcad` | Scripts, CI, verificações em lote, exportações e relatórios |
| Servidor MCP | `stcad mcp` | Agentes de IA que leem o modelo, rodam análises e propõem mudanças |

## Por onde seguir

- [Primeiros passos](/structurecraft/pt-br/docs/getting-started/): instale a partir do código-fonte e verifique seu primeiro pórtico.
- [Workspaces regionais](/structurecraft/pt-br/docs/workspaces/): normas, combinações e unidades de cada região.
- [Agentes de IA via MCP](/structurecraft/pt-br/docs/mcp/): conecte um agente com segurança no modo `propose`.
- [Arquitetura](/structurecraft/pt-br/docs/ref/architecture/) e [Como contribuir](/structurecraft/pt-br/docs/ref/contributing/) (em inglês): como o código é organizado e como ajudar.

## Autores e licença

Por Francis Rebouças e Sergio Santos de Assis.

StructureCraft é software livre sob a **GNU General Public License**, versão 3 ou posterior
(`GPL-3.0-or-later`), distribuído **sem nenhuma garantia**.
Código: <https://github.com/francisreboucas/structurecraft>
