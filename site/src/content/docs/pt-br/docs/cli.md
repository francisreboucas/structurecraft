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
| `--solver frame`, `frame-pinned` ou `simple` | Pórtico 3D com bases engastadas (padrão), com bases rotuladas, ou o solver didático de vão simples |

## Comandos

| Grupo | Comandos |
|---|---|
| Projetos | `new`, `info`, `building`, `workspaces`, `validate`, `log`, `undo`, `redo`, `merge` |
| Modelagem | `apply` (arquivo de comandos JSON), `level`, `grid`, `member`, `load`, `footing`, `wall`, `strip-footing`, `pile-cap`, `slab`, `connection`, `ls`, `catalog`, `schema` |
| Análise e dimensionamento | `analyze`, `check`, `design`, `combinations` |
| Saídas | `report` (HTML), `export` (IFC4, DXF), `import` (IFC), `drawing` (detalhes DXF), `schedule` (quadro de ferros), `bom` (lista de materiais) |
| Agentes | `mcp`, `proposal` |
| Ferramentas do projeto | `bench` (benchmarks de referência), `i18n` (verificação das traduções) |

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
