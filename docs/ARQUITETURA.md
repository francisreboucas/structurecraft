# StructureCraft — Arquitetura

> Software open-source de modelagem BIM, análise e dimensionamento estrutural (aço e concreto) em Rust,
> com UI, CLI e MCP operando sobre o mesmo núcleo.

## 1. Workspace e fluxo de comandos

```
                ┌──────────┐  ┌──────────┐  ┌──────────────┐
                │ ui-shell │  │   cli    │  │  mcp-server  │   adaptadores finos (sem regra de negócio)
                └────┬─────┘  └────┬─────┘  └──────┬───────┘
                     └─────────────┼───────────────┘
                                   ▼
                            ┌─────────────┐   Command (JSON) → plan → validate → preview/proposal
                            │   app-api   │   → policy → commit → journal → Event
                            └──────┬──────┘
          ┌──────────────┬─────────┼──────────────┬────────────────┐
          ▼              ▼         ▼              ▼                ▼
   ┌──────────────┐ ┌─────────┐ ┌─────────────┐ ┌──────────────┐ ┌──────┐
   │ steel-domain │ │concrete-│ │analysis-    │ │ design-codes │ │ i18n │
   │ (NBR 8800…)  │ │domain   │ │engine       │ │ (traits)     │ │      │
   └──────┬───────┘ └────┬────┘ └──────┬──────┘ └──────┬───────┘ └──────┘
          └──────────────┴─────────────┼───────────────┘
                                       ▼
                               ┌──────────────┐
                               │   core-bim   │  entidades, Op reversível, journal, arquivo
                               └──────┬───────┘
                                      ▼
                               ┌──────────────┐
                               │ geom-kernel  │
                               └──────────────┘
```

| Crate | Responsabilidade | Estabilidade do contrato |
|---|---|---|
| `geom-kernel` | Point3/Line3, tolerâncias; Fase 2: sólidos, cortes, snaps | média |
| `core-bim` | `Element`, `Model`, `Op` (diff reversível), `Document` (journal + undo/redo), validação | **alta** (RFC para mudar) |
| `analysis-engine` | derivação físico→analítico, `trait Solver`, resultados com `model_revision` | alta (trait), baixa (solvers) |
| `design-codes` | `trait DesignCode`, `CodeRegistry`, combinações NBR 8681 | **alta** |
| `steel-domain` | perfis, classes de aço, ligações paramétricas, NBR 8800 | baixa (evolui rápido) |
| `concrete-domain` | classes, armaduras tipadas, NBR 6118 | baixa |
| `i18n` | `.ftl` (subconjunto Fluent), `Quantity`, `UnitSystem`, `Formatter` | média |
| `app-api` | `Session`, `Command`, `Policy`, propostas, eventos, relatórios | **alta** (é a API pública) |
| `cli` | binário `scraft` | alta (scripts de usuários) |
| `mcp-server` | JSON-RPC/stdio; tools, resources, prompts | alta (agentes) |
| `ui-shell` | view-models (palette); Fase 2: egui + wgpu | baixa |

**Pipeline de uma mutação** (`app-api::Session`):

1. `Command` (serde, `op` tag) chega de qualquer adaptador.
2. **Plan**: aplicado numa cópia do modelo → `Vec<Op>` com `before/after`. Comandos posteriores do lote enxergam os anteriores (referência por marca "V101").
3. **Validate**: issues antes × depois → `new_errors`.
4. **Policy**: humano executa direto; agente só via `preview` → `Proposal{token}` → `commit_proposal` (se o modo permitir).
5. **Commit**: `Document::commit` checa `base_revision` (concorrência otimista) e cada `Op` checa `before` (compare-and-swap). Tudo ou nada.
6. **Journal** append-only com `author`, `proposed_by`, `origin`, `intent`; undo é transação compensatória.
7. **Event** (`Committed`, `ProposalCreated`, `AnalysisCompleted`, `ReloadedFromDisk`) para UI/MCP.

## 2. Modelo de dados

- **Físico** (`core-bim::Element`): `id: Id(UUID)` estável, `name` (marca), `level`, `material: MaterialRef{family, grade}`,
  `kind: ElementKind` (Member{Beam|Column|Brace, axis, section} | Slab | Footing | Plate | Connection{template, members, params}),
  `ext: BTreeMap<String, Value>` para dados de domínio namespaced (`concrete.reinforcement`).
- **Cargas**: `LoadCase{id, nature}`, `MemberLoad{element, case, q}`; peso próprio automático no caso `G`.
- **Analítico** (derivado, nunca editado à mão): `Node`, `Bar{element, n1, n2, props}`; resultados `MemberResult` por combinação.
- **Rastreabilidade**: `Transaction{meta: TxMeta, ops}`;
  `TxMeta{id, author: Human{user}|Agent{model, session}, proposed_by, origin: Gui|Cli|Mcp|Script, intent, timestamp_ms, base_revision, kind}`.

Decisão-chave: **enum fechado no núcleo + `ext` aberto**. Categorias físicas mudam pouco e precisam de tratamento uniforme
(geometria, IFC, análise); detalhes de domínio mudam muito e não devem forçar releases do núcleo. O custo: `ext` é
fracamente tipado no núcleo — os domínios validam o schema no planejamento (ver `SetExtension`).

Mapeamento IFC (Fase 2): Member→`IfcBeam/IfcColumn/IfcMember`, Slab→`IfcSlab`, Footing→`IfcFooting`, Plate→`IfcPlate`,
Connection→`IfcElementAssembly` + `IfcMechanicalFastener`; armaduras→`IfcReinforcingBar`; modelo analítico→`IfcStructuralAnalysisModel`.
`Id` ↔ `GlobalId` (UUID comprimido) para round-trip.

## 3. CLI e MCP

### CLI `scraft`
```
scraft new <f> --name N [--locale pt-BR]      scraft info|ls|validate|analyze <f>
scraft level add <f> --name --elevation       scraft member add <f> --kind beam --from x,y,z --to x,y,z --material A572-50 --section W250x25.3 [--dry-run]
scraft member set-section <f> V101 W310x32.7  scraft load add <f> --element V101 --case Q --q 5   (kN/m)
scraft apply <f> cmds.json [--dry-run]        scraft check <f> --code nbr8800 [--fail-on-error]   (exit 3 → CI)
scraft log <f>   scraft undo|redo <f>         scraft proposal list|show|apply|reject <f> [token]
scraft catalog   scraft i18n check            scraft mcp <f> --mode read-only|propose|autonomous
Globais: --lang pt-BR|en-US  --units si|mks|imperial  --json
```
Planejado: `export ifc|dxf`, `import ifc`, `bench run`, `script run pipeline.toml`, `diff <rev1> <rev2>`.

### MCP
| Tipo | Nome | Notas |
|---|---|---|
| Tool (RO) | `get_model_summary`, `list_elements`, `list_catalog`, `validate_model`, `list_proposals`, `run_analysis`, `run_design_checks` | `readOnlyHint` |
| Tool | `propose_changes {intent, commands[]}` | dry-run + diff + `new_errors` + token; nunca muta |
| Tool | `commit_proposal {token}` | só em `autonomous`, só a própria proposta, sem novos erros |
| Resource | `structurecraft://model/summary`, `model/elements`, `proposals`, `audit/journal`, `catalog`, `results/analysis`, `results/checks/{code}` | JSON |
| Prompt | `review_structure`, `size_members`, `audit_agent_changes` | fluxos guiados que mandam *propor*, nunca afirmar commit |

Planejado: `export_ifc`, `explain_check` (memorial de cálculo passo a passo), `compare_revisions`, notificações
`resources/updated` quando o modelo muda, transporte Streamable HTTP local para a UI hospedar o servidor.

## 4. Trade-offs reais

**UI ao vivo × servidor MCP.** Duas topologias:
- *(a) Arquivo compartilhado* (MVP, implementado): CLI e MCP são processos separados; concorrência otimista por
  `mtime` + `revision`; o MCP chama `refresh()` antes de cada requisição; propostas ficam em `obra.stcad.proposals.json`.
  Simples e robusto, mas sem notificação instantânea e com granularidade de arquivo.
- *(b) Escritor único* (Fase 2): a UI hospeda a `Session` e expõe MCP via socket local/HTTP. Um único dono do estado,
  eventos em tempo real (o usuário *vê* a proposta do agente como overlay "fantasma" antes de aprovar). Exige UI aberta.
  Recomendação: manter (a) para headless/CI e adotar (b) quando a UI existir — o `app-api` já é o mesmo.

**Segurança de mutação por IA.** O modo é decidido por quem inicia o servidor, nunca pelo agente. Defesa em camadas:
dry-run obrigatório → validação → token amarrado à revisão (proposta obsoleta é recusada) → aprovação humana por padrão →
journal com `proposed_by`. Limites: `clientInfo` é autodeclarado (atribuição, não autenticação); validação de consistência
não detecta *engenharia ruim* (um perfil subdimensionado é válido geometricamente) — por isso o prompt `size_members`
manda reverificar e o padrão é `propose`. Próximos passos: escopo por pavimento/categoria, cota de ops por sessão,
assinatura de propostas.

**Estabilidade de contratos para contribuidores.** Estáveis e versionados: `Command` JSON, `DesignCode`, formato
`.stcad` (`format_version` + migrações), schema MCP. Livres para mudar: solvers, catálogos, UI. Regras: adicionar
métodos de trait com implementação padrão; campos novos com `#[serde(default)]`; quebra só em major + RFC.

**Planejamento por clone do modelo.** O(n) por lote — trivial até dezenas de milhares de elementos; acima disso, trocar
`BTreeMap` por estruturas persistentes (`im`/`rpds`) sem mudar a API.

**Arquivo `.stcad` (RON versionado).** Mesmo padrão do `.ccad` do ConstructCraft: um documento RON
`(format_version, generator, project: (model, journal, undo_stack, redo_stack))`, gravado em arquivo temporário +
rename, com quebras de linha LF em qualquer sistema, tamanho conferido antes de ler (`MAX_FILE_BYTES`) e recusa de
versões mais novas que o build. RON é legível e dá diff limpo no git (enums e structs aparecem como no código); o custo
é ser pior que JSON para outras linguagens lerem — por isso CLI (`--json`) e MCP continuam falando JSON. Para modelos
grandes ou journal longo, Fase 2: journal em arquivo separado append-only e snapshots.

**MCP próprio × SDK.** Implementação mínima (~400 linhas) evita acoplamento a SDK em evolução; trocar por `rmcp` é
mudar só o adaptador.

## 5. Extensibilidade, UX e i18n

- **Normas plugáveis**: `impl DesignCode` + `registry.register(...)`. Toda verificação cita item da norma (`clause`),
  usa chave i18n (`check.*`) e declara hipóteses (`note.*`), que aparecem no relatório. Sem hipótese escondida.
- **Benchmarks**: cada norma traz casos com valores de referência (exemplos resolvidos, livros, normas). Fase 1:
  `benchmarks/<norma>/*.toml` + `scraft bench run` no CI, com tolerância e fonte citada.
- **Catálogos**: hoje em código (ilustrativos); Fase 1: `catalogs/<fabricante>/*.toml` versionados, com fonte.
- **Familiar por design**: command palette com sinônimos regionais ("viga", "pilar", "beam"); vocabulário TQS/CYPE
  (pavimento, lançamento, processar) e Tekla (perfil, componente, ligação); presets de unidades `si`, `mks` (tf, kgf/cm²),
  `imperial`; atalhos configuráveis; todo resultado clicável leva ao elemento; nenhum modal que bloqueie o viewport.
- **Acessibilidade**: contraste AA, navegação total por teclado, cores de status com ícone/texto (daltonismo), escala
  de UI, leitor de tela via AccessKit (integrado ao egui).
- **i18n**: `.ftl` (subconjunto do Fluent, migrável para `fluent-bundle`); `en-US` é referência; teste de paridade e
  `scraft i18n check` no CI; o núcleo é sempre SI e a conversão é feita só na exibição.

## 6. Roadmap

**Fase 1 — Núcleo confiável + automação (MVP técnico)**
- [x] Workspace, `core-bim` com Op/journal/undo, `app-api`, CLI, MCP stdio, i18n pt-BR/en-US
- [x] NBR 8800 / NBR 6118 (subconjunto), combinações NBR 8681, solver didático
- [ ] Solver de pórtico espacial 3D (rigidez direta, esparso: `faer`), apoios, liberações, cargas nodais/vento
- [ ] Benchmarks versionados + `scraft bench`; CI (fmt, clippy, test, i18n check)
- [ ] Catálogos em TOML (Gerdau/AISC), schemas JSON gerados (`schemars`) para `Command`
- [ ] Exportação IFC4 (física) e DXF (planta/elevação)

**Fase 2 — UI e fluxos de produto**
- [ ] `ui-shell` egui+wgpu: viewport 3D, planta por pavimento, palette, propriedades, overlay de propostas de IA
- [ ] Topologia de escritor único (UI hospeda MCP); notificações `resources/updated`
- [ ] Concreto: pavimentos, grelha de lajes, pilares com 2ª ordem, detalhamento de armaduras
- [ ] Aço: FLT/FLM/FLA, flexo-compressão, ligações (aleta, chapa de topo, placa de base) com verificação
- [ ] Importação IFC; formato de container; Eurocódigo/AISC como plugins externos

**Fase 3 — Produção**
- [ ] Detalhamento e pranchas (aço: peças/montagem; concreto: armação), listas de material
- [ ] Lajes/cascas por elementos finitos, fundações, estruturas mistas
- [ ] Memorial de cálculo rastreável; colaboração multiusuário sobre o journal
