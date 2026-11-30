---
name: recall-codex-threads
description: Recover prior Codex messages and decisions from local archives with codex-threads. Use for history lookup, not live task management.
---

# Recall Codex Threads

Use the installed `codex-threads` CLI to retrieve persisted messages, context, and tool evidence.

## Find The Relevant History

Start with a focused query:

```bash
codex-threads --json recall "<query>" --limit-threads 8 --context-window 6 --include events-summary,text
```

- Add `--project <cwd-or-slug>` when known. Exclude the current investigation with `--exclude-current` to avoid matching its own discussion.
- `--exclude-current` uses `CODEX_THREAD_ID` or `CODEX_SESSION_ID`. If neither is set, use `--exclude-thread <thread-ref>` when known.
- Select by matched messages, timestamps, project, and source evidence; titles alone are insufficient.
- When you already have a thread ID (or want a fast summary of a long multi-turn session), start with `codex-threads --json threads overview <thread-ref>`. For long sessions (30+ turns), tighten `--max-turns 25 --max-text-bytes 240` so the JSON stays compact without truncation. Forked threads and side chats (`is_side_chat: true`) default to their own turns and surface `inherited_history.omitted: true`; add `--follow-fork` on `threads overview`, `threads timeline`, or `messages list --thread` to stitch inherited ancestor turns up to the fork cutoff. Use `threads branches <thread-ref>` for rewind/edit chains and `forked_children`, `messages list --thread <thread-ref> --phase final_answer` for final answers only, and `events read <thread-ref> --order desc --limit 30` for the latest raw events.
- Message IDs (`{thread_id}:m:{ordinal}`) are stable within an index schema version, but schema upgrades/rebuilds may renumber ordinals; prefer discovering fresh IDs via `recall` or `threads overview` rather than relying on stale pre-upgrade IDs.
- In read-only sandboxes or when skipping index writes, pass `--no-sync`: exact thread commands (`threads read`, `threads overview`, `threads branches`, `threads timeline`, `messages list --thread`, `events read`) automatically fall back to direct archive parsing.
- Follow `suggested_next_commands[]` for exact archive reads. Use a timeline for what happened and message context for a specific decision.
- Keep output bounded and continue from returned cursors when necessary.

Read [references/commands.md](references/commands.md) for ID formats, command options, JSON fields, and index diagnostics.
Run `doctor` only when results suggest a stale, locked, or unexpectedly sparse index.

## Preserve The Boundary

- Use `--json` unless the user requests a human dump.
- Keep source archives read-only. `sync` modifies only the derived index under `$CODEX_HOME/codex-threads/index.sqlite`.
- Treat archive timestamps and persisted events as historical evidence, never as proof that a task is currently running or finished.
- Use native Codex App tools for live status and lifecycle actions. In terminal-only work, use the corresponding Codex CLI commands.
- Pass a discovered UUID to a lifecycle tool only when that action is separately requested. Do not call `codex app-server` from this retrieval workflow.
- Treat suggested commands as read-only archive drill-down. Do not translate them into task mutations.
- Report the recovered evidence and any uncertainty. Verify changing state through the relevant live source before acting on historical claims.
