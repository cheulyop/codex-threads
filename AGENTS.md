# AGENTS.md

## Repository Rules

- Read `README.md` early before making code or documentation changes.
- Keep changes narrow and task-focused. Do not bundle unrelated behavior,
  cleanup, formatting churn, or documentation changes into the same commit
  unless they are required for the task.
- Prefer atomic commits: each commit should represent one coherent change that
  can be reviewed, reverted, or cherry-picked independently.
- Before committing, verify the relevant command or test for the changed
  surface. For ordinary code changes, prefer `cargo fmt -- --check` and
  `cargo test`.

## Commit Messages

- Use Semantic Commit / Conventional Commit style:
  `type(scope): summary`.
- Use a lowercase `type`, such as `feat`, `fix`, `docs`, `test`, `refactor`,
  `chore`, or `ci`.
- Include a concise scope when it clarifies the affected surface, for example
  `feat(recall): add thread-deduped recall command`.
- Keep the summary imperative, specific, and under roughly 72 characters.
- Use a body when the motivation, migration impact, or verification evidence is
  not obvious from the diff.
