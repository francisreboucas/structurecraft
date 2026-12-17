// Text of the landing page, in the site's two languages. Paths are relative to the site's base.
export type Lang = "en" | "pt-BR";

/// The release the download links point at: change it when a new version is published.
export const release = "v0.3.0";
export const repo = "https://github.com/francisreboucas/structurecraft";

export const shots = {
  building3d: "screenshots/concrete-building-3d.png",
  utilization: "screenshots/concrete-building-utilization.png",
  plan: "screenshots/concrete-building-plan.png",
  stairs: "screenshots/concrete-building-stairs.png",
  steel3d: "screenshots/steel-building-3d.png",
  bracing: "screenshots/steel-building-bracing-stair.png",
  record: "screenshots/calculation-record.png",
  combos: "screenshots/components-and-combinations.png",
  levels: "screenshots/levels-dialog.png",
  grid: "screenshots/grid-dialog.png",
  settlement: "screenshots/support-displacement.png",
  sheet: "screenshots/drawing-sheet.png",
  moments: "screenshots/moment-diagram.png",
  checks: "screenshots/checks-table.png",
  failed: "screenshots/failed-checks.png",
  truss: "screenshots/truss-wizard.png",
} as const;

type Shot = keyof typeof shots;

/// Screenshots of 0.2.0, in another size than the rest.
const older: Shot[] = ["steel3d", "bracing", "record", "combos", "settlement"];

/// The pixel size of a screenshot, so that the page does not move while it loads.
export const size = (shot: Shot) =>
  older.includes(shot) ? { width: 1720, height: 696 } : { width: 1920, height: 1032 };

interface Strings {
  tag: string;
  warning: string;
  heroAlt: string;
  heroCaption: string;
  stats: [string, string][];
  stepsLabel: string;
  stepsTitle: string;
  stepsSub: string;
  steps: { title: string; text: string; shot: Shot; alt: string; code: string }[];
  codesLabel: string;
  codesTitle: string;
  codesSub: string;
  codesHead: string[];
  codesRows: string[][];
  scopeTitle: string;
  scope: { title: string; text: string }[];
  agentsLabel: string;
  agentsTitle: string;
  agentsText: string;
  agentsLink: string;
  galleryLabel: string;
  galleryTitle: string;
  gallery: { shot: Shot; alt: string; caption: string }[];
  startLabel: string;
  startTitle: string;
  startText: string;
  startLink: string;
  download: string;
  startCode: string;
  footProject: string;
  footSource: string;
  footAuthors: string;
  license: string;
  contributing: string;
  docs: string;
}

const en: Strings = {
  tag: `${release.slice(0, 4)} · Open source · Rust · GPL-3.0`,
  warning:
    "<strong>Early stage.</strong> Design-code checks are subsets with declared assumptions, and some catalogs are still illustrative. <strong>Do not use it for real projects.</strong>",
  heroAlt:
    "A four-storey reinforced concrete building in the 3D view, with U-shaped stairs and a water tank over the stairwell",
  heroCaption:
    "Four-storey reinforced concrete building with concrete stairs and a water tank, modelled from a script.",
  stats: [
    ["3580", "NBR 6118 checks, all passing, on the building above"],
    ["313", "reinforced concrete elements in that building"],
    ["8", "design codes: steel and concrete"],
    ["4", "regional workspaces: BR, US, EU, IN"],
  ],
  stepsLabel: "How it works",
  stepsTitle: "Model, check, read the record",
  stepsSub:
    "Every change is a JSON command that is planned, validated and recorded in the project's journal, whether it comes from the app, the CLI or an agent. The three steps below look the same from each of them.",
  steps: [
    {
      title: "Model",
      text: "Grid, levels, members, slabs, walls and foundations, plus components that expand into ordinary elements: stairs, water tanks, bracing, connections.",
      shot: "grid",
      alt: "Grid dialog typed as spacings",
      code: 'stcad new demo --name "Demo"\nstcad apply demo.stcad examples/mixed-frame.json',
    },
    {
      title: "Analyse and check",
      text: "A 3D frame solver with the region's combinations, then each element against its code. Colour the model by utilization and see the worst check of every element.",
      shot: "utilization",
      alt: "Concrete building coloured by utilization ratio",
      code: "stcad analyze demo.stcad\nstcad check demo.stcad --code nbr8800",
    },
    {
      title: "Read the record",
      text: "Each check opens its calculation record: the formulas, the values used and the code clause, so that a result can be reviewed and not just trusted.",
      shot: "record",
      alt: "Calculation record of a steel column",
      code: "stcad check demo.stcad --code nbr8800 --explain V1\nstcad report demo.stcad --out report.html",
    },
  ],
  codesLabel: "Regional workspaces",
  codesTitle: "Engineering is regulated locally",
  codesSub:
    "A project lives in a workspace that bundles its region's codes, combinations, units, materials, sections and mark conventions. A check against another region's code is refused instead of silently mixing standards.",
  codesHead: ["Workspace", "Combinations", "Steel", "Concrete", "Units and catalog"],
  codesRows: [
    ["<code>brazil</code> Brazil", "NBR 8681:2025", "NBR 8800", "NBR 6118", "SI (MKS available), W shapes, marks V/P"],
    ["<code>us</code> United States", "ASCE 7 (LRFD)", "AISC 360-22", "ACI 318-19", "US customary, W shapes, A992"],
    ["<code>eu</code> Europe", "EN 1990 (6.10)", "EN 1993-1-1", "EN 1992-1-1", "SI, IPE/HEA, S235–S355, C30/37"],
    ["<code>in</code> India", "IS 875 / IS 456", "IS 800:2007", "IS 456:2000", "SI, ISMB/W shapes, E250/E350, M20–M40"],
  ],
  scopeTitle: "What is in the box",
  scope: [
    { title: "Steel", text: "Members and connections: shear tabs, end plates, base plates, splices, gussets, rod ends." },
    { title: "Concrete", text: "Beams, columns, slabs, walls, stairs, footings, strip footings and pile caps, with automatic reinforcement and bar schedules." },
    { title: "Analysis", text: "Releases, elastic supports, temperature and settlements; slabs by the grillage analogy." },
    { title: "Exchange", text: "IFC4 import and export, DXF plans and details, HTML reports and bills of materials." },
    { title: "Journal", text: "Who changed what and why; undo, redo, and merging two copies of a project." },
    { title: "Two languages", text: "Interface and reports in English and Brazilian Portuguese; SI, MKS and US units." },
  ],
  agentsLabel: "AI agents",
  agentsTitle: "Agents propose, you decide",
  agentsText:
    "An agent connected through MCP reads the model, runs analyses and checks, and proposes changes. In <code>propose</code> mode it never edits the model: each proposal waits next to the project, with its diff and validation, until you apply it in the app's Proposals tab or from the CLI.",
  agentsLink: "MCP guide",
  galleryLabel: "Screenshots",
  galleryTitle: "The desktop app",
  gallery: [
    { shot: "plan", alt: "Roof plan with grid, beams, slabs and dimensions", caption: "Plan of a level: grid, marks, slab thicknesses and dimensions that follow the model." },
    { shot: "sheet", alt: "A1 sheet with the reinforcement details of beams", caption: "Drawing sheets with a title block, exported to PDF and DXF (RFC 0017)." },
    { shot: "moments", alt: "Elevation of a frame with its bending moment diagram", caption: "Ultimate bending moments on the frame of a grid line." },
    { shot: "checks", alt: "Plan coloured by utilization over the table of checks", caption: "The checks of every element, worst first; a click opens the calculation record." },
    { shot: "failed", alt: "Table of checks filtered to the failed ones, with their count in the status bar", caption: "Where failed checks show: the count in the status bar, and the table filtered to them with demand, capacity and clause." },
    { shot: "stairs", alt: "The stairwell with U-shaped concrete stairs", caption: "Concrete stairs analysed with the frame as one-way slab strips (RFC 0012)." },
    { shot: "steel3d", alt: "Steel building with loads, connections and footings", caption: "A steel building with its loads, bolted connections, base plates and footings." },
    { shot: "bracing", alt: "Steel frame with X bracing, a steel stair and guardrails", caption: "X bracing, a steel stair and guardrails from the components panel." },
    { shot: "combos", alt: "Load combination settings and the components panel", caption: "NBR 8681 combination settings and the catalog of steel details." },
    { shot: "levels", alt: "Levels dialog with elevations and storey heights", caption: "Levels and storey heights; the model follows when one moves." },
    { shot: "settlement", alt: "Support displacement dialog", caption: "Support settlements and rotations as load cases." },
    { shot: "truss", alt: "Truss wizard with a Pratt truss", caption: "The truss wizard: parallel, gable and mono-pitch chords with four web patterns." },
  ],
  startLabel: "Quick start",
  startTitle: "From clone to checked frame",
  startText:
    "Install from source with Cargo (Rust 1.96 or later), create a project, apply the example frame, run the checks and open it in the app.",
  startLink: "Getting started",
  download: `Or download ${release} for Windows, macOS or Linux`,
  startCode:
    'git clone https://github.com/francisreboucas/structurecraft.git\ncd structurecraft\ncargo install --path crates/cli\ncargo install --path crates/ui-shell\n\nstcad new demo --name "Demo"\nstcad apply demo.stcad examples/mixed-frame.json\nstcad check demo.stcad --code nbr8800\nstructurecraft demo.stcad',
  footProject: "Project",
  footSource: "Source",
  footAuthors: "Authors",
  license: "free software under {link}, without any warranty.",
  contributing: "Contributing",
  docs: "Documentation",
};

const pt: Strings = {
  tag: `${release.slice(0, 4)} · Código aberto · Rust · GPL-3.0`,
  warning:
    "<strong>Estágio inicial.</strong> As verificações de norma são subconjuntos com hipóteses declaradas e alguns catálogos ainda são ilustrativos. <strong>Não use em projeto real.</strong>",
  heroAlt:
    "Edifício de concreto armado de 4 pavimentos na vista 3D, com escadas em U e reservatório sobre a caixa de escada",
  heroCaption:
    "Edifício de concreto armado de 4 pavimentos com escadas de concreto e reservatório, modelado a partir de um script.",
  stats: [
    ["3580", "verificações da NBR 6118, todas aprovadas, no edifício acima"],
    ["313", "elementos de concreto armado nesse edifício"],
    ["8", "normas de dimensionamento: aço e concreto"],
    ["4", "workspaces regionais: BR, EUA, UE, Índia"],
  ],
  stepsLabel: "Como funciona",
  stepsTitle: "Modelar, verificar, ler a memória",
  stepsSub:
    "Toda alteração é um comando JSON planejado, validado e registrado no histórico do projeto, venha do aplicativo, da CLI ou de um agente. Os três passos abaixo são os mesmos em qualquer um deles.",
  steps: [
    {
      title: "Modelar",
      text: "Eixos, pavimentos, barras, lajes, paredes e fundações, além de componentes que viram elementos comuns: escadas, reservatórios, contraventamentos, ligações.",
      shot: "grid",
      alt: "Diálogo de eixos digitados como espaçamentos",
      code: 'stcad new demo --name "Demo"\nstcad apply demo.stcad examples/mixed-frame.json',
    },
    {
      title: "Analisar e verificar",
      text: "Pórtico 3D com as combinações da região e depois cada elemento contra a sua norma. Pinte o modelo pela taxa de utilização e veja a pior verificação de cada elemento.",
      shot: "utilization",
      alt: "Edifício de concreto colorido pela taxa de utilização",
      code: "stcad analyze demo.stcad\nstcad --lang pt-BR check demo.stcad --code nbr8800",
    },
    {
      title: "Ler a memória de cálculo",
      text: "Cada verificação abre a sua memória de cálculo: as fórmulas, os valores usados e o item da norma, para que o resultado possa ser revisado e não apenas aceito.",
      shot: "record",
      alt: "Memória de cálculo de um pilar metálico",
      code: "stcad --lang pt-BR check demo.stcad --code nbr8800 --explain V1\nstcad --lang pt-BR report demo.stcad --out memorial.html",
    },
  ],
  codesLabel: "Workspaces regionais",
  codesTitle: "Engenharia estrutural é regulada localmente",
  codesSub:
    "Cada projeto vive num workspace que reúne as normas, combinações, unidades, materiais, perfis e convenções de marcação da região. Uma verificação com a norma de outra região é recusada em vez de misturar normas em silêncio.",
  codesHead: ["Workspace", "Combinações", "Aço", "Concreto", "Unidades e catálogo"],
  codesRows: [
    ["<code>brazil</code> Brasil", "NBR 8681:2025", "NBR 8800", "NBR 6118", "SI (MKS disponível), perfis W, marcas V/P"],
    ["<code>us</code> Estados Unidos", "ASCE 7 (LRFD)", "AISC 360-22", "ACI 318-19", "Unidades americanas, perfis W, A992"],
    ["<code>eu</code> Europa", "EN 1990 (6.10)", "EN 1993-1-1", "EN 1992-1-1", "SI, IPE/HEA, S235–S355, C30/37"],
    ["<code>in</code> Índia", "IS 875 / IS 456", "IS 800:2007", "IS 456:2000", "SI, perfis ISMB/W, E250/E350, M20–M40"],
  ],
  scopeTitle: "O que já vem pronto",
  scope: [
    { title: "Aço", text: "Barras e ligações: chapas de cisalhamento, chapas de topo, chapas de base, emendas, gussets, tirantes." },
    { title: "Concreto", text: "Vigas, pilares, lajes, paredes, escadas, sapatas, sapatas corridas e blocos sobre estacas, com armadura automática e quadro de ferros." },
    { title: "Análise", text: "Liberações, apoios elásticos, temperatura e recalques; lajes por analogia de grelha." },
    { title: "Intercâmbio", text: "Importação e exportação IFC4, plantas e detalhes em DXF, memorial em HTML e lista de materiais." },
    { title: "Histórico", text: "Quem mudou o quê, e por quê; desfazer, refazer e mesclar duas cópias de um projeto." },
    { title: "Dois idiomas", text: "Interface e relatórios em português e inglês; unidades SI, MKS e americanas." },
  ],
  agentsLabel: "Agentes de IA",
  agentsTitle: "O agente propõe, você decide",
  agentsText:
    "Um agente conectado via MCP lê o modelo, roda análises e verificações e propõe mudanças. No modo <code>propose</code> ele nunca altera o modelo: cada proposta fica ao lado do projeto, com o diff e a validação, até você aplicá-la na aba Propostas do aplicativo ou pela CLI.",
  agentsLink: "Guia do MCP",
  galleryLabel: "Capturas de tela",
  galleryTitle: "O aplicativo desktop",
  gallery: [
    { shot: "plan", alt: "Planta da cobertura com eixos, vigas, lajes e cotas", caption: "Planta de um pavimento: eixos, marcas, espessuras das lajes e cotas que acompanham o modelo." },
    { shot: "sheet", alt: "Prancha A1 com a armação das vigas", caption: "Pranchas com carimbo, exportadas em PDF e DXF (RFC 0017)." },
    { shot: "moments", alt: "Elevação de um pórtico com o diagrama de momentos fletores", caption: "Momentos fletores últimos no pórtico de um eixo." },
    { shot: "checks", alt: "Planta colorida pela taxa de utilização sobre a tabela de verificações", caption: "As verificações de todos os elementos, a pior primeiro; um clique abre a memória de cálculo." },
    { shot: "failed", alt: "Tabela de verificações filtrada nas reprovadas, com a contagem na barra de status", caption: "Onde aparecem as reprovações: a contagem na barra de status e a tabela filtrada, com solicitante, resistente e item da norma." },
    { shot: "stairs", alt: "A caixa de escada com escadas de concreto em U", caption: "Escadas de concreto analisadas com o pórtico como faixas de laje armada em uma direção (RFC 0012)." },
    { shot: "steel3d", alt: "Edifício metálico com cargas, ligações e sapatas", caption: "Um edifício metálico com cargas, ligações parafusadas, chapas de base e sapatas." },
    { shot: "bracing", alt: "Pórtico metálico com contraventamento em X, escada metálica e guarda-corpos", caption: "Contraventamento em X, escada metálica e guarda-corpos do painel de componentes." },
    { shot: "combos", alt: "Configuração das combinações e o painel de componentes", caption: "Configuração das combinações da NBR 8681 e o catálogo de detalhes metálicos." },
    { shot: "levels", alt: "Diálogo de pavimentos com cotas e alturas", caption: "Pavimentos e pés-direitos; o modelo acompanha quando um deles se move." },
    { shot: "settlement", alt: "Diálogo de deslocamento de apoio", caption: "Recalques e rotações de apoio como casos de carga." },
    { shot: "truss", alt: "Assistente de treliça com uma treliça Pratt", caption: "O assistente de treliças: banzos paralelos, duas águas e uma água, com quatro tipos de alma." },
  ],
  startLabel: "Início rápido",
  startTitle: "Do clone ao pórtico verificado",
  startText:
    "Instale a partir do código-fonte com o Cargo (Rust 1.96 ou mais recente), crie um projeto, aplique o pórtico de exemplo, rode as verificações e abra no aplicativo.",
  startLink: "Primeiros passos",
  download: `Ou baixe a ${release} para Windows, macOS ou Linux`,
  startCode:
    'git clone https://github.com/francisreboucas/structurecraft.git\ncd structurecraft\ncargo install --path crates/cli\ncargo install --path crates/ui-shell\n\nstcad new demo --name "Demo"\nstcad apply demo.stcad examples/mixed-frame.json\nstcad --lang pt-BR check demo.stcad --code nbr8800\nstructurecraft --lang pt-BR demo.stcad',
  footProject: "Projeto",
  footSource: "Código",
  footAuthors: "Autores",
  license: "software livre sob a {link}, sem nenhuma garantia.",
  contributing: "Como contribuir",
  docs: "Documentação",
};

export function strings(lang: string): Strings {
  return lang === "pt-BR" ? pt : en;
}
