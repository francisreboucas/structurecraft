---
title: "Linha de comando (stcad)"
---

O `stcad` trabalha sobre um arquivo de projeto (`nome.stcad`). Rode `stcad help <comando>` para ver
todas as opções.

## Opções globais

| Opção | Significado |
|---|---|
| `--lang pt-BR` ou `en-US` | Idioma da saída (padrão: o idioma do projeto; variável `STCAD_LANG`) |
| `--units si`, `mks` ou `imperial` | Unidades de exibição (padrão `si`) |
| `--json` | Saída estruturada em JSON, para scripts |
| `--solver frame`, `frame-pinned`, `frame-pdelta`, `frame-pinned-pdelta` ou `simple` | Pórtico 3D com bases engastadas (padrão) ou rotuladas, o mesmo com efeitos de 2ª ordem (P-Delta), ou o solver didático de vão simples |

## Comandos

| Grupo | Comandos |
|---|---|
| Projetos | `new`, `info`, `building`, `workspaces`, `validate`, `log`, `undo`, `redo`, `merge` |
| Modelagem | `apply` (arquivo de comandos JSON), `level`, `grid`, `member`, `load`, `footing`, `wall`, `strip-footing`, `pile-cap`, `slab`, `connection`, `ls`, `catalog`, `schema` |
| Análise e dimensionamento | `analyze`, `modal` (modos e espectro de resposta), `check`, `design`, `combinations`, `truss` (treliça não linear, JSON avulso) |
| Saídas | `report` (HTML), `export` (IFC4, DXF), `import` (IFC), `drawing` (detalhes DXF), `sheet` (pranchas em PDF ou DXF), `schedule` (quadro de ferros), `bom` (lista de materiais) |
| Agentes | `mcp`, `proposal` |
| Ferramentas do projeto | `bench` (benchmarks de referência), `i18n` (verificação das traduções) |

## Análise modal e espectro de resposta

`stcad modal ARQUIVO` lista os modos mais baixos do pórtico 3D (`--modes`, 12 por padrão):
período, frequência e a fração da massa que cada modo mobiliza em X, Y e Z. A massa é a carga
gravitacional de uma fonte de massa dividida por g: por padrão os casos permanentes e o peso
próprio; escolha-a com `--mass G=1 --mass Q=0.3`.

Com `--spectrum ARQUIVO.json` roda também a análise por espectro de resposta na direção
`--direction` (`x`, `y`, `z` ou `dx,dy,dz`), combinando os modos por CQC (`--damping 0.05`) ou
`--combination srss`:

```json
{ "type": "nbr15421", "ag": 1.47, "ca": 1.2, "cv": 1.7, "r": 3, "importance": 1 }
```

Outros espectros: `eurocode8` (`ag`, `soil`, `tb`, `tc`, `td`, `q`, `importance`), `asce7`
(`sds`, `sd1` em g, `tl`, `r`, `importance`) e `table` (`points`: `[[T, Sa], ...]` em s e
m/s²). Com `--json` saem todos os modos e os cortantes na base, deslocamentos dos nós e esforços
de extremidade das barras combinados; `--shapes` acrescenta as formas modais.

## Comandos em JSON

O `stcad apply` lê um arquivo de comandos, o mesmo contrato que os agentes usam pelo
`propose_changes` do MCP. Os valores são em unidades SI. O `stcad schema` imprime o JSON Schema.

```bash
stcad schema > commands.schema.json
stcad apply demo.stcad examples/mixed-frame.json --intent "Pórtico de exemplo"
```

## Verificações na CI

```bash
stcad check demo.stcad --code nbr8800 --fail-on-error   # sai com código 3 se alguma verificação falhar
stcad check demo.stcad --code nbr8800 --explain V1       # memória de cálculo de um elemento
stcad report demo.stcad --out demo.html
stcad report demo.stcad --verify demo.html               # sai com 5 se o modelo mudou desde então
```

## Exportações

```bash
stcad export demo.stcad model.ifc
stcad export demo.stcad planta.dxf --plan "Level 1"
stcad export demo.stcad elevacao.dxf --elevation A
stcad drawing demo.stcad B1 --out detalhe-B1.dxf         # armadura ou desenho de fabricação
```

## Pranchas

```bash
stcad sheet list demo.stcad                              # o que há em cada uma e o que está errado
stcad sheet export demo.stcad pranchas.pdf               # todas em um arquivo
stcad sheet export demo.stcad saida/ --format dxf --sheets EST-001,EST-002
```

Imprima o PDF em tamanho real (100%) para manter a escala. As pranchas são feitas no aplicativo, ou com
`stcad apply` e comandos como `create_sheet`, `place_on_sheet` e `generate_sheets`.
