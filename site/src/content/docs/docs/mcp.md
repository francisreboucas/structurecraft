---
title: "AI agents via MCP"
---

`stcad mcp` starts a [Model Context Protocol](https://modelcontextprotocol.io) server (stdio) on one
project. With Claude Code, for example:

```bash
claude mcp add structurecraft -- stcad mcp /path/demo.stcad --mode propose
```

## Modes

`--mode` takes `read-only`, `propose` (the default) or `autonomous`.

In `propose` mode the agent reads the model, runs analyses and **proposes** changes; it **never
edits the model directly**. Proposals are saved next to the project (`demo.stcad.proposals.json`).
Review them in the app's **Proposals** tab, which shows each one as a ghost preview in the
viewport, or from the CLI:

```bash
stcad proposal list demo.stcad
stcad proposal apply demo.stcad <token>
```

When the desktop app hosts agents for the project, `stcad mcp` relays to the app instead, so the
app stays the only writer.

## Tools

The server exposes tools such as `get_model_summary`, `list_elements`, `list_loads`,
`list_annotations`, `list_sheets`, `list_catalog`, `validate_model`, `run_analysis`, `run_design_checks`, `explain_check`,
`size_members`, `design_reinforcement`, `material_list`, `review_structure`, `propose_changes`,
`list_proposals`, `commit_proposal` and `audit_agent_changes`.
`propose_changes` takes the same JSON commands as `stcad apply`.
