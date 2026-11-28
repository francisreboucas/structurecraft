# StructureCraft

Modelagem BIM, análise e dimensionamento estrutural **open-source** (aço e concreto) em Rust.
Interface gráfica, CLI (`stcad`) e servidor **MCP** para agentes de IA, todos sobre o mesmo núcleo.

> ⚠️ Estágio inicial (v0.1). As verificações de norma são subconjuntos com hipóteses declaradas e os catálogos são
> ilustrativos. **Não use em projeto real.**

## Início rápido

```bash
git clone https://github.com/francisreboucas/structurecraft.git
cd structurecraft
cargo build --workspace
stcad new demo.stcad --name "Demo"
stcad apply demo.stcad examples/portico-misto.json --intent "Pórtico de exemplo"
stcad check demo.stcad --code nbr8800
stcad --lang en-US --units mks check demo.stcad --code nbr6118
stcad log demo.stcad
```

### Agente de IA via MCP (Claude Code, por exemplo)
```bash
claude mcp add structurecraft -- stcad mcp /caminho/demo.stcad --mode propose
```
O agente lê o modelo, roda análises e **propõe** mudanças. Você revisa e aplica:
```bash
stcad proposal list demo.stcad
stcad proposal apply demo.stcad <token>
```

## Estrutura
Veja [docs/ARQUITETURA.md](docs/ARQUITETURA.md) e [CONTRIBUTING.md](CONTRIBUTING.md).

## Licença
Copyright (C) 2026 Francis Rebouças.

StructureCraft é software livre: você pode redistribuí-lo e/ou modificá-lo sob os termos da
**GNU General Public License**, versão 3 ou (a seu critério) qualquer versão posterior
(`GPL-3.0-or-later`). Distribuído **sem nenhuma garantia**. Veja [LICENSE](LICENSE).

Repositório: <https://github.com/francisreboucas/structurecraft>
