# StructureCraft

[Read in English](README.md)

Modelagem BIM, análise e dimensionamento estrutural **open-source** (aço e concreto) em Rust.
Aplicativo desktop (`structurecraft`), CLI (`stcad`) e servidor **MCP** para agentes de IA, todos sobre o mesmo núcleo.

> ⚠️ Estágio inicial (v0.1). As verificações de norma são subconjuntos com hipóteses declaradas e a série VS,
> a tabela ISMB e as séries de espessuras de chapa ainda são ilustrativas. **Não use em projeto real.**

## Início rápido

```bash
git clone https://github.com/francisreboucas/structurecraft.git
cd structurecraft
cargo install --path crates/cli        # instala o `stcad`
cargo install --path crates/ui-shell   # instala o `structurecraft` (aplicativo desktop)

stcad new demo --name "Demo"           # cria demo.stcad
stcad apply demo.stcad examples/mixed-frame.json --intent "Example frame"
stcad check demo.stcad --code nbr8800
stcad --lang pt-BR --units mks check demo.stcad --code nbr6118
stcad log demo.stcad
```

Abra o modelo no aplicativo desktop (viewport 3D, árvore do modelo, propriedades, painéis de verificações, análise,
problemas e histórico):

```bash
structurecraft demo.stcad
# ou, sem instalar:
cargo run -p ui-shell --release -- demo.stcad
```

Use `--lang pt-BR` na CLI ou no aplicativo (`structurecraft --lang pt-BR demo.stcad`) para a interface e os relatórios em português.

O painel **Aplicações e componentes** (ao lado de Propriedades) é um catálogo visual de detalhes metálicos: emendas de viga (parafusada, soldada), ligações viga-pilar, chapas de base com chumbadores em J e enrijecedores soldados, contraventamentos, tirantes, telhas e painéis de fechamento (Isoeste, Kingspan…), escadas e guarda-corpos. Selecione as barras, clique no item, ajuste e aplique; os mesmos detalhes são comandos para a CLI e para agentes:

```bash
stcad apply demo.stcad examples/components.json   # contraventamento, tirantes, escada, guarda-corpo, telhas
```

### Agente de IA via MCP (Claude Code, por exemplo)
```bash
claude mcp add structurecraft -- stcad mcp /caminho/demo.stcad --mode propose
```
O agente lê o modelo, roda análises e **propõe** mudanças; no modo `propose` ele nunca altera o modelo diretamente.
As propostas ficam ao lado do projeto (`demo.stcad.proposals.json`). Revise-as na aba **Propostas** do aplicativo,
que mostra cada uma como prévia "fantasma" no viewport, ou pela CLI:
```bash
stcad proposal list demo.stcad
stcad proposal apply demo.stcad <token>
```

## Estrutura
Veja [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (em inglês) e [CONTRIBUTING.md](CONTRIBUTING.md).

## Licença
Copyright (C) 2026 Francis Rebouças.

StructureCraft é software livre: você pode redistribuí-lo e/ou modificá-lo sob os termos da
**GNU General Public License**, versão 3 ou (a seu critério) qualquer versão posterior
(`GPL-3.0-or-later`). Distribuído **sem nenhuma garantia**. Veja [LICENSE](LICENSE).

Repositório: <https://github.com/francisreboucas/structurecraft>
