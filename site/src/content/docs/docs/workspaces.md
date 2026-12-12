---
title: "Regional workspaces"
---

Structural engineering is regulated locally, so every project lives in a **workspace** that
bundles the region's design codes, load combinations, units, materials, section catalog and
mark conventions. The project file stores it and the app loads it when the file opens; the
new-project dialog asks which one to use (or an office template brings it).

| Workspace | Combinations | Design codes | Units / catalog |
|---|---|---|---|
| `brazil` Brazil | NBR 8681 | NBR 8800, NBR 6118 | SI (MKS available), W shapes, marks V/P |
| `usa` United States | ASCE 7 (LRFD) | AISC 360-22 (steel), ACI 318-19 (concrete) | US customary, W shapes, A992 |
| `europe` Europe | EN 1990 (6.10) | EN 1993-1-1 (steel), EN 1992-1-1 (concrete) | SI, IPE/HEA, S235–S355, C30/37 |
| `india` India | IS 875 / IS 456 | IS 800:2007 (steel), IS 456:2000 (concrete) | SI, ISMB/W shapes, E250/E350, M20–M40 |

```bash
stcad workspaces                                    # lists them, with their code ids
stcad new obra --name "X" --workspace europe
```

Checks against another region's code are refused instead of silently mixing standards.
Each workspace is built from an **environment**, a folder of readable TOML files in
`environments/` ([RFC 0014](https://github.com/francisreboucas/structurecraft/blob/main/docs/rfcs/0014-environments.md)); `stcad env list|show|validate` reads them. The ids of
0.2.0 (`br-abnt`, `us`, `eu`, `in`) still name them, so older projects open unchanged.
A project uses the sections, materials and bars of its environment and no others. An office
with its own tables makes an environment of its own, based on a shipped one or on `blank` (no
standard: generic materials, unfactored combinations, nothing checked), and moves its projects
to it:

```bash
stcad env new acme-brazil --from brazil --libraries ./our-tables
stcad project env update obra.stcad --to acme-brazil
```
Contributions of the planned codes are welcome (see [Contributing](/structurecraft/docs/ref/contributing/)).

## Rules every check follows

1. It reports the code clause it applies.
2. It declares every simplification in its notes, in every language.
3. It is covered by a benchmark with the reference value and its source (worked example, textbook, standard).
4. It cites clauses instead of copying copyrighted text from the standards.
