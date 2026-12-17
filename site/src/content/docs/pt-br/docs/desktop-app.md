---
title: "Aplicativo desktop"
---

```bash
structurecraft --lang pt-BR demo.stcad
```

O aplicativo abre o projeto num viewport 3D com a árvore do modelo, o painel de propriedades e
painéis de verificações, análise, problemas e histórico. Para projetos novos, o diálogo de novo projeto
pergunta qual [workspace regional](/structurecraft/pt-br/docs/workspaces/) usar.

## Início

Sem projeto aberto, o aplicativo mostra a tela **Início** (também por cima de um projeto: Arquivo ›
Início ou Ctrl+Shift+H; Esc volta). A linha **Começar** cria um projeto em branco, parte de um
**modelo do escritório** (cada `.stcad` da pasta definida em Preferências › Arquivos: o projeto novo
herda a região, os tipos de barra, os casos de carga e as combinações, sem a geometria;
`stcad new --template` faz o mesmo) ou abre um dos **exemplos** como projeto não salvo. Os **projetos
recentes** mostram uma miniatura, a região e as unidades, se as verificações passam (com a maior taxa)
ou quantos elementos reprovam, as propostas do agente pendentes e *alterado fora do app* quando a CLI
ou um agente gravou o arquivo depois da última abertura. Fixe um projeto para mantê-lo no topo;
digite para buscar; setas e Enter abrem; Delete tira da lista (não apaga o arquivo); um arquivo
ausente oferece Localizar…. Em Preferências › Arquivos dá para reabrir o último projeto ao iniciar.

## A edificação

A aba **Modelo** começa com **Nova edificação**. O assistente pede, página a página, os dados do
projeto (cliente, endereço, responsável técnico e ART), o sistema estrutural (concreto, aço, misto ou
partes em aço e em concreto; uso; estabilidade em X e em Y), as classes de material com que os novos
elementos são lançados, durabilidade e incêndio (CAA, corrosividade, proteção, TRRF), vento, zona
sísmica e temperatura, os critérios de projeto (flechas, deslocamento horizontal, frequência dos
pisos, ligação padrão das vigas de aço) e, no aço, os limites de fabricação; a última página cria os
eixos e os pavimentos (térreo, pavimentos tipo e cobertura). **Criar edificação** faz tudo num passo
(um só desfazer). Depois o botão vira **Editar edificação** e mostra as mesmas páginas; eixos e
pavimentos são editados em **Eixos** e **Pavimentos**. O relatório imprime estes dados, os elementos
de concreto sem classe de agressividade própria adotam a da edificação e as vigas de aço são
verificadas com a sua flecha limite de piso. Pela linha de comando: `stcad building demo.stcad --init
--set '{"system": {"material": "steel"}}'`. Veja a [RFC 0013](/structurecraft/docs/ref/rfcs/0013-building-settings/).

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

## Pranchas

**Exibir → Pranchas** cria uma prancha em branco ou gera um conjunto com as plantas, elevações e
tabelas do projeto. Com uma prancha aberta, a aba **Prancha** coloca vistas, detalhes, tabelas, notas
e imagens; plantas, elevações e elementos também podem ser arrastados do navegador. Arraste para mover
(Alt desliga o encaixe), clique duas vezes para abrir o desenho, Delete para retirar. **Carimbos** lista
os do projeto, as imagens e as variáveis próprias. **Exportar** grava PDF ou DXF e mostra antes o que
está errado em cada prancha.

## Propostas

A aba **Propostas** lista as mudanças sugeridas por agentes de IA e mostra cada uma como prévia
"fantasma" no viewport antes de você aplicá-la. Veja [Agentes de IA via MCP](/structurecraft/pt-br/docs/mcp/).

## Câmera fixa para capturas de tela

`STCAD_VIEW=x,y,z,distancia,yaw,pitch` fixa a câmera ao enquadrar a vista, para capturas de tela
reproduzíveis.
