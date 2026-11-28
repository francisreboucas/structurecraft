# Contribuindo

## Por onde entrar
| Perfil | Onde | Exemplo de primeiro PR |
|---|---|---|
| Engenheiro(a) de aço | `crates/steel-domain` | FLT (NBR 8800 Anexo G), novo template de ligação |
| Engenheiro(a) de concreto | `crates/concrete-domain` | VRd3/estribos, flecha com Branson |
| Normas estrangeiras | novo crate `codes-eurocode3` com `impl DesignCode` | EN 1993-1-1 flexão |
| Tradução | `crates/i18n/locales/*.ftl` | novo idioma (es-ES) |
| CLI/MCP | `crates/cli`, `crates/mcp-server` | `export ifc`, tool `explain_check` |
| Numérico | `crates/analysis-engine` | solver de pórtico 3D |

## Regras para normas (obrigatórias)
1. Cada verificação informa o item da norma em `clause` e usa uma chave i18n `check.*`.
2. Toda simplificação é declarada em `notes` (chave `note.*`), em todos os idiomas.
3. Todo PR inclui teste de benchmark com o valor de referência e a **fonte** (exemplo resolvido, livro, norma).
4. Não copie texto de norma protegida por direitos autorais; cite o item.

## Contratos estáveis (mudança exige RFC em `docs/rfcs/`)
`core_bim::{Element, ElementKind, Op, TxMeta}`, `design_codes::DesignCode`, `app_api::Command` (JSON),
formato `.stcad` (`FORMAT_VERSION` em `core-bim/src/document.rs`) e tools/resources MCP. Campos novos usam `#[serde(default)]`; métodos novos de trait trazem
implementação padrão.

## Antes de abrir PR
```bash
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
cargo run -p cli -- i18n check
```

## Licença das contribuições
O projeto é `GPL-3.0-or-later`. Ao abrir um PR você declara que tem o direito de enviar o código e concorda
que ele seja distribuído sob essa licença (*inbound = outbound*). Assine os commits com `git commit -s`
(Developer Certificate of Origin, <https://developercertificate.org>).

- Dependências novas precisam ser compatíveis com GPLv3 (MIT, Apache-2.0, BSD, MPL-2.0, LGPL… sim;
  licenças proprietárias, "non-commercial" ou GPL-2.0-only não).
- Crates de norma ou catálogo que linkam com o StructureCraft e são distribuídos junto ficam sob a GPL.
  Ferramentas externas que só conversam via CLI/MCP/arquivo `.stcad` não são afetadas.
