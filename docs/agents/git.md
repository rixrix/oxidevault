# Git workflow

- Create a linked worktree on a task branch from the intended base. Run `git rev-parse --show-toplevel` and `git status --short --branch` in the active worktree before staging, committing, or pushing.
- Commit code with its tests. Review the staged diff, separate unrelated changes, and run the [quality gate](testing.md) before committing.
- Use the current project name, OxideVault. Describe compatibility with other applications and keep wording that implies derivation out of files and commit titles.

## Commit and pull request titles

Use one imperative [Conventional Commits](https://www.conventionalcommits.org/) title of at most 72 characters. Omit the final period. A scope is optional and uses lowercase letters, digits and hyphens. Commit messages contain only the title. Put rationale, test evidence and migration details in the PR description.

| Title | Changelog meaning |
| --- | --- |
| `feat(search): match entry tags` | New feature, minor release signal |
| `fix(save): retain the backup on failure` | Fix, patch release signal |
| `perf: reduce search allocations` | Performance improvement, patch release signal |
| `refactor(core)!: remove the legacy API` | Breaking change, major release signal for any type |

Other accepted types are `build`, `chore`, `ci`, `docs`, `refactor`, `revert`, `style` and `test`. Without `!`, these are maintenance changes. Choose the type for the effect on users. Reviewers check the wording and classification.

The [validator](../../scripts/title.rs) checks the PR title and each submitted commit. Carry any breaking marker into the PR title. For squash merges, review the final title and clear the generated body and trailers. After platform checks pass on `main`, the [release workflow](../../.github/workflows/publish-desktop.yml) uses the titles in the resulting commit history to choose the next version and generate changelog entries.
