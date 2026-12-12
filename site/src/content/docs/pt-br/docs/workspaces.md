---
title: "Workspaces regionais"
---

Engenharia estrutural é regulada localmente, então todo projeto vive num **workspace** que reúne as
normas de dimensionamento, as combinações de cargas, as unidades, os materiais, o catálogo de perfis
e as convenções de marcação da região. O arquivo do projeto guarda o workspace e o aplicativo o
carrega ao abrir o arquivo; o diálogo de novo projeto pergunta qual usar (ou um modelo do escritório o traz).

| Workspace | Combinações | Normas de dimensionamento | Unidades / catálogo |
|---|---|---|---|
| `brazil` Brasil | NBR 8681 | NBR 8800, NBR 6118 | SI (MKS disponível), perfis W, marcas V/P |
| `usa` Estados Unidos | ASCE 7 (LRFD) | AISC 360-22 (aço), ACI 318-19 (concreto) | Unidades americanas, perfis W, A992 |
| `europe` Europa | EN 1990 (6.10) | EN 1993-1-1 (aço), EN 1992-1-1 (concreto) | SI, IPE/HEA, S235–S355, C30/37 |
| `india` Índia | IS 875 / IS 456 | IS 800:2007 (aço), IS 456:2000 (concreto) | SI, perfis ISMB/W, E250/E350, M20–M40 |

```bash
stcad workspaces                                    # lista os workspaces e os códigos das normas
stcad new obra --name "X" --workspace europe
```

Verificações com a norma de outra região são recusadas em vez de misturar normas em silêncio.
Cada workspace é montado a partir de um **environment**, uma pasta de arquivos TOML legíveis em
`environments/` ([RFC 0014](https://github.com/francisreboucas/structurecraft/blob/main/docs/rfcs/0014-environments.md)); `stcad env list|show|validate` os lê. Os ids da
0.2.0 (`br-abnt`, `us`, `eu`, `in`) continuam valendo, então projetos antigos abrem sem mudança.
Um projeto usa os perfis, materiais e barras do seu environment e nenhum outro. Um escritório
com tabelas próprias cria um environment seu, baseado em um dos distribuídos ou no `blank` (sem
norma: materiais genéricos, combinações sem fatores, nada verificado), e move seus projetos para
ele:

```bash
stcad env new acme-brazil --from brazil --libraries ./nossas-tabelas
stcad project env update obra.stcad --to acme-brazil
```
Contribuições das normas planejadas são bem-vindas (veja [Como contribuir](/structurecraft/pt-br/docs/ref/contributing/)).

## Regras de toda verificação

1. Informa o item da norma que aplica.
2. Declara cada simplificação nas notas, em todos os idiomas.
3. É coberta por um benchmark com o valor de referência e sua fonte (exemplo resolvido, livro, norma).
4. Cita os itens da norma em vez de copiar texto protegido por direitos autorais.
