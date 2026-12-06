# Git workflow

- Create a linked worktree on a task branch from the intended base. Check the repository, branch, and worktree status before staging, committing, or pushing.
- Use one imperative [Conventional Commits](https://www.conventionalcommits.org/) title of about 72 characters or fewer. Use a prefix such as `feat:`, `fix:`, `docs:`, `test:`, `refactor:`, `style:`, or `chore:`. Omit the body and trailers.
- Commit code with its tests, and keep unrelated docs or formatting changes in separate commits. Run the [quality gate](testing.md) before committing.
- Use the current project name, OxideVault. Describe compatibility with other applications and keep wording that implies derivation out of files and commit titles.
