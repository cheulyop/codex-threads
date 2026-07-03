# codex-threads

`codex-threads` is a local CLI for querying Codex session archives and selected live app-server thread operations with stable JSON, predictable errors, and minimal noise.

It is designed for repeated agent use against local `~/.codex` data, not as a hosted service or GUI.

> **Scope.** This is a personal tool published for convenience. No support is
> guaranteed, external contributions aren't accepted, and behavior may change
> between releases.

## What It Does

- Indexes local Codex archives from `~/.codex/sessions/**` and `~/.codex/archived_sessions/**`
- Derives a project dimension from in-band `cwd` metadata instead of archive layout
- Exposes normalized `projects`, `threads`, `messages`, and `events` reads
- Adds an agent-first `recall` command that groups evidence by thread
- Adds a `doctor` check for archive discovery, index health, and sync readiness
- Adds project-scoped "recent threads" and message-context reads for faster recall
- Adds rich search includes, URI normalization, current-thread exclusion, and
  turn/tool-call timeline reads for agent workflows
- Adds read-only `live threads list/read` commands backed by `codex app-server`
- Adds guarded `live messages send --detach` submission through `codex app-server`
- Supports exact reads by stable ids after discovery/search
- Keeps machine-readable output stable with `--json`

## Install

### 1. Install the CLI

Pinned to a specific version (reproducible across machines):

```bash
cargo install --git https://github.com/0xmrwn/codex-threads --tag v0.1.0 --locked
```

Always-latest (re-run with `--force` to upgrade in place):

```bash
cargo install --git https://github.com/0xmrwn/codex-threads --tag latest --locked --force
```

The `latest` tag is automatically moved to the newest released commit by
[`.github/workflows/move-latest.yml`](.github/workflows/move-latest.yml)
whenever a release is published or edited.

Both install commands build from source — one-time ~20s compile per machine,
no precompiled binaries. After install, run the CLI normally:

```bash
codex-threads --help
```

### 2. Optional: install the skill so agents discover it

`codex-threads` ships a `recall-codex-threads` skill under
[`skills/recall-codex-threads/`](skills/recall-codex-threads/SKILL.md). Install
it globally into any supported agent with [`vercel-labs/skills`](https://github.com/vercel-labs/skills):

```bash
npx skills add 0xmrwn/codex-threads -g -a claude-code -a codex -y
```

The same SKILL.md works for Claude Code, Codex, and the other 40+ agents
`skills` supports — the package symlinks a single canonical copy into each
agent's skills dir, so one `npx skills update` later propagates to all of
them at once. Skill install and CLI install are independent; you can have
either without the other.

## Common Commands

```bash
codex-threads --json sync
codex-threads --json doctor
codex-threads --json recall "firecrawl scrapling web scraping" --limit-threads 8 --context-window 6
codex-threads --json projects list
codex-threads --json projects recent --project /Users/me/Projects/sweatshop --limit 5
codex-threads --json threads list --project /Users/me/Projects/sweatshop --order asc --limit 1
codex-threads --json threads search "build a CLI" --limit 20 --include thread,events-summary
codex-threads --json threads search "refactor index" --project /Users/me/Projects/sweatshop
codex-threads --json threads resolve "tweet idea"
codex-threads --json threads read <thread-id-or-codex-uri>
codex-threads --json threads timeline <thread-id-or-codex-uri> --around <message-id> --window 3
codex-threads --json messages list --project /Users/me/Projects/sweatshop --role user --order asc --limit 1
codex-threads --json messages list --thread <thread-id-or-codex-uri> --order asc --limit 200
codex-threads --json messages search "archive format" --project /Users/me/Projects/sweatshop --limit 20 --include thread,context,text
codex-threads --json messages read <message-id>
codex-threads --json messages context <message-id> --before 2 --after 2
codex-threads --json events read <thread-id> --limit 50
codex-threads --json live threads list --limit 5
codex-threads --json live threads read <thread-id> --include-turns
codex-threads --json live messages send --thread <thread-id> --text "Continue" --yes
codex-threads --json index stats
codex-threads --json debug paths
```

## Behavior

- Source archives are read-only
- The derived index lives under `$CODEX_HOME/codex-threads/index.sqlite` or `~/.codex/codex-threads/index.sqlite`
- `sync` is explicit, but read/search commands also auto-sync when the index is missing or stale
- If another `codex-threads` process is already syncing, read commands fall back to the current index instead of failing on a write lock
- Project identity is derived from per-session `cwd` values. Unlike `claude-threads`, Codex archives are date-based, so there is no path-native `projects/{slug}/` tree to inspect
- Derived `project_slug` values use a collision-free escaped encoding of `cwd`, so `--project` is usually easiest to use with the full workspace path shown in `projects list`
- `threads search` and `messages search` accept `--project`, which matches exact project slug, exact `cwd`, or a unique substring of either
- `threads search` and `messages search` accept `--include thread,context,text,events-summary` for richer agent evidence while keeping the default lightweight output stable
- `recall` performs a thread-deduped agent workflow in one call: search messages and threads, group hits by thread, attach context windows, return relevance metadata, and provide exact next-command arguments
- `--exclude-thread <id-or-uri>` and `--exclude-current` help agents avoid contaminating recall/search results with the active investigation thread
- `threads list` and `messages list` provide chronological ordering with `--order asc|desc`; `messages list` also supports `--role user|assistant` for questions like "what was my first message in this project?"
- `messages list --thread <id-or-uri>` lists normalized messages in one exact thread without requiring raw event inspection
- `projects recent` gives a short "what happened most recently in this project?" view without needing to remember the `threads list --project ... --order desc` shape
- `messages context` lets you take a discovered `message_id` and fetch just the neighboring messages around it
- `threads timeline` returns a turn-oriented view with user/assistant messages, tool/function calls, tool outputs, exit codes, durations, and error classifications where available
- Exact thread inputs accept bare UUIDs, `codex://threads/<uuid>`, rollout JSONL paths, and rollout filenames. Message inputs accept stable ids like `<thread-id>:m:<ordinal>` and URI-prefixed forms where applicable
- JSON `meta` on read/search/recall commands includes index-health fields when available: `sync_required`, `index_last_sync_at`, `skipped_file_count`, and `stale_index_possible`
- Ambiguous and not-found errors include agent-actionable details such as `candidate_ids`, `retry_with`, `normalized_input`, and `suggested_next_commands` where applicable
- `doctor` is intentionally read-only: it reports archive discovery, index state, and whether a sync is needed without mutating the derived index
- `doctor` also exposes live `sync.progress` when a long-running rebuild is in flight, so you can poll one command instead of guessing whether the indexer is still moving
- `live` commands spawn `codex app-server --stdio`, perform the app-server JSON-RPC initialize handshake, and call app-server APIs without reading or writing the archive index
- `live threads list/read` are read-only
- `live messages send` calls app-server `turn/start`, requires `--yes`, and currently returns immediately in detach mode after app-server accepts the turn
- Creating threads, delegation helpers, steering, and `--wait` streaming are not implemented in this archive CLI yet

## Agent-First Recall

For agent use, prefer one rich `recall` call before reaching for primitive
search/read commands:

```bash
codex-threads --json recall "firecrawl scrapling web scraping" \
  --project /Users/me/Projects/sweatshop \
  --limit-threads 8 \
  --context-window 6 \
  --include events-summary,text \
  --exclude-thread codex://threads/<current-thread-id>
```

The response is grouped by thread:

- `data.candidates[].thread` is the exact thread record with archive status and source path
- `matched_messages[]` contains all matching messages for that candidate thread
- `context_windows[]` contains neighboring messages around each hit
- `events_summary[]` contains extracted tool/function call evidence when requested
- `score`, `score_breakdown`, `matched_fields`, `recency_rank`, and `ambiguity_reason` help an agent compare candidates
- `suggested_next_commands[]` contains exact drill-down commands
- `next_cursor`, `truncated`, and `truncate_policy` support deterministic follow-up reads

Use `threads timeline` when the question is "what happened in this thread?"
rather than "which thread is relevant?":

```bash
codex-threads --json threads timeline codex://threads/<thread-id> \
  --around <thread-id>:m:42 \
  --window 3
```

## Output Contract

Every `--json` command writes a single JSON envelope to stdout with:

- `schema_version`
- `command`
- `ok`
- `data`
- `meta`
- `error`

For read/search/recall commands, `meta` may also include:

- `auto_sync_performed`
- `sync_required`
- `index_last_sync_at`
- `skipped_file_count`
- `stale_index_possible`

Diagnostics and warnings go to stderr.

## Development

```bash
cargo test
cargo fmt
```
