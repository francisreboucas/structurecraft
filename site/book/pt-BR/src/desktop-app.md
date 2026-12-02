# Aplicativo desktop

```bash
structurecraft --lang pt-BR demo.stcad
```

O aplicativo abre o projeto num viewport 3D com a árvore do modelo, o painel de propriedades e
painéis de verificações, análise, problemas e histórico. Para projetos novos, a tela de boas-vindas
pergunta qual [workspace regional](workspaces.md) usar.

## Aplicações e componentes

O painel **Aplicações e componentes** (ao lado de Propriedades, Ctrl+9) é um catálogo visual de
detalhes metálicos: emendas de viga (parafusada, soldada), ligações viga-pilar, chapas de base com
chumbadores em J e enrijecedores soldados, contraventamentos, tirantes, telhas e painéis de
fechamento (Isoeste, Kingspan…), escadas e guarda-corpos.

1. Selecione as barras.
2. Clique no item: ele vira a ferramenta de componente.
3. Ajuste os parâmetros (mm, chapas e parafusos do catálogo) e clique em **Aplicar**.

Busque por nome, número ou jargão regional ("emenda", "chumbador J", "telha"); **Mostrar
selecionados** mantém os itens que se aplicam à seleção. Os mesmos detalhes são comandos para a CLI
e para agentes:

```bash
stcad apply demo.stcad examples/components.json
```

## Concreto

A aba **Concreto** lança vigas, pilares e **paredes estruturais** (dois cliques na planta) e cria
**sapatas**, **sapatas corridas** e **blocos sobre estacas** sob os pilares ou paredes selecionados.
Todos são verificados nas quatro normas de concreto (solo, flexão, cisalhamento, bielas e tirantes,
carga nas estacas) e entram no quadro de ferros, na lista de materiais e no IFC.

## Propostas

A aba **Propostas** lista as mudanças sugeridas por agentes de IA e mostra cada uma como prévia
"fantasma" no viewport antes de você aplicá-la. Veja [Agentes de IA via MCP](mcp.md).

## Câmera fixa para capturas de tela

`STCAD_VIEW=x,y,z,distancia,yaw,pitch` fixa a câmera ao enquadrar a vista, para capturas de tela
reproduzíveis.
