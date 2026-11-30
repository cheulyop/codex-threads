use crate::error::{AppError, ErrorCode, io_error, sync_failed};
use crate::paths::ResolvedPaths;
use camino::Utf8PathBuf;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredFile {
    pub thread_id: String,
    pub segment_id: String,
    pub path: Utf8PathBuf,
    pub archived: bool,
    pub size: i64,
    pub mtime_ns: i64,
}

#[derive(Debug, Clone)]
pub struct TitleInfo {
    pub thread_name: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ArchiveInventory {
    pub files: Vec<DiscoveredFile>,
    pub titles: BTreeMap<String, TitleInfo>,
    pub session_index_mtime_ns: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct HistoryBase {
    pub thread_id: String,
    pub end_ordinal_exclusive: Option<i64>,
    pub end_byte_offset: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct IndexedSegment {
    pub segment_id: String,
    pub thread_id: String,
    pub path: Utf8PathBuf,
    pub parent_segment_id: Option<String>,
    pub base_thread_id: Option<String>,
    pub base_end_byte_offset: Option<i64>,
    pub base_end_ordinal_exclusive: Option<i64>,
    pub effective_read_byte_limit: Option<i64>,
    pub is_active: bool,
    pub is_leaf: bool,
    pub chain_order: Option<i64>,
    pub started_at: Option<String>,
    pub archived: bool,
    pub size: i64,
    pub mtime_ns: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexedCompaction {
    pub thread_id: String,
    pub ordinal: i64,
    pub event_id: String,
    pub timestamp: Option<String>,
    pub window_number: Option<i64>,
    pub window_id: Option<String>,
    pub previous_window_id: Option<String>,
    pub replacement_history_count: Option<i64>,
    pub inherited: bool,
}

#[derive(Debug, Clone)]
pub struct IndexedThread {
    pub thread_id: String,
    pub project_slug: Option<String>,
    pub project_cwd: Option<String>,
    pub path: Utf8PathBuf,
    pub archived: bool,
    pub default_scope: bool,
    pub title: Option<String>,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub source_kind: String,
    pub thread_source: Option<String>,
    pub is_side_chat: bool,
    pub cwd: Option<String>,
    pub cli_version: Option<String>,
    pub has_subagents: bool,
    pub message_count: i64,
    pub event_count: i64,
    pub search_text: String,
    pub forked_from_id: Option<String>,
    pub forked_from_ordinal_exclusive: Option<i64>,
    pub active_segment_id: Option<String>,
    pub segment_count: i64,
    pub abandoned_branch_count: i64,
    pub compaction_count: i64,
    pub last_status: Option<String>,
    pub has_incomplete_history: bool,
    pub branch_ambiguous: bool,
}

#[derive(Debug, Clone)]
pub struct IndexedMessage {
    pub message_id: String,
    pub thread_id: String,
    pub ordinal: i64,
    pub turn_id: Option<String>,
    pub role: String,
    pub kind: String,
    pub phase: Option<String>,
    pub timestamp: Option<String>,
    pub text: String,
    pub snippet: String,
    pub inherited: bool,
    pub source_thread_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct IndexedEvent {
    pub event_id: String,
    pub thread_id: String,
    pub ordinal: i64,
    pub timestamp: Option<String>,
    pub record_type: String,
    pub payload_type: Option<String>,
    pub file_path: Utf8PathBuf,
    pub byte_start: i64,
    pub byte_len: i64,
    pub inherited: bool,
}

#[derive(Debug, Clone)]
pub struct ParsedThread {
    pub thread: IndexedThread,
    pub messages: Vec<IndexedMessage>,
    pub events: Vec<IndexedEvent>,
    pub segments: Vec<IndexedSegment>,
    pub compactions: Vec<IndexedCompaction>,
    pub indexed_files: Vec<DiscoveredFile>,
    pub skipped_files: Vec<(DiscoveredFile, String)>,
    pub ancestor_thread_ids: Vec<String>,
}

#[derive(Debug, Clone)]
struct SegmentHeader {
    file: DiscoveredFile,
    started_at: Option<String>,
    last_timestamp: Option<String>,
    history_base: Option<HistoryBase>,
    forked_from_id: Option<String>,
    forked_from_ordinal_exclusive: Option<i64>,
}

#[derive(Debug, Clone)]
struct ChainEntry {
    file: DiscoveredFile,
    byte_limit: Option<i64>,
    ordinal_limit: Option<i64>,
    inherited: bool,
    source_thread_id: String,
}

pub fn discover_archives(paths: &ResolvedPaths) -> Result<ArchiveInventory, AppError> {
    let mut files = Vec::new();
    let sessions_exists = paths.sessions_root.exists();
    let archived_exists = paths.archived_root.exists();

    if !sessions_exists && !archived_exists {
        return Err(AppError::with_details(
            ErrorCode::ArchiveNotFound,
            "could not find Codex archive roots",
            serde_json::json!({
                "sessions_root": paths.sessions_root,
                "archived_root": paths.archived_root,
            }),
        ));
    }

    if sessions_exists {
        collect_files(&paths.sessions_root, false, true, &mut files)?;
    }
    if archived_exists {
        collect_files(&paths.archived_root, true, true, &mut files)?;
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let (titles, session_index_mtime_ns) = load_session_index(paths)?;

    Ok(ArchiveInventory {
        files,
        titles,
        session_index_mtime_ns,
    })
}

pub fn parse_thread_group(
    files: &[DiscoveredFile],
    title_info: Option<&TitleInfo>,
) -> Result<ParsedThread, AppError> {
    parse_thread_group_internal(files, title_info, None, false)
}

pub fn parse_thread_with_forks(
    inventory: &ArchiveInventory,
    logical_thread_id: &str,
    follow_fork: bool,
) -> Result<Option<ParsedThread>, AppError> {
    let group_files: Vec<DiscoveredFile> = inventory
        .files
        .iter()
        .filter(|file| file.thread_id == logical_thread_id)
        .cloned()
        .collect();
    if group_files.is_empty() {
        return Ok(None);
    }
    let parsed = parse_thread_group_internal(
        &group_files,
        inventory.titles.get(logical_thread_id),
        Some(inventory),
        follow_fork,
    )?;
    Ok(Some(parsed))
}

fn parse_thread_group_internal(
    files: &[DiscoveredFile],
    title_info: Option<&TitleInfo>,
    inventory: Option<&ArchiveInventory>,
    follow_fork: bool,
) -> Result<ParsedThread, AppError> {
    if files.is_empty() {
        return Err(sync_failed("cannot parse empty thread file group"));
    }

    let logical_thread_id = files[0].thread_id.clone();

    let mut raw_headers = Vec::new();
    let mut skipped_files = Vec::new();
    for file in files {
        match peek_segment_header(file) {
            Ok(header) => raw_headers.push(header),
            Err(error) if matches!(error.code(), ErrorCode::SyncFailed) => {
                skipped_files.push((file.clone(), error.to_string()));
            }
            Err(error) => return Err(error),
        }
    }

    if raw_headers.is_empty() {
        let reason = skipped_files
            .first()
            .map(|(_, reason)| reason.clone())
            .unwrap_or_else(|| "no readable segment files in thread group".to_string());
        return Err(sync_failed(reason));
    }

    // Deduplicate copies of the same segment_id across sessions/ and archived_sessions/
    // while keeping all valid files tracked for index freshness.
    let all_valid_files: Vec<DiscoveredFile> = raw_headers.iter().map(|h| h.file.clone()).collect();
    let headers = deduplicate_segment_headers(raw_headers);

    let chain_plan = build_segment_chain(&logical_thread_id, &headers);
    let mut full_chain: Vec<ChainEntry> = Vec::new();
    let mut ancestor_thread_ids: Vec<String> = Vec::new();
    let mut incomplete_ancestry = false;

    if follow_fork {
        if let Some(inv) = inventory {
            if let Some(root_base) = chain_plan.root_external_base.as_ref() {
                let (ancestors, anc_ids, anc_incomplete) =
                    collect_ancestor_chain(inv, root_base, &logical_thread_id);
                full_chain.extend(ancestors);
                ancestor_thread_ids = anc_ids;
                incomplete_ancestry = anc_incomplete;
            }
        }
    }

    for (file, byte_limit, ordinal_limit) in &chain_plan.active_chain {
        full_chain.push(ChainEntry {
            file: file.clone(),
            byte_limit: *byte_limit,
            ordinal_limit: *ordinal_limit,
            inherited: false,
            source_thread_id: logical_thread_id.clone(),
        });
    }

    let mut event_ordinal: i64 = 0;
    let mut message_ordinal: i64 = 0;
    let mut all_messages: Vec<IndexedMessage> = Vec::new();
    let mut all_events: Vec<IndexedEvent> = Vec::new();
    let mut all_compactions: Vec<IndexedCompaction> = Vec::new();
    let mut inherited_messages: Vec<IndexedMessage> = Vec::new();
    let mut inherited_events: Vec<IndexedEvent> = Vec::new();
    let mut inherited_compactions: Vec<IndexedCompaction> = Vec::new();
    let mut primary_events: Vec<IndexedEvent> = Vec::new();
    let mut tail_messages: Vec<IndexedMessage> = Vec::new();
    let mut tail_events: Vec<IndexedEvent> = Vec::new();
    let mut tail_compactions: Vec<IndexedCompaction> = Vec::new();

    let mut started_at: Option<String> = None;
    let mut last_timestamp: Option<String> = None;
    let mut session_cwd: Option<String> = None;
    let mut first_turn_context_cwd: Option<String> = None;
    let mut tail_turn_context_cwd: Option<String> = None;
    let mut cli_version: Option<String> = None;
    let mut source_kind = "unknown".to_string();
    let mut thread_source: Option<String> = None;
    let mut is_side_chat = false;
    let mut default_scope = true;
    let mut has_subagents = false;
    let mut related_thread_ids: BTreeSet<String> = BTreeSet::new();
    let mut derived_title: Option<String> = None;
    let mut foreign_session_meta_seen = false;
    let mut tail_block_started = false;
    let mut current_turn_id: Option<String> = None;
    let mut last_user_text_in_turn: Option<(String, String)> = None;
    let mut last_assistant_in_turn: Option<(String, Option<String>, String, usize, Option<usize>)> =
        None;
    let mut last_status: Option<String> = None;
    let mut primary_session_meta_seen = false;
    let mut chain_forked_from_id = chain_plan.forked_from_id.clone();
    let mut chain_forked_from_ordinal = chain_plan.forked_from_ordinal_exclusive;

    let mut completed_own_segments = 0usize;
    let mut has_incomplete_history = !skipped_files.is_empty() || incomplete_ancestry;
    let mut failed_segment_paths: BTreeSet<String> = BTreeSet::new();
    let mut source_msg_ordinals: BTreeMap<String, i64> = BTreeMap::new();
    let mut source_event_ordinals: BTreeMap<String, i64> = BTreeMap::new();
    let mut prev_source_thread_id: Option<String> = None;

    for (seg_idx, entry) in full_chain.iter().enumerate() {
        let file = &entry.file;
        let byte_limit = entry.byte_limit;
        let ordinal_limit = entry.ordinal_limit;
        let is_inherited = entry.inherited;
        let owner_tid = &entry.source_thread_id;
        let seg_id = &file.segment_id;
        let source_thread_changed = prev_source_thread_id.as_deref() != Some(owner_tid.as_str());

        let handle = File::open(&file.path)
            .map_err(|error| io_error(&format!("failed to open {}", file.path), error))?;
        let mut reader = BufReader::new(handle);
        let mut line = String::new();
        let mut offset: i64 = 0;

        // Stage per-segment outputs so a corrupt line midway doesn't leave partial
        // records or wipe out valid ancestor segments.
        let mut seg_event_ordinal = event_ordinal;
        let mut seg_message_ordinal = message_ordinal;
        let mut seg_owner_event_ordinal =
            source_event_ordinals.get(owner_tid).copied().unwrap_or(0);
        let mut seg_owner_msg_ordinal = source_msg_ordinals.get(owner_tid).copied().unwrap_or(0);
        let mut seg_local_event_ordinal: i64 = 0;
        let mut seg_local_msg_ordinal: i64 = 0;
        let mut seg_messages: Vec<IndexedMessage> = Vec::new();
        let mut seg_events: Vec<IndexedEvent> = Vec::new();
        let mut seg_compactions: Vec<IndexedCompaction> = Vec::new();
        let mut seg_primary_events: Vec<IndexedEvent> = Vec::new();
        let mut seg_tail_messages = tail_messages.clone();
        let mut seg_tail_events = tail_events.clone();
        let mut seg_tail_compactions = tail_compactions.clone();
        let mut seg_tail_block_started = tail_block_started;
        let mut seg_tail_turn_context_cwd = tail_turn_context_cwd.clone();
        // Reset turn & deduplication state when crossing a fork boundary (different source thread),
        // while preserving it across paginated segments of the same thread.
        let mut seg_current_turn_id = if source_thread_changed {
            None
        } else {
            current_turn_id.clone()
        };
        let mut seg_last_user_text = if source_thread_changed {
            None
        } else {
            last_user_text_in_turn.clone()
        };
        let mut seg_last_assistant = if source_thread_changed {
            None
        } else {
            last_assistant_in_turn.clone()
        };
        let mut seg_last_timestamp = last_timestamp.clone();
        let mut seg_last_status = last_status.clone();
        let mut seg_started_at = started_at.clone();
        let mut seg_session_cwd = session_cwd.clone();
        let mut seg_first_turn_context_cwd = first_turn_context_cwd.clone();
        let mut seg_cli_version = cli_version.clone();
        let mut seg_source_kind = source_kind.clone();
        let mut seg_thread_source = thread_source.clone();
        let mut seg_is_side_chat = is_side_chat;
        let mut seg_default_scope = default_scope;
        let mut seg_has_subagents = has_subagents;
        let mut seg_related_thread_ids = related_thread_ids.clone();
        let mut seg_derived_title = derived_title.clone();
        let mut seg_foreign_session_meta_seen = foreign_session_meta_seen;
        let mut seg_primary_session_meta_seen = primary_session_meta_seen;
        let mut seg_forked_from_id = chain_forked_from_id.clone();
        let mut seg_forked_from_ordinal = chain_forked_from_ordinal;

        let mut parse_error: Option<String> = None;
        let mut cutoff_straddled = false;

        loop {
            if let Some(limit) = byte_limit {
                if limit < 0 {
                    has_incomplete_history = true;
                    break;
                }
                if offset >= limit {
                    break;
                }
            } else if let Some(ord_limit) = ordinal_limit {
                if ord_limit < 0 {
                    has_incomplete_history = true;
                    break;
                }
                if seg_local_event_ordinal >= ord_limit {
                    break;
                }
            }
            line.clear();
            let bytes_read = reader
                .read_line(&mut line)
                .map_err(|error| io_error(&format!("failed to read {}", file.path), error))?;
            if bytes_read == 0 {
                break;
            }

            let byte_start = offset;
            let next_offset = offset + bytes_read as i64;
            if let Some(limit) = byte_limit {
                if next_offset > limit {
                    // Record crosses the declared byte cutoff; do not surface post-cutoff data.
                    cutoff_straddled = true;
                    break;
                }
            }
            offset = next_offset;
            let trimmed = line.trim_end_matches(['\n', '\r']);
            if trimmed.is_empty() {
                continue;
            }
            seg_event_ordinal += 1;
            seg_owner_event_ordinal += 1;
            seg_local_event_ordinal += 1;

            let value: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(error) => {
                    parse_error = Some(format!(
                        "failed to parse JSONL in {} at event {}: {error}",
                        file.path, seg_event_ordinal
                    ));
                    break;
                }
            };

            let record_type = value
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            let timestamp = value
                .get("timestamp")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            if !is_inherited {
                if let Some(ts) = timestamp.as_deref() {
                    seg_last_timestamp = Some(ts.to_string());
                }
            }
            let payload = value.get("payload");
            let payload_type = payload
                .and_then(|item| item.get("type"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);

            if record_type == "session_meta" {
                let payload_thread_id = payload
                    .and_then(|item| item.get("id"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);

                if is_inherited {
                    let event = IndexedEvent {
                        event_id: format!("{owner_tid}@{seg_id}:e:{seg_local_event_ordinal}"),
                        thread_id: owner_tid.clone(),
                        ordinal: seg_event_ordinal,
                        timestamp,
                        record_type,
                        payload_type,
                        file_path: file.path.clone(),
                        byte_start,
                        byte_len: bytes_read as i64,
                        inherited: true,
                    };
                    seg_events.push(event);
                    continue;
                }

                if let Some(thread_id) = payload_thread_id.clone() {
                    seg_related_thread_ids.insert(thread_id.clone());
                    if thread_id != logical_thread_id && thread_id != file.segment_id {
                        seg_has_subagents = true;
                    }
                }

                let applies_to_primary = payload_thread_id
                    .as_deref()
                    .map(|thread_id| thread_id == logical_thread_id || thread_id == file.segment_id)
                    .unwrap_or(true);
                if applies_to_primary {
                    if seg_started_at.is_none() {
                        seg_started_at = payload
                            .and_then(|item| item.get("timestamp"))
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned);
                    }
                    if seg_session_cwd.is_none() {
                        seg_session_cwd = payload
                            .and_then(|item| item.get("cwd"))
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned);
                    }
                    if seg_cli_version.is_none() {
                        seg_cli_version = payload
                            .and_then(|item| item.get("cli_version"))
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned);
                    }
                    if seg_thread_source.is_none() {
                        seg_thread_source = payload
                            .and_then(|item| item.get("thread_source"))
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned);
                    }
                    if seg_forked_from_id.is_none() {
                        seg_forked_from_id = payload
                            .and_then(|item| item.get("forked_from_id"))
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned);
                    }
                    if seg_forked_from_ordinal.is_none() {
                        seg_forked_from_ordinal = payload
                            .and_then(|item| item.get("forked_from_ordinal_exclusive"))
                            .and_then(Value::as_i64);
                    }
                    if !seg_primary_session_meta_seen {
                        if let Some(source) = payload.and_then(|item| item.get("source")) {
                            let (kind, is_default_scope) = classify_source(source);
                            seg_source_kind = kind;
                            seg_default_scope = is_default_scope;
                            if !is_default_scope {
                                seg_has_subagents = true;
                            }
                        }
                        seg_primary_session_meta_seen = true;
                    }
                } else {
                    seg_has_subagents = true;
                    seg_foreign_session_meta_seen = true;
                }

                if applies_to_primary
                    && !follow_fork
                    && (seg_idx == 0
                        || (primary_events.is_empty() && seg_primary_events.is_empty()))
                {
                    seg_primary_events.push(IndexedEvent {
                        event_id: format!("{owner_tid}:e:{seg_owner_event_ordinal}"),
                        thread_id: owner_tid.clone(),
                        ordinal: seg_event_ordinal,
                        timestamp,
                        record_type,
                        payload_type,
                        file_path: file.path.clone(),
                        byte_start,
                        byte_len: bytes_read as i64,
                        inherited: false,
                    });
                } else if applies_to_primary {
                    let event = IndexedEvent {
                        event_id: format!("{owner_tid}:e:{seg_owner_event_ordinal}"),
                        thread_id: owner_tid.clone(),
                        ordinal: seg_event_ordinal,
                        timestamp,
                        record_type,
                        payload_type,
                        file_path: file.path.clone(),
                        byte_start,
                        byte_len: bytes_read as i64,
                        inherited: false,
                    };
                    seg_events.push(event.clone());
                    if seg_tail_block_started {
                        seg_tail_events.push(event);
                    }
                }
                continue;
            }

            if starts_new_turn_block(&record_type, payload) {
                let incoming_turn_id = payload
                    .and_then(|item| item.get("turn_id"))
                    .and_then(Value::as_str);
                let is_same_turn = incoming_turn_id.is_some()
                    && seg_current_turn_id.as_deref() == incoming_turn_id;

                if !is_same_turn {
                    if !is_inherited {
                        seg_tail_block_started = true;
                        seg_tail_messages.clear();
                        seg_tail_events.clear();
                        seg_tail_compactions.clear();
                        seg_tail_turn_context_cwd = None;
                    }
                    seg_last_user_text = None;
                    seg_last_assistant = None;
                }
                if let Some(tid) = incoming_turn_id {
                    seg_current_turn_id = Some(tid.to_string());
                }
            }

            if !is_inherited && record_type == "turn_context" {
                let turn_context_cwd = payload
                    .and_then(|item| item.get("cwd"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                if seg_first_turn_context_cwd.is_none() {
                    seg_first_turn_context_cwd = turn_context_cwd.clone();
                }
                if seg_tail_block_started && seg_tail_turn_context_cwd.is_none() {
                    seg_tail_turn_context_cwd = turn_context_cwd;
                }
            }

            if !is_inherited && record_type == "event_msg" {
                match payload_type.as_deref() {
                    Some("task_started") => seg_last_status = Some("in_progress".to_string()),
                    Some("task_complete") => seg_last_status = Some("task_complete".to_string()),
                    Some("turn_aborted") => seg_last_status = Some("turn_aborted".to_string()),
                    _ => {}
                }
            }

            if record_type == "compacted" {
                let comp_event_id = if is_inherited {
                    format!("{owner_tid}@{seg_id}:e:{seg_local_event_ordinal}")
                } else {
                    format!("{owner_tid}:e:{seg_owner_event_ordinal}")
                };
                let compaction = IndexedCompaction {
                    thread_id: owner_tid.clone(),
                    ordinal: seg_event_ordinal,
                    event_id: comp_event_id,
                    timestamp: timestamp.clone(),
                    window_number: payload
                        .and_then(|item| item.get("window_number"))
                        .and_then(Value::as_i64),
                    window_id: payload
                        .and_then(|item| item.get("window_id"))
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned),
                    previous_window_id: payload
                        .and_then(|item| item.get("previous_window_id"))
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned),
                    replacement_history_count: payload
                        .and_then(|item| item.get("replacement_history"))
                        .and_then(Value::as_array)
                        .map(|items| items.len() as i64),
                    inherited: is_inherited,
                };
                seg_compactions.push(compaction.clone());
                if !is_inherited && seg_tail_block_started {
                    seg_tail_compactions.push(compaction);
                }
            }

            if matches!(
                payload_type.as_deref(),
                Some("function_call")
                    | Some("function_call_output")
                    | Some("custom_tool_call")
                    | Some("custom_tool_call_output")
                    | Some("exec_command_begin")
                    | Some("exec_command_end")
            ) {
                // Tool execution separates assistant messages so an identical commentary
                // before and after a tool call is never collapsed as a duplicate.
                seg_last_assistant = None;
            }

            // Detect side conversation boundary injected as a user message.
            if !is_inherited
                && record_type == "response_item"
                && payload.and_then(|p| p.get("type")).and_then(Value::as_str) == Some("message")
                && payload.and_then(|p| p.get("role")).and_then(Value::as_str) == Some("user")
            {
                if let Some(raw_text) = payload
                    .and_then(|p| p.get("content"))
                    .and_then(extract_message_text)
                {
                    if is_side_chat_boundary(&raw_text) {
                        seg_is_side_chat = true;
                    }
                }
            }

            if let Some(mut message) = extract_message(
                &value,
                &record_type,
                payload,
                timestamp.clone(),
                &logical_thread_id,
                seg_message_ordinal + 1,
                seg_current_turn_id.as_deref(),
                is_inherited,
                is_inherited.then(|| entry.source_thread_id.clone()),
            ) {
                let mut skip_emit = false;
                if message.role == "user" {
                    let explicit_turn_changed = message.turn_id.is_some()
                        && seg_current_turn_id.is_some()
                        && message.turn_id != seg_current_turn_id;
                    let is_paired_duplicate = !explicit_turn_changed
                        && seg_last_user_text.as_ref().is_some_and(
                            |(prev_text, prev_record_type)| {
                                prev_text == &message.text && prev_record_type != &record_type
                            },
                        );
                    if is_paired_duplicate {
                        skip_emit = true;
                    } else {
                        seg_last_user_text = Some((message.text.clone(), record_type.clone()));
                        seg_last_assistant = None;
                    }
                } else if message.role == "assistant" {
                    if let Some((
                        ref prev_text,
                        ref prev_phase,
                        ref prev_record_type,
                        prev_seg_idx,
                        prev_tail_idx,
                    )) = seg_last_assistant
                    {
                        // Only deduplicate paired dual-emitted copies (event_msg <-> response_item).
                        // Repeated messages from the same record type are distinct utterances.
                        if prev_text == &message.text && prev_record_type != &record_type {
                            match (prev_phase.as_deref(), message.phase.as_deref()) {
                                // Identical text and identical phase -> paired duplicate
                                (a, b) if a == b => {
                                    skip_emit = true;
                                }
                                // Unphased copy followed by phased copy -> upgrade phase in place
                                (None, Some(new_phase)) => {
                                    if prev_seg_idx >= all_messages.len() {
                                        let local_idx = prev_seg_idx - all_messages.len();
                                        if let Some(prev_msg) = seg_messages.get_mut(local_idx) {
                                            prev_msg.phase = Some(new_phase.to_string());
                                        }
                                    } else if let Some(prev_msg) =
                                        all_messages.get_mut(prev_seg_idx)
                                    {
                                        prev_msg.phase = Some(new_phase.to_string());
                                    }
                                    if let Some(t_idx) = prev_tail_idx {
                                        if let Some(prev_tail) = seg_tail_messages.get_mut(t_idx) {
                                            prev_tail.phase = Some(new_phase.to_string());
                                        }
                                    }
                                    seg_last_assistant = Some((
                                        message.text.clone(),
                                        Some(new_phase.to_string()),
                                        record_type.clone(),
                                        prev_seg_idx,
                                        prev_tail_idx,
                                    ));
                                    skip_emit = true;
                                }
                                // Phased copy followed by unphased copy -> already have richer metadata
                                (Some(_), None) => {
                                    skip_emit = true;
                                }
                                // Distinct explicit phases (e.g. commentary then final_answer) -> keep both!
                                _ => {}
                            }
                        }
                    }
                }

                if !skip_emit {
                    if let Some(tid) = message.turn_id.as_deref() {
                        seg_current_turn_id = Some(tid.to_string());
                    } else if seg_current_turn_id.is_some() {
                        message.turn_id = seg_current_turn_id.clone();
                    }
                    if !is_inherited && seg_derived_title.is_none() && message.role == "user" {
                        seg_derived_title = Some(snippet_from_text(&message.text, 72));
                    }
                    seg_message_ordinal += 1;
                    seg_owner_msg_ordinal += 1;
                    seg_local_msg_ordinal += 1;
                    message.ordinal = seg_message_ordinal;
                    message.message_id = if is_inherited {
                        format!("{owner_tid}@{seg_id}:m:{seg_local_msg_ordinal}")
                    } else {
                        format!("{owner_tid}:m:{seg_owner_msg_ordinal}")
                    };
                    let global_idx = all_messages.len() + seg_messages.len();
                    let tail_idx = if !is_inherited && seg_tail_block_started {
                        let idx = seg_tail_messages.len();
                        seg_tail_messages.push(message.clone());
                        Some(idx)
                    } else {
                        None
                    };
                    if message.role == "assistant" {
                        seg_last_assistant = Some((
                            message.text.clone(),
                            message.phase.clone(),
                            record_type.clone(),
                            global_idx,
                            tail_idx,
                        ));
                    }
                    seg_messages.push(message);
                }
            }

            let event = IndexedEvent {
                event_id: if is_inherited {
                    format!("{owner_tid}@{seg_id}:e:{seg_local_event_ordinal}")
                } else {
                    format!("{owner_tid}:e:{seg_owner_event_ordinal}")
                },
                thread_id: owner_tid.clone(),
                ordinal: seg_event_ordinal,
                timestamp,
                record_type,
                payload_type,
                file_path: file.path.clone(),
                byte_start,
                byte_len: bytes_read as i64,
                inherited: is_inherited,
            };
            seg_events.push(event.clone());
            if !is_inherited && seg_tail_block_started {
                seg_tail_events.push(event);
            }
        }

        if let Some(reason) = parse_error {
            has_incomplete_history = true;
            prev_source_thread_id = Some(owner_tid.clone());
            if is_inherited {
                // Ancestor segment was malformed; preserve incomplete flag and continue
                // parsing the child's own segments so the child remains readable.
                continue;
            }
            failed_segment_paths.insert(file.path.to_string());
            skipped_files.push((file.clone(), reason));
            // Do not commit the broken own segment; stop walking further descendants.
            break;
        }

        // If a declared history_base byte or ordinal cutoff was not reached cleanly,
        // mark history incomplete.
        if cutoff_straddled {
            has_incomplete_history = true;
        } else if let Some(limit) = byte_limit {
            if offset < limit {
                has_incomplete_history = true;
            }
        } else if let Some(ord_limit) = ordinal_limit {
            if seg_local_event_ordinal < ord_limit {
                has_incomplete_history = true;
            }
        }

        // Commit segment state
        prev_source_thread_id = Some(owner_tid.clone());
        event_ordinal = seg_event_ordinal;
        message_ordinal = seg_message_ordinal;
        source_event_ordinals.insert(owner_tid.clone(), seg_owner_event_ordinal);
        source_msg_ordinals.insert(owner_tid.clone(), seg_owner_msg_ordinal);
        if is_inherited {
            inherited_messages.extend(seg_messages.iter().cloned());
            inherited_events.extend(seg_events.iter().cloned());
            inherited_compactions.extend(seg_compactions.iter().cloned());
        }
        all_messages.extend(seg_messages);
        all_events.extend(seg_events);
        all_compactions.extend(seg_compactions);
        primary_events.extend(seg_primary_events);
        tail_messages = seg_tail_messages;
        tail_events = seg_tail_events;
        tail_compactions = seg_tail_compactions;
        tail_block_started = seg_tail_block_started;
        tail_turn_context_cwd = seg_tail_turn_context_cwd;
        current_turn_id = seg_current_turn_id;
        last_user_text_in_turn = seg_last_user_text;
        last_assistant_in_turn = seg_last_assistant;
        last_timestamp = seg_last_timestamp;
        last_status = seg_last_status;
        started_at = seg_started_at;
        session_cwd = seg_session_cwd;
        first_turn_context_cwd = seg_first_turn_context_cwd;
        cli_version = seg_cli_version;
        source_kind = seg_source_kind;
        thread_source = seg_thread_source;
        is_side_chat = seg_is_side_chat;
        default_scope = seg_default_scope;
        has_subagents = seg_has_subagents;
        related_thread_ids = seg_related_thread_ids;
        derived_title = seg_derived_title;
        foreign_session_meta_seen = seg_foreign_session_meta_seen;
        primary_session_meta_seen = seg_primary_session_meta_seen;
        chain_forked_from_id = seg_forked_from_id;
        chain_forked_from_ordinal = seg_forked_from_ordinal;
        if !is_inherited {
            completed_own_segments += 1;
        }
    }

    if completed_own_segments == 0 {
        let reason = skipped_files
            .first()
            .map(|(_, reason)| reason.clone())
            .unwrap_or_else(|| "no valid segment parsed in thread group".to_string());
        return Err(sync_failed(reason));
    }

    let use_tail_scope = foreign_session_meta_seen && !default_scope && tail_block_started;
    let messages = if use_tail_scope {
        let mut combined = inherited_messages;
        combined.extend(tail_messages);
        combined
    } else {
        all_messages
    };
    let compactions = if use_tail_scope {
        let mut combined = inherited_compactions;
        combined.extend(tail_compactions);
        combined
    } else {
        all_compactions
    };
    let mut events = primary_events;
    if use_tail_scope {
        events.extend(inherited_events);
        events.extend(tail_events);
    } else {
        events.extend(all_events);
    }

    let title = title_info
        .map(|item| item.thread_name.clone())
        .or(derived_title)
        .or_else(|| Some(logical_thread_id.clone()));
    let index_updated = title_info.and_then(|item| item.updated_at.clone());
    let updated_at = match (index_updated, last_timestamp) {
        (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => started_at.clone(),
    };
    let search_text = build_thread_search_text(title.as_deref(), &messages);
    let project_cwd = if use_tail_scope {
        session_cwd.or(tail_turn_context_cwd)
    } else {
        session_cwd.or(first_turn_context_cwd)
    }
    .map(|cwd| normalize_project_cwd(&cwd));
    let project_slug = project_cwd.as_deref().map(project_slug_from_cwd);
    let cwd = project_cwd.clone();

    let abandoned_branch_count = chain_plan
        .segments
        .iter()
        .filter(|seg| !seg.is_active && seg.is_leaf)
        .count() as i64;
    let segment_count = chain_plan.segments.len() as i64;
    let compaction_count = compactions.len() as i64;
    let indexed_files: Vec<DiscoveredFile> = all_valid_files
        .into_iter()
        .filter(|file| !failed_segment_paths.contains(file.path.as_str()))
        .collect();

    Ok(ParsedThread {
        thread: IndexedThread {
            thread_id: logical_thread_id,
            project_slug,
            project_cwd,
            path: chain_plan.active_leaf_file.path.clone(),
            archived: chain_plan.active_leaf_file.archived,
            default_scope,
            title,
            updated_at,
            started_at,
            source_kind,
            thread_source,
            is_side_chat,
            cwd,
            cli_version,
            has_subagents: has_subagents || related_thread_ids.len() > 1,
            message_count: messages.len() as i64,
            event_count: events.len() as i64,
            search_text,
            forked_from_id: chain_forked_from_id,
            forked_from_ordinal_exclusive: chain_forked_from_ordinal,
            active_segment_id: Some(chain_plan.active_leaf_file.segment_id),
            segment_count,
            abandoned_branch_count,
            compaction_count,
            last_status,
            has_incomplete_history,
            branch_ambiguous: chain_plan.branch_ambiguous,
        },
        messages,
        events,
        segments: chain_plan.segments,
        compactions,
        indexed_files,
        skipped_files,
        ancestor_thread_ids,
    })
}

fn collect_ancestor_chain(
    inventory: &ArchiveInventory,
    initial_base: &HistoryBase,
    child_logical_id: &str,
) -> (Vec<ChainEntry>, Vec<String>, bool) {
    // Index inventory files by segment_id (preferring non-archived, larger copy).
    let mut by_segment_id: BTreeMap<String, DiscoveredFile> = BTreeMap::new();
    for file in &inventory.files {
        by_segment_id
            .entry(file.segment_id.clone())
            .and_modify(|existing| {
                if prefer_file(file, existing) {
                    *existing = file.clone();
                }
            })
            .or_insert_with(|| file.clone());
    }

    let mut rev_entries: Vec<ChainEntry> = Vec::new();
    let mut rev_ancestor_threads: Vec<String> = Vec::new();
    let mut visited_segments: BTreeSet<String> = BTreeSet::new();
    visited_segments.insert(child_logical_id.to_string());

    let mut next_target = initial_base.thread_id.clone();
    let mut next_byte_limit = initial_base.end_byte_offset;
    let mut next_ordinal_limit = initial_base.end_ordinal_exclusive;
    let mut incomplete = false;

    loop {
        let Some(file) = by_segment_id.get(&next_target).cloned() else {
            incomplete = true;
            break;
        };
        if !visited_segments.insert(file.segment_id.clone()) {
            incomplete = true;
            break;
        }
        let header = match peek_segment_header(&file) {
            Ok(h) => h,
            Err(_) => {
                incomplete = true;
                break;
            }
        };
        let source_tid = file.thread_id.clone();
        if rev_ancestor_threads.last().map(String::as_str) != Some(source_tid.as_str()) {
            rev_ancestor_threads.push(source_tid.clone());
        }
        rev_entries.push(ChainEntry {
            file,
            byte_limit: next_byte_limit,
            ordinal_limit: next_ordinal_limit,
            inherited: true,
            source_thread_id: source_tid,
        });

        match header.history_base {
            Some(base) => {
                next_target = base.thread_id;
                next_byte_limit = base.end_byte_offset;
                next_ordinal_limit = base.end_ordinal_exclusive;
            }
            None => break,
        }
    }

    rev_entries.reverse();
    rev_ancestor_threads.reverse();
    (rev_entries, rev_ancestor_threads, incomplete)
}

fn prefer_file(candidate: &DiscoveredFile, existing: &DiscoveredFile) -> bool {
    // Prefer non-archived over archived, then larger size, then lexicographical path.
    if candidate.archived != existing.archived {
        return !candidate.archived;
    }
    if candidate.size != existing.size {
        return candidate.size > existing.size;
    }
    candidate.path.as_str() > existing.path.as_str()
}

fn deduplicate_segment_headers(headers: Vec<SegmentHeader>) -> Vec<SegmentHeader> {
    let mut by_seg: BTreeMap<String, SegmentHeader> = BTreeMap::new();
    for header in headers {
        by_seg
            .entry(header.file.segment_id.clone())
            .and_modify(|existing| {
                if prefer_file(&header.file, &existing.file) {
                    *existing = header.clone();
                }
            })
            .or_insert(header);
    }
    let mut result: Vec<SegmentHeader> = by_seg.into_values().collect();
    result.sort_by(|a, b| a.file.path.cmp(&b.file.path));
    result
}

fn peek_segment_header(file: &DiscoveredFile) -> Result<SegmentHeader, AppError> {
    let mut handle = File::open(&file.path)
        .map_err(|error| io_error(&format!("failed to open {}", file.path), error))?;
    let mut reader = BufReader::new(&mut handle);
    let mut line = String::new();
    let bytes_read = reader
        .read_line(&mut line)
        .map_err(|error| io_error(&format!("failed to read {}", file.path), error))?;
    if bytes_read == 0 {
        return Err(sync_failed(format!("empty archive file {}", file.path)));
    }
    let trimmed = line.trim_end_matches(['\n', '\r']);
    let value: Value = serde_json::from_str(trimmed).map_err(|error| {
        sync_failed(format!(
            "failed to parse JSONL in {} at event 1: {error}",
            file.path
        ))
    })?;

    let payload = value.get("payload");
    let is_session_meta = value.get("type").and_then(Value::as_str) == Some("session_meta");
    let started_at = if is_session_meta {
        payload
            .and_then(|item| item.get("timestamp"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| {
                value
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            })
    } else {
        value
            .get("timestamp")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    };
    let history_base = if is_session_meta {
        payload
            .and_then(|item| item.get("history_base"))
            .and_then(parse_history_base)
    } else {
        None
    };
    let forked_from_id = if is_session_meta {
        payload
            .and_then(|item| item.get("forked_from_id"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    } else {
        None
    };
    let forked_from_ordinal_exclusive = if is_session_meta {
        payload
            .and_then(|item| item.get("forked_from_ordinal_exclusive"))
            .and_then(Value::as_i64)
    } else {
        None
    };

    drop(reader);
    let last_timestamp = peek_last_timestamp(&mut handle, file.size).or_else(|| started_at.clone());

    Ok(SegmentHeader {
        file: file.clone(),
        started_at,
        last_timestamp,
        history_base,
        forked_from_id,
        forked_from_ordinal_exclusive,
    })
}

fn peek_last_timestamp(file: &mut File, size: i64) -> Option<String> {
    if size <= 0 {
        return None;
    }
    let total = size as u64;
    let mut window: u64 = total.min(65_536);
    loop {
        let seek_pos = total.saturating_sub(window);
        if file.seek(SeekFrom::Start(seek_pos)).is_err() {
            return None;
        }
        let mut buf = Vec::with_capacity(window as usize);
        if file.read_to_end(&mut buf).is_err() {
            return None;
        }
        let text = String::from_utf8_lossy(&buf);
        // Skip the potentially partial first line when seek_pos > 0.
        let mut lines = text.lines().collect::<Vec<_>>();
        if seek_pos > 0 && !lines.is_empty() {
            lines.remove(0);
        }
        for line in lines.into_iter().rev() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                if let Some(ts) = value.get("timestamp").and_then(Value::as_str) {
                    return Some(ts.to_string());
                }
            }
        }
        if seek_pos == 0 {
            break;
        }
        window = window.saturating_mul(4).min(total);
    }
    None
}

#[derive(Debug, Clone)]
pub struct DirectChildInfo {
    pub thread_id: String,
    pub title: Option<String>,
    pub is_side_chat: bool,
    pub updated_at: Option<String>,
}

pub fn discover_forked_children_direct(
    inventory: &ArchiveInventory,
    parent_thread_id: &str,
) -> Vec<DirectChildInfo> {
    let mut by_thread: BTreeMap<String, Vec<&DiscoveredFile>> = BTreeMap::new();
    for file in &inventory.files {
        if file.thread_id == parent_thread_id {
            continue;
        }
        by_thread
            .entry(file.thread_id.clone())
            .or_default()
            .push(file);
    }
    let mut children = Vec::new();
    for (tid, files) in by_thread {
        let mut is_child = false;
        let mut latest_ts: Option<String> = None;
        let mut is_side = false;
        for file in &files {
            let Ok(handle) = File::open(&file.path) else {
                continue;
            };
            let mut reader = BufReader::new(handle);
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let payload = value.get("payload");
            let forked_from = payload
                .and_then(|p| p.get("forked_from_id"))
                .and_then(Value::as_str);
            if forked_from == Some(parent_thread_id) {
                is_child = true;
                if let Some(ts) = payload
                    .and_then(|p| p.get("timestamp"))
                    .and_then(Value::as_str)
                    .or_else(|| value.get("timestamp").and_then(Value::as_str))
                {
                    if latest_ts.as_deref().map(|cur| ts > cur).unwrap_or(true) {
                        latest_ts = Some(ts.to_string());
                    }
                }
                // Check first lines for Side conversation boundary.
                for _ in 0..32 {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if line.contains("Side conversation boundary.") {
                        is_side = true;
                        break;
                    }
                }
            }
        }
        if is_child {
            // Derive last persisted activity timestamp from child's archive records
            // (matching indexed ranking rather than creation header timestamps).
            for file in &files {
                if let Ok(mut handle) = File::open(&file.path) {
                    if let Some(ts) = peek_last_timestamp(&mut handle, file.size) {
                        if latest_ts
                            .as_deref()
                            .map(|cur| ts.as_str() > cur)
                            .unwrap_or(true)
                        {
                            latest_ts = Some(ts);
                        }
                    }
                }
            }
            let title_info = inventory.titles.get(&tid);
            let title = title_info.map(|t| t.thread_name.clone());
            let idx_ts = title_info.and_then(|t| t.updated_at.clone());
            let updated_at = match (idx_ts, latest_ts) {
                (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            children.push(DirectChildInfo {
                thread_id: tid,
                title,
                is_side_chat: is_side,
                updated_at,
            });
        }
    }
    children.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.thread_id.cmp(&b.thread_id))
    });
    children
}

pub fn discover_projects_direct(inventory: &ArchiveInventory) -> BTreeMap<String, String> {
    let mut projects: BTreeMap<String, String> = BTreeMap::new();
    let mut resolved_threads: BTreeSet<String> = BTreeSet::new();
    for file in &inventory.files {
        if resolved_threads.contains(&file.thread_id) {
            continue;
        }
        let Ok(handle) = File::open(&file.path) else {
            continue;
        };
        let mut reader = BufReader::new(handle);
        let mut line = String::new();
        for _ in 0..16 {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let rtype = value.get("type").and_then(Value::as_str);
            let payload = value.get("payload");
            if rtype == Some("session_meta") {
                if let Some(source) = payload.and_then(|p| p.get("source")) {
                    let (_, default_scope) = classify_source(source);
                    if !default_scope {
                        resolved_threads.insert(file.thread_id.clone());
                        break;
                    }
                }
                if let Some(cwd) = payload.and_then(|p| p.get("cwd")).and_then(Value::as_str) {
                    let norm = normalize_project_cwd(cwd);
                    let slug = project_slug_from_cwd(&norm);
                    projects.entry(slug).or_insert(norm);
                    resolved_threads.insert(file.thread_id.clone());
                    break;
                }
            } else if rtype == Some("turn_context") {
                if let Some(cwd) = payload.and_then(|p| p.get("cwd")).and_then(Value::as_str) {
                    let norm = normalize_project_cwd(cwd);
                    let slug = project_slug_from_cwd(&norm);
                    projects.entry(slug).or_insert(norm);
                    resolved_threads.insert(file.thread_id.clone());
                    break;
                }
            }
        }
    }
    projects
}

fn parse_history_base(value: &Value) -> Option<HistoryBase> {
    let thread_id = value.get("thread_id")?.as_str()?.to_string();
    let end_ordinal_exclusive = value.get("end_ordinal_exclusive").and_then(Value::as_i64);
    let end_byte_offset = value.get("end_byte_offset").and_then(Value::as_i64);
    Some(HistoryBase {
        thread_id,
        end_ordinal_exclusive,
        end_byte_offset,
    })
}

struct SegmentChainPlan {
    active_chain: Vec<(DiscoveredFile, Option<i64>, Option<i64>)>,
    segments: Vec<IndexedSegment>,
    active_leaf_file: DiscoveredFile,
    forked_from_id: Option<String>,
    forked_from_ordinal_exclusive: Option<i64>,
    root_external_base: Option<HistoryBase>,
    branch_ambiguous: bool,
}

fn build_segment_chain(logical_thread_id: &str, headers: &[SegmentHeader]) -> SegmentChainPlan {
    if headers.len() == 1 {
        let header = &headers[0];
        let seg = IndexedSegment {
            segment_id: header.file.segment_id.clone(),
            thread_id: logical_thread_id.to_string(),
            path: header.file.path.clone(),
            parent_segment_id: None,
            base_thread_id: header
                .history_base
                .as_ref()
                .map(|base| base.thread_id.clone()),
            base_end_byte_offset: header
                .history_base
                .as_ref()
                .and_then(|base| base.end_byte_offset),
            base_end_ordinal_exclusive: header
                .history_base
                .as_ref()
                .and_then(|base| base.end_ordinal_exclusive),
            effective_read_byte_limit: None,
            is_active: true,
            is_leaf: true,
            chain_order: Some(0),
            started_at: header.started_at.clone(),
            archived: header.file.archived,
            size: header.file.size,
            mtime_ns: header.file.mtime_ns,
        };
        return SegmentChainPlan {
            active_chain: vec![(header.file.clone(), None, None)],
            segments: vec![seg],
            active_leaf_file: header.file.clone(),
            forked_from_id: header.forked_from_id.clone(),
            forked_from_ordinal_exclusive: header.forked_from_ordinal_exclusive,
            root_external_base: header.history_base.clone(),
            branch_ambiguous: false,
        };
    }

    let mut by_segment_id: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, header) in headers.iter().enumerate() {
        by_segment_id.insert(header.file.segment_id.clone(), idx);
    }

    let mut referenced_as_parent: BTreeSet<String> = BTreeSet::new();
    for header in headers {
        if let Some(base) = header.history_base.as_ref() {
            if by_segment_id.contains_key(&base.thread_id)
                && base.thread_id != header.file.segment_id
            {
                referenced_as_parent.insert(base.thread_id.clone());
            }
        }
    }

    let leaves: Vec<usize> = headers
        .iter()
        .enumerate()
        .filter(|(_, header)| !referenced_as_parent.contains(&header.file.segment_id))
        .map(|(idx, _)| idx)
        .collect();
    let candidate_leaves: Vec<usize> = if leaves.is_empty() {
        (0..headers.len()).collect()
    } else {
        leaves
    };

    // Compute in-thread chain depth for each candidate leaf so persisted branch evidence
    // (persisted timestamps + chain depth, NOT fragile filesystem mtime) chooses the leaf.
    let leaf_rank = |idx: usize| -> (Option<&str>, Option<&str>, usize) {
        let mut depth = 0usize;
        let mut visited = BTreeSet::new();
        let mut cur = idx;
        while visited.insert(cur) {
            depth += 1;
            let Some(base) = headers[cur].history_base.as_ref() else {
                break;
            };
            let Some(&parent_idx) = by_segment_id.get(&base.thread_id) else {
                break;
            };
            cur = parent_idx;
        }
        (
            headers[idx].last_timestamp.as_deref(),
            headers[idx].started_at.as_deref(),
            depth,
        )
    };

    let active_leaf_idx = candidate_leaves
        .iter()
        .copied()
        .max_by(|&a, &b| {
            leaf_rank(a).cmp(&leaf_rank(b)).then_with(|| {
                headers[a]
                    .file
                    .path
                    .as_str()
                    .cmp(headers[b].file.path.as_str())
            })
        })
        .unwrap_or(0);

    let best_rank = leaf_rank(active_leaf_idx);
    let tied_best_count = candidate_leaves
        .iter()
        .filter(|&&idx| leaf_rank(idx) == best_rank)
        .count();
    let branch_ambiguous = tied_best_count > 1;

    let mut rev_chain: Vec<(usize, Option<i64>, Option<i64>)> = Vec::new();
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    let mut current_idx = active_leaf_idx;
    let mut current_byte_limit: Option<i64> = None;
    let mut current_ordinal_limit: Option<i64> = None;

    while visited.insert(current_idx) {
        rev_chain.push((current_idx, current_byte_limit, current_ordinal_limit));
        let Some(base) = headers[current_idx].history_base.as_ref() else {
            break;
        };
        let Some(&parent_idx) = by_segment_id.get(&base.thread_id) else {
            break;
        };
        if visited.contains(&parent_idx) {
            break;
        }
        current_byte_limit = base.end_byte_offset;
        current_ordinal_limit = base.end_ordinal_exclusive;
        current_idx = parent_idx;
    }

    rev_chain.reverse();

    let mut active_order_by_idx: BTreeMap<usize, (i64, Option<i64>)> = BTreeMap::new();
    let mut active_chain = Vec::with_capacity(rev_chain.len());
    let active_root_idx = rev_chain
        .first()
        .map(|(idx, _, _)| *idx)
        .unwrap_or(active_leaf_idx);
    for (order, (idx, byte_limit, ordinal_limit)) in rev_chain.into_iter().enumerate() {
        active_order_by_idx.insert(idx, (order as i64, byte_limit));
        active_chain.push((headers[idx].file.clone(), byte_limit, ordinal_limit));
    }

    let mut segments = Vec::with_capacity(headers.len());
    for (idx, header) in headers.iter().enumerate() {
        let in_thread_parent = header.history_base.as_ref().and_then(|base| {
            if by_segment_id.contains_key(&base.thread_id)
                && base.thread_id != header.file.segment_id
            {
                Some(base.thread_id.clone())
            } else {
                None
            }
        });
        let active_info = active_order_by_idx.get(&idx).copied();
        let is_active = active_info.is_some();
        let is_leaf = !referenced_as_parent.contains(&header.file.segment_id);
        let chain_order = active_info.map(|(order, _)| order);
        let effective_read_byte_limit = active_info.and_then(|(_, limit)| limit);
        segments.push(IndexedSegment {
            segment_id: header.file.segment_id.clone(),
            thread_id: logical_thread_id.to_string(),
            path: header.file.path.clone(),
            parent_segment_id: in_thread_parent,
            base_thread_id: header
                .history_base
                .as_ref()
                .map(|base| base.thread_id.clone()),
            base_end_byte_offset: header
                .history_base
                .as_ref()
                .and_then(|base| base.end_byte_offset),
            base_end_ordinal_exclusive: header
                .history_base
                .as_ref()
                .and_then(|base| base.end_ordinal_exclusive),
            effective_read_byte_limit,
            is_active,
            is_leaf,
            chain_order,
            started_at: header.started_at.clone(),
            archived: header.file.archived,
            size: header.file.size,
            mtime_ns: header.file.mtime_ns,
        });
    }

    segments.sort_by(|a, b| {
        b.is_active
            .cmp(&a.is_active)
            .then_with(|| a.chain_order.cmp(&b.chain_order))
            .then_with(|| a.path.as_str().cmp(b.path.as_str()))
    });

    let active_leaf = &headers[active_leaf_idx];
    let active_root = &headers[active_root_idx];
    let forked_from_id = active_root.forked_from_id.clone().or_else(|| {
        headers
            .iter()
            .find_map(|header| header.forked_from_id.clone())
    });
    let forked_from_ordinal = active_root.forked_from_ordinal_exclusive.or_else(|| {
        headers
            .iter()
            .find_map(|header| header.forked_from_ordinal_exclusive)
    });
    let root_external_base = active_root
        .history_base
        .clone()
        .filter(|base| !by_segment_id.contains_key(&base.thread_id));

    SegmentChainPlan {
        active_chain,
        segments,
        active_leaf_file: active_leaf.file.clone(),
        forked_from_id,
        forked_from_ordinal_exclusive: forked_from_ordinal,
        root_external_base,
        branch_ambiguous,
    }
}

fn collect_files(
    root: &Utf8PathBuf,
    archived: bool,
    recursive: bool,
    files: &mut Vec<DiscoveredFile>,
) -> Result<(), AppError> {
    let mut walker = WalkDir::new(root);
    if !recursive {
        walker = walker.max_depth(1);
    }
    for entry in walker.into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        if entry.path().extension().and_then(|item| item.to_str()) != Some("jsonl") {
            continue;
        }
        let path = Utf8PathBuf::from_path_buf(entry.path().to_path_buf()).map_err(|_| {
            AppError::new(
                ErrorCode::InternalError,
                format!(
                    "archive path is not valid UTF-8: {}",
                    entry.path().display()
                ),
            )
        })?;
        let metadata = entry
            .metadata()
            .map_err(|error| io_error(&format!("failed to stat {path}"), error.into()))?;
        let mtime_ns = metadata
            .modified()
            .ok()
            .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
            .map(|value| value.as_nanos() as i64)
            .unwrap_or_default();
        let size = metadata.len() as i64;
        let (thread_id, segment_id) = thread_and_segment_id_from_filename(&path);
        files.push(DiscoveredFile {
            thread_id,
            segment_id,
            path,
            archived,
            size,
            mtime_ns,
        });
    }
    Ok(())
}

fn load_session_index(
    paths: &ResolvedPaths,
) -> Result<(BTreeMap<String, TitleInfo>, Option<i64>), AppError> {
    if !paths.session_index_path.exists() {
        return Ok((BTreeMap::new(), None));
    }

    let metadata = std::fs::metadata(&paths.session_index_path)
        .map_err(|error| io_error("failed to stat session_index.jsonl", error))?;
    let mtime_ns = metadata
        .modified()
        .ok()
        .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
        .map(|value| value.as_nanos() as i64);

    let file = File::open(&paths.session_index_path)
        .map_err(|error| io_error("failed to open session_index.jsonl", error))?;
    let reader = BufReader::new(file);
    let mut titles = BTreeMap::new();
    for (line_number, line) in reader.lines().enumerate() {
        let line = line.map_err(|error| io_error("failed to read session_index.jsonl", error))?;
        let value: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                eprintln!(
                    "warning: ignoring malformed session_index.jsonl line {}: {}",
                    line_number + 1,
                    error
                );
                continue;
            }
        };
        let Some(id) = value.get("id").and_then(Value::as_str) else {
            continue;
        };
        let thread_name = value
            .get("thread_name")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_string();
        let updated_at = value
            .get("updated_at")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        titles.insert(
            id.to_string(),
            TitleInfo {
                thread_name,
                updated_at,
            },
        );
    }
    Ok((titles, mtime_ns))
}

fn starts_new_turn_block(record_type: &str, payload: Option<&Value>) -> bool {
    if record_type == "turn_context" {
        return true;
    }
    record_type == "event_msg"
        && payload
            .and_then(|item| item.get("type"))
            .and_then(Value::as_str)
            == Some("task_started")
        && payload
            .and_then(|item| item.get("turn_id"))
            .and_then(Value::as_str)
            .is_some()
}

fn classify_source(value: &Value) -> (String, bool) {
    if let Some(source) = value.as_str() {
        return (source.to_string(), true);
    }
    if let Some(subagent) = value.get("subagent") {
        if let Some(kind) = subagent.as_str() {
            return (format!("subagent:{kind}"), false);
        }
        return ("subagent".to_string(), false);
    }
    ("object".to_string(), false)
}

pub fn normalize_project_cwd(raw: &str) -> String {
    let mut normalized = raw.to_string();
    while normalized.len() > 1
        && (normalized.ends_with('/') || normalized.ends_with('\\'))
        && !is_windows_drive_root(&normalized)
    {
        normalized.pop();
    }
    normalized
}

fn is_windows_drive_root(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 3
        && bytes[1] == b':'
        && bytes[0].is_ascii_alphabetic()
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

pub fn project_slug_from_cwd(cwd: &str) -> String {
    let mut slug = String::with_capacity(cwd.len());
    for byte in cwd.bytes() {
        if byte.is_ascii_alphanumeric() {
            slug.push(byte as char);
            continue;
        }
        slug.push('~');
        slug.push(hex_digit(byte >> 4));
        slug.push(hex_digit(byte & 0x0f));
    }
    slug
}

fn hex_digit(value: u8) -> char {
    match value {
        0..=9 => (b'0' + value) as char,
        10..=15 => (b'A' + (value - 10)) as char,
        _ => unreachable!("nibble out of range"),
    }
}

fn is_side_chat_boundary(text: &str) -> bool {
    text.trim_start().starts_with("Side conversation boundary.")
}

fn is_system_injected_user_text(text: &str) -> bool {
    let trimmed = text.trim_start();
    const PREFIXES: &[&str] = &[
        "Side conversation boundary.",
        "# AGENTS.md instructions for ",
        "<environment_context>",
        "<INSTRUCTIONS>",
        "<permissions ",
        "<permissions>",
        "<collaboration_mode>",
        "<app-context>",
        "<turn_aborted>",
        "<subagent_notification>",
        "<skill>",
        "<system-reminder>",
    ];
    PREFIXES.iter().any(|prefix| trimmed.starts_with(prefix))
}

fn normalize_user_response_item_text(raw: &str) -> (String, &'static str) {
    if let Some(parsed) = parse_response_annotations(raw) {
        return (parsed, "user_annotation");
    }
    if let Some(parsed) = parse_question_reply(raw) {
        return (parsed, "user_reply");
    }
    (raw.trim().to_string(), "user_message")
}

fn parse_response_annotations(raw: &str) -> Option<String> {
    let start_tag = "<response-annotations>";
    let end_tag = "</response-annotations>";
    let start = raw.find(start_tag)? + start_tag.len();
    let end = raw[start..].find(end_tag)? + start;
    let json_slice = raw[start..end].trim();
    let items: Value = serde_json::from_str(json_slice).ok()?;
    let mut parts = Vec::new();
    if let Some(array) = items.as_array() {
        for item in array {
            if let Some(annotation) = item.get("annotation").and_then(Value::as_str) {
                let trimmed = annotation.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                }
            }
        }
    }
    if let Some(request_idx) = raw.find("## My request:") {
        let after = raw[request_idx + "## My request:".len()..].trim();
        if !after.is_empty() {
            parts.push(after.to_string());
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

fn parse_question_reply(raw: &str) -> Option<String> {
    let start_tag = "<send_user_message_question_reply>";
    let end_tag = "</send_user_message_question_reply>";
    let start = raw.find(start_tag)? + start_tag.len();
    let end = raw[start..]
        .find(end_tag)
        .map(|idx| idx + start)
        .unwrap_or(raw.len());
    let json_slice = raw[start..end].trim();
    let items: Value = serde_json::from_str(json_slice).ok()?;
    let array = items.as_array()?;
    let mut parts = Vec::new();
    for item in array {
        let q = item
            .get("question")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let answer = item
            .get("answer")
            .or_else(|| item.get("selectedOptions"))
            .or_else(|| item.get("response"));
        let a_str = match answer {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            Some(other) => other.to_string(),
            None => String::new(),
        };
        if !q.is_empty() && !a_str.is_empty() {
            parts.push(format!("{q} -> {a_str}"));
        } else if !a_str.is_empty() {
            parts.push(a_str);
        } else if !q.is_empty() {
            parts.push(q.to_string());
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

pub fn strip_display_markup(text: &str) -> String {
    let mut result = text.to_string();
    while let Some(start) = result.find("<oai-mem-citation>") {
        if let Some(rel_end) = result[start..].find("</oai-mem-citation>") {
            let end = start + rel_end + "</oai-mem-citation>".len();
            result.replace_range(start..end, "");
        } else {
            break;
        }
    }
    while let Some(start) = result.find(":codex-annotation{") {
        if let Some(rel_end) = result[start..].find('}') {
            let end = start + rel_end + 1;
            result.replace_range(start..end, "");
        } else {
            break;
        }
    }
    result.trim().to_string()
}

#[allow(clippy::too_many_arguments)]
fn extract_message(
    value: &Value,
    record_type: &str,
    payload: Option<&Value>,
    timestamp: Option<String>,
    thread_id: &str,
    ordinal: i64,
    current_turn_id: Option<&str>,
    inherited: bool,
    source_thread_id: Option<String>,
) -> Option<IndexedMessage> {
    match record_type {
        "event_msg" => {
            let payload = payload?;
            match payload.get("type").and_then(Value::as_str) {
                Some("user_message") => {
                    let text = payload
                        .get("message")
                        .and_then(Value::as_str)?
                        .trim()
                        .to_string();
                    if text.is_empty() {
                        return None;
                    }
                    let clean_for_snippet = strip_display_markup(&text);
                    Some(IndexedMessage {
                        message_id: format!("{thread_id}:m:{ordinal}"),
                        thread_id: thread_id.to_string(),
                        ordinal,
                        turn_id: payload
                            .get("turn_id")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                            .or_else(|| current_turn_id.map(ToOwned::to_owned)),
                        role: "user".to_string(),
                        kind: "user_message".to_string(),
                        phase: None,
                        timestamp,
                        snippet: snippet_from_text(&clean_for_snippet, 140),
                        text,
                        inherited,
                        source_thread_id,
                    })
                }
                Some("agent_message") => {
                    let text = payload
                        .get("message")
                        .and_then(Value::as_str)?
                        .trim()
                        .to_string();
                    if text.is_empty() {
                        return None;
                    }
                    let phase = payload
                        .get("phase")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    let clean_for_snippet = strip_display_markup(&text);
                    Some(IndexedMessage {
                        message_id: format!("{thread_id}:m:{ordinal}"),
                        thread_id: thread_id.to_string(),
                        ordinal,
                        turn_id: payload
                            .get("turn_id")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                            .or_else(|| current_turn_id.map(ToOwned::to_owned)),
                        role: "assistant".to_string(),
                        kind: "agent_message".to_string(),
                        phase,
                        timestamp,
                        snippet: snippet_from_text(&clean_for_snippet, 140),
                        text,
                        inherited,
                        source_thread_id,
                    })
                }
                _ => None,
            }
        }
        "response_item" => {
            let payload = payload?;
            if payload.get("type").and_then(Value::as_str) != Some("message") {
                return None;
            }
            let role = payload.get("role").and_then(Value::as_str)?;
            match role {
                "assistant" => {
                    let text = extract_message_text(payload.get("content")?)?;
                    let text = text.trim().to_string();
                    if text.is_empty() {
                        return None;
                    }
                    let phase = payload
                        .get("phase")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    let clean_for_snippet = strip_display_markup(&text);
                    Some(IndexedMessage {
                        message_id: format!("{thread_id}:m:{ordinal}"),
                        thread_id: thread_id.to_string(),
                        ordinal,
                        turn_id: current_turn_id.map(ToOwned::to_owned),
                        role: "assistant".to_string(),
                        kind: "assistant_message".to_string(),
                        phase,
                        timestamp,
                        snippet: snippet_from_text(&clean_for_snippet, 140),
                        text,
                        inherited,
                        source_thread_id,
                    })
                }
                "user" => {
                    let raw_text = extract_message_text(payload.get("content")?)?;
                    let raw_trimmed = raw_text.trim();
                    if raw_trimmed.is_empty() || is_system_injected_user_text(raw_trimmed) {
                        return None;
                    }
                    let (text, kind) = normalize_user_response_item_text(raw_trimmed);
                    if text.is_empty() {
                        return None;
                    }
                    let clean_for_snippet = strip_display_markup(&text);
                    Some(IndexedMessage {
                        message_id: format!("{thread_id}:m:{ordinal}"),
                        thread_id: thread_id.to_string(),
                        ordinal,
                        turn_id: current_turn_id.map(ToOwned::to_owned),
                        role: "user".to_string(),
                        kind: kind.to_string(),
                        phase: None,
                        timestamp,
                        snippet: snippet_from_text(&clean_for_snippet, 140),
                        text,
                        inherited,
                        source_thread_id,
                    })
                }
                _ => None,
            }
        }
        _ => {
            let _ = value;
            None
        }
    }
}

fn extract_message_text(content: &Value) -> Option<String> {
    let array = content.as_array()?;
    let mut parts = Vec::new();
    for item in array {
        if let Some(text) = item.get("text").and_then(Value::as_str) {
            if !text.trim().is_empty() {
                parts.push(text.trim());
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

fn build_thread_search_text(title: Option<&str>, messages: &[IndexedMessage]) -> String {
    let mut search = String::new();
    if let Some(title) = title {
        search.push_str(title);
        search.push('\n');
    }
    for message in messages.iter().take(48) {
        search.push_str(&message.text);
        search.push('\n');
        if search.len() > 64_000 {
            break;
        }
    }
    search
}

pub fn snippet_from_text(text: &str, limit: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let char_count = normalized.chars().count();
    if char_count <= limit {
        return normalized;
    }
    let take_count = limit.saturating_sub(3);
    let clipped = normalized.chars().take(take_count).collect::<String>();
    format!("{clipped}...")
}

pub fn thread_and_segment_id_from_filename(path: &Utf8PathBuf) -> (String, String) {
    let stem = path.file_stem().unwrap_or_default();
    let bytes = stem.as_bytes();
    if bytes.len() >= 73 {
        let tail = &bytes[bytes.len() - 73..];
        if tail[36] == b'_' {
            let main_part = &tail[..36];
            let seg_part = &tail[37..];
            if is_uuid_bytes(main_part) && is_uuid_bytes(seg_part) {
                let main_str = std::str::from_utf8(main_part).expect("ASCII UUID is valid UTF-8");
                let seg_str = std::str::from_utf8(seg_part).expect("ASCII UUID is valid UTF-8");
                return (main_str.to_string(), seg_str.to_string());
            }
        }
    }
    if bytes.len() >= 36 {
        let tail = &bytes[bytes.len() - 36..];
        if is_uuid_bytes(tail) {
            let id = std::str::from_utf8(tail)
                .expect("ASCII UUID is valid UTF-8")
                .to_string();
            return (id.clone(), id);
        }
    }
    let id = stem.to_string();
    (id.clone(), id)
}

fn is_uuid_bytes(bytes: &[u8]) -> bool {
    if bytes.len() != 36 {
        return false;
    }
    for (index, &byte) in bytes.iter().enumerate() {
        match index {
            8 | 13 | 18 | 23 => {
                if byte != b'-' {
                    return false;
                }
            }
            _ => {
                if !byte.is_ascii_hexdigit() {
                    return false;
                }
            }
        }
    }
    true
}
