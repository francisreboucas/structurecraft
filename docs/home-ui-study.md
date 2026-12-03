# StructureCraft: UI study of the Home (start) screen

> Status: research note, December 2026. Input to the redesign of the welcome screen in `ui-shell`
> (`crates/ui-shell/src/app/chrome.rs`, `welcome`). It does not change any contract. Companion to
> `docs/ui-study.md`, which covers the working UI and leaves the start screen out.

## 0. How to read this document

Evidence tags as in `docs/ui-study.md`:

| Tag | Meaning |
|---|---|
| **[D]** | Documented by the vendor (URL given). |
| **[U]** | User report: forum, review, Q&A (URL given). |
| **[U\*]** | Forum claim seen only as a search snippet (the Autodesk forums refused automated reads). Weaker than [U]. |
| **[S]** | Screenshot supplied by the project owner (version not stated). |
| **[A]** | Author's assessment, not checked against a source. A hypothesis. |

Gaps: no source was found for the start screen of **TQS** (Eberick is covered by a screenshot), and the Blender manual
and FreeCAD wiki could not be read, so those entries are mostly [A].

As in the main study, we adopt **principles, not looks**: no proprietary icons, product names for tools,
layouts copied as trade dress, or wording. The look of the screen follows ConstructCraft
(`D:\constructcad\crates\cc_app\src\home.rs`), as the rest of the UI already does.

## 1. Where StructureCraft is today

The welcome screen (`chrome.rs`, `welcome`) is shown when no project is open:

- one centred column: logo, name, tagline, three large buttons (**New**, **Open**, **Example**);
- the recent projects as text links (file name, folder below), at most 8 (`RECENT_MAX`);
- a hint that a `.stcad` file can be dropped on the window.

The File page (`backstage.rs`) already does more with the same list: it marks missing files and can
remove one from the list. The region is chosen in the new-project dialog (`windows/forms.rs`, workspace cards
`br-abnt`, `us`, `eu`, `in`), not on the start screen, which is a deliberate choice worth keeping.

What it lacks compared with the market (section 3): no thumbnails, no project metadata, no pin or
search, no remove or missing-file state on the welcome screen itself, one hard-coded example instead of the
five in `examples/`, no way back to it while a project is open, and no keyboard path.

ConstructCraft's Home already has the target structure: a 250 px sidebar (back, open, new, import,
preferences at the bottom), recent projects as 200×133 cards with GPU-rendered thumbnails cached per
file and modification time, remove from the context menu, a dimmed card for a missing file, an update
notice strip, and a samples row.

## 2. Product survey

### 2.1 Structural software

**Revit (2024–2026).** Left pane with Recent and Learn; right pane with recent models and families as
thumbnails. Home is reachable at any time from the Quick Access Toolbar or **Ctrl+D**. Opening a central
(workshared) file from Recent always creates a local copy, to protect the central model: the recent list
applies a domain rule.
[D] https://help.autodesk.com/cloudhelp/2026/ENU/Revit-GetStarted/files/GUID-5BD7ECC3-93C4-4968-BD81-BB56651B5525.htm
The new Home (default since 2025.2) adds grid and list views, pinned models, search, filters by date and
type, cloud metadata on thumbnails (workshared, publish state) and configurable list columns; models
from other versions are shown disabled but stay searchable.
[D] https://help.autodesk.com/cloudhelp/2025/ENU/Revit-GetStarted/files/GUID-B6AD2298-C89C-4087-9C76-4759FEA8DB36.htm
Complaints: templates felt buried
[U\*] https://forums.autodesk.com/t5/revit-ideas/add-templates-as-the-third-row-on-the-new-revit-opening-page/idi-p/8295079 ;
startup and File-tab freezes traced to probing recent files on slow or unreachable network paths
[U\*] https://forums.autodesk.com/t5/revit-architecture-forum/slow-launch-after-computer-startup/m-p/7902021 ;
[D, title only] https://autodesk.com/es/support/technical/article/Hang-up-in-Revit-when-clicking-the-File-Ribbon-Tab

**Tekla Structures (2025/2026).** The classic start-up dialog asks for an *environment* (locale:
materials, profiles, drawing settings), a *role* and a licence; changing it later needs a restart.
[D] https://support.tekla.com/doc/tekla-structures/2025/gen_start_tekla_structures
The new Launcher has tabs New (template cards labelled with environment and role, searchable by region
and industry, favourites), Recent (reopens with the last settings, no prompt), Models (table or tiles,
sort, search, pin, edit thumbnail and description), Shared models and Sample models; the header holds
help, release notes, language, theme, licence and an online/offline indicator; it works offline.
[D] https://help.trimble.com/doc/tekla-structures/2025/gen_start_tekla_structures_with_launcher

**Robot Structural Analysis (2025).** Start panel with project thumbnails and, for a new project, a row
of *structure types* (building, 2D/3D frame, truss, plate, shell…). Units, materials and codes are set
afterwards in Job Preferences.
[D] https://help.autodesk.com/cloudhelp/2025/ENU/RSAPRO-UsersGuide/files/GUID-5FDBEA03-5253-40CB-8A01-A9158334E375.htm
[A] Choosing the analytical type up front is good; leaving codes and units to a later dialog invites wrong defaults.

**ETABS / SAP2000.** No home page. File › New opens *Model Initialization*: saved user defaults, settings
copied from an existing model (units, properties, load patterns, combinations, *not geometry*; offices
keep starter files), or built-in settings (units, section database, steel and concrete codes). Then
*Quick Templates*: grid and storey data and structural systems (steel deck, staggered truss, flat slab,
waffle, ribbed…), plus grid-only and blank. Units are fixed at creation.
[D] https://docs.csiamerica.com/help-files/etabs/Menus/File/New_Model/New_Model.htm

**Dlubal RFEM 6.** Dlubal Center: a project navigator across Dlubal apps (list or preview, with size,
model data and date); models grouped under *projects*; a database of parametric *blocks*; account,
licences and links to snow/wind/seismic zone maps.
[D] https://www.dlubal.com/en/products/rfem-fea-software/rfem/dlubal-center

**SCIA Engineer (22).** Project manager: new, new from template, recent, browse, tutorials, learning
links, licence. The selected project shows a **preview panel** with images, author, number of members and
**whether results are calculated**. Search and sortable columns. Skipped when "open last project" is set.
[D] https://help.scia.net/22.0/en/tools/startup_screen/start_up_screen.htm
New projects ask for the national code and annex first.
[D, summary] https://help.scia.net/22.0/en/modelling/basics/basic_project_data.htm

**CYPE (since 2017.j).** Programs open on a start screen instead of the last job: New, file manager,
examples on the left; recent files (paths, no thumbnails) in the centre; help, a **new-version notice** and
licence on the right; BIMserver.center connection at the top.
[D] https://info.cype.com/en/general-tools-start-screen

**IDEA StatiCa (25).** A launcher groups apps by steel / concrete / BIM, with an update button in a fixed
corner, recent projects, a news feed, support links and **e-learning progress**; default materials and
fasteners for new projects are set there.
[D] https://www.ideastatica.com/support-center/new-launcher-application

**Advance Steel.** New opens the template folder to pick a `.dwt`; otherwise it inherits AutoCAD's Start tab.
[D, snippet] https://help.autodesk.com/cloudhelp/2016/ENU/AdvSteel-UsrGuide/files/GUID-1801FB19-F1AE-4E97-917E-748D37A95592.htm

**AltoQi Eberick.** [S] A small modal dialog over the main window, titled with the product name:
- four large buttons down the left: **Nova edificação**, **Abrir edificação**, **Procurar projeto**,
  **Guia rápido**;
- on the right, **Documentos recentes** as a plain list box (no thumbnails, no metadata), shown empty with
  no hint of what to do;
- at the foot, a **"Não exibir novamente esta mensagem"** checkbox, **Ajuda** and **Fechar**.

[A] Read against section 3: it is fast and can be turned off (good, like Blender's splash), and it speaks
of the *building* (edificação) rather than a file, which fits a program that only designs concrete
buildings. But it is the minimum: no starting points, no samples, no search or pin, no project state,
an empty state that is just a blank box, and calling itself a "message" frames Home as an interruption
rather than a place to work. It is close to StructureCraft's current welcome screen, so the proposal in
section 4 would put us ahead of what most Brazilian users see today.

**TQS.** Not researched (no source found). [A] TQS is organised around its building manager
(a tree of buildings) rather than a home page, which is closer to RFEM's project grouping.

### 2.2 General design tools

**AutoCAD Start tab.** Redesigned in 2022 around four intents: resume work, begin new work, learn, engage.
[D] https://help.autodesk.com/cloudhelp/2022/ENU/AutoCAD-WhatsNew/files/GUID-9BF95746-D3E4-44F9-9BA8-0BFB6FE60777.htm
2024: smaller thumbnails so more files fit, sort with reverse, live search on name **or path**, pins that
stay on top of any sort, reorderable columns, pin and menu icons on hover.
[D] https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-WhatsNew/files/GUID-3EB7B2CB-C04B-4F24-AE5E-0EC8CDA37728.htm
2025: the default template plus recent templates beside New; learning hidden when offline; also
"My Insights" (usage-based tips) and announcements including **surveys**.
[D] https://help.autodesk.com/cloudhelp/2025/ENU/AutoCAD-LT/files/GUID-53EC6386-50E6-4983-A2BE-33BFB46F495B.htm
Complaints: freezes while the list re-checks files on network folders
[U\*] https://forums.autodesk.com/t5/autocad-forum/start-tab-freezing/m-p/7624757 ;
on Mac 2025 the tab cannot be turned off
[U\*] https://forums.autodesk.com/t5/autocad-for-mac-forum/disable-start-tab-autocad-2025-for-mac/td-p/12699238

**Fusion.** Home reachable from any workspace; open/new, projects, samples, hub-wide search, a pinnable
details panel; first-run "things to try" replaced by product updates later; units and default design type
set from Home; start-up preference: Home or a new design.
[D] https://help.autodesk.com/cloudhelp/ENU/Fusion-GetStarted/files/GS-HOME-TAB.htm
Complaint: being sent back to Home after closing the last design.
[U\*] https://forums.autodesk.com/t5/fusion-support-forum/how-to-get-rid-of-quot-home-quot-were-i-can-see-all-the-recent/td-p/14090886

**Office (Word).** Templates strip at the top, recent list with pin on hover, *Remove from list* kept
apart from *Delete file*, search; the start screen can be turned off per app.
[D] https://support.microsoft.com/en-us/office/start-backstage-with-the-file-tab-04610088-406c-43d0-98a0-c1999ab4ef53
Complaint: a promotion still shows after the start screen is disabled.
[U] https://learn.microsoft.com/en-us/answers/questions/1636520/stop-word-from-displaying-make-that-last-minute-ad

**Rhino (Mac start window).** The most recent model is preselected and **Return opens it**; arrows move,
typing jumps to a name; shortcuts toggle templates and recents; right-click sets the default template.
[D] https://wiki.mcneel.com/rhino/mac/startwindow . Templates carry units, tolerances and layers.
[D, snippet] https://docs.mcneel.com/rhino/8/help/en-us/commands/new.htm

**JetBrains IDEs.** Search over recent projects, project groups with bulk remove, custom project icons,
"reopen projects on startup".
[D] https://www.jetbrains.com/help/idea/open-close-and-move-projects.html

**VS Code.** Welcome page under Help; walkthroughs that **track progress** and that extensions contribute;
Ctrl+R opens recent folders without the page; the start-up editor is a setting.
[D] https://code.visualstudio.com/docs/getstarted/tips-and-tricks

**SketchUp.** Welcome window with recent files as tiles or list and a template picker with a default.
[D] https://help.sketchup.com/en/sketchup/opening-saved-model . Removing recent entries apparently needs
editing a preferences file. [U\*] https://forums.sketchup.com/t/deleting-recent-files-list/310725

**Figma.** File browser with sidebar, starred files, recents and drafts.
[D] https://help.figma.com/hc/en-us/articles/30926159906967-FD4B-Tour-the-file-browser-and-customize-your-profile

**FreeCAD 1.0.** "A new, streamlined and faster start page replaces the Start Workbench."
[D] https://blog.freecad.org/2024/11/19/freecad-version-1-0-released/

**Blender.** [A] A small splash over the window: new-file templates, recents, open, recover last session;
quick setup (language, theme) on first launch; dismissed by clicking outside. Widely seen as fast and unobtrusive.

**Bonsai (BlenderBIM).** No home; a new-project wizard picks the IFC schema and units; changing units later
means a conversion. [D, snippet] https://docs.bonsaibim.org/guides/authoring/starting_new_project.html

## 3. Synthesis

### 3.1 Best practices (with who does it)

1. **Recent work is the main content; resuming is one click.** Revit, AutoCAD, Fusion, SCIA, Tekla, Office, JetBrains, Rhino, CYPE.
2. **Pins that survive sorting.** AutoCAD, Revit, Office, Tekla, Figma.
3. **Instant search, by name and folder.** AutoCAD, Revit, Fusion, SCIA, Tekla, Office, JetBrains.
4. **Grid and list views.** AutoCAD, Revit, Fusion, Tekla, RFEM.
5. **Rich preview of the selected item**, up to model statistics and results state. SCIA, RFEM, Fusion, Revit.
6. **"Remove from list" separate from "Delete file"**, and a clear missing-file state. Office, JetBrains.
7. **Starting points on the page**, with a default. AutoCAD, Office, Rhino, Tekla, SCIA, ETABS.
8. **Region, codes and units bound at creation, saying what can change later.** Tekla, SCIA, ETABS, Bonsai.
9. **Samples reachable from Home.** AutoCAD, Fusion, Tekla, CYPE, FreeCAD.
10. **Home reachable at any time**, not only at launch. Revit (Ctrl+D), Fusion, VS Code, FreeCAD.
11. **Configurable start-up** (Home, last project, nothing). SCIA, Fusion, JetBrains, AutoCAD, Office.
12. **Keyboard-first**: a preselected item, Return opens, arrows, type-to-filter. Rhino, JetBrains, VS Code.
13. **Learning that tracks progress and then steps aside.** VS Code, IDEA StatiCa, Fusion.
14. **Works offline; online parts degrade quietly.** AutoCAD, Tekla.
15. **Version and update status in one fixed corner.** IDEA StatiCa, CYPE, Tekla, SCIA.

### 3.2 Anti-patterns

1. **Blocking the screen on recent-file checks** (network drives). AutoCAD, Revit.
2. **No way to turn it off, or an "off" that does not stick.** AutoCAD for Mac, Word.
3. **Marketing, surveys and telemetry tips mixed with work.** AutoCAD, Word.
4. **Starting points buried behind a folder dialog.** Revit (users' request), Advance Steel.
5. **Creation-only settings that do not say so.** ETABS units, Bonsai units.
6. **Restarts to change setup; stale recent lists.** Tekla classic, SCIA, Fusion.
7. **Forcing the user back to Home** after closing the last document. Fusion.
8. **Managing the recent list only through config files.** SketchUp.

### 3.3 What only a structural app can put on Home

The generic tools compete on speed and calm; structural tools add value with **standards at creation**
(Tekla, SCIA, ETABS) and **engineering state on the recent models** (SCIA's "results calculated"). [A]
StructureCraft can go further than anyone surveyed, because it already records what others do not:

- every result carries `model_revision`, so a card can say *results current*, *stale since revision N*
  or *not run*, and give the worst unity ratio and the number of failing members;
- the journal knows who changed the model last and why (person or agent, intent);
- pending agent proposals live in `name.stcad.proposals.json`, so a card can say *2 proposals to review*;
- the workspace (`br-abnt`, `us`, `eu`, `in`) and unit preset belong to the project.

## 4. Proposal for StructureCraft

### 4.1 Layout

ConstructCraft's two-pane Home, sized as the File page (`SIDE_WIDTH` 240):

- **Sidebar.** Back to the project (only when one is open) · **New project** (Ctrl+N) · **Open** (Ctrl+O)
  · **Import IFC** later (the app exports IFC but does not import it yet) · navigation: *Recent*, *Samples*, *Learn* · at the bottom:
  Preferences, Help, language (pt-BR / en-US).
- **Main area, top to bottom.** One notice strip when needed (update available, or the early-stage
  warning, which today shows only in the About window and in reports) · **Start** row · **Recent**
  section · drop hint in the empty state.

**Start row** (decided, see section 5). Two kinds of card, kept apart because they do different jobs:

- **New project** cards. *Blank project* opens the new-project dialog as today. Then one card per
  **office template**, after ETABS's "settings from an existing model": the new project takes the template's
  workspace, unit preset, materials, section catalogue choices, load cases and combinations, **but not its
  geometry**. A template is any `.stcad`; the templates folder is a preference, so an office can share
  one on a network drive. The dialog still asks for the name and shows the region the template brings.
- **Examples**, from `examples/`: steel and concrete frame (`mixed-frame.json`), flat slab
  (`flat-slab.json`), slab floor (`slab-floor.json`), foundations (`concrete-foundations.json`), steel
  components (`components.json`). Each opens as an **unsaved project to explore**, like today's Example
  button (`action_example`), in the workspace chosen for new projects. Saving one asks for a name as any
  new project does.

This keeps the current rule that the start page only starts things and the region belongs to the
project; it fixes "starting points buried" (3.2.4), and it is the ETABS idea in a generic form.

**Recent cards.** Thumbnail (3:2, cached as in ConstructCraft) · name · folder on hover · footer chips:
workspace and units (`ABNT · kN, m`) · **check state** (passing or failing with the worst ratio, or
*changed outside the app*, see decision 8) · pending proposals · last changed (relative date). Pin on hover; right-click: Open, Show in
folder, Pin, Remove from list. A missing file is dimmed and offers **Locate…** and **Remove from list**.
A search box and a grid/list toggle sit on the section bar; the list view shows the same facts as
columns.

### 4.2 Behaviour rules

- **Never block on the file system.** Check existence, read metadata and render thumbnails off the UI
  thread; draw the card at once and fill it in. Never parse a `.stcad` to draw Home: the engineering summary
  is written to app storage when the project is saved (keyed by path hash and modification time, as the
  thumbnails are), so Home reads small files only.
- **Reachable at any time.** A Home entry on the File page and a shortcut; with a project open, Home
  shows the back button and opening another project goes through the usual unsaved-changes guard.
- **Do not force it.** Closing the last project shows Home (there is nothing else to show), but
  start-up is a preference: Home (default) / reopen last project / nothing.
- **Keyboard.** The first recent card has focus; arrows move; Return opens; typing filters; Delete removes
  from the list (not from disk); Esc returns to the project when one is open.
- **Calm.** No feeds, surveys or tips from usage. Learning is local: a *first steps* checklist (open a
  sample, run the analysis, read a check report, review a proposal) that tracks progress and can be
  dismissed for good. Online content, if any ever exists, is optional and hidden offline.
- **Accessible.** Every card is a button with an accessible label that includes its state ("Frame A,
  results stale, 2 proposals"); colour never carries the state alone (icon + text).

### 4.3 Prioritised work

| # | Item | Size | Depends on |
|---|---|---|---|
| 1 | Two-pane layout; buttons to the sidebar; recent list with remove and missing-file state (reuse the File page's code) | S | — |
| 2 | Start row: Blank project and the five examples, each opening as an unsaved project | S | 1 |
| 3 | Home reachable while a project is open (File page entry, shortcut, back button) | S | 1 |
| 4 | Keyboard path (focus, arrows, Return, type-to-filter, Delete) | S | 1 |
| 5 | Thumbnails rendered on save and cached per path and mtime | M | `render3d` offscreen render |
| 6 | Engineering summary written on save; chips on the cards (workspace, units, analysis state, worst ratio, proposals) | M | 5's cache |
| 7 | Search, pins, grid/list toggle | S–M | 1 |
| 8 | Start-up preference (Home / last project / nothing) | S | — |
| 9 | First-steps checklist with progress | S–M | 2 |
| 10 | Notice strip (version status; update check when it exists) | S | — |
| 11 | Office templates: a command that starts a project from another one's settings without geometry (workspace, units, materials, catalogues, load cases, combinations); templates folder in the preferences; cards on the Start row | M | 2, new `app-api` command |

Items 1 to 4 bring the screen to the level of ConstructCraft's Home in a few days of work. Items 5, 6
and 11 are where StructureCraft can be better than the products surveyed.

## 5. Decisions and open questions

Decided by the project owner, December 2026:

1. **Examples open as unsaved projects to explore**, like today's Example button, not as templates.
2. **Office templates, as in ETABS**: a new project can take another project's settings (workspace,
   units, materials, catalogues, load cases, combinations) without its geometry (item 11).
3. **The engineering summary lives in app storage**, keyed by path and modification time. The `.stcad`
   format does not change; a project copied to another machine shows its summary after its first save there.
4. **The unit of work is "projeto"**, not "edificação": Eberick says building because it only does
   concrete buildings, while a `.stcad` can be a shed, a footbridge or a set of foundations.
5. **TQS stays unresearched**: no source was found, and the design does not wait for it.

Settled during implementation (December 2026), by the practice of the products surveyed:

6. **Examples need no stored results.** The app analyses and checks a model as soon as it opens, so an
   example opens with its check panels full; nothing is stored with it. An example that does not build in
   the chosen workspace (its catalogs) opens in the Brazilian one it was written for.
7. **Templates carry no levels or grids** (ETABS copies properties, load patterns and combinations but
   not geometry). If users ask for them, a later option can add them.
8. **"Analysis state" became "changed outside the app".** Results are not stored in the project: the app
   recomputes them on open, so a card cannot be "stale" in the sense of section 3.3. What can go out of
   date is the summary itself, when the CLI or an agent changes the file while the app is closed; the
   card then says so instead of showing the old ratio.
9. **The recent list keeps 12 projects**, and pinned ones are never pushed out of it.
10. **Start-up is Home or the last project** (a switch in Preferences › Files); "nothing" is the same as
    Home in an app without a project open.

Still open:

1. Grouping models under a project (building, connections, foundations), as RFEM and TQS do, is out of
   scope until StructureCraft has more than one file per job.
