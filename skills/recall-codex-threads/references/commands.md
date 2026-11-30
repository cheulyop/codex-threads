# Archive Retrieval Reference

Read for exact IDs, deeper commands, output interpretation, pagination, or index diagnostics.

## References And IDs

- `thread_id` is the logical session UUID from the JSONL filename (`<thread_id>_<segment_id>.jsonl` resolves to `<thread_id>`).
- `message_id` is `{thread_id}:m:{ordinal}` (stable within an index schema version; may be renumbered across schema upgrades/rebuilds). When `--follow-fork` stitches inherited ancestor history, inherited messages use branch-aware IDs `{owner_thread_id}@{segment_id}:m:{ordinal}` (and events use `{owner_thread_id}@{segment_id}:e:{ordinal}`) so they never silently alias a rewound parent's canonical IDs.
- `event_id` is `{thread_id}:e:{ordinal}`.
- Exact thread commands accept these thread references:
  - bare UUID (logical thread id or paginated segment id)
  - `codex://threads/<uuid>`
  - rollout JSONL path
  - rollout JSONL filename
- Message commands accept stable message ids. When an error includes
  `normalized_input`, use that value in the next exact command.

## Primary Commands

Use `codex-threads <subcommand> --help` for the complete current CLI surface.
Add `--no-sync` before any subcommand to skip index writes (reads existing SQLite index read-only, or falls back to direct archive parsing for exact thread commands).
These are the command shapes most useful to agents:

```text
codex-threads --json recall <query> [--project <cwd-or-slug>] [--limit-threads 8] [--context-window 6] [--include thread,context,text,events-summary] [--exclude-thread <thread-ref>] [--exclude-current]
codex-threads --json threads search <query> [--project <cwd-or-slug>] [--limit 20] [--include thread,events-summary] [--exclude-thread <thread-ref>] [--exclude-current]
codex-threads --json messages search <query> [--project <cwd-or-slug>] [--phase commentary|final_answer] [--limit 20] [--include thread,context,text,events-summary] [--context-window 2] [--exclude-thread <thread-ref>] [--exclude-current]
codex-threads --json threads resolve <query>
codex-threads --json threads read <thread-ref>
codex-threads --json threads overview <thread-ref> [--max-turns 50] [--cursor 0] [--max-text-bytes 600] [--follow-fork]
codex-threads --json threads branches <thread-ref>
codex-threads --json threads timeline <thread-ref> [--around <message-id>] [--window 3] [--cursor 0] [--follow-fork]
codex-threads --json messages list [--project <cwd-or-slug>] [--thread <thread-ref>] [--role user|assistant] [--phase commentary|final_answer] [--follow-fork] [--order asc|desc] [--limit 20]
codex-threads --json messages read <message-id>
codex-threads --json messages context <message-id> [--before 2] [--after 2]
codex-threads --json events read <thread-ref> [--order asc|desc] [--limit 50]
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
- `meta.direct_read` (present and `true` when served directly from archive JSONL without SQLite writes)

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
