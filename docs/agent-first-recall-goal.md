# Agent-First Recall Goal

Implement agent-first recall improvements for `codex-threads`.

## Context

`codex-threads` is primarily used by agents to recover prior Codex work from
local archives. Optimize for rich, structured, stable JSON that helps an agent
decide what to read next. Do not optimize for pretty human display. Keep
existing commands and JSON envelopes backward compatible unless explicitly
versioned.

## Before Editing

- Read `AGENTS.md` if present, `README.md`, and
  `skills/recall-codex-threads/SKILL.md`.
- Inspect the current command surface and tests.
- Keep source archives read-only.
- Do not post external comments or take external actions.

## Required Improvements

1. Add a high-level `recall` command.
   - Example: `codex-threads --json recall "firecrawl scrapling web scraping" --limit-threads 8 --context-window 6`
   - Return thread-deduped candidates with matched messages, context windows,
     thread metadata, archive status, source paths, relevance metadata, and
     suggested next commands.
   - Reduce the current multi-step workflow: `doctor -> search -> context -> thread read`.

2. Add input normalization for thread/message references.
   - Support bare UUIDs, `codex://threads/<uuid>`, rollout JSONL paths,
     rollout filenames, and stable message ids where applicable.
   - Apply consistently to `threads read`, `threads resolve`, `events read`,
     `messages context`, and `recall`.
   - Return `normalized_input` in JSON meta or error details where useful.

3. Add rich search output mode.
   - Extend `threads search` and `messages search` with opt-in `--include`
     values such as `thread,context,text,events-summary`.
   - Include thread title, `project_cwd`, archived status, source path, full
     text when requested, and nearby context when requested.
   - Preserve current lightweight default output.

4. Add ranking and explainability metadata.
   - Return `score`, `score_breakdown`, `matched_fields`, `recency_rank`,
     `project_match`, and `ambiguity_reason` where applicable.
   - Use simple deterministic scoring if needed.

5. Add result exclusion support.
   - Add repeatable `--exclude-thread <thread-id-or-uri>` where relevant.
   - Add `--exclude-current` if current thread id can be discovered. If it
     cannot, return an actionable error explaining `--exclude-thread`.
   - Use this in `recall` and search commands.

6. Deduplicate recall results by thread.
   - Group multiple message hits under one candidate thread.
   - Use `matched_messages[]` instead of duplicate top-level candidates.

7. Add a timeline or turn-oriented view.
   - Example: `codex-threads --json threads timeline <thread-id> --around <message-id> --window 3`
   - Return user prompts, assistant messages, function/tool calls, tool outputs,
     exit codes, and failures grouped by turn where possible.

8. Add pagination and chunking controls for large agent outputs.
   - Add controls such as `--max-context-bytes`, `--max-text-bytes`,
     `--cursor`, or an equivalent stable mechanism.
   - Return `next_cursor`, `truncated`, and `truncate_policy` when output is
     truncated.

9. Add tool-call summary support.
   - Index or derive tool/function calls from events.
   - Include command, cwd, exit code, status, duration, output snippet, and
     error classification where available.
   - Expose through timeline and optionally `recall --include events-summary`.

10. Include index health metadata in read/search/recall results.
    - Add meta fields such as `auto_sync_performed`, `sync_required`,
      `index_last_sync_at`, `skipped_file_count`, and `stale_index_possible`.
    - Keep the existing envelope contract intact.

11. Make errors agent-actionable.
    - Error details should include useful fields such as
      `suggested_next_commands`, `normalized_input`, `candidate_ids`,
      `retry_with`, or `not_found_scope`.
    - Ambiguous and not-found errors should help an agent choose the next
      command without guessing.

12. Update documentation and skill instructions for agent use.
    - Update `README.md` with the new command surface and JSON examples.
    - Update `skills/recall-codex-threads/SKILL.md` to prefer `recall` first.
    - Document URI handling, current-thread exclusion, rich includes, timeline
      use, pagination, ambiguity handling, and output contracts.
    - Include examples showing one-call context recovery and drill-down only
      when needed.

## Tests And Verification

- Add or update integration tests in `tests/cli.rs`.
- Cover URI normalization, recall with thread-deduped hits, current-thread
  exclusion, rich include fields, timeline/tool-call summaries, pagination or
  truncation metadata, and actionable ambiguous/not-found errors.
- Run `cargo fmt`.
- Run `cargo test`.
- Run a live smoke test against local archives:
  - `codex-threads --json doctor`
  - one representative `codex-threads --json recall ...` query
- Report exact commands and pass/fail results.

## Implementation Guidance

- Prefer additive changes and backward compatibility.
- Keep lightweight existing commands usable for scripts.
- Use stable JSON field names and deterministic ordering.
- If the full scope is too large for one pass, implement in this order:
  1. input normalization
  2. `recall` with grouped candidates and context windows
  3. rich include fields
  4. timeline/tool-call summaries
  5. docs and skill workflow updates
- Do not silently drop requested behavior. If something remains incomplete,
  clearly mark what remains and why.
