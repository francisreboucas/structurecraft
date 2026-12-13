---
title: "Primeiros passos"
---

## Download

Versões prontas do aplicativo desktop e da CLI para Windows, macOS e Linux estão na página de
[Download](/structurecraft/pt-br/docs/download/): descompacte uma e pule para
[Seu primeiro modelo](#seu-primeiro-modelo), usando o `stcad` e o `structurecraft` da pasta.

## Requisitos

Para compilar a partir do código-fonte:


- [Rust](https://rustup.rs) **1.96** ou mais recente.
- Git.

## Instalação a partir do código-fonte

```bash
git clone https://github.com/francisreboucas/structurecraft.git
cd structurecraft
cargo install --path crates/cli        # instala o `stcad`
cargo install --path crates/ui-shell   # instala o `structurecraft` (aplicativo desktop)
```

## Seu primeiro modelo

```bash
stcad new demo --name "Demo"           # cria demo.stcad no workspace brazil
stcad apply demo.stcad examples/mixed-frame.json --intent "Pórtico de exemplo"
stcad --lang pt-BR check demo.stcad --code nbr8800
stcad --lang pt-BR --units mks check demo.stcad --code nbr6118
stcad log demo.stcad                   # quem mudou o quê, e por quê
```

`stcad new` aceita `--workspace brazil | us | eu | in` (veja [Workspaces regionais](/structurecraft/pt-br/docs/workspaces/)).
O `--intent` fica registrado no histórico junto com a alteração.

## Abrir no aplicativo desktop

```bash
structurecraft --lang pt-BR demo.stcad
# ou, sem instalar:
cargo run -p ui-shell --release -- --lang pt-BR demo.stcad
```

Use `--lang pt-BR` na CLI ou no aplicativo para a interface e os relatórios em português.

## Mais exemplos

A pasta `examples/` tem arquivos de comandos que você pode aplicar a um projeto:

| Arquivo | O que cria |
|---|---|
| `mixed-frame.json` | Um pórtico de aço e concreto |
| `components.json` | Contraventamento, tirantes, escada, guarda-corpo e telhas |
| `concrete-foundations.json` | Parede sobre sapata corrida, pilares sobre blocos de estacas |
| `slab-floor.json` | Um pavimento com lajes de concreto |
| `flat-slab.json` | Uma laje lisa |

```bash
stcad apply demo.stcad examples/components.json
stcad analyze demo.stcad
stcad --lang pt-BR report demo.stcad --out demo.html
```
