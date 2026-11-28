# StructureCraft: UI/UX study of structural BIM and analysis/design software

> Status: research note, November 2026. Input to the design of the `ui-shell` crate (ribbon, viewport,
> panels, palette). It does not change any contract.
>
> Scope: Tekla Structures, Revit (structure), Advance Steel, Bentley ProStructures / OpenBuildings, TQS,
> CYPECAD, AltoQi Eberick, CSI ETABS / SAP2000, Autodesk Robot Structural Analysis, SCIA Engineer,
> Dlubal RFEM 6, and briefly IDEA StatiCa and Allplan.

## 0. How to read this document

Every claim is tagged with the kind of evidence behind it:

| Tag | Meaning |
|---|---|
| **[D]** | Documented: vendor help, release notes or official manuals (URL given). |
| **[U]** | User report: forum posts, academic comparisons, tutorials (URL given). Anecdotal, sometimes dated. |
| **[A]** | Author's assessment: well-known behavior from general practice, or an opinion. Not verified against a source for this study; treat it as a hypothesis to check. |

The point of this study is to adopt **principles**, not looks. StructureCraft must not copy any proprietary
icon, product-specific name for a tool (e.g. "Quick Launch", "Spotlight", "Marking menu"), layout trade dress or
wording. Where a product inspires a feature, the feature below is described in generic terms.

Constraints that shape every recommendation (from `docs/ARCHITECTURE.md` and `crates/ui-shell/src/app.rs`):

- egui/eframe immediate-mode UI; the viewport is drawn with the egui `Painter`.
- Every model change is a serde `Command` that goes through plan → validate → policy → commit → journal.
  The UI is a thin adapter; it may hold **view state** (selection, camera, visibility, active level), but must never
  mutate the model directly.
- An agent can only propose; proposals are previewed as a ghost and applied or rejected by a human.
- Results are tagged with `model_revision`, so the UI can know when they are stale.
- pt-BR and en-US; unit presets SI, MKS (tf), imperial.

---

## 1. Product reviews

### 1.1 Tekla Structures (Trimble)

Detailing-grade 3D BIM for steel and precast/cast-in-place concrete. The reference for "model everything, then
produce drawings and fabrication data".

**Strengths**

- **Grids as typed text.** Grids are created from coordinate strings with repeat syntax (e.g. `0 4*6000 4500`) and
  labels per direction; views can be created along every grid line automatically. [A] (long-standing, in every
  Tekla basic course; not re-verified for 2026)
- **Selection switches and filters.** A toolbar of switches decides which object types a click or box can select,
  plus named selection filters. Switches can be toggled by typing their name in the command search; Ctrl+click
  toggles one switch at a time. [D] https://support.tekla.com/doc/tekla-structures/2025/gen_select_switches
- **Command search that also drives toggles.** The search box finds commands, dialogs, toolbars *and* switches
  ("type a switch name and pick it"). [D] same page; [D] Get familiar 2026:
  https://support.tekla.com/dist/sxf/document/TS_GEF_2026_en_Get_familiar_with_Tekla_Structures_0.pdf
- **Contextual toolbar** near the selected object for the few most-used properties (profile, material, name), with
  Tab navigation between fields, plus a full **property pane** with search inside it.
  [D] https://support.tekla.com/doc/tekla-structures/2021/gen_contextual_toolbar ;
  [D] https://support.tekla.com/dist/sxf/document/TS_GES_2025_en_Get_familiar_with_Tekla_Structures.pdf
- **Organizer / object browser**: rule-based categories (filters that update automatically when the model changes),
  property templates, quantities and reports from the current selection; categories can define building
  locations. [D] https://support.tekla.com/doc/tekla-structures/2026/mod_organizer
- **Collaboration**: model sharing and Trimble Connect; property sets synced from Connect usable in filters, reports
  and templates (2026). [D] https://support.tekla.com/fi/doc/tekla-structures/2026/rel_cover

**Weaknesses**

- **Steep learning curve**; the number of switches, filters, representation settings and snap modes means that
  "why can't I select that?" is a classic beginner problem. [A]
- **Ribbon customizations do not follow upgrades**: admins must compare and merge customized ribbons by hand when a
  new version moves commands. [D] https://support.tekla.com/doc/tekla-structures/2025/admin_rel_ribbon_updates
- Analysis is not the core: structural analysis/design lives mostly in the separate Tekla Structural Designer,
  linked through integrators. [A]
- Property dialogs with many tabs and "modify/apply/OK" semantics (apply-to-selection vs apply-to-new) confuse new
  users. [A]

### 1.2 Revit (structure)

Multi-discipline BIM authoring; the structural toolset models physical members on levels and grids; analysis is
delegated (Robot, cloud analysis, third-party links).

**Strengths**

- **Datums first**: levels and grids are first-class objects; every level gets a structural plan view; elevations and
  sections are live views. [A]
- **Grid-driven placement**: columns can be placed "at grid intersections" for a whole selection of grids; beams can
  be placed "on grids". [A] (standard tool in the Structure tab)
- **Contextual ribbon tab** appears for the current selection ("Modify | <category>") with only relevant tools;
  an **options bar** carries the parameters of the running tool (level, height, chain on/off). [A]
- **Properties palette** with type selector and instance parameters; multi-selection shows shared parameters and
  `<varies>` for differing values; the **Filter** dialog splits a mixed selection by category; "Select all
  instances" (visible in view / in project). [A]
- **View templates** standardize visibility, scale and detail per view type. [A]
- Worksharing (central model, worksets) is mature. [A]

**Weaknesses**

- **Analytical model rework (2023+)**: the analytical model became independent from the physical one and is generated
  through an automation (Dynamo-based) step. Autodesk's own support article acknowledges incorrect/unaligned output
  needing manual correction; users called it a step backwards.
  [D] https://help.autodesk.com/cloudhelp/2023/ENU/Revit-Analyze/files/GUID-A23F0F2D-C5D4-426A-8130-5F491B0D7C6C.htm ;
  [D] https://autodesk.com/support/technical/article/caas/sfdcarticles/sfdcarticles/Incorrect-analytical-model-produced-by-Model-Automation-in-Revit-2023.html ;
  [U] https://forums.autodesk.com/t5/revit-structure-forum/revit-2023-bad-physical-to-analytical-model-conversion-via/td-p/11654468
- Round-trip to an analysis program loses information and needs re-mapping of sections/loads. [A]
- Hidden view state ("view range", visibility overrides, phase filters) makes objects "disappear". [A]
- Warning dialogs accumulate in large models and are routinely ignored. [A]
- Load input and result display inside Revit are minimal for an engineer. [A]

### 1.3 Advance Steel (Autodesk)

AutoCAD-based steel detailing (connections, shop drawings, NC).

**Strengths**

- Inherits AutoCAD's **command line**, object snaps, UCS and keyboard culture: very fast for CAD users. [A]
- Large library of parametric connections with a property dialog and live update. [A]
- Model browser and numbering/drawing manager for fabrication. [A]

**Weaknesses**

- Property dialogs are large, modal-feeling, with many tabs; finding the right one requires memorization. [A]
- UI mixes AutoCAD idioms and steel-specific palettes; two mental models. [A]
- No structural analysis/design; integration via Revit/Robot links. [A]
- Note: an Autodesk "What's new 2027" page describes a refreshed ribbon with contextual tabs and a classic fallback,
  but its URL path ("ASBD") suggests it may belong to a different product; **unverified for Advance Steel**.
  https://help.autodesk.com/cloudhelp/ENU/ASBD-WhatsNew/files/new_features/2027.0_ui.html

### 1.4 Bentley ProStructures / OpenBuildings Designer

MicroStation-based steel and concrete modeling, now integrated as tools in OpenBuildings.

**Strengths**

- **Tool settings window**: every tool opens a small non-modal settings panel with its parameters while the tool
  runs; ribbon **search** finds tools across tabs and workflows.
  [D] https://docs.bentley.com/LiveContent/web/ProStructures%20Help-v9/en/GUID-C0344A8E-7993-44CF-9B0F-4A88D0AAD3FB.html
- **Workflows**: ribbon sets per discipline (structural ribbon holds member placement, truss/joist/girder
  automation). [D] https://DOCS.BENTLEY.COM/LiveContent/web/OpenBuildings%20StationDesigner%20Help-v3/en/GUID-F0131BFE-8936-2A20-36EC-BFA2538179CD.html
- Strong in multi-discipline, large-project and infrastructure contexts. [A]

**Weaknesses**

- Tools moved/removed between updates; users had to re-add modify tools via ribbon customization.
  [U] https://communities.bentley.com/products/building/building_analysis___design/w/building_analysis_and_design__wiki/57254/how-to-add-the-prostructures-modify-tools-to-the-structural-ribbon
- Legacy vs new structural modes require an upgrade utility for existing models.
  [D] https://DOCS.BENTLEY.COM/LiveContent/web/OpenBuildings%20StationDesigner%20Help-v5/en/StructuralElementUpgradeUtility.html
- MicroStation's configuration (worksets, levels-as-layers, element templates) is heavy for small offices. [A]

### 1.5 TQS (Brazil)

Integrated reinforced/prestressed concrete building system, NBR-native, dominant in large Brazilian offices.

**Strengths**

- **Floor-by-floor (pavimento) workflow** in a 2D structural modeler, with the architectural drawing as a grey
  reference underlay. [U] https://studylib.net/doc/26146584/pdfcoffee.com-apostila-de-tqs-12-pdf-free
- **"Current data" panel** holds the parameters for the next element to insert (section, load, stiffness options)
  and doubles as an insert button. [D] https://docs.tqs.com.br/Docs/PrintAllReport/3779
- **Slab detection**: the modeler recognizes closed contours formed by beam and column faces and marks where slabs
  can be inserted. [D] same doc.
- Deep NBR coverage, detailing and drawings are the product's core value; continuous releases (V26 in 2026, V27
  focusing on editing). [D] https://dl.tqs.com.br/tqs-news/JornalTQS_56.pdf

**Weaknesses**

- Many separate editors/programs behind a manager window; the user has to know which editor owns which data. [A]
- Mostly 2D-first interaction; 3D is a viewer rather than the main modeling space. [A]
- Learning curve and price oriented to specialized offices. [A]

### 1.6 CYPECAD (CYPE)

RC/steel building analysis and design, strong in Spain, Portugal and Latin America; Open BIM via BIMserver.center.

**Strengths**

- **Floor groups**: identical floors are grouped so one input serves many storeys; work starts with the typical
  floor. [U] https://es.scribd.com/document/723344443/E2-Tutorial-CYPECAD
- **Templates from DXF/DWG** per floor, aligned to a common reference point; input by coordinates or graphically.
  [U] https://es.scribd.com/document/529490528/CYPECAD
- **Open BIM**: the architectural IFC is an *updatable template*; changes in architecture can update floors, slab
  outlines and column outlines. [D] https://info.cype.com/en/new-feature/integration-of-cypecad-in-the-open-bim-workflow/
- Academic comparison credits its **dynamism in structural input** and cost.
  [U] https://repositorio.ufpb.br/jspui/bitstream/123456789/35887/1/Compara%c3%a7%c3%a3o%20de%20programas%20computacionais%20de%20c%c3%a1lculo%20estrutural%20para%20dimensionamento%20de%20estruturas%20de%20concreto%20armado%20reticuladas.pdf
- Element editors (beam editor, column editor) show checks and reinforcement together, with failing items in red. [A]

**Weaknesses**

- Dialog-heavy, legacy Windows look; many modal editors. [A]
- Limited freedom outside building typologies (irregular 3D frames go to a separate program). [A]
- Model locked into its own logic; IFC export is the escape hatch. [A]

### 1.7 AltoQi Eberick (Brazil)

RC building design for small and medium offices, NBR 6118; ~12k active users (2026).
[D] https://jornaldebrasilia.com.br/blogs-e-colunas/analice-nicolau/plataforma-eberick-da-altoqi-celebra-trinta-anos-de-engenharia-estrutural/

**Strengths**

- **Guided sequence**: columns → beams → 3D frame check → foundations → process → slabs; every element belongs to a
  floor. [U] https://gebim.paginas.ufsc.br/files/2021/03/Curso-Eberick-e-QiBuilder-B%C3%A1sico.pdf
- **Architecture-driven**: importing the architectural BIM model identifies floors automatically and generates the
  reference plans; elements are drawn directly on the architectural plan. [U] same source.
- Validation is code-aware (e.g. columns below NBR minimum section can be drawn but block processing).
  [U] https://pt.scribd.com/document/640805749/Untitled
- Approachable for small offices; Portuguese-native UI and terminology. [A]

**Weaknesses**

- "Draw now, fail at processing" can produce late surprises; errors surface after a long process step. [U]/[A]
- Constrained to typical RC buildings; little freedom for steel or irregular geometry. [A]

### 1.8 CSI ETABS / SAP2000

ETABS: building-focused analysis/design. SAP2000: general-purpose. Same UI family.

**Strengths**

- **Story-based plan views** with a **"Similar stories / All stories"** selector in the status bar: drawing in one
  plan replicates the object on the similar stories. Does not apply in elevation/3D views.
  [D] https://docs.csiamerica.com/help-files/etabs/Menus/Draw/Drawing_Beam_Column_Brace_Objects.htm
- **Quick-draw tools**: click inside a grid bay to place a beam, click (or window) grid intersections to place
  columns, one click to fill a bay with secondary beams; elements are split at visible grid intersections.
  [D] same page; [D] https://docs.csiamerica.com/help-files/safe/Menus/Draw/Quick_Draw_Beams_Lines.htm ;
  [U] https://www.slideshare.net/slideshow/tips-for-developing-models-and-sap2000-and-etabspdf/257835921
- **Grid data as a spreadsheet** (ordinates, labels, bubble location, visibility). [A]
- **Interactive database editing**: every model datum is a table that can be edited (or exported to Excel and back).
  [D] https://docs.csiamerica.com/help-files/sap/Menus/Design/Steel_Frame_Design/SF_Display_Design_Info.htm
- **Design results on the model**: color-coded ratio display; right-click a member to open the check details;
  the governing line (largest ratio) is highlighted first; interactive design lets you change the section there.
  [D] https://docs.csiamerica.com/help-files/etabs/Menus/Design/Display_Design_Info.htm
- Fast analysis, huge user base, plentiful tutorials. [A]

**Weaknesses**

- Dense menus and many modal forms (define → assign → run → display) with forms nested in forms. [A]
- Users describe parts of the interface as illogical (e.g. defaults on right-click overrides); opinions on the
  post-v17 redesign are split. [U] https://www.eng-tips.com/viewthread.cfm?qid=474550 ;
  [U] https://eng-tips.com/threads/etabs-2013-has-tons-of-bugs.348462
- BIM is weak: physical detail (connections, rebar, drawings) belongs elsewhere. [A]
- Design overwrites are scattered and easy to forget; hidden state again. [A]

### 1.9 Autodesk Robot Structural Analysis

General FE analysis and design, Revit-linked.

**Strengths**

- **Layouts**: a predefined sequence of screen arrangements (nodes/bars → supports → sections → loads → results) that
  guides beginners and can be ignored by experts; the current layout is saved with the project.
  [D] https://help.autodesk.com/cloudhelp/2022/ENU/Robot-GSG/files/An_Introduction_to_RSA/Robot_GSG_An_Introduction_to_RSA_RSA_Process_html.html
- **Text-based selection** (lists like `1to100By2`) usable everywhere a set of objects is asked for. [A]
- Diagrams for bars with labels/filled options; tables for every entity. [D]
  https://help.autodesk.com/cloudhelp/2015/ENU/Robot/files/GUID-E7A0DD4E-C2C0-4CC0-9211-2CD16A467A4B.htm

**Weaknesses**

- Interface essentially unchanged across versions; icons "not organized in a logical way"; development perceived as
  stagnant. [U] https://forums.autodesk.com/t5/robot-structural-analysis-ideas/how-serious-are-autodesk-about-developing-and-continually/idi-p/12235947/page/2 ;
  [U] https://forums.autodesk.com/t5/robot-structural-analysis-ideas/complete-redesign-of-gui/m-p/10224068
- Floating dialogs everywhere; window management becomes the user's job. [A]
- No confirmed retirement announcement found; future direction unclear. [U]

### 1.10 SCIA Engineer (Nemetschek)

General analysis and design, strong in Benelux/central Europe; redesigned UI in version 21.

**Strengths**

- **Minimal-chrome redesign (v21)**: toolbars reduced to two, modeling window "nearly 100%" larger, tree menu removed.
  [D] https://www.scia.net/en/support/faq/scia-engineer/interface-gui/differences-old-versus-new-interface ;
  [U] https://aecmag.com/structural-engineering/scia-engineer-2021/
- **Search + command line in one box**, which replaced the old command line. [D] same FAQ.
- **Radial menu** on a modifier + right click with four segments (Model, Loads, Modify, Visibility). [D]
  https://www.scia.net/en/scia-engineer/fact-sheets/new-features-version/new-features-scia-engineer-211
- **Properties panel with basic/advanced modes** (only the most used properties vs all). [D] same FAQ.
- User configuration templates (toolbars, radial menus, hotkeys). [D] same FAQ.
- Live engineering report (document that updates with the model). [A]

**Weaknesses**

- Removing the tree hurt discoverability for existing users; a long transition with old/new UI comparison pages
  suggests friction. [A] (inferred from the existence of the FAQ)
- Version 25 changes are mainly analysis features; UI churn has stabilized. [D]
  https://www.scia.net/en/scia-engineer/fact-sheets/new-features-version/new-features-scia-engineer-250

### 1.11 Dlubal RFEM 6

General FE analysis and design with add-ons (steel, concrete, timber, joints, building model).

**Strengths**

- **Three navigators**: *Data* (model, loads, design objects), *Display* (visibility of everything, by checkbox),
  *Results* (result type to show). Double-click an item to edit it.
  [D] https://www.dlubal.com/en/downloads-and-information/documents/online-manuals/rfem-6/000009
- **Data state is colored**: incorrectly defined objects are shown in red, unused ones in blue. [D] same.
- **Tables synchronized with graphics**: selecting in a table highlights in the model and vice versa; edits in either
  appear instantly in the other. [D] https://www.dlubal.com/en/downloads-and-information/documents/online-manuals/rfem-6/000016
- **Design check details**: from a result row, a dialog shows the design equations with intermediate values; the
  left side lets you switch design situation, member, location and criterion; clicking a row shows its formula.
  [D] https://www.dlubal.com/en/downloads-and-information/documents/online-manuals/rfem-6-steel-design/000286
- **Filter results by ratio, object, criterion and limit state (ULS/SLS/fire)** in tables and graphics.
  [D] same; [D] https://www.dlubal.com/en/downloads-and-information/documents/online-manuals/rfem-6-steel-design/000100
- **Result diagrams** for design ratios along members; color scale editable in the control panel.
  [D] https://www.dlubal.com/en/img/061534
- Printout report integrating tables and graphics. [D] same steel manual.

**Weaknesses**

- Feature density: dozens of object types, add-ons and dialogs; "everything is possible" also means "everything
  must be configured". [A]
- Mostly vendor-authored descriptions; independent user evaluations were not found in this study. [U]
- Modal dialogs for object definition remain common. [A]

### 1.12 IDEA StatiCa (brief)

Connection/member check tool, often driven from Tekla/Revit/RFEM via BIM links.

- **Traffic-light check overview** (OK / not OK per component: plates, bolts, welds, buckling) as the first thing the
  user sees. [D]/[A] https://www.ideastatica.com/support-center/support-center-knowledge-base/engineer-of-record-eor-checklist-for-idea-statica-reports
- **Brief vs detailed report**: brief = status and ratio per item; detailed = full checks, explanatory notes,
  **norm references** and non-conformity warnings.
  [D] https://www.ideastatica.com/support-center/support-center-knowledge-base/how-to-create-a-report-according-to-your-needs-in-rcs-application
- Reviewer-oriented: the vendor publishes an Engineer-of-Record checklist on what to verify (inputs before outputs).
  [D] link above. Strong principle for StructureCraft's "assumptions" column.

### 1.13 Allplan (brief)

- **Task-based "Actionbar"**: tools grouped by role (e.g. engineering) → task → task area; roles are configurable,
  exportable and importable. [D] https://help.allplan.com/Allplan/2024-0/1033/Allplan/88767.htm ;
  [D] https://help.allplan.com/Allplan/2025-0/1033/Allplan/88766.htm
- Principle for StructureCraft: ribbon tabs should follow the **task sequence** (Model → Loads → Analysis → Design →
  Report) rather than object types.

---

## 2. Summary tables

### 2.1 Per product (one line per dimension)

Legend: ++ notable strength, + good, o average, − weak, −− notable pain point. These ratings are the author's
synthesis of the sources above **[A]**, not measurements.

| Product | Modeling workflow | Grids / levels / input on grid | Selection & filtering | Property editing | Loads | Results viz | Check presentation | Reports | Learning curve | Customization | Collaboration |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Tekla Structures | ++ 3D detailing | ++ text grids, views per grid | ++ switches, filters, rule categories | + contextual bar + pane | o (via TSD) | o | o | + organizer reports | −− | + (merge pain on upgrade) | ++ |
| Revit (structure) | + physical BIM | ++ datums, at-grids placement | + filter, select instances | ++ palette, `<varies>` | − | −− | −− | o | − | + templates | ++ |
| Advance Steel | + CAD-centric | o (AutoCAD UCS/grids) | o | − big dialogs | n/a | n/a | n/a | + drawings | − | + | o |
| ProStructures / OBD | + | + | o | + tool settings | − | − | − | o | −− | + workflows | + |
| TQS | + floor-by-floor 2D | + architecture underlay | o | + current-data panel | + | + | + NBR-native | ++ drawings | − | o | o |
| CYPECAD | ++ fast typical buildings | + floor groups, DXF templates | o | o modal editors | + | + | + red errors in editors | + listings | o | − | + Open BIM |
| Eberick | + guided sequence | + floors from architecture | o | o | + | + | + code-aware | + | + | − | o |
| ETABS / SAP2000 | + | ++ similar stories, quick draw | + select by property | o forms | + | ++ | + color ratios, details | + | − | o | − |
| Robot | o | o | + text selection | o | + | + | o | + | − | o | o (Revit link) |
| SCIA Engineer | + | + | + | ++ basic/advanced | + | + | + | ++ live report | o | ++ config templates | + |
| RFEM 6 | + | + | + | + tables sync | ++ | ++ | ++ formula details | + | − | + | + |
| IDEA StatiCa | n/a | n/a | n/a | o | n/a | + | ++ traffic light + clauses | ++ brief/detailed | + | o | + BIM links |

### 2.2 Where each idea comes from

| Idea | Strongest examples |
|---|---|
| Grid text syntax and views along grids | Tekla |
| Place columns at selected grid intersections / beams on grids / fill bay | Revit, ETABS, SAP2000 |
| Similar stories / floor groups | ETABS, CYPECAD |
| Architecture underlay per floor | TQS, Eberick, CYPECAD |
| Selection switches, rule-based categories | Tekla |
| Contextual ribbon tab for the selection | Revit (and the 2027 Autodesk refresh noted above) |
| Tool parameters panel while a tool runs | ProStructures tool settings, Revit options bar, TQS current data |
| Search box that runs commands and toggles | Tekla, SCIA, ProStructures ribbon search |
| Data / display / results navigators | RFEM 6 |
| Red = invalid, blue = unused | RFEM 6 |
| Editable synchronized tables | RFEM 6, ETABS/SAP2000 |
| Ratio color on model + governing case first | ETABS/SAP2000, RFEM 6 |
| Equation-level check details with clause | RFEM 6, IDEA StatiCa, ETABS |
| Brief vs detailed report | IDEA StatiCa, RFEM printout, SCIA report |
| Guided task sequence | Robot layouts, Eberick, Allplan roles |
| Basic / advanced property modes | SCIA |

---

## 3. Synthesis

### 3.1 Cross-cutting strengths worth adopting

1. **Datums are the backbone.** Levels and grids are first-class, typed objects; plans per level and elevations per
   axis come for free; placing members by picking grid intersections is the fastest input method in the market
   (Revit, ETABS, Tekla, CYPECAD, Eberick, TQS all converge here).
2. **Repetition is explicit.** "Similar stories" and "floor groups" make the common case (typical floors) one action.
3. **Selection is a power tool.** Type switches, select-by-property, rule-based sets, and text lists turn selection into
   queries; the property panel then edits the whole set.
4. **Context, not menus.** Contextual tabs/toolbars for the selection and a small parameters panel for the running
   tool beat dialogs.
5. **One search box for everything.** Commands, toggles, views and objects.
6. **Model ↔ table ↔ viewport are the same data.** Edits anywhere, highlight everywhere.
7. **Show state honestly.** Invalid in red, unused in blue, overstressed in a ratio color, stale results flagged.
8. **Design checks are explainable.** The governing case first, then equations with intermediate values and the code
   clause; brief and detailed outputs for different readers.
9. **Guidance without lock-in.** A task-ordered ribbon (Robot layouts, Eberick sequence, Allplan roles) that experts
   can ignore.

### 3.2 Common pain points to avoid

| Pain point | Seen in | StructureCraft stance |
|---|---|---|
| Modal dialog chains (define → assign → OK → OK) | ETABS/SAP2000, Robot, CYPECAD, Advance Steel [A] | Non-modal side panels and in-place editors; dialogs only for project-level settings. |
| Physical/analytical drift and lossy round-trips | Revit 2023+ [D][U], Revit↔Robot [A] | Keep one model; analytical model is derived and never hand-edited (already the architecture). Show the derived model as an overlay, not a second model. |
| Hidden state making objects unselectable/invisible | Tekla switches, Revit view range [A] | Always show active filters as chips in the viewport with one-click "clear"; status bar says "N hidden by filter". |
| Late failure ("draw now, fail at processing") | Eberick [U] | Validate on every Command (planning step already does); surface issues immediately in the issues tab. |
| Results silently stale after edits | General [A] | Use `model_revision` tags: dim results and show a "results are from rev N" banner. |
| Warning floods that everyone ignores | Revit [A] | Group, deduplicate and rank issues; allow "acknowledge with reason" (journaled). |
| Ribbon customization broken by upgrades | Tekla [D], Bentley [U] | Store user customization as a diff over command ids, not a copy of the ribbon. |
| Illogical, unchanging icon walls | Robot [U] | Ribbon grouped by task, with text labels on large buttons; palette as the fallback. |
| Black-box design | General [A] | Every ratio clickable to equations, clause, inputs and assumptions. |
| Too many separate programs/editors | TQS, Revit+Robot [A] | One window; bottom tabs and panels, not separate apps. |

### 3.3 What StructureCraft already has that the market lacks

- **Authorship and proposals**: no product reviewed has a journaled, reviewable, ghost-previewed change pipeline for
  automated (agent/script) edits. This is a differentiator; every feature below should produce Commands so it works
  for humans, CLI scripts and agents alike.
- **Checks table with assumptions column**: aligns with IDEA StatiCa's reviewer checklist philosophy.
- **Same model in CLI and MCP**: tables, filters and selection sets defined in the UI should be expressible as JSON so
  they can be shared with scripts.

---

## 4. Prioritized feature list for StructureCraft

Effort: **S** ≈ days, **M** ≈ 1–3 weeks, **L** ≈ a month or more (one developer, including tests and i18n).
"Command?" says whether the feature needs new `app-api` Commands (model changes) or is pure view state.

| # | Feature | Inspired by | Effort | Command? |
|---|---|---|---|---|
| 1 | Grid/axis system with snapping and placement on grid intersections | Tekla, Revit, ETABS, CYPECAD | L | Yes |
| 2 | 2D plan view per level and elevation per axis | ETABS, Revit, TQS, Eberick, Tekla | M–L | No |
| 3 | Selection filters, select-by-property and saved selection sets | Tekla, Revit, ETABS, Robot | M | Sets: yes |
| 4 | Contextual ribbon tab for the selection | Revit, Tekla contextual bar | S–M | No (launches Commands) |
| 5 | Multi-edit properties with "varies" and basic/advanced mode | Revit, Tekla, SCIA | M | Yes (batch) |
| 6 | Tool parameter strip + numeric input bar | ProStructures, Revit options bar, TQS, AutoCAD | M | No (feeds Commands) |
| 7 | Results diagrams (N, V, M) on members, deformed shape, color legend | ETABS, RFEM, Robot, SCIA | M–L | No |
| 8 | Unity-check browser and per-element check report with clause | RFEM, ETABS, IDEA StatiCa | M | No |
| 9 | Warnings/issues center with locate, severity and acknowledgement | RFEM red/blue, CYPECAD, Revit (anti-pattern) | S–M | Ack: yes |
| 10 | Stale-results indicator and one-key re-run | General gap | S | No |
| 11 | Universal palette: commands, toggles, views, objects, units | Tekla, SCIA, ProStructures | S | No |
| 12 | Similar-levels replication | ETABS, CYPECAD | M | Yes |
| 13 | Editable synchronized tables | RFEM, ETABS/SAP2000 | M–L | Yes |
| 14 | Display navigator and saved view states | RFEM, Revit view templates | S–M | No |
| 15 | Project templates and report builder (brief/detailed) | Revit, SCIA, IDEA StatiCa, RFEM | M | Partly |

### 4.1 Details

#### 1. Grid/axis system with snapping and placement on grid intersections — **L**

- **What.** A `Grid` datum (per project or per level range) with two or more named axis families (e.g. `A, B, C…` and
  `1, 2, 3…`), optional rotation/origin, and arbitrary extra lines. Created from a text field using a compact spacing
  syntax (`0 3*6000 4500`), editable as a small table. The viewport draws axis lines with bubbles; snapping to
  intersections, to axis lines and to member ends/midpoints. Placement tools: *columns at picked intersections* (click
  or box-select intersections, then commit), *beam between two intersections*, *beams on picked axis lines split at
  intersections*, *fill bay with secondary beams at N spacing*.
- **Why.** The fastest input method in every building product; StructureCraft's current forms ask for coordinates.
- **Fit.** New Commands: `AddGrid{name, families, spacing}`, `EditGrid`, and placement Commands that expand to a batch of
  `AddMember` with stable marks (the planner already supports batches with references by mark). Members can store the
  grid references they were placed on (`ext: grid.refs`) so a later `EditGrid` can propose moving them (as a
  proposal with ghost preview, the same path as agent edits). Agents get it for free via MCP (`"place columns at A1..C3"`).
  Ribbon: Model tab → group "Datums" (Level, Grid) and group "Members" with grid-aware tools.

#### 2. 2D plan view per level and elevation per axis — **M–L**

- **What.** A view switcher (3D / Plan <level> / Elevation <axis>) in the viewport header, plus PageUp/PageDown to walk
  levels. Plan = orthographic top view clipped to a band around the level (members on that level drawn solid, the level
  below dashed); elevation = view along a grid axis clipped to a depth band. Member placement works in both.
- **Why.** Engineers think in plans; ETABS/Revit/TQS/Eberick all model mostly in plan. Clicking in 3D is ambiguous in
  depth.
- **Fit.** Pure view state in `ui-shell` (camera presets + clip band); the painter already depth-sorts. Model tree "by
  level" can open the plan of that level on double-click. Later: architecture underlay (DXF/IFC) per level, inspired by
  TQS/Eberick/CYPECAD.

#### 3. Selection filters, select-by-property and saved selection sets — **M**

- **What.** (a) Type toggles (beams, columns, braces, slabs, loads, grids) shown as compact chips over the viewport;
  (b) "Select similar" (same section / same material / same level / same kind) from right-click and the contextual tab;
  (c) a query field: `kind=beam level=L2 section~W310 ratio>0.9`; (d) saved named sets.
- **Why.** Turns selection into a query; foundation for multi-edit, results filtering and reports. Tekla's switches and
  Revit's filter are among the most-used tools; their hidden state is a pain point, hence visible chips.
- **Fit.** Live selection stays in UI state. Saved sets that must persist become a Command (`SaveSelectionSet{name,
  query}`), stored as a *query* rather than ids where possible so it stays valid. The same query grammar can be exposed
  to the CLI (`stcad ls --where ...`) and MCP (`list_elements{where}`), which makes agent prompts more precise.

#### 4. Contextual ribbon tab for the selection — **S–M**

- **What.** When something is selected, an extra ribbon tab appears (accent-colored, labelled by what is selected, e.g.
  "3 beams") with: change section, change material, add load, reinforcement (concrete), split, copy/move/mirror, delete,
  select similar, isolate/hide, show checks.
- **Why.** Removes the hunt across tabs; Revit's contextual tab and Tekla's contextual toolbar validate the pattern.
- **Fit.** Natural extension of the ribbon being built; every button launches an existing Command form or palette
  entry. Must remain keyboard reachable (Tab into it, or Alt key tips).

#### 5. Multi-edit properties with "varies" and basic/advanced mode — **M**

- **What.** With N elements selected the properties panel shows each field once; equal values are shown, differing ones
  display "varies"; editing a field applies to all. A toggle switches between basic (mark, section, material, level,
  release) and advanced (all fields, ext data).
- **Why.** Revit's `<varies>` and SCIA's basic/advanced modes; essential once selection is powerful.
- **Fit.** One edit = one batch of Commands committed as a single transaction (one undo step, one journal entry with
  intent "set section W310x32.7 on 12 beams"). The validation report of the batch can be previewed before commit if new
  errors appear.

#### 6. Tool parameter strip and numeric input bar — **M**

- **What.** While a placement tool runs, a strip under the ribbon (or docked at the viewport bottom) shows its
  parameters (kind, section, material, level, top/bottom offsets, chain mode) and a text field accepting coordinates
  (`x,y`, `@dx,dy` relative, `<angle`, length), grid references (`B3`, `B3-C3`) and Enter/Escape semantics.
- **Why.** ProStructures tool settings, Revit options bar, TQS "current data", AutoCAD command line: parameters stay
  visible without a modal form; keyboard input is exact.
- **Fit.** Replaces the current floating member/level/load forms with a non-modal strip; the strip produces exactly the
  same Commands. Units parsed through `i18n::Formatter` (accepts `6 m`, `6000 mm`, `20 ft`).

#### 7. Results diagrams on members, deformed shape and color legend — **M–L**

- **What.** Result-type selector (N, Vy, Vz, My, Mz, T, displacement, reactions) and combination/envelope selector;
  diagrams drawn perpendicular to members with values at extremes and optional filled style; deformed shape with scale
  slider and animation; a **legend** with editable range and discrete steps; hover tooltip with value at position.
- **Why.** Standard in ETABS, RFEM, Robot, SCIA; currently StructureCraft shows tables.
- **Fit.** Pure view state over `MemberResult`; diagram painting via egui `Painter` in screen space (no new renderer).
  Legend as a small overlay; the same legend component serves utilization coloring. Results tied to `model_revision`
  (see #10).

#### 8. Unity-check browser and per-element check report with clause — **M**

- **What.** The checks tab becomes a browser: grouped by element / by check type / by clause; sorted by ratio; filters
  (ratio > x, failing only, ULS/SLS, level, selection set); the governing combination first. Selecting a row selects the
  element; double-click opens a **check report**: inputs (section, material, lengths, factors), assumptions, each check
  with code clause (e.g. NBR 8800 item), formula, intermediate values, result and ratio bar.
- **Why.** RFEM's design check details, ETABS's design details and IDEA StatiCa's brief/detailed reports are the
  best-received parts of those products; explainability is a must for review and for agent proposals.
- **Fit.** Requires `design-codes` to return structured steps (clause, formula id, values) rather than strings; that
  is exactly the planned MCP `explain_check`. One data structure feeds the UI report, the CLI and the agent.

#### 9. Warnings/issues center — **S–M**

- **What.** Issues grouped by kind and severity (error, warning, info), with count badges on the bottom tab and the
  status bar; click to select and zoom to the element; elements with errors outlined red in the viewport and in the
  model tree, unused definitions grey/blue; "acknowledge with reason" for warnings.
- **Why.** RFEM's red/blue state is effective; Revit's warning flood is the counterexample. Early feedback avoids
  Eberick-style late failures.
- **Fit.** Validation already produces issues per revision. Acknowledgement is a Command (journaled with author and
  reason), so reviewers can see who dismissed what.

#### 10. Stale-results indicator and one-key re-run — **S**

- **What.** When the model revision moves past the analysis revision, result overlays and check ratios are dimmed and a
  banner says "Results from rev N, model at rev M — Re-run (F5)". Optionally auto re-run on idle for small models.
- **Why.** A frequent silent error source in all analysis tools [A]; StructureCraft already tags results with
  `model_revision`, so this is cheap.
- **Fit.** Pure UI; the re-run triggers the existing analysis/checks Commands. Agent proposals can show "ratio before
  → after" by running checks on the planned model.

#### 11. Universal command palette — **S**

- **What.** Extend Ctrl+K to search commands, toggles (selection type chips, snaps, overlays), views (Plan L3,
  Elevation B), elements by mark (`B101`), selection sets, unit presets and language; show the shortcut next to each
  entry; "repeat last command" (Enter in empty viewport or a key). Keyboard shortcuts editable and stored as a diff over
  command ids.
- **Why.** Tekla's search drives switches, SCIA merged search and command line, ProStructures has ribbon search.
- **Fit.** The palette already exists; the work is a registry where every ribbon button, toggle and view is an entry
  with an id, i18n label and optional shortcut, so ribbon, palette and shortcuts share one source.

#### 12. Similar-levels replication — **M**

- **What.** A selector "Apply to: this level / similar levels / all levels" next to the active level; levels can be
  tagged as a group (e.g. "typical floor"). Placing or editing in a plan replicates to the group; an explicit "copy
  level to…" command.
- **Why.** ETABS similar stories and CYPECAD floor groups make typical buildings fast.
- **Fit.** Replication expands into one batch of Commands (one transaction, previewable). Level groups stored as a
  small model entity (`SetLevelGroup`). Ghost preview shows the replicated members before commit.

#### 13. Editable synchronized tables — **M–L**

- **What.** A bottom tab with tables per entity (members, levels, loads, sections in use, grids): sortable, filterable,
  multi-row edit, copy/paste to spreadsheets, selection synchronized with the viewport.
- **Why.** RFEM tables and ETABS/SAP2000 interactive database editing are favorites of power users for bulk edits and
  audits.
- **Fit.** Each edited cell or pasted block becomes a batch of Commands; paste validates in the planner and reports new
  errors before commit. egui table via `egui_extras::TableBuilder`.

#### 14. Display navigator and saved view states — **S–M**

- **What.** A "Display" section (tab in the left panel) with checkboxes for categories (members by kind, loads, marks,
  levels, grids, analytical nodes, results), color mode (material / utilization / level / author), and saved view
  states (camera + visibility + color mode + filters) recallable from the palette.
- **Why.** RFEM display navigator, Revit view templates; keeps the ribbon free of visibility toggles.
- **Fit.** View state persisted in app settings or as a sidecar per project; never in the model journal.

#### 15. Project templates and report builder — **M**

- **What.** New-project templates (code, unit preset, language, default load cases and combinations, material grades,
  section shortlist, level/grid presets) and a report builder that assembles brief (table of ratios) or detailed
  (equations per element) reports for a selection set, in the active language and units, with authorship history
  appendix.
- **Why.** Revit templates and SCIA config templates reduce setup; IDEA StatiCa's brief/detailed split and SCIA/RFEM
  reports answer the deliverable need.
- **Fit.** A template is just a `.stcad` + a batch of Commands; reports reuse the structured check output of #8.

### 4.2 Lower priority / later

- Architecture underlay per level (DXF/IFC), inspired by TQS/Eberick/CYPECAD (M–L, depends on IFC import).
- Radial menu on right-click for frequent actions (S), inspired by SCIA; keep optional.
- Guided task sequence / "next step" hints for new users (S), inspired by Robot layouts and Eberick.
- Slab detection from closed beam/column contours (M), inspired by TQS.
- Rule-based categories and quantity reports (M), inspired by Tekla Organizer.
- Compare revisions view (ghost diff between two revisions) reusing the proposal ghost renderer (M).

### 4.3 Suggested sequencing

1. #11 palette registry and #4 contextual tab (they define how commands are exposed while the ribbon is built).
2. #1 grids and #6 parameter strip, then #2 plan/elevation views (the core modeling loop).
3. #3 selection and #5 multi-edit (power editing), #9 issues and #10 staleness (honest state).
4. #7 diagrams and #8 check browser/report (analysis and design loop).
5. #12, #13, #14, #15.

---

## 5. Open questions and uncertainties

- Most product strengths/weaknesses tagged **[A]** come from general practice knowledge and should be validated
  against current versions (especially Tekla 2026 property pane behavior, ETABS 22+ UI, Revit 2026/2027 analytical
  tools, CYPECAD 2026 editors).
- No independent user evaluations were found for RFEM 6, SCIA 25, TQS V26 or Eberick 2026 UIs; their sections lean on
  vendor docs and academic material.
- The Autodesk 2027 ribbon refresh page may not be Advance Steel's.
- Robot's future status is unclear; no official retirement notice was found.
- Brazilian-market specifics (TQS/Eberick terminology such as *pavimento*, *croqui*) suggest the pt-BR UI should use
  local engineering vocabulary rather than literal translation; worth a review by a Brazilian structural engineer.
