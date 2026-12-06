# Sprints with AgenticFlowX

- Track work with [AgenticFlowX](https://github.com/AgenticFlowX/afx) using [`.afx.yaml`](../../.afx.yaml). The [blueprint](../specs/00-blueprint/blueprint.md) describes the product, features, and phases. Record status, timing, and tasks in sprint documents and journals.
- Store numbered sprints in `docs/specs/900-sprint/<NN>-<slug>/`, with `<NN>-<slug>.md` and `journal.md`. Read the approved scope, design, and tasks before implementing a sprint item. Record progress, verification results, and blockers in the journal as work proceeds. Store research in `docs/research/res-<slug>.md`.
- The maintainer approves the spec, design, and tasks at their respective gates.
- Link implementation to requirements with `@see docs/specs/900-sprint/<NN>-<slug>/<NN>-<slug>.md [FR-x] [DES-x]`. Use the same repository-root path in every worktree and list each applicable ID individually.
