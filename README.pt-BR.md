# StructureCraft

[Read in English](README.md) · Site e documentação: <https://francisreboucas.github.io/structurecraft/pt-br/>

Modelagem BIM, análise e dimensionamento estrutural **open-source** (aço e concreto) em Rust.
Aplicativo desktop (`structurecraft`), CLI (`stcad`) e servidor **MCP** para agentes de IA, todos sobre o mesmo núcleo.

> ⚠️ Estágio inicial (v0.1). As verificações de norma são subconjuntos com hipóteses declaradas e a série VS,
> a tabela ISMB e as séries de espessuras de chapa ainda são ilustrativas. **Não use em projeto real.**

[![Edifício de concreto armado de 4 pavimentos no StructureCraft](site/public/screenshots/concrete-building-3d.png)](site/public/screenshots/concrete-building-3d.png)

*Edifício de concreto armado de 4 pavimentos com escadas de concreto em U e reservatório: 313 elementos armados, 3580 verificações da NBR 6118 aprovadas.*

## Capturas de tela

<table>
  <tr>
    <td width="50%"><a href="site/public/screenshots/concrete-building-utilization.png"><img src="site/public/screenshots/concrete-building-utilization.png" alt="Colorir por taxa de utilização"></a><br><sub>Colorir por taxa de utilização</sub></td>
    <td width="50%"><a href="site/public/screenshots/concrete-building-plan.png"><img src="site/public/screenshots/concrete-building-plan.png" alt="Planta com cotas que acompanham o modelo"></a><br><sub>Planta com cotas que acompanham o modelo</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/drawing-sheet.png"><img src="site/public/screenshots/drawing-sheet.png" alt="Pranchas: armação das vigas em A1"></a><br><sub>Pranchas: armação das vigas em A1</sub></td>
    <td width="50%"><a href="site/public/screenshots/moment-diagram.png"><img src="site/public/screenshots/moment-diagram.png" alt="Momentos fletores últimos num pórtico"></a><br><sub>Momentos fletores últimos num pórtico</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/checks-table.png"><img src="site/public/screenshots/checks-table.png" alt="Verificações de todos os elementos, a pior primeiro"></a><br><sub>Verificações de todos os elementos, a pior primeiro</sub></td>
    <td width="50%"><a href="site/public/screenshots/concrete-building-stairs.png"><img src="site/public/screenshots/concrete-building-stairs.png" alt="Escadas de concreto, analisadas com o pórtico"></a><br><sub>Escadas de concreto, analisadas com o pórtico</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/steel-building-3d.png"><img src="site/public/screenshots/steel-building-3d.png" alt="Edifício metálico: cargas, ligações, chapas de base"></a><br><sub>Edifício metálico: cargas, ligações, chapas de base</sub></td>
    <td width="50%"><a href="site/public/screenshots/steel-building-bracing-stair.png"><img src="site/public/screenshots/steel-building-bracing-stair.png" alt="Contraventamento em X, escada metálica e guarda-corpos"></a><br><sub>Contraventamento em X, escada metálica e guarda-corpos</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/calculation-record.png"><img src="site/public/screenshots/calculation-record.png" alt="Memória de cálculo de cada verificação"></a><br><sub>Memória de cálculo de cada verificação</sub></td>
    <td width="50%"><a href="site/public/screenshots/components-and-combinations.png"><img src="site/public/screenshots/components-and-combinations.png" alt="Combinações da NBR 8681 e o painel de componentes"></a><br><sub>Combinações da NBR 8681 e o painel de componentes</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/levels-dialog.png"><img src="site/public/screenshots/levels-dialog.png" alt="Pavimentos e alturas"></a><br><sub>Pavimentos e alturas</sub></td>
    <td width="50%"><a href="site/public/screenshots/grid-dialog.png"><img src="site/public/screenshots/grid-dialog.png" alt="Eixos digitados como espaçamentos"></a><br><sub>Eixos digitados como espaçamentos</sub></td>
  </tr>
</table>

Mais no [site](https://francisreboucas.github.io/structurecraft/pt-br/#screenshots).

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

A aba **Concreto** lança vigas, pilares e **paredes estruturais** (dois cliques na planta) e cria **sapatas**, **sapatas corridas** e **blocos sobre estacas** sob os pilares ou paredes selecionados. Todos são verificados nas quatro normas de concreto (solo, flexão, cisalhamento, bielas e tirantes, carga nas estacas), entram no quadro de ferros, na lista de materiais e no IFC:

```bash
stcad apply demo.stcad examples/concrete-foundations.json   # parede sobre sapata corrida, pilares sobre blocos
stcad wall add demo.stcad --from 0,5 --to 5,5 --base 0 --top 3 --t 0.2 --material C30
stcad pile-cap add demo.stcad --column P1 --b 1.6 --l 0.6 --h 0.7 --material C30 \
  --pile -0.5,0 --pile 0.5,0 --diameter 0.4 --length 12 --capacity 600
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
Veja [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (em inglês) e [CONTRIBUTING.md](CONTRIBUTING.md); as próximas prioridades estão em [ROADMAP.md](ROADMAP.md) (em inglês).

## Licença
Copyright (C) 2026 Francis Rebouças.

StructureCraft é software livre: você pode redistribuí-lo e/ou modificá-lo sob os termos da
**GNU General Public License**, versão 3 ou (a seu critério) qualquer versão posterior
(`GPL-3.0-or-later`). Distribuído **sem nenhuma garantia**. Veja [LICENSE](LICENSE).

Repositório: <https://github.com/francisreboucas/structurecraft>
