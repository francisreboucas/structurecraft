# Performance

What the desktop app spends its time on, how that was measured, what was changed and what is
left. The numbers are from December 2026, on a release build on Windows 11 (the machine the
study was made on); they compare one build with another, they are not a promise for other
hardware.

## How to measure

```bash
cargo run --release -p ui-shell --example perf -- project.stcad [repeats]
```

`crates/ui-shell/examples/perf.rs` works on a copy of the project (the file given is never
written) and prints the median time of:

- **what follows a change of the model**: opening, saving, the analysis, the design checks of
  each code, validation, the solids of the 3D view with their tessellation and mesh, and an
  edit through the whole command pipeline (plan, validate, commit, save);
- **what a panel could ask the session for on every frame**: validation, the summary, a copy
  of the results;
- **the frames of the app itself**, run without a window (`egui` laid out, painted and
  tessellated, no GPU): the first frame, the frames until the analysis and the checks are on
  screen, an idle frame and a frame with the pointer moving over the model view.

Run it on a real project before and after a change that may cost time. Two projects were used
here: a 4-storey reinforced concrete building with slabs, stairs and a water tank (205
elements, which the slabs' grillages turn into 1 949 nodes and 11 598 equations) and a
generated 6-storey one (594 elements, 11 352 nodes, 67 932 equations).

## What was found

The app felt slow for two unrelated reasons, both on the thread that draws the window.

**1. The analysis ran again after every edit, and took seconds.** Of 7.9 s on the 205-element
building, 7.4 s were the factorization of the stiffness matrix. It was stored as a skyline
after a reverse Cuthill–McKee ordering: every column kept from its first entry to the diagonal.
A slab is a grillage of strips, and a floor of slabs joined to the other floors by columns
has no narrow band in any ordering, so the skyline held 12.6 million entries for 11 598
equations (1 090 a column) and the factorization grew with the square of that. The rest of
the analysis had three searches through all nodes: one for every node made (deriving the
analytical model), one for every member (finding the nodes that split it) and one for every
nodal load in every combination (loads on slabs become thousands of nodal forces).

**2. Every frame redid work that only changes with the model.** An idle frame took 69 ms
(a ceiling of 15 frames a second with nothing happening):

| Per frame | Time | Why |
|---|---|---|
| Checks table | 31 ms | every row cloned (with its calculation record), sorted, laid out and painted, in view or not |
| Properties, nothing selected | 26 ms | `Session::summary`, which schedules the reinforcement and checks its anchorages, for five fields |
| Analysis table (when shown) | 7 ms + its 3 225 rows | the results (40 MB as JSON) and the model copied, every row laid out |
| Tab titles, ribbon, Issues | 4 × `validate` | the model validated again for a count |
| Everything else | 4 ms | ribbon, navigator, model view, tessellation |

## What was changed

| | Before | After |
|---|---|---|
| Analysis, 205 elements | 7 870 ms | 218 ms |
| Analysis, 594 elements | 87 s | 1.3 s |
| First frame of a project | 8 060 ms, window frozen | 32 ms; results 0.24 s later, window live |
| Idle frame, 205 elements | 68.7 ms | 5.0 ms |
| Frame with the pointer over the view | 64.7 ms | 5.2 ms |
| An edit, on the drawing thread | 15 ms + 7.9 s of analysis and checks | 11 ms (+ 20 ms of checks when the analysis arrives) |

- **Sparse solver** (`analysis-engine/src/frame3d.rs`). The nodes are put in minimum-degree
  order and the matrix is factored as a sparse LDLᵀ over its elimination tree (the up-looking
  algorithm of Davis's LDL). The factors of the first project have 0.74 million entries instead
  of 12.6 million; the factorization went from 7.4 s to 60 ms. Zero pivots are reported and
  restrained as before. The results agree with the skyline's to 3 × 10⁻¹⁰ of each quantity's
  largest value over a million numbers, and the design checks to 2 × 10⁻⁹.
- **No search through all nodes.** Nodes are found by position in the cells of a grid
  (`NodeIndex`, `NodeCells`), with the same answer as the search in order: the first node
  within the tolerance. Line loads are grouped by bar once instead of looked up by a new
  string for every element, case and combination.
- **The analysis leaves the drawing thread** (`Session::analysis_job`,
  `Session::accept_analysis`, `StructureApp::sync`). A job is a copy of the model with the
  solver's settings; its outcome is taken only if the model, the solver and the self-weight
  setting are still the ones it was made from. Meanwhile the window draws the results of the
  revision before and the status bar says so; the model's problems, which need no analysis, are
  found at once. One job runs at a time.
- **Results are shared, not copied**: the session keeps them in an `Arc`
  (`Session::current_analysis`).
- **Tables draw the rows in view** (`ui-shell/src/app/table.rs`): the texts of the Checks and
  Analysis tables are made when the checks, the filters, the language or the units change, the
  columns take the width of their widest cell up front, and rows out of view are empty space.
- **Counts are kept**: the issues of the current revision are computed once
  (`StructureApp::issues`), proposals are counted without listing them
  (`Session::proposal_count`), and the Properties panel reads its five fields from the model.
- **Debug builds** optimize the dependencies fully and the workspace lightly
  (`[profile.dev]` in `Cargo.toml`): in a debug build the analysis of the first project went
  from 2.2 s to 0.27 s and an idle frame from 39 ms to 6 ms, so `cargo run` without
  `--release` is usable. The first build takes longer (the dependencies are optimized once);
  rebuilding after a change in `ui-shell` takes 13 s.

## Tried and dropped

- **Thin LTO with one codegen unit for release builds**: nine and a half minutes to build
  instead of two, and no difference outside the noise in any row of `perf`. The time is in
  our own loops, which the default release profile already optimizes.

## What is left

- **The factorization is now most of the analysis of a large model** (1.0 s of 1.3 s at
  68 thousand equations). A supernodal factorization would use the dense blocks the six
  degrees of freedom of a node make; it is the next step when models of that size are common.
- **The design checks run on the drawing thread** when the analysis arrives (20 ms here).
  They hold design codes of plugins and scripts, which are not built to move between threads.
- **The reinforcement of the 3D view** (*Show → Reinforcement*) is generated again for the
  whole model on every edit: 190 ms for the first project. Per-element solids would need to
  know which elements an element's bars depend on (its supports).
- **An edit rewrites the whole project file** (10 ms for 1 MB of RON), by design of the
  format: the journal goes to an append-only sidecar only past its inline limit.
- **The navigator and the History table** lay out every row; at 594 elements the navigator
  is a third of a 10 ms frame.
- **The GPU side was read, not measured**: `render3d` already skips a frame whose camera,
  size and mesh did not change, and rebuilds the tessellation only when the geometry does.
