---
name: recall-codex-threads
description: >-
  Recover prior Codex conversations from local ~/.codex session archives with
  the `codex-threads` CLI. Use when you need to find an earlier thread by
  topic, recover decisions, inspect tool usage, quote a message, or mine past
  work for reusable context. Prefer the high-level `recall` command first.
  Always use `--json`; source archives are read-only.
---

# recall-codex-threads

`codex-threads` indexes `~/.codex/sessions/**/*.jsonl` and
`~/.codex/archived_sessions/**/*.jsonl` into a derived SQLite + FTS5 index. It
is an agent API: optimize for stable JSON, exact ids, context recovery, and
next commands rather than human-readable transcript browsing.

## When To Use

- The user asks to find, recall, or inspect a prior Codex thread.
- You need the history behind a decision before resuming related work.
- You need exact evidence from a past thread: `thread_id`, `message_id`,
  source path, tool call, command output, or neighboring context.
- You need to check whether local Codex archives and the derived index are
  healthy before a recall task.

## Default Workflow

1. Start with `recall` for topic lookup:

   ```bash
   codex-threads --json recall "<query>" --limit-threads 8 --context-window 6 --include events-summary,text
   ```

2. Add project and current-thread filters when available:

   ```bash
   codex-threads --json recall "<query>" --project <cwd-or-slug> --exclude-current
   codex-threads --json recall "<query>" --exclude-thread codex://threads/<thread-id>
   ```

   `--exclude-current` uses `CODEX_THREAD_ID` or `CODEX_SESSION_ID`. If neither
   is set, use `--exclude-thread <thread-ref>` explicitly.

3. Follow `suggested_next_commands[]` from the JSON when present. If the
   candidate looks right and you need behavior, use timeline before raw events:

   ```bash
   codex-threads --json threads timeline <thread-ref> --around <message-id> --window 3
   ```

4. Use exact reads only after you have a target id:

   ```bash
   codex-threads --json threads read <thread-ref>
   codex-threads --json messages context <message-id> --before 2 --after 2
   codex-threads --json events read <thread-ref> --limit 50
   ```

5. If the index looks stale, locked, or unexpectedly sparse, inspect health:

   ```bash
   codex-threads --json doctor
   codex-threads --json index stats
   codex-threads --json debug paths
   ```

## Core Rules

- Always pass `--json` unless the user explicitly wants a human dump. JSON
  responses use the envelope `{ schema_version, command, ok, data, meta, error }`.
- Prefer `recall` over manually chaining `doctor -> search -> context -> read`.
  Drop down to lower-level commands only when recall output is too broad,
  ambiguous, or already gave you the exact drill-down command.
- Keep source archives read-only. `sync` writes only to the derived index under
  `$CODEX_HOME/codex-threads/index.sqlite`.
- Do not rely on titles alone. Use matched messages, context windows,
  timestamps, project metadata, and source paths before concluding a thread is
  the right one.
- Do not include the active investigation thread in recall results when it can
  pollute ranking. Use `--exclude-current` or `--exclude-thread`.

## References And IDs

- `thread_id` is the session UUID from the JSONL filename.
- `message_id` is `{thread_id}:m:{ordinal}`.
- `event_id` is `{thread_id}:e:{ordinal}`.
- Exact thread commands accept these thread references:
  - bare UUID
  - `codex://threads/<uuid>`
  - rollout JSONL path
  - rollout JSONL filename
- Message commands accept stable message ids. When an error includes
  `normalized_input`, use that value in the next exact command.

## Primary Commands

Use `codex-threads <subcommand> --help` for the complete current CLI surface.
These are the command shapes most useful to agents:

```text
codex-threads --json recall <query> [--project <cwd-or-slug>] [--limit-threads 8] [--context-window 6] [--include thread,context,text,events-summary] [--exclude-thread <thread-ref>] [--exclude-current]
codex-threads --json threads search <query> [--project <cwd-or-slug>] [--limit 20] [--include thread,events-summary] [--exclude-thread <thread-ref>] [--exclude-current]
codex-threads --json messages search <query> [--project <cwd-or-slug>] [--limit 20] [--include thread,context,text,events-summary] [--context-window 2] [--exclude-thread <thread-ref>] [--exclude-current]
codex-threads --json threads resolve <query>
codex-threads --json threads read <thread-ref>
codex-threads --json threads timeline <thread-ref> [--around <message-id>] [--window 3] [--cursor 0]
codex-threads --json messages list [--project <cwd-or-slug>] [--thread <thread-ref>] [--role user|assistant] [--order asc|desc] [--limit 20]
codex-threads --json messages read <message-id>
codex-threads --json messages context <message-id> [--before 2] [--after 2]
codex-threads --json events read <thread-ref> [--limit 50]
codex-threads --json projects list [--limit 50]
codex-threads --json projects recent --project <cwd-or-slug> [--limit 5]
codex-threads --json doctor
```

## Rich Output Knobs

- `--include thread` adds richer thread metadata such as title, cwd, archived
  status, and source path.
- `--include context` adds neighboring messages around search hits.
- `--include text` includes full text fields up to `--max-text-bytes`.
- `--include events-summary` adds compact tool/function call summaries.
- `--context-window`, `--max-text-bytes`, `--max-context-bytes`, and `--cursor`
  bound large outputs. Continue from `next_cursor` when present.
- `--project` accepts a project slug, exact cwd, or unique substring of either.
  Ambiguous project filters return candidates instead of guessing.

## Output Contract

`recall` returns thread-deduped candidates. Read these fields first:

- `data.candidates[].thread`: metadata for the candidate thread.
- `matched_messages[]`: messages that matched the query.
- `context_windows[]`: nearby conversation context.
- `events_summary[]`: compact tool calls, commands, cwd, exit status, duration,
  output snippets, and error classifications when requested.
- `score`, `score_breakdown`, `matched_fields`, `recency_rank`,
  `project_match`, and `ambiguity_reason`: deterministic ranking evidence.
- `suggested_next_commands[]`: preferred exact follow-up commands.
- `cursor`, `next_cursor`, `truncated`, and `truncate_policy`: pagination and
  truncation state.

Read envelope metadata too:

- `meta.auto_sync_performed`
- `meta.sync_required`
- `meta.index_last_sync_at`
- `meta.skipped_file_count`
- `meta.stale_index_possible`

Ambiguous and not-found errors are actionable. Inspect `error.details` for
`candidate_ids`, `retry_with`, `normalized_input`, `not_found_scope`, and
`suggested_next_commands`.

## Useful JQ Snippets

```bash
# Candidate ids and ranking evidence from recall.
codex-threads --json recall "retry policy" --limit-threads 5 |
  jq '.data.candidates[] | {thread_id: .thread.thread_id, score, matched_fields, recency_rank}'

# Suggested exact follow-up commands.
codex-threads --json recall "schema update" --limit-threads 3 |
  jq -r '.data.candidates[].suggested_next_commands[]?.command'

# Top message hits with neighboring context.
codex-threads --json messages search "sandbox policy" --include thread,context --limit 5 |
  jq '.data.items[] | {message_id, thread_id, thread_title, context}'

# Earliest user message in a workspace.
codex-threads --json messages list --project /Users/me/Projects/sweatshop --role user --order asc --limit 1 |
  jq '.data.items[0] | {message_id, thread_id, text}'
```

## Operational Details

- Default scope excludes subagent threads from recall/search/list results.
  Exact reads still work for any indexed thread when you already know the id.
- Projects are derived from `session_meta.payload.cwd`, falling back to the
  first primary `turn_context.payload.cwd`. Archive paths are not project ids.
- Titles come from `~/.codex/session_index.jsonl` when available, then fall
  back to the first user message, then the UUID.
- Read/search/list/recall commands lazily auto-sync when the index is stale.
  If another process holds the SQLite write lock, reads fall back to the
  existing index rather than failing.
- Events store source byte offsets, not duplicated payload blobs. `events read`
  rehydrates payloads from the JSONL file, so source archives must remain on
  disk and unmodified.
- Use `sync --rebuild` only when you suspect derived-index corruption or need
  to pick up a schema change. During a long rebuild, poll `doctor` and inspect
  `data.sync.progress`.
- Stable exit codes: `0` ok, `2` usage error, `3` archive not found,
  `4` index missing, `5` not found, `6` ambiguous, `7` sync failed.
