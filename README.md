# StructureCraft

Modelagem BIM, análise e dimensionamento estrutural **open-source** (aço e concreto) em Rust.
Interface gráfica, CLI (`scraft`) e servidor **MCP** para agentes de IA, todos sobre o mesmo núcleo.

> ⚠️ Estágio inicial (v0.1). As verificações de norma são subconjuntos com hipóteses declaradas e os catálogos são
> ilustrativos. **Não use em projeto real.**

## Início rápido

```bash
git clone https://github.com/francisreboucas/structurecraft.git
cd structurecraft
cargo build --workspace
scraft new demo.scjson --name "Demo"
scraft apply demo.scjson examples/portico-misto.json --intent "Pórtico de exemplo"
scraft check demo.scjson --code nbr8800
scraft --lang en-US --units mks check demo.scjson --code nbr6118
scraft log demo.scjson
```

### Agente de IA via MCP (Claude Code, por exemplo)
```bash
claude mcp add structurecraft -- scraft mcp /caminho/demo.scjson --mode propose
```
O agente lê o modelo, roda análises e **propõe** mudanças. Você revisa e aplica:
```bash
scraft proposal list demo.scjson
scraft proposal apply demo.scjson <token>
```

## Estrutura
Veja [docs/ARQUITETURA.md](docs/ARQUITETURA.md) e [CONTRIBUTING.md](CONTRIBUTING.md).

## Licença
Copyright (C) 2026 Francis Rebouças.

StructureCraft é software livre: você pode redistribuí-lo e/ou modificá-lo sob os termos da
**GNU General Public License**, versão 3 ou (a seu critério) qualquer versão posterior
(`GPL-3.0-or-later`). Distribuído **sem nenhuma garantia**. Veja [LICENSE](LICENSE).

Repositório: <https://github.com/francisreboucas/structurecraft>
