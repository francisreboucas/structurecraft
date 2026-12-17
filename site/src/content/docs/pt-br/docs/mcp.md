---
title: "Agentes de IA via MCP"
---

O `stcad mcp` inicia um servidor [Model Context Protocol](https://modelcontextprotocol.io) (stdio)
sobre um projeto. Com o Claude Code, por exemplo:

```bash
claude mcp add structurecraft -- stcad mcp /caminho/demo.stcad --mode propose
```

## Modos

O `--mode` aceita `read-only`, `propose` (o padrão) ou `autonomous`.

No modo `propose` o agente lê o modelo, roda análises e **propõe** mudanças; ele **nunca altera o
modelo diretamente**. As propostas ficam ao lado do projeto (`demo.stcad.proposals.json`).
Revise-as na aba **Propostas** do aplicativo, que mostra cada uma como prévia "fantasma" no
viewport, ou pela CLI:

```bash
stcad proposal list demo.stcad
stcad proposal apply demo.stcad <token>
```

Quando o aplicativo desktop hospeda agentes para o projeto, o `stcad mcp` repassa as chamadas a
ele, para que o aplicativo continue sendo o único a gravar.

## Ferramentas

O servidor oferece ferramentas como `get_model_summary`, `list_elements`, `list_loads`,
`list_annotations`, `list_sheets`, `list_catalog`, `validate_model`, `run_analysis`, `run_design_checks`, `explain_check`,
`size_members`, `design_reinforcement`, `material_list`, `review_structure`, `propose_changes`,
`list_proposals`, `commit_proposal` e `audit_agent_changes`.
O `propose_changes` aceita os mesmos comandos JSON do `stcad apply`.
