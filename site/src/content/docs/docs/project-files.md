---
title: "Project files"
---

A project is `name.stcad`, a versioned RON document with the model and its journal (who changed
what, and why). Next to it may live:

| File | Contents |
|---|---|
| `name.stcad.proposals.json` | Pending agent proposals |
| `name.stcad.journal` | For projects with long histories: the journal, append-only, one transaction per line |

Copy them together. `stcad merge` combines two copies of a project: it brings in the other copy's
transactions (author, proposer and intent kept) and lists those that touch entities changed in
both, which are skipped unless `--prefer theirs`.
