# Sprints with AgenticFlowX

- Track public work in GitHub Issues and priorities in GitHub Projects. Reference the issue from the pull request. Keep vulnerabilities in the [private reporting channel](../../SECURITY.md).
- Use [AgenticFlowX](https://github.com/AgenticFlowX/afx) with [`.afx.yaml`](../../.afx.yaml) for requirements and decisions. The [blueprint](../specs/00-blueprint/blueprint.md) describes the product and architecture.
- Store numbered sprint records in `docs/specs/900-sprint/<NN>-<slug>/`. Keep approved scope and design in `<NN>-<slug>.md`. Record decisions and verification in `journal.md`. Link to issues for task status and follow-up work. Store supporting research in `docs/research/res-<slug>.md`.
- The maintainer approves the spec, design, and tasks at their respective gates.
- Link implementation to requirements with `@see docs/specs/900-sprint/<NN>-<slug>/<NN>-<slug>.md [FR-x] [DES-x]`. Use the same repository-root path in every worktree and list each applicable ID individually.
