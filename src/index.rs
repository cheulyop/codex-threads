use crate::archive::{
    ArchiveInventory, DiscoveredFile, IndexedCompaction, IndexedEvent, IndexedMessage,
    IndexedSegment, ParsedThread, discover_archives, discover_forked_children_direct,
    discover_projects_direct, parse_thread_group, parse_thread_with_forks, strip_display_markup,
};
use crate::error::{AppError, ErrorCode, internal, io_error};
use crate::paths::ResolvedPaths;
use camino::Utf8PathBuf;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

const SCHEMA_VERSION: &str = "5";
const SYNC_BATCH_SIZE: usize = 100;

#[derive(Debug, Clone, Copy, Default)]
pub struct ReadMode {
    pub no_sync: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ReadMeta {
    pub auto_sync: bool,
    pub direct_read: bool,
}

enum PreparedRead {
    Sqlite {
        conn: Connection,
        auto_sync: bool,
        readonly_fallback: bool,
    },
    DirectOnly,
}

#[derive(Debug, Serialize)]
pub struct SyncSummary {
    pub discovered_files: usize,
    pub updated_files: usize,
    pub skipped_files: usize,
    pub removed_files: usize,
    pub project_count: usize,
    pub thread_count: usize,
    pub message_count: usize,
    pub event_count: usize,
    pub rebuilt: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThreadRecord {
    pub thread_id: String,
    pub project_slug: Option<String>,
    pub project_cwd: Option<String>,
    pub title: Option<String>,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub source_kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_source: Option<String>,
    pub is_side_chat: bool,
    pub cwd: Option<String>,
    pub cli_version: Option<String>,
    pub has_subagents: bool,
    pub message_count: i64,
    pub event_count: i64,
    pub archived: bool,
    pub default_scope: bool,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_from_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_from_ordinal_exclusive: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_segment_id: Option<String>,
    pub segment_count: i64,
    pub abandoned_branch_count: i64,
    pub compaction_count: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_status: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_incomplete_history: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub branch_ambiguous: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThreadSearchHit {
    pub thread_id: String,
    pub project_slug: Option<String>,
    pub title: Option<String>,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub source_kind: String,
    pub cwd: Option<String>,
    pub snippet: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events_summary: Option<Vec<ToolCallSummary>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageRecord {
    pub message_id: String,
    pub thread_id: String,
    pub project_slug: Option<String>,
    pub turn_id: Option<String>,
    pub role: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    pub timestamp: Option<String>,
    pub text: String,
    pub snippet: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_thread_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageSearchHit {
    pub message_id: String,
    pub thread_id: String,
    pub project_slug: Option<String>,
    pub role: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    pub timestamp: Option<String>,
    pub snippet: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<MessageContextRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events_summary: Option<Vec<ToolCallSummary>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventRecord {
    pub event_id: String,
    pub thread_id: String,
    pub ordinal: i64,
    pub timestamp: Option<String>,
    pub record_type: String,
    pub payload_type: Option<String>,
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectRecord {
    pub project_slug: String,
    pub project_cwd: Option<String>,
    pub thread_count: i64,
    pub last_seen_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageContextRecord {
    pub thread: ThreadRecord,
    pub anchor: MessageRecord,
    pub before: Vec<MessageRecord>,
    pub after: Vec<MessageRecord>,
}

#[derive(Debug, Clone, Default)]
pub struct IncludeOptions {
    pub thread: bool,
    pub context: bool,
    pub text: bool,
    pub events_summary: bool,
}

impl IncludeOptions {
    pub fn any(&self) -> bool {
        self.thread || self.context || self.text || self.events_summary
    }
}

#[derive(Debug, Clone)]
pub struct RecallOptions {
    pub query: String,
    pub project: Option<String>,
    pub limit_threads: usize,
    pub context_window: usize,
    pub cursor: usize,
    pub max_text_bytes: usize,
    pub max_context_bytes: usize,
    pub include: IncludeOptions,
    pub exclude_threads: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecallRecord {
    pub query: String,
    pub project: Option<String>,
    pub candidates: Vec<RecallCandidate>,
    pub limit_threads: usize,
    pub cursor: usize,
    pub next_cursor: Option<usize>,
    pub truncated: bool,
    pub truncate_policy: String,
    pub excluded_threads: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecallCandidate {
    pub thread: ThreadRecord,
    pub matched_messages: Vec<MessageSearchHit>,
    pub context_windows: Vec<MessageContextRecord>,
    pub events_summary: Vec<ToolCallSummary>,
    pub score: f64,
    pub score_breakdown: RecallScoreBreakdown,
    pub matched_fields: Vec<String>,
    pub recency_rank: usize,
    pub project_match: bool,
    pub ambiguity_reason: Option<String>,
    pub suggested_next_commands: Vec<SuggestedCommand>,
    pub provenance: CandidateProvenance,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecallScoreBreakdown {
    pub message_hits: usize,
    pub title_hit: bool,
    pub project_match: bool,
    pub recency_rank: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct CandidateProvenance {
    pub source_path: String,
    pub archived: bool,
    pub matched_message_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SuggestedCommand {
    pub command: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolCallSummary {
    pub event_id: String,
    pub ordinal: i64,
    pub timestamp: Option<String>,
    pub kind: String,
    pub call_id: Option<String>,
    pub name: Option<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub status: Option<String>,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<i64>,
    pub output_snippet: Option<String>,
    pub error_classification: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SegmentRecord {
    pub segment_id: String,
    pub thread_id: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_segment_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_end_byte_offset: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_end_ordinal_exclusive: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_read_byte_limit: Option<i64>,
    pub is_active: bool,
    pub is_leaf: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chain_order: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    pub archived: bool,
    pub size: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompactionRecord {
    pub ordinal: i64,
    pub event_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_number: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_window_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replacement_history_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChildThreadSummary {
    pub thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub is_side_chat: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InheritedHistoryInfo {
    pub parent_thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_from_ordinal_exclusive: Option<i64>,
    pub included: bool,
    pub omitted: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ancestor_thread_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThreadBranchesRecord {
    pub thread: ThreadRecord,
    pub active_chain: Vec<SegmentRecord>,
    pub abandoned_segments: Vec<SegmentRecord>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forked_children: Vec<ChildThreadSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ParentThreadSummary {
    pub thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_from_ordinal_exclusive: Option<i64>,
    pub found: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TurnOverview {
    pub turn_index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_answer_message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_answer_preview: Option<String>,
    pub commentary_count: usize,
    pub compacted_during_turn: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub referenced_paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_thread_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThreadOverviewRecord {
    pub thread: ThreadRecord,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_thread: Option<ParentThreadSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited_history: Option<InheritedHistoryInfo>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forked_children: Vec<ChildThreadSummary>,
    pub active_segments: Vec<SegmentRecord>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub abandoned_segments: Vec<SegmentRecord>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub compactions: Vec<CompactionRecord>,
    pub turn_count: usize,
    pub turns: Vec<TurnOverview>,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct OverviewOptions {
    pub max_turns: usize,
    pub cursor: usize,
    pub max_text_bytes: usize,
    pub follow_fork: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineRecord {
    pub thread: ThreadRecord,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited_history: Option<InheritedHistoryInfo>,
    pub around: Option<String>,
    pub window: usize,
    pub groups: Vec<TimelineGroup>,
    pub events_summary: Vec<ToolCallSummary>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub compactions: Vec<CompactionRecord>,
    pub truncated: bool,
    pub truncate_policy: String,
    pub next_cursor: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineGroup {
    pub group_index: usize,
    pub turn_id: Option<String>,
    pub items: Vec<TimelineItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineItem {
    pub event_id: String,
    pub ordinal: i64,
    pub timestamp: Option<String>,
    pub record_type: String,
    pub payload_type: Option<String>,
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    pub text: Option<String>,
    pub tool_call: Option<ToolCallSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compaction: Option<CompactionRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexHealthRecord {
    pub sync_required: Option<bool>,
    pub index_last_sync_at: Option<String>,
    pub skipped_file_count: Option<i64>,
    pub stale_index_possible: bool,
}

#[derive(Debug, Serialize)]
pub struct StatsRecord {
    pub index_path: String,
    pub last_sync_at: Option<String>,
    pub source_file_count: i64,
    pub skipped_file_count: i64,
    pub project_count: i64,
    pub thread_count: i64,
    pub message_count: i64,
    pub event_count: i64,
    pub sessions_root: String,
    pub archived_root: String,
}

#[derive(Debug, Serialize)]
pub struct DoctorRecord {
    pub codex_home: String,
    pub sessions_root: String,
    pub archived_root: String,
    pub session_index_path: String,
    pub index_dir: String,
    pub index_path: String,
    pub sessions_root_exists: bool,
    pub archived_root_exists: bool,
    pub session_index_exists: bool,
    pub index_dir_exists: bool,
    pub index_exists: bool,
    pub archive: DoctorArchiveState,
    pub index: DoctorIndexState,
    pub sync: DoctorSyncState,
    pub issues: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DoctorArchiveState {
    pub ok: bool,
    pub discovered_files: Option<usize>,
    pub session_index_mtime_ns: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct DoctorIndexState {
    pub openable: bool,
    pub schema_version: Option<String>,
    pub schema_current: Option<bool>,
    pub last_sync_at: Option<String>,
    pub source_file_count: Option<i64>,
    pub skipped_file_count: Option<i64>,
    pub project_count: Option<i64>,
    pub thread_count: Option<i64>,
    pub message_count: Option<i64>,
    pub event_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct DoctorSyncState {
    pub required: Option<bool>,
    pub auto_sync_on_reads: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<DoctorSyncProgress>,
}

#[derive(Debug, Serialize)]
pub struct DoctorSyncProgress {
    pub status: String,
    pub phase: String,
    pub started_at: String,
    pub updated_at: String,
    pub rebuilt: bool,
    pub discovered_files: usize,
    pub removed_files: usize,
    pub updated_files: usize,
    pub processed_removed_files: usize,
    pub processed_updated_files: usize,
    pub completed_work_items: usize,
    pub total_work_items: usize,
    pub percent_complete: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
struct FileState {
    path: String,
    thread_id: String,
    size: i64,
    mtime_ns: i64,
}

#[derive(Debug)]
struct SkippedFileRecord {
    path: String,
    thread_id: String,
    reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SyncProgressState {
    status: String,
    phase: String,
    started_at: String,
    updated_at: String,
    rebuilt: bool,
    discovered_files: usize,
    removed_files: usize,
    updated_files: usize,
    processed_removed_files: usize,
    processed_updated_files: usize,
    current_path: Option<String>,
    last_error: Option<String>,
}

impl SyncProgressState {
    fn new(
        discovered_files: usize,
        removed_files: usize,
        updated_files: usize,
        rebuilt: bool,
    ) -> Self {
        let now = crate::envelope::now_rfc3339();
        Self {
            status: "in_progress".to_string(),
            phase: "planning".to_string(),
            started_at: now.clone(),
            updated_at: now,
            rebuilt,
            discovered_files,
            removed_files,
            updated_files,
            processed_removed_files: 0,
            processed_updated_files: 0,
            current_path: None,
            last_error: None,
        }
    }

    fn completed_work_items(&self) -> usize {
        self.processed_removed_files + self.processed_updated_files
    }

    fn total_work_items(&self) -> usize {
        self.removed_files + self.updated_files
    }

    fn percent_complete(&self) -> f64 {
        let total = self.total_work_items();
        if total == 0 {
            100.0
        } else {
            (self.completed_work_items() as f64 / total as f64) * 100.0
        }
    }

    fn checkpoint(&mut self, phase: &str, current_path: Option<String>) {
        self.phase = phase.to_string();
        self.current_path = current_path;
        self.updated_at = crate::envelope::now_rfc3339();
        self.last_error = None;
    }

    fn mark_failed(&mut self, error: &AppError) {
        self.status = "failed".to_string();
        self.phase = "failed".to_string();
        self.updated_at = crate::envelope::now_rfc3339();
        self.last_error = Some(error.to_string());
    }

    fn to_doctor_view(&self) -> DoctorSyncProgress {
        DoctorSyncProgress {
            status: self.status.clone(),
            phase: self.phase.clone(),
            started_at: self.started_at.clone(),
            updated_at: self.updated_at.clone(),
            rebuilt: self.rebuilt,
            discovered_files: self.discovered_files,
            removed_files: self.removed_files,
            updated_files: self.updated_files,
            processed_removed_files: self.processed_removed_files,
            processed_updated_files: self.processed_updated_files,
            completed_work_items: self.completed_work_items(),
            total_work_items: self.total_work_items(),
            percent_complete: self.percent_complete(),
            current_path: self.current_path.clone(),
            last_error: self.last_error.clone(),
        }
    }
}

pub fn sync(paths: &ResolvedPaths, rebuild: bool) -> Result<SyncSummary, AppError> {
    let inventory = discover_archives(paths)?;
    let rebuild = rebuild || schema_requires_rebuild(paths)?;
    match sync_with_inventory(paths, inventory, rebuild) {
        Ok(summary) => Ok(summary),
        Err(error) => {
            let _ = mark_sync_failed(paths, &error);
            Err(error)
        }
    }
}

pub fn ensure_fresh(paths: &ResolvedPaths) -> Result<bool, AppError> {
    let inventory = discover_archives(paths)?;
    let rebuild = schema_requires_rebuild(paths)?;
    if rebuild || needs_sync(paths, &inventory)? {
        match sync_with_inventory(paths, inventory, rebuild) {
            Ok(_) => return Ok(true),
            Err(error) if !rebuild && error.is_sqlite_locked() && paths.index_path.exists() => {
                return Ok(false);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

fn prepare_read(paths: &ResolvedPaths, mode: ReadMode) -> Result<PreparedRead, AppError> {
    if mode.no_sync {
        if paths.index_path.exists() {
            if let Ok(conn) = open_readonly_connection(paths) {
                if !index_schema_mismatch(&conn).unwrap_or(true) {
                    return Ok(PreparedRead::Sqlite {
                        conn,
                        auto_sync: false,
                        readonly_fallback: true,
                    });
                }
            }
        }
        return Ok(PreparedRead::DirectOnly);
    }

    match ensure_fresh(paths) {
        Ok(auto_sync) => {
            let conn = open_readonly_connection(paths)?;
            Ok(PreparedRead::Sqlite {
                conn,
                auto_sync,
                readonly_fallback: false,
            })
        }
        Err(error) if error.is_readonly_or_permission() => {
            if paths.index_path.exists() {
                if let Ok(conn) = open_readonly_connection(paths) {
                    if !index_schema_mismatch(&conn).unwrap_or(true) {
                        return Ok(PreparedRead::Sqlite {
                            conn,
                            auto_sync: false,
                            readonly_fallback: true,
                        });
                    }
                }
            }
            Ok(PreparedRead::DirectOnly)
        }
        Err(error) => Err(error),
    }
}

fn open_for_index_query(
    paths: &ResolvedPaths,
    mode: ReadMode,
) -> Result<(Connection, bool), AppError> {
    match prepare_read(paths, mode)? {
        PreparedRead::Sqlite {
            conn, auto_sync, ..
        } => Ok((conn, auto_sync)),
        PreparedRead::DirectOnly => Err(AppError::with_details(
            ErrorCode::IndexMissing,
            "local index is missing or outdated and sync was disabled or read-only",
            serde_json::json!({
                "index_path": paths.index_path,
                "retry_with": "codex-threads --json sync"
            }),
        )),
    }
}

fn parse_single_thread_direct(
    paths: &ResolvedPaths,
    thread_ref: &str,
) -> Result<Option<(ParsedThread, ArchiveInventory)>, AppError> {
    parse_single_thread_direct_with_options(paths, thread_ref, false)
}

fn parse_single_thread_direct_with_options(
    paths: &ResolvedPaths,
    thread_ref: &str,
    follow_fork: bool,
) -> Result<Option<(ParsedThread, ArchiveInventory)>, AppError> {
    let inventory = discover_archives(paths)?;
    let normalized =
        normalize_thread_reference(thread_ref).unwrap_or_else(|| thread_ref.to_string());
    let mut matched_logical_id: Option<String> = None;

    for file in &inventory.files {
        if file.thread_id == normalized
            || file.segment_id == normalized
            || file.path.as_str() == thread_ref
            || file.path.file_name() == Some(thread_ref)
        {
            matched_logical_id = Some(file.thread_id.clone());
            break;
        }
    }

    let Some(logical_id) = matched_logical_id else {
        return Ok(None);
    };
    let Some(parsed) = parse_thread_with_forks(&inventory, &logical_id, follow_fork)? else {
        return Ok(None);
    };
    Ok(Some((parsed, inventory)))
}

fn parsed_to_thread_record(parsed: &ParsedThread) -> ThreadRecord {
    let t = &parsed.thread;
    ThreadRecord {
        thread_id: t.thread_id.clone(),
        project_slug: t.project_slug.clone(),
        project_cwd: t.project_cwd.clone(),
        title: t.title.clone(),
        updated_at: t.updated_at.clone(),
        started_at: t.started_at.clone(),
        source_kind: t.source_kind.clone(),
        thread_source: t.thread_source.clone(),
        is_side_chat: t.is_side_chat,
        cwd: t.cwd.clone(),
        cli_version: t.cli_version.clone(),
        has_subagents: t.has_subagents,
        message_count: t.message_count,
        event_count: t.event_count,
        archived: t.archived,
        default_scope: t.default_scope,
        path: t.path.to_string(),
        forked_from_id: t.forked_from_id.clone(),
        forked_from_ordinal_exclusive: t.forked_from_ordinal_exclusive,
        active_segment_id: t.active_segment_id.clone(),
        segment_count: t.segment_count,
        abandoned_branch_count: t.abandoned_branch_count,
        compaction_count: t.compaction_count,
        last_status: t.last_status.clone(),
        has_incomplete_history: t.has_incomplete_history,
        branch_ambiguous: t.branch_ambiguous,
    }
}

fn parsed_to_segment_records(parsed: &ParsedThread) -> Vec<SegmentRecord> {
    parsed
        .segments
        .iter()
        .map(|s| SegmentRecord {
            segment_id: s.segment_id.clone(),
            thread_id: s.thread_id.clone(),
            path: s.path.to_string(),
            parent_segment_id: s.parent_segment_id.clone(),
            base_thread_id: s.base_thread_id.clone(),
            base_end_byte_offset: s.base_end_byte_offset,
            base_end_ordinal_exclusive: s.base_end_ordinal_exclusive,
            effective_read_byte_limit: s.effective_read_byte_limit,
            is_active: s.is_active,
            is_leaf: s.is_leaf,
            chain_order: s.chain_order,
            started_at: s.started_at.clone(),
            archived: s.archived,
            size: s.size,
        })
        .collect()
}

fn parsed_to_compaction_records(parsed: &ParsedThread) -> Vec<CompactionRecord> {
    parsed
        .compactions
        .iter()
        .map(|c| CompactionRecord {
            ordinal: c.ordinal,
            event_id: c.event_id.clone(),
            timestamp: c.timestamp.clone(),
            window_number: c.window_number,
            window_id: c.window_id.clone(),
            previous_window_id: c.previous_window_id.clone(),
            replacement_history_count: c.replacement_history_count,
            inherited: c.inherited.then_some(true),
        })
        .collect()
}

fn parsed_to_message_records(parsed: &ParsedThread) -> Vec<MessageRecord> {
    let project_slug = parsed.thread.project_slug.clone();
    parsed
        .messages
        .iter()
        .map(|m| MessageRecord {
            message_id: m.message_id.clone(),
            thread_id: m.thread_id.clone(),
            project_slug: project_slug.clone(),
            turn_id: m.turn_id.clone(),
            role: m.role.clone(),
            kind: m.kind.clone(),
            phase: m.phase.clone(),
            timestamp: m.timestamp.clone(),
            text: m.text.clone(),
            snippet: m.snippet.clone(),
            inherited: m.inherited.then_some(true),
            source_thread_id: m.source_thread_id.clone(),
        })
        .collect()
}

fn direct_forked_children(
    inventory: &ArchiveInventory,
    parent_thread_id: &str,
) -> Vec<ChildThreadSummary> {
    discover_forked_children_direct(inventory, parent_thread_id)
        .into_iter()
        .map(|child| ChildThreadSummary {
            thread_id: child.thread_id,
            title: child.title,
            is_side_chat: child.is_side_chat,
            updated_at: child.updated_at,
        })
        .collect()
}

fn resolve_project_filter_direct(
    inventory: &ArchiveInventory,
    project: Option<&str>,
) -> Result<Option<String>, AppError> {
    let Some(query) = project else {
        return Ok(None);
    };
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let projects = discover_projects_direct(inventory);
    if projects.contains_key(trimmed) {
        return Ok(Some(trimmed.to_string()));
    }
    if let Some((slug, _)) = projects.iter().find(|(_, cwd)| cwd.as_str() == trimmed) {
        return Ok(Some(slug.clone()));
    }

    let needle = trimmed.to_ascii_lowercase();
    let mut matches: Vec<String> = projects
        .iter()
        .filter(|(slug, cwd)| {
            slug.to_ascii_lowercase().contains(&needle)
                || cwd.to_ascii_lowercase().contains(&needle)
        })
        .map(|(slug, _)| slug.clone())
        .take(5)
        .collect();

    if matches.is_empty() {
        return Err(AppError::with_details(
            ErrorCode::NotFound,
            format!("no project matched '{trimmed}'"),
            serde_json::json!({ "project": trimmed }),
        ));
    }
    if matches.len() > 1 {
        return Err(AppError::with_details(
            ErrorCode::Ambiguous,
            format!("multiple projects matched '{trimmed}'"),
            serde_json::json!({ "candidates": matches }),
        ));
    }
    Ok(Some(matches.remove(0)))
}

fn build_inherited_history_info(
    thread: &ThreadRecord,
    included: bool,
    ancestor_thread_ids: Vec<String>,
) -> Option<InheritedHistoryInfo> {
    let parent_id = thread.forked_from_id.clone()?;
    Some(InheritedHistoryInfo {
        parent_thread_id: parent_id,
        forked_from_ordinal_exclusive: thread.forked_from_ordinal_exclusive,
        included,
        omitted: !included,
        ancestor_thread_ids,
    })
}

pub fn list_projects(
    paths: &ResolvedPaths,
    limit: usize,
    mode: ReadMode,
) -> Result<(Vec<ProjectRecord>, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let mut stmt = conn
        .prepare(
            "SELECT project_slug, project_cwd, thread_count, last_seen_at
             FROM projects
             ORDER BY COALESCE(last_seen_at, '') DESC, project_slug
             LIMIT ?1",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map(params![limit as i64], |row| {
            Ok(ProjectRecord {
                project_slug: row.get(0)?,
                project_cwd: row.get(1)?,
                thread_count: row.get(2)?,
                last_seen_at: row.get(3)?,
            })
        })
        .map_err(sqlite_err)?;
    let items = rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?;
    Ok((items, auto_sync))
}

pub fn recent_threads_by_project(
    paths: &ResolvedPaths,
    project: &str,
    limit: usize,
    mode: ReadMode,
) -> Result<(ProjectRecord, Vec<ThreadRecord>, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let resolved_project = resolve_project_filter(&conn, Some(project))?
        .ok_or_else(|| internal("project filter unexpectedly resolved to none"))?;
    let project_record = read_project_from_conn(&conn, &resolved_project)?.ok_or_else(|| {
        AppError::with_details(
            ErrorCode::NotFound,
            format!("project '{resolved_project}' was not found"),
            serde_json::json!({ "project": resolved_project }),
        )
    })?;

    let sql = format!(
        "SELECT {THREAD_SELECT_COLUMNS}
         FROM threads
         WHERE default_scope = 1 AND project_slug = ?1
         ORDER BY CASE WHEN COALESCE(updated_at, started_at) IS NULL THEN 1 ELSE 0 END ASC,
                  COALESCE(updated_at, started_at, '') DESC,
                  thread_id ASC
         LIMIT ?2"
    );
    let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
    let rows = stmt
        .query_map(params![resolved_project, limit as i64], thread_record_row)
        .map_err(sqlite_err)?;
    let items = rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?;
    Ok((project_record, items, auto_sync))
}

pub fn list_threads(
    paths: &ResolvedPaths,
    limit: usize,
    project: Option<&str>,
    ascending: bool,
    mode: ReadMode,
) -> Result<(Vec<ThreadRecord>, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let resolved_project = resolve_project_filter(&conn, project)?;
    let direction = if ascending { "ASC" } else { "DESC" };
    let sql = if resolved_project.is_some() {
        format!(
            "SELECT {THREAD_SELECT_COLUMNS}
             FROM threads
             WHERE default_scope = 1 AND project_slug = ?2
             ORDER BY CASE WHEN COALESCE(started_at, updated_at) IS NULL THEN 1 ELSE 0 END ASC,
                      COALESCE(started_at, updated_at, '') {direction},
                      thread_id ASC
             LIMIT ?1"
        )
    } else {
        format!(
            "SELECT {THREAD_SELECT_COLUMNS}
             FROM threads
             WHERE default_scope = 1
             ORDER BY CASE WHEN COALESCE(started_at, updated_at) IS NULL THEN 1 ELSE 0 END ASC,
                      COALESCE(started_at, updated_at, '') {direction},
                      thread_id ASC
             LIMIT ?1"
        )
    };

    let items = if let Some(slug) = resolved_project {
        let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
        let rows = stmt
            .query_map(params![limit as i64, slug], thread_record_row)
            .map_err(sqlite_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
    } else {
        let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
        let rows = stmt
            .query_map(params![limit as i64], thread_record_row)
            .map_err(sqlite_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
    };
    Ok((items, auto_sync))
}

pub fn search_threads(
    paths: &ResolvedPaths,
    query: &str,
    limit: usize,
    project: Option<&str>,
    exclude_threads: &[String],
    include: &IncludeOptions,
    mode: ReadMode,
) -> Result<(Vec<ThreadSearchHit>, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let resolved_project = resolve_project_filter(&conn, project)?;
    let excluded = normalize_thread_refs(&conn, exclude_threads)?;
    let query = fts_query(query);
    let mut sql = String::from(
        "SELECT t.thread_id, t.project_slug, t.title, t.updated_at, t.started_at,
                t.source_kind, t.cwd,
                snippet(thread_fts, 1, '', '', ' ... ', 14) AS snippet
         FROM thread_fts
         JOIN threads t USING(thread_id)
         WHERE thread_fts MATCH ?1 AND t.default_scope = 1",
    );
    if resolved_project.is_some() {
        sql.push_str(" AND t.project_slug = ?3");
    }
    sql.push_str(
        " ORDER BY bm25(thread_fts), COALESCE(t.updated_at, '') DESC, t.thread_id
          LIMIT ?2",
    );

    let mut hits = if let Some(slug) = resolved_project {
        let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
        let rows = stmt
            .query_map(params![query, limit as i64, slug], thread_search_hit_row)
            .map_err(sqlite_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
    } else {
        let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
        let rows = stmt
            .query_map(params![query, limit as i64], thread_search_hit_row)
            .map_err(sqlite_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
    };
    hits.retain(|hit| !excluded.contains(&hit.thread_id));
    if include.any() {
        enrich_thread_hits(&conn, &mut hits, include)?;
    }
    Ok((hits, auto_sync))
}

pub fn resolve_thread(
    paths: &ResolvedPaths,
    query: &str,
    mode: ReadMode,
) -> Result<(ThreadRecord, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let normalized = normalize_thread_reference(query);

    if let Some(thread_id) = normalized.as_deref() {
        if let Some(record) = read_thread_from_conn(&conn, thread_id)? {
            return Ok((record, auto_sync));
        }
        return Err(AppError::with_details(
            ErrorCode::NotFound,
            format!("thread '{thread_id}' was not found"),
            serde_json::json!({
                "input": query,
                "normalized_input": thread_id,
                "not_found_scope": "thread_id",
                "suggested_next_commands": [
                    {
                        "command": "threads search",
                        "args": [query]
                    }
                ]
            }),
        ));
    }

    if let Some(record) = read_thread_from_conn(&conn, query)? {
        return Ok((record, auto_sync));
    }

    let exact_title_matches = exact_title_matches(&conn, query)?;
    if exact_title_matches.len() == 1 {
        let record = read_thread_from_conn(&conn, &exact_title_matches[0])?
            .ok_or_else(|| internal("resolved thread disappeared"))?;
        return Ok((record, auto_sync));
    }
    if exact_title_matches.len() > 1 {
        let candidate_ids = exact_title_matches.clone();
        return Err(AppError::with_details(
            ErrorCode::Ambiguous,
            format!("multiple threads exactly matched '{query}'"),
            serde_json::json!({
                "candidates": thread_hits_for_ids(&conn, &exact_title_matches)?,
                "candidate_ids": candidate_ids,
                "retry_with": "threads read <thread-id>",
                "suggested_next_commands": exact_title_matches
                    .iter()
                    .map(|thread_id| serde_json::json!({
                        "command": "threads read",
                        "args": [thread_id]
                    }))
                    .collect::<Vec<_>>()
            }),
        ));
    }

    let candidates = search_threads_inner(&conn, query, 5)?;
    if candidates.is_empty() {
        return Err(AppError::with_details(
            ErrorCode::NotFound,
            format!("no thread matched '{query}'"),
            serde_json::json!({ "query": query }),
        ));
    }
    if candidates.len() > 1 {
        let candidate_ids = candidates
            .iter()
            .map(|candidate| candidate.thread_id.clone())
            .collect::<Vec<_>>();
        return Err(AppError::with_details(
            ErrorCode::Ambiguous,
            format!("multiple threads matched '{query}'"),
            serde_json::json!({
                "candidates": candidates,
                "candidate_ids": candidate_ids,
                "retry_with": "threads read <thread-id>",
                "suggested_next_commands": candidate_ids
                    .iter()
                    .map(|thread_id| serde_json::json!({
                        "command": "threads read",
                        "args": [thread_id]
                    }))
                    .collect::<Vec<_>>()
            }),
        ));
    }
    let record = read_thread_from_conn(&conn, &candidates[0].thread_id)?
        .ok_or_else(|| internal("resolved thread disappeared"))?;
    Ok((record, auto_sync))
}

pub fn read_thread(
    paths: &ResolvedPaths,
    thread_id: &str,
    mode: ReadMode,
) -> Result<(ThreadRecord, ReadMeta), AppError> {
    let normalized = normalize_thread_reference(thread_id).unwrap_or_else(|| thread_id.to_string());
    match prepare_read(paths, mode)? {
        PreparedRead::Sqlite {
            conn,
            auto_sync,
            readonly_fallback,
        } => {
            if let Some(record) = read_thread_from_conn(&conn, &normalized)? {
                return Ok((
                    record,
                    ReadMeta {
                        auto_sync,
                        direct_read: false,
                    },
                ));
            }
            if readonly_fallback {
                if let Some((parsed, _)) = parse_single_thread_direct(paths, thread_id)? {
                    return Ok((
                        parsed_to_thread_record(&parsed),
                        ReadMeta {
                            auto_sync: false,
                            direct_read: true,
                        },
                    ));
                }
            }
            Err(thread_not_found_error(thread_id, &normalized))
        }
        PreparedRead::DirectOnly => {
            if let Some((parsed, _)) = parse_single_thread_direct(paths, thread_id)? {
                return Ok((
                    parsed_to_thread_record(&parsed),
                    ReadMeta {
                        auto_sync: false,
                        direct_read: true,
                    },
                ));
            }
            Err(thread_not_found_error(thread_id, &normalized))
        }
    }
}

fn thread_not_found_error(thread_id: &str, normalized: &str) -> AppError {
    AppError::with_details(
        ErrorCode::NotFound,
        format!("thread '{normalized}' was not found"),
        serde_json::json!({
            "thread_id": thread_id,
            "normalized_input": normalized,
            "not_found_scope": "thread_id",
            "suggested_next_commands": [
                {
                    "command": "threads search",
                    "args": [thread_id]
                }
            ]
        }),
    )
}

pub fn thread_branches(
    paths: &ResolvedPaths,
    thread_id: &str,
    mode: ReadMode,
) -> Result<(ThreadBranchesRecord, ReadMeta), AppError> {
    let normalized = normalize_thread_reference(thread_id).unwrap_or_else(|| thread_id.to_string());
    match prepare_read(paths, mode)? {
        PreparedRead::Sqlite {
            conn,
            auto_sync,
            readonly_fallback,
        } => {
            if let Some(thread) = read_thread_from_conn(&conn, &normalized)? {
                let segments = read_segments_from_conn(&conn, &thread.thread_id)?;
                let forked_children = read_forked_children_from_conn(&conn, &thread.thread_id)?;
                let (active_chain, abandoned_segments) = partition_segments(segments);
                return Ok((
                    ThreadBranchesRecord {
                        thread,
                        active_chain,
                        abandoned_segments,
                        forked_children,
                    },
                    ReadMeta {
                        auto_sync,
                        direct_read: false,
                    },
                ));
            }
            if readonly_fallback {
                if let Some((parsed, inventory)) = parse_single_thread_direct(paths, thread_id)? {
                    let thread = parsed_to_thread_record(&parsed);
                    let forked_children = direct_forked_children(&inventory, &thread.thread_id);
                    let (active_chain, abandoned_segments) =
                        partition_segments(parsed_to_segment_records(&parsed));
                    return Ok((
                        ThreadBranchesRecord {
                            thread,
                            active_chain,
                            abandoned_segments,
                            forked_children,
                        },
                        ReadMeta {
                            auto_sync: false,
                            direct_read: true,
                        },
                    ));
                }
            }
            Err(thread_not_found_error(thread_id, &normalized))
        }
        PreparedRead::DirectOnly => {
            if let Some((parsed, inventory)) = parse_single_thread_direct(paths, thread_id)? {
                let thread = parsed_to_thread_record(&parsed);
                let forked_children = direct_forked_children(&inventory, &thread.thread_id);
                let (active_chain, abandoned_segments) =
                    partition_segments(parsed_to_segment_records(&parsed));
                return Ok((
                    ThreadBranchesRecord {
                        thread,
                        active_chain,
                        abandoned_segments,
                        forked_children,
                    },
                    ReadMeta {
                        auto_sync: false,
                        direct_read: true,
                    },
                ));
            }
            Err(thread_not_found_error(thread_id, &normalized))
        }
    }
}

fn partition_segments(segments: Vec<SegmentRecord>) -> (Vec<SegmentRecord>, Vec<SegmentRecord>) {
    let mut active = Vec::new();
    let mut abandoned = Vec::new();
    for seg in segments {
        if seg.is_active {
            active.push(seg);
        } else {
            abandoned.push(seg);
        }
    }
    (active, abandoned)
}

pub fn thread_overview(
    paths: &ResolvedPaths,
    thread_id: &str,
    options: OverviewOptions,
    mode: ReadMode,
) -> Result<(ThreadOverviewRecord, ReadMeta), AppError> {
    let normalized = normalize_thread_reference(thread_id).unwrap_or_else(|| thread_id.to_string());
    match prepare_read(paths, mode)? {
        PreparedRead::Sqlite {
            conn,
            auto_sync,
            readonly_fallback,
        } => {
            if let Some(thread) = read_thread_from_conn(&conn, &normalized)? {
                let forked_children = read_forked_children_from_conn(&conn, &thread.thread_id)?;
                if options.follow_fork && thread.forked_from_id.is_some() {
                    if let Some((parsed, inventory)) =
                        parse_single_thread_direct_with_options(paths, &thread.thread_id, true)?
                    {
                        let children = if readonly_fallback {
                            direct_forked_children(&inventory, &thread.thread_id)
                        } else {
                            forked_children
                        };
                        let overview =
                            build_direct_overview(&parsed, &inventory, &options, children);
                        return Ok((
                            overview,
                            ReadMeta {
                                auto_sync,
                                direct_read: true,
                            },
                        ));
                    }
                }
                let segments = read_segments_from_conn(&conn, &thread.thread_id)?;
                let compactions = read_compactions_from_conn(&conn, &thread.thread_id)?;
                let messages = read_all_messages_for_thread(&conn, &thread.thread_id)?;
                let parent_thread = if options.follow_fork {
                    if let Some(parent_id) = thread.forked_from_id.as_deref() {
                        let parent = read_thread_from_conn(&conn, parent_id)?;
                        Some(ParentThreadSummary {
                            thread_id: parent_id.to_string(),
                            title: parent.as_ref().and_then(|p| p.title.clone()),
                            forked_from_ordinal_exclusive: thread.forked_from_ordinal_exclusive,
                            found: parent.is_some(),
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };
                let inherited_history = build_inherited_history_info(&thread, false, Vec::new());
                let overview = build_overview(
                    thread,
                    parent_thread,
                    inherited_history,
                    forked_children,
                    segments,
                    compactions,
                    &messages,
                    &options,
                );
                return Ok((
                    overview,
                    ReadMeta {
                        auto_sync,
                        direct_read: false,
                    },
                ));
            }
            if readonly_fallback {
                if let Some((parsed, inventory)) =
                    parse_single_thread_direct_with_options(paths, thread_id, options.follow_fork)?
                {
                    let forked_children =
                        direct_forked_children(&inventory, &parsed.thread.thread_id);
                    let overview =
                        build_direct_overview(&parsed, &inventory, &options, forked_children);
                    return Ok((
                        overview,
                        ReadMeta {
                            auto_sync: false,
                            direct_read: true,
                        },
                    ));
                }
            }
            Err(thread_not_found_error(thread_id, &normalized))
        }
        PreparedRead::DirectOnly => {
            if let Some((parsed, inventory)) =
                parse_single_thread_direct_with_options(paths, thread_id, options.follow_fork)?
            {
                let forked_children = direct_forked_children(&inventory, &parsed.thread.thread_id);
                let overview =
                    build_direct_overview(&parsed, &inventory, &options, forked_children);
                return Ok((
                    overview,
                    ReadMeta {
                        auto_sync: false,
                        direct_read: true,
                    },
                ));
            }
            Err(thread_not_found_error(thread_id, &normalized))
        }
    }
}

fn build_direct_overview(
    parsed: &ParsedThread,
    inventory: &ArchiveInventory,
    options: &OverviewOptions,
    forked_children: Vec<ChildThreadSummary>,
) -> ThreadOverviewRecord {
    let thread = parsed_to_thread_record(parsed);
    let segments = parsed_to_segment_records(parsed);
    let compactions = parsed_to_compaction_records(parsed);
    let messages = parsed_to_message_records(parsed);
    let parent_thread = if options.follow_fork {
        thread.forked_from_id.as_deref().map(|parent_id| {
            let found = inventory.files.iter().any(|f| f.thread_id == parent_id);
            let title = inventory
                .titles
                .get(parent_id)
                .map(|t| t.thread_name.clone());
            ParentThreadSummary {
                thread_id: parent_id.to_string(),
                title,
                forked_from_ordinal_exclusive: thread.forked_from_ordinal_exclusive,
                found,
            }
        })
    } else {
        None
    };
    let included_inherited = options.follow_fork && !parsed.ancestor_thread_ids.is_empty();
    let inherited_history = build_inherited_history_info(
        &thread,
        included_inherited,
        parsed.ancestor_thread_ids.clone(),
    );
    build_overview(
        thread,
        parent_thread,
        inherited_history,
        forked_children,
        segments,
        compactions,
        &messages,
        options,
    )
}

fn read_all_messages_for_thread(
    conn: &Connection,
    thread_id: &str,
) -> Result<Vec<MessageRecord>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT m.message_id, m.thread_id, t.project_slug, m.turn_id, m.role, m.kind,
                    m.phase, m.timestamp, m.text, m.snippet
             FROM messages m
             JOIN threads t ON t.thread_id = m.thread_id
             WHERE m.thread_id = ?1
             ORDER BY m.ordinal ASC",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map([thread_id], message_record_row)
        .map_err(sqlite_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)
}

#[allow(clippy::too_many_arguments)]
fn build_overview(
    thread: ThreadRecord,
    parent_thread: Option<ParentThreadSummary>,
    inherited_history: Option<InheritedHistoryInfo>,
    forked_children: Vec<ChildThreadSummary>,
    segments: Vec<SegmentRecord>,
    compactions: Vec<CompactionRecord>,
    messages: &[MessageRecord],
    options: &OverviewOptions,
) -> ThreadOverviewRecord {
    let (active_segments, abandoned_segments) = partition_segments(segments);

    let mut all_turns: Vec<TurnOverview> = Vec::new();
    let mut current: Option<TurnOverview> = None;
    let mut last_final_raw = String::new();
    let mut has_explicit_final = false;
    let mut has_explicit_phase = false;

    for msg in messages {
        if msg.role == "user" {
            let same_turn = current.as_ref().is_some_and(|turn| {
                turn.turn_id.is_some()
                    && msg.turn_id.is_some()
                    && turn.turn_id == msg.turn_id
                    && turn.inherited == msg.inherited
            });
            if same_turn {
                if let Some(turn) = current.as_mut() {
                    if msg.timestamp.is_some() {
                        turn.completed_at = msg.timestamp.clone();
                    }
                }
                continue;
            }
            if let Some(mut finished) = current.take() {
                finished.referenced_paths = extract_referenced_paths(&last_final_raw, 8);
                all_turns.push(finished);
            }
            last_final_raw.clear();
            has_explicit_final = false;
            has_explicit_phase = false;
            let clean = strip_display_markup(&msg.text);
            let preview = truncate_text(&clean, options.max_text_bytes).0;
            current = Some(TurnOverview {
                turn_index: all_turns.len() + 1,
                turn_id: msg.turn_id.clone(),
                started_at: msg.timestamp.clone(),
                completed_at: msg.timestamp.clone(),
                user_message_id: Some(msg.message_id.clone()),
                user_kind: Some(msg.kind.clone()),
                user_preview: Some(preview),
                final_answer_message_id: None,
                final_answer_preview: None,
                commentary_count: 0,
                compacted_during_turn: false,
                referenced_paths: Vec::new(),
                inherited: msg.inherited,
                source_thread_id: msg.source_thread_id.clone(),
            });
        } else if msg.role == "assistant" {
            let assistant_turn_changed = current.as_ref().is_some_and(|turn| {
                (turn.turn_id.is_some() && msg.turn_id.is_some() && turn.turn_id != msg.turn_id)
                    || turn.inherited != msg.inherited
            });
            if assistant_turn_changed {
                if let Some(mut finished) = current.take() {
                    finished.referenced_paths = extract_referenced_paths(&last_final_raw, 8);
                    all_turns.push(finished);
                }
                last_final_raw.clear();
                has_explicit_final = false;
                has_explicit_phase = false;
            }
            if current.is_none() {
                current = Some(TurnOverview {
                    turn_index: all_turns.len() + 1,
                    turn_id: msg.turn_id.clone(),
                    started_at: msg.timestamp.clone(),
                    completed_at: msg.timestamp.clone(),
                    user_message_id: None,
                    user_kind: None,
                    user_preview: None,
                    final_answer_message_id: None,
                    final_answer_preview: None,
                    commentary_count: 0,
                    compacted_during_turn: false,
                    referenced_paths: Vec::new(),
                    inherited: msg.inherited,
                    source_thread_id: msg.source_thread_id.clone(),
                });
            }
            if let Some(turn) = current.as_mut() {
                if msg.timestamp.is_some() {
                    turn.completed_at = msg.timestamp.clone();
                }
                if turn.turn_id.is_none() {
                    turn.turn_id = msg.turn_id.clone();
                }
                let is_commentary = msg.phase.as_deref() == Some("commentary");
                let is_final = msg.phase.as_deref() == Some("final_answer");
                if is_commentary {
                    turn.commentary_count += 1;
                    has_explicit_phase = true;
                    if !has_explicit_final {
                        // A turn that records explicit phases without a final_answer should
                        // not promote an earlier unphased progress note as its final answer.
                        last_final_raw.clear();
                        turn.final_answer_message_id = None;
                        turn.final_answer_preview = None;
                    }
                } else if is_final || !has_explicit_phase {
                    if is_final {
                        has_explicit_final = true;
                        has_explicit_phase = true;
                    }
                    let clean = strip_display_markup(&msg.text);
                    last_final_raw = clean.clone();
                    turn.final_answer_message_id = Some(msg.message_id.clone());
                    turn.final_answer_preview =
                        Some(truncate_text(&clean, options.max_text_bytes).0);
                }
            }
        }
    }
    if let Some(mut finished) = current.take() {
        finished.referenced_paths = extract_referenced_paths(&last_final_raw, 8);
        all_turns.push(finished);
    }

    // Mark turns during which compaction happened (by timestamp window).
    for comp in &compactions {
        if let Some(comp_ts) = comp.timestamp.as_deref() {
            for turn in &mut all_turns {
                if let (Some(start), Some(end)) =
                    (turn.started_at.as_deref(), turn.completed_at.as_deref())
                {
                    if comp_ts >= start && comp_ts <= end {
                        turn.compacted_during_turn = true;
                        break;
                    }
                }
            }
        }
    }

    let turn_count = all_turns.len();
    let start = options.cursor.min(turn_count);
    let end = if options.max_turns == 0 {
        turn_count
    } else {
        start.saturating_add(options.max_turns).min(turn_count)
    };
    let truncated = end < turn_count;
    let next_cursor = truncated.then_some(end);
    let turns = all_turns[start..end].to_vec();

    ThreadOverviewRecord {
        thread,
        parent_thread,
        inherited_history,
        forked_children,
        active_segments,
        abandoned_segments,
        compactions,
        turn_count,
        turns,
        truncated,
        next_cursor,
    }
}

fn extract_referenced_paths(text: &str, max_paths: usize) -> Vec<String> {
    let mut paths = Vec::new();
    let mut seen = BTreeSet::new();
    for token in text.split(|ch: char| {
        ch.is_whitespace()
            || matches!(
                ch,
                '(' | ')' | '[' | ']' | '"' | '\'' | '`' | '<' | '>' | ','
            )
    }) {
        let candidate = token.strip_prefix("file://").unwrap_or(token);
        if candidate.starts_with('/')
            && candidate.len() > 4
            && !candidate.starts_with("//")
            && candidate.contains('.')
            && candidate.chars().all(|ch| !ch.is_control())
        {
            let trimmed = candidate.trim_end_matches(['.', ';', ':']);
            if seen.insert(trimmed.to_string()) {
                paths.push(trimmed.to_string());
                if paths.len() >= max_paths {
                    break;
                }
            }
        }
    }
    paths
}

pub fn search_messages(
    paths: &ResolvedPaths,
    query: &str,
    limit: usize,
    project: Option<&str>,
    phase: Option<&str>,
    exclude_threads: &[String],
    include: &IncludeOptions,
    context_window: usize,
    max_text_bytes: usize,
    mode: ReadMode,
) -> Result<(Vec<MessageSearchHit>, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let resolved_project = resolve_project_filter(&conn, project)?;
    let excluded = normalize_thread_refs(&conn, exclude_threads)?;
    let query = fts_query(query);
    let mut sql = String::from(
        "SELECT m.message_id, m.thread_id, t.project_slug, m.role, m.kind, m.phase, m.timestamp,
                snippet(message_fts, 2, '', '', ' ... ', 18) AS snippet
         FROM message_fts
         JOIN messages m USING(message_id)
         JOIN threads t ON t.thread_id = m.thread_id
         WHERE message_fts MATCH ?1 AND t.default_scope = 1",
    );
    let mut next_param = 3;
    if resolved_project.is_some() {
        sql.push_str(&format!(" AND t.project_slug = ?{next_param}"));
        next_param += 1;
    }
    if phase.is_some() {
        sql.push_str(&format!(" AND m.phase = ?{next_param}"));
    }
    sql.push_str(
        " ORDER BY bm25(message_fts), COALESCE(m.timestamp, '') DESC, m.message_id
          LIMIT ?2",
    );

    let mut hits = match (resolved_project.as_deref(), phase) {
        (Some(slug), Some(phase)) => {
            let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
            let rows = stmt
                .query_map(
                    params![query, limit as i64, slug, phase],
                    message_search_hit_row,
                )
                .map_err(sqlite_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
        }
        (Some(slug), None) => {
            let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
            let rows = stmt
                .query_map(params![query, limit as i64, slug], message_search_hit_row)
                .map_err(sqlite_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
        }
        (None, Some(phase)) => {
            let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
            let rows = stmt
                .query_map(params![query, limit as i64, phase], message_search_hit_row)
                .map_err(sqlite_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
        }
        (None, None) => {
            let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
            let rows = stmt
                .query_map(params![query, limit as i64], message_search_hit_row)
                .map_err(sqlite_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
        }
    };
    hits.retain(|hit| !excluded.contains(&hit.thread_id));
    if include.any() {
        enrich_message_hits(&conn, &mut hits, include, context_window, max_text_bytes)?;
    }
    Ok((hits, auto_sync))
}

#[allow(clippy::too_many_arguments)]
pub fn list_messages(
    paths: &ResolvedPaths,
    limit: usize,
    project: Option<&str>,
    thread: Option<&str>,
    role: Option<String>,
    phase: Option<String>,
    ascending: bool,
    follow_fork: bool,
    mode: ReadMode,
) -> Result<(Vec<MessageRecord>, ReadMeta), AppError> {
    let direct_list_for_thread =
        |thread_ref: &str| -> Result<(Vec<MessageRecord>, ReadMeta), AppError> {
            let inventory = discover_archives(paths)?;
            let resolved_project = resolve_project_filter_direct(&inventory, project)?;
            let normalized =
                normalize_thread_reference(thread_ref).unwrap_or_else(|| thread_ref.to_string());
            let matched_logical_id = inventory
                .files
                .iter()
                .find(|file| {
                    file.thread_id == normalized
                        || file.segment_id == normalized
                        || file.path.as_str() == thread_ref
                        || file.path.file_name() == Some(thread_ref)
                })
                .map(|file| file.thread_id.clone());
            let Some(logical_id) = matched_logical_id else {
                return Ok((
                    Vec::new(),
                    ReadMeta {
                        auto_sync: false,
                        direct_read: true,
                    },
                ));
            };
            let Some(parsed) = parse_thread_with_forks(&inventory, &logical_id, follow_fork)?
            else {
                return Ok((
                    Vec::new(),
                    ReadMeta {
                        auto_sync: false,
                        direct_read: true,
                    },
                ));
            };
            if let Some(ref resolved_slug) = resolved_project {
                if parsed.thread.project_slug.as_deref() != Some(resolved_slug.as_str()) {
                    return Ok((
                        Vec::new(),
                        ReadMeta {
                            auto_sync: false,
                            direct_read: true,
                        },
                    ));
                }
            }
            let mut ordered: Vec<(i64, MessageRecord)> = parsed
                .messages
                .iter()
                .map(|m| m.ordinal)
                .zip(parsed_to_message_records(&parsed))
                .filter(|(_, m)| role.as_deref().map(|r| m.role == r).unwrap_or(true))
                .filter(|(_, m)| {
                    phase
                        .as_deref()
                        .map(|p| m.phase.as_deref() == Some(p))
                        .unwrap_or(true)
                })
                .collect();
            ordered.sort_by(|(ord_a, a), (ord_b, b)| {
                let null_cmp = a.timestamp.is_none().cmp(&b.timestamp.is_none());
                if null_cmp != std::cmp::Ordering::Equal {
                    return null_cmp;
                }
                let ts_a = a.timestamp.as_deref().unwrap_or("");
                let ts_b = b.timestamp.as_deref().unwrap_or("");
                let ts_cmp = if ascending {
                    ts_a.cmp(ts_b)
                } else {
                    ts_b.cmp(ts_a)
                };
                if ts_cmp != std::cmp::Ordering::Equal {
                    return ts_cmp;
                }
                ord_a.cmp(ord_b)
            });
            ordered.truncate(limit);
            let items = ordered.into_iter().map(|(_, m)| m).collect();
            Ok((
                items,
                ReadMeta {
                    auto_sync: false,
                    direct_read: true,
                },
            ))
        };

    if follow_fork {
        if let Some(thread_ref) = thread {
            return direct_list_for_thread(thread_ref);
        }
    }

    match prepare_read(paths, mode)? {
        PreparedRead::Sqlite {
            conn,
            auto_sync,
            readonly_fallback,
        } => {
            if let Some(raw_thread) = thread {
                let norm = normalize_thread_reference(raw_thread)
                    .unwrap_or_else(|| raw_thread.to_string());
                let resolved_tid = resolve_logical_thread_id_from_conn(&conn, &norm)?;
                if resolved_tid.is_none() && readonly_fallback {
                    return direct_list_for_thread(raw_thread);
                }
            }
            let resolved_project = resolve_project_filter(&conn, project)?;
            let normalized_thread = if let Some(raw) = thread {
                let norm = normalize_thread_reference(raw).unwrap_or_else(|| raw.to_string());
                Some(resolve_logical_thread_id_from_conn(&conn, &norm)?.unwrap_or(norm))
            } else {
                None
            };
            let direction = if ascending { "ASC" } else { "DESC" };
            let mut sql = String::from(
                "SELECT m.message_id, m.thread_id, t.project_slug, m.turn_id, m.role, m.kind,
                        m.phase, m.timestamp, m.text, m.snippet
                 FROM messages m
                 JOIN threads t ON t.thread_id = m.thread_id
                 WHERE 1 = 1",
            );
            let mut bound: Vec<rusqlite::types::Value> =
                vec![rusqlite::types::Value::Integer(limit as i64)];
            let mut next_param = 2;
            if normalized_thread.is_none() {
                sql.push_str(" AND t.default_scope = 1");
            }
            if let Some(slug) = resolved_project {
                sql.push_str(&format!(" AND t.project_slug = ?{next_param}"));
                bound.push(rusqlite::types::Value::Text(slug));
                next_param += 1;
            }
            if let Some(thread_id) = normalized_thread {
                sql.push_str(&format!(" AND m.thread_id = ?{next_param}"));
                bound.push(rusqlite::types::Value::Text(thread_id));
                next_param += 1;
            }
            if let Some(role) = role {
                sql.push_str(&format!(" AND m.role = ?{next_param}"));
                bound.push(rusqlite::types::Value::Text(role));
                next_param += 1;
            }
            if let Some(phase) = phase {
                sql.push_str(&format!(" AND m.phase = ?{next_param}"));
                bound.push(rusqlite::types::Value::Text(phase));
            }
            sql.push_str(&format!(
                " ORDER BY CASE WHEN m.timestamp IS NULL THEN 1 ELSE 0 END ASC,
                          COALESCE(m.timestamp, '') {direction},
                          m.thread_id ASC,
                          m.ordinal ASC
                  LIMIT ?1"
            ));

            let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(bound.iter()), message_record_row)
                .map_err(sqlite_err)?;
            let items = rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?;
            Ok((
                items,
                ReadMeta {
                    auto_sync,
                    direct_read: false,
                },
            ))
        }
        PreparedRead::DirectOnly => {
            let Some(thread_ref) = thread else {
                return Err(AppError::with_details(
                    ErrorCode::IndexMissing,
                    "local index is missing or outdated; specify --thread <id> for direct archive read or run sync",
                    serde_json::json!({
                        "index_path": paths.index_path,
                        "retry_with": "codex-threads --json sync"
                    }),
                ));
            };
            direct_list_for_thread(thread_ref)
        }
    }
}

pub fn read_message(
    paths: &ResolvedPaths,
    message_id: &str,
    mode: ReadMode,
) -> Result<(MessageRecord, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let normalized =
        normalize_message_reference(message_id).unwrap_or_else(|| message_id.to_string());
    let mut stmt = conn
        .prepare(
            "SELECT m.message_id, m.thread_id, t.project_slug, m.turn_id, m.role, m.kind,
                    m.phase, m.timestamp, m.text, m.snippet
             FROM messages m
             JOIN threads t ON t.thread_id = m.thread_id
             WHERE m.message_id = ?1",
        )
        .map_err(sqlite_err)?;
    let record = stmt
        .query_row([normalized.as_str()], message_record_row)
        .optional()
        .map_err(sqlite_err)?
        .ok_or_else(|| {
            AppError::with_details(
                ErrorCode::NotFound,
                format!("message '{normalized}' was not found"),
                serde_json::json!({
                    "message_id": message_id,
                    "normalized_input": normalized,
                    "not_found_scope": "message_id",
                    "suggested_next_commands": [
                        {
                            "command": "messages search",
                            "args": [message_id]
                        }
                    ]
                }),
            )
        })?;
    Ok((record, auto_sync))
}

pub fn message_context(
    paths: &ResolvedPaths,
    message_id: &str,
    before: usize,
    after: usize,
    mode: ReadMode,
) -> Result<(MessageContextRecord, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let normalized =
        normalize_message_reference(message_id).unwrap_or_else(|| message_id.to_string());
    let anchor = read_message_with_ordinal(&conn, &normalized)?.ok_or_else(|| {
        AppError::with_details(
            ErrorCode::NotFound,
            format!("message '{normalized}' was not found"),
            serde_json::json!({
                "message_id": message_id,
                "normalized_input": normalized,
                "not_found_scope": "message_id",
                "suggested_next_commands": [
                    {
                        "command": "messages search",
                        "args": [message_id]
                    }
                ]
            }),
        )
    })?;
    let thread = read_thread_from_conn(&conn, &anchor.record.thread_id)?
        .ok_or_else(|| internal("message context anchor thread disappeared from index"))?;

    let before_items = read_context_window(
        &conn,
        &anchor.record.thread_id,
        anchor.ordinal.saturating_sub(before as i64),
        anchor.ordinal - 1,
    )?;
    let after_items = read_context_window(
        &conn,
        &anchor.record.thread_id,
        anchor.ordinal + 1,
        anchor.ordinal + after as i64,
    )?;

    Ok((
        MessageContextRecord {
            thread,
            anchor: anchor.record,
            before: before_items,
            after: after_items,
        },
        auto_sync,
    ))
}

fn normalize_thread_refs(
    conn: &Connection,
    inputs: &[String],
) -> Result<BTreeSet<String>, AppError> {
    let mut excluded = BTreeSet::new();
    for input in inputs {
        if let Some(uuid) = normalize_thread_reference(input) {
            if let Some(logical_id) = resolve_logical_thread_id_from_conn(conn, &uuid)? {
                excluded.insert(logical_id);
            }
            excluded.insert(uuid);
        }
    }
    Ok(excluded)
}

fn enrich_thread_hits(
    conn: &Connection,
    hits: &mut [ThreadSearchHit],
    include: &IncludeOptions,
) -> Result<(), AppError> {
    for hit in hits {
        if let Some(thread) = read_thread_from_conn(conn, &hit.thread_id)? {
            hit.project_cwd = thread.project_cwd.clone();
            hit.archived = Some(thread.archived);
            hit.path = Some(thread.path.clone());
            if include.events_summary {
                hit.events_summary = Some(tool_summaries_for_thread(conn, &hit.thread_id, 20)?);
            }
        }
    }
    Ok(())
}

fn enrich_message_hits(
    conn: &Connection,
    hits: &mut [MessageSearchHit],
    include: &IncludeOptions,
    context_window: usize,
    max_text_bytes: usize,
) -> Result<(), AppError> {
    for hit in hits {
        if let Some(thread) = read_thread_from_conn(conn, &hit.thread_id)? {
            hit.thread_title = thread.title.clone();
            hit.project_cwd = thread.project_cwd.clone();
            hit.archived = Some(thread.archived);
            hit.path = Some(thread.path.clone());
        }
        if include.text {
            if let Some(message) = read_message_record_from_conn(conn, &hit.message_id)? {
                let (text, _) = truncate_text(&message.text, max_text_bytes);
                hit.text = Some(text);
            }
        }
        if include.context {
            if let Some(mut context) =
                message_context_from_conn(conn, &hit.message_id, context_window, context_window)?
            {
                truncate_context(&mut context, max_text_bytes);
                hit.context = Some(context);
            }
        }
        if include.events_summary {
            hit.events_summary = Some(tool_summaries_for_thread(conn, &hit.thread_id, 20)?);
        }
    }
    Ok(())
}

fn truncate_context(context: &mut MessageContextRecord, max_text_bytes: usize) {
    context.anchor.text = truncate_text(&context.anchor.text, max_text_bytes).0;
    for item in &mut context.before {
        item.text = truncate_text(&item.text, max_text_bytes).0;
    }
    for item in &mut context.after {
        item.text = truncate_text(&item.text, max_text_bytes).0;
    }
}

fn message_context_from_conn(
    conn: &Connection,
    message_id: &str,
    before: usize,
    after: usize,
) -> Result<Option<MessageContextRecord>, AppError> {
    let Some(anchor) = read_message_with_ordinal(conn, message_id)? else {
        return Ok(None);
    };
    let Some(thread) = read_thread_from_conn(conn, &anchor.record.thread_id)? else {
        return Ok(None);
    };
    let before_items = read_context_window(
        conn,
        &anchor.record.thread_id,
        anchor.ordinal.saturating_sub(before as i64),
        anchor.ordinal - 1,
    )?;
    let after_items = read_context_window(
        conn,
        &anchor.record.thread_id,
        anchor.ordinal + 1,
        anchor.ordinal + after as i64,
    )?;
    Ok(Some(MessageContextRecord {
        thread,
        anchor: anchor.record,
        before: before_items,
        after: after_items,
    }))
}

fn read_message_record_from_conn(
    conn: &Connection,
    message_id: &str,
) -> Result<Option<MessageRecord>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT m.message_id, m.thread_id, t.project_slug, m.turn_id, m.role, m.kind,
                    m.phase, m.timestamp, m.text, m.snippet
             FROM messages m
             JOIN threads t ON t.thread_id = m.thread_id
             WHERE m.message_id = ?1",
        )
        .map_err(sqlite_err)?;
    stmt.query_row([message_id], message_record_row)
        .optional()
        .map_err(sqlite_err)
}

fn indexed_events_for_thread(
    conn: &Connection,
    thread_id: &str,
    limit: usize,
    cursor: usize,
) -> Result<Vec<IndexedEvent>, AppError> {
    indexed_events_for_thread_ordered(conn, thread_id, limit, cursor, true)
}

fn indexed_events_for_thread_ordered(
    conn: &Connection,
    thread_id: &str,
    limit: usize,
    cursor: usize,
    ascending: bool,
) -> Result<Vec<IndexedEvent>, AppError> {
    let direction = if ascending { "ASC" } else { "DESC" };
    let sql = format!(
        "SELECT event_id, thread_id, ordinal, timestamp, record_type, payload_type,
                file_path, byte_start, byte_len
         FROM events
         WHERE thread_id = ?1
         ORDER BY ordinal {direction}
         LIMIT ?2 OFFSET ?3"
    );
    let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
    let rows = stmt
        .query_map(params![thread_id, limit as i64, cursor as i64], |row| {
            Ok(IndexedEvent {
                event_id: row.get(0)?,
                thread_id: row.get(1)?,
                ordinal: row.get(2)?,
                timestamp: row.get(3)?,
                record_type: row.get(4)?,
                payload_type: row.get(5)?,
                file_path: Utf8PathBuf::from(row.get::<_, String>(6)?),
                byte_start: row.get(7)?,
                byte_len: row.get(8)?,
                inherited: false,
            })
        })
        .map_err(sqlite_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)
}

fn tool_summaries_for_thread(
    conn: &Connection,
    thread_id: &str,
    limit: usize,
) -> Result<Vec<ToolCallSummary>, AppError> {
    let indexed = indexed_events_for_thread(conn, thread_id, 10_000, 0)?;
    let mut summaries = Vec::new();
    let mut open_files: BTreeMap<String, File> = BTreeMap::new();
    for event in indexed {
        let path = event.file_path.to_string();
        if !open_files.contains_key(&path) {
            let file = File::open(&event.file_path)
                .map_err(|error| io_error(&format!("failed to open {}", event.file_path), error))?;
            open_files.insert(path.clone(), file);
        }
        let file = open_files
            .get_mut(&path)
            .ok_or_else(|| internal("event source file cache disappeared"))?;
        let payload = read_payload(file, &event)?;
        if let Some(summary) = tool_summary_from_payload(&event, &payload) {
            summaries.push(summary);
            if summaries.len() >= limit {
                break;
            }
        }
    }
    Ok(summaries)
}

fn extract_command_field(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return (!text.trim().is_empty()).then(|| text.to_string());
    }
    if let Some(parts) = value.as_array() {
        let joined = parts
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        return (!joined.trim().is_empty()).then_some(joined);
    }
    None
}

fn extract_tool_output_text(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        return (!text.is_empty()).then(|| text.to_string());
    }
    if let Some(items) = value.as_array() {
        let joined = items
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .or_else(|| item.get("input_text"))
                    .or_else(|| item.get("output_text"))
                    .and_then(Value::as_str)
            })
            .collect::<Vec<_>>()
            .join("\n");
        return (!joined.is_empty()).then_some(joined);
    }
    if let Some(content) = value.get("content") {
        return extract_tool_output_text(content);
    }
    None
}

fn tool_summary_from_payload(event: &IndexedEvent, payload: &Value) -> Option<ToolCallSummary> {
    let kind = payload
        .get("type")
        .and_then(Value::as_str)
        .or(event.payload_type.as_deref())
        .unwrap_or(event.record_type.as_str());

    match kind {
        "function_call" => {
            let call_id = payload
                .get("call_id")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let name = payload
                .get("name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let arguments = payload.get("arguments").and_then(Value::as_str);
            let parsed_args = arguments.and_then(|value| serde_json::from_str::<Value>(value).ok());
            Some(ToolCallSummary {
                event_id: event.event_id.clone(),
                ordinal: event.ordinal,
                timestamp: event.timestamp.clone(),
                kind: "function_call".to_string(),
                call_id,
                name,
                command: parsed_args.as_ref().and_then(|value| {
                    value
                        .get("cmd")
                        .or_else(|| value.get("command"))
                        .and_then(extract_command_field)
                }),
                cwd: parsed_args
                    .as_ref()
                    .and_then(|value| value.get("workdir").or_else(|| value.get("cwd")))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                status: None,
                exit_code: None,
                duration_ms: None,
                output_snippet: arguments.map(|value| truncate_text(value, 500).0),
                error_classification: None,
            })
        }
        "function_call_output" => Some(ToolCallSummary {
            event_id: event.event_id.clone(),
            ordinal: event.ordinal,
            timestamp: event.timestamp.clone(),
            kind: "function_call_output".to_string(),
            call_id: payload
                .get("call_id")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            name: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            duration_ms: None,
            output_snippet: payload
                .get("output")
                .and_then(extract_tool_output_text)
                .map(|value| truncate_text(&value, 500).0),
            error_classification: None,
        }),
        "custom_tool_call" => {
            let call_id = payload
                .get("call_id")
                .or_else(|| payload.get("id"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let name = payload
                .get("name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let status = payload
                .get("status")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let input_str = payload.get("input").and_then(Value::as_str);
            let parsed_input = input_str.and_then(|v| serde_json::from_str::<Value>(v).ok());
            let command = parsed_input
                .as_ref()
                .and_then(|value| {
                    value
                        .get("cmd")
                        .or_else(|| value.get("command"))
                        .and_then(extract_command_field)
                })
                .or_else(|| {
                    if matches!(
                        name.as_deref(),
                        Some("exec") | Some("shell") | Some("shell_command") | Some("exec_command")
                    ) {
                        input_str.map(|v| truncate_text(v.trim(), 500).0)
                    } else {
                        None
                    }
                });
            let cwd = parsed_input
                .as_ref()
                .and_then(|value| value.get("workdir").or_else(|| value.get("cwd")))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let error_classification = classify_tool_error(None, status.as_deref(), None);
            Some(ToolCallSummary {
                event_id: event.event_id.clone(),
                ordinal: event.ordinal,
                timestamp: event.timestamp.clone(),
                kind: "custom_tool_call".to_string(),
                call_id,
                name,
                command,
                cwd,
                status,
                exit_code: None,
                duration_ms: None,
                output_snippet: input_str.map(|value| truncate_text(value, 500).0),
                error_classification,
            })
        }
        "custom_tool_call_output" => {
            let output = payload
                .get("output")
                .and_then(extract_tool_output_text)
                .map(|value| truncate_text(&value, 500).0);
            Some(ToolCallSummary {
                event_id: event.event_id.clone(),
                ordinal: event.ordinal,
                timestamp: event.timestamp.clone(),
                kind: "custom_tool_call_output".to_string(),
                call_id: payload
                    .get("call_id")
                    .or_else(|| payload.get("id"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                name: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                duration_ms: None,
                output_snippet: output,
                error_classification: None,
            })
        }
        "item_completed" => {
            let item = payload.get("item")?;
            let item_type = item.get("type").and_then(Value::as_str)?;
            match item_type {
                "McpToolCall" => {
                    let server = item.get("server").and_then(Value::as_str);
                    let tool = item.get("tool").and_then(Value::as_str);
                    let name = match (server, tool) {
                        (Some(s), Some(t)) => Some(format!("{s}.{t}")),
                        (None, Some(t)) => Some(t.to_string()),
                        (Some(s), None) => Some(s.to_string()),
                        (None, None) => None,
                    };
                    let status = item
                        .get("status")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    let is_error = item
                        .get("result")
                        .and_then(|r| r.get("isError"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let output = item
                        .get("result")
                        .and_then(extract_tool_output_text)
                        .or_else(|| {
                            item.get("arguments")
                                .and_then(|args| serde_json::to_string(args).ok())
                        })
                        .map(|value| truncate_text(&value, 500).0);
                    let error_classification = if is_error {
                        Some("tool_failed".to_string())
                    } else {
                        classify_tool_error(None, status.as_deref(), output.as_deref())
                    };
                    Some(ToolCallSummary {
                        event_id: event.event_id.clone(),
                        ordinal: event.ordinal,
                        timestamp: event.timestamp.clone(),
                        kind: "mcp_tool_call".to_string(),
                        call_id: item
                            .get("id")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned),
                        name,
                        command: None,
                        cwd: None,
                        status,
                        exit_code: None,
                        duration_ms: duration_ms(item),
                        output_snippet: output,
                        error_classification,
                    })
                }
                "CommandExecution" => {
                    let exit_code = item
                        .get("exitCode")
                        .or_else(|| item.get("exit_code"))
                        .and_then(Value::as_i64);
                    let status = item
                        .get("status")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    let command = item.get("command").and_then(extract_command_field);
                    let cwd = item
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    let output = item
                        .get("aggregatedOutput")
                        .or_else(|| item.get("aggregated_output"))
                        .or_else(|| item.get("output"))
                        .and_then(extract_tool_output_text)
                        .map(|value| truncate_text(&value, 500).0);
                    let error_classification =
                        classify_tool_error(exit_code, status.as_deref(), output.as_deref());
                    Some(ToolCallSummary {
                        event_id: event.event_id.clone(),
                        ordinal: event.ordinal,
                        timestamp: event.timestamp.clone(),
                        kind: "command_execution".to_string(),
                        call_id: item
                            .get("id")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned),
                        name: Some("command_execution".to_string()),
                        command,
                        cwd,
                        status,
                        exit_code,
                        duration_ms: duration_ms(item),
                        output_snippet: output,
                        error_classification,
                    })
                }
                _ => None,
            }
        }
        "exec_command_end" => {
            let exit_code = payload.get("exit_code").and_then(Value::as_i64);
            let status = payload
                .get("status")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let output = payload
                .get("aggregated_output")
                .or_else(|| payload.get("stdout"))
                .or_else(|| payload.get("stderr"))
                .and_then(Value::as_str)
                .map(|value| truncate_text(value, 500).0);
            let command = payload.get("command").and_then(extract_command_field);
            let error_classification =
                classify_tool_error(exit_code, status.as_deref(), output.as_deref());
            Some(ToolCallSummary {
                event_id: event.event_id.clone(),
                ordinal: event.ordinal,
                timestamp: event.timestamp.clone(),
                kind: "exec_command_end".to_string(),
                call_id: payload
                    .get("call_id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                name: Some("exec_command".to_string()),
                command,
                cwd: payload
                    .get("cwd")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                status,
                exit_code,
                duration_ms: duration_ms(payload),
                output_snippet: output,
                error_classification,
            })
        }
        _ => None,
    }
}

fn classify_tool_error(
    exit_code: Option<i64>,
    status: Option<&str>,
    output: Option<&str>,
) -> Option<String> {
    let output = output.unwrap_or("");
    if output.contains("database is locked") {
        return Some("sqlite_locked".to_string());
    }
    if matches!(status, Some("failed")) {
        return Some("tool_failed".to_string());
    }
    if exit_code.is_some_and(|code| code != 0) {
        return Some("non_zero_exit".to_string());
    }
    None
}

fn duration_ms(payload: &Value) -> Option<i64> {
    let duration = payload.get("duration")?;
    let secs = duration.get("secs").and_then(Value::as_i64).unwrap_or(0);
    let nanos = duration.get("nanos").and_then(Value::as_i64).unwrap_or(0);
    Some(secs * 1000 + nanos / 1_000_000)
}

pub fn recall(
    paths: &ResolvedPaths,
    options: RecallOptions,
    mode: ReadMode,
) -> Result<(RecallRecord, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let resolved_project = resolve_project_filter(&conn, options.project.as_deref())?;
    let excluded = normalize_thread_refs(&conn, &options.exclude_threads)?;
    let search_limit = options
        .limit_threads
        .saturating_mul(12)
        .max(options.limit_threads);
    let mut include = options.include.clone();
    include.thread = true;
    include.context = true;
    let mut message_hits = search_messages_from_conn(
        &conn,
        &options.query,
        search_limit,
        resolved_project.as_deref(),
        &excluded,
    )?;
    enrich_message_hits(
        &conn,
        &mut message_hits,
        &include,
        options.context_window,
        options.max_text_bytes,
    )?;

    let mut by_thread: BTreeMap<String, Vec<MessageSearchHit>> = BTreeMap::new();
    for hit in message_hits {
        by_thread
            .entry(hit.thread_id.clone())
            .or_default()
            .push(hit);
    }

    let mut thread_hits = search_threads_inner(&conn, &options.query, options.limit_threads * 4)?;
    thread_hits.retain(|hit| {
        !excluded.contains(&hit.thread_id)
            && resolved_project
                .as_ref()
                .map(|project| hit.project_slug.as_ref() == Some(project))
                .unwrap_or(true)
    });
    for hit in thread_hits {
        by_thread.entry(hit.thread_id).or_default();
    }

    let query_terms = options
        .query
        .split_whitespace()
        .map(|term| term.to_ascii_lowercase())
        .collect::<Vec<_>>();
    let mut candidates = Vec::new();
    for (thread_id, mut hits) in by_thread {
        let Some(thread) = read_thread_from_conn(&conn, &thread_id)? else {
            continue;
        };
        let title_hit = thread
            .title
            .as_deref()
            .map(|title| {
                let title = title.to_ascii_lowercase();
                query_terms.iter().any(|term| title.contains(term))
            })
            .unwrap_or(false);
        let project_match = resolved_project
            .as_ref()
            .map(|project| thread.project_slug.as_ref() == Some(project))
            .unwrap_or(false);
        hits.sort_by(|a, b| a.message_id.cmp(&b.message_id));
        let mut context_windows = Vec::new();
        for hit in &hits {
            if let Some(context) = message_context_from_conn(
                &conn,
                &hit.message_id,
                options.context_window,
                options.context_window,
            )? {
                context_windows.push(context);
            }
        }
        let events_summary = if options.include.events_summary {
            tool_summaries_for_thread(&conn, &thread_id, 20)?
        } else {
            Vec::new()
        };
        let message_hits = hits.len();
        let matched_fields = recall_matched_fields(message_hits, title_hit, project_match);
        let score_breakdown = RecallScoreBreakdown {
            message_hits,
            title_hit,
            project_match,
            recency_rank: 0,
        };
        let suggested_next_commands = vec![
            SuggestedCommand {
                command: "threads read".to_string(),
                args: vec![thread.thread_id.clone()],
            },
            SuggestedCommand {
                command: "threads timeline".to_string(),
                args: vec![
                    thread.thread_id.clone(),
                    "--window".to_string(),
                    "3".to_string(),
                ],
            },
        ];
        candidates.push(RecallCandidate {
            provenance: CandidateProvenance {
                source_path: thread.path.clone(),
                archived: thread.archived,
                matched_message_ids: hits.iter().map(|hit| hit.message_id.clone()).collect(),
            },
            thread,
            matched_messages: hits,
            context_windows,
            events_summary,
            score: 0.0,
            score_breakdown,
            matched_fields,
            recency_rank: 0,
            project_match,
            ambiguity_reason: None,
            suggested_next_commands,
        });
    }

    candidates.sort_by(|a, b| {
        let a_updated = a.thread.updated_at.as_deref().unwrap_or("");
        let b_updated = b.thread.updated_at.as_deref().unwrap_or("");
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b_updated.cmp(a_updated))
            .then_with(|| a.thread.thread_id.cmp(&b.thread.thread_id))
    });
    for (index, candidate) in candidates.iter_mut().enumerate() {
        candidate.recency_rank = index + 1;
        candidate.score_breakdown.recency_rank = index + 1;
        candidate.score = recall_score(&candidate.score_breakdown);
        if candidate.matched_messages.is_empty() && candidate.score_breakdown.title_hit {
            candidate.ambiguity_reason =
                Some("title-only match; inspect timeline before relying on it".to_string());
        }
    }
    candidates.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.recency_rank.cmp(&b.recency_rank))
            .then_with(|| a.thread.thread_id.cmp(&b.thread.thread_id))
    });

    let total = candidates.len();
    let start = options.cursor.min(total);
    let end = (start + options.limit_threads).min(total);
    let mut page = candidates[start..end].to_vec();
    let next_cursor = (end < total).then_some(end);
    let mut truncated = next_cursor.is_some();
    if options.max_context_bytes > 0 {
        for candidate in &mut page {
            for context in &mut candidate.context_windows {
                truncate_context(context, options.max_context_bytes);
            }
        }
    }
    if options.max_text_bytes > 0 {
        for candidate in &mut page {
            for hit in &mut candidate.matched_messages {
                if let Some(text) = hit.text.as_mut() {
                    let (new_text, was_truncated) = truncate_text(text, options.max_text_bytes);
                    *text = new_text;
                    truncated |= was_truncated;
                }
            }
        }
    }

    Ok((
        RecallRecord {
            query: options.query,
            project: options.project,
            candidates: page,
            limit_threads: options.limit_threads,
            cursor: options.cursor,
            next_cursor,
            truncated,
            truncate_policy: format!(
                "max_text_bytes={}, max_context_bytes={}, cursor={}",
                options.max_text_bytes, options.max_context_bytes, options.cursor
            ),
            excluded_threads: excluded.into_iter().collect(),
        },
        auto_sync,
    ))
}

fn recall_matched_fields(message_hits: usize, title_hit: bool, project_match: bool) -> Vec<String> {
    let mut fields = Vec::new();
    if message_hits > 0 {
        fields.push("messages".to_string());
    }
    if title_hit {
        fields.push("title".to_string());
    }
    if project_match {
        fields.push("project".to_string());
    }
    fields
}

fn recall_score(score: &RecallScoreBreakdown) -> f64 {
    let mut value = score.message_hits as f64 * 10.0;
    if score.title_hit {
        value += 5.0;
    }
    if score.project_match {
        value += 3.0;
    }
    if score.recency_rank > 0 {
        value += 1.0 / score.recency_rank as f64;
    }
    value
}

fn search_messages_from_conn(
    conn: &Connection,
    query: &str,
    limit: usize,
    project_slug: Option<&str>,
    excluded: &BTreeSet<String>,
) -> Result<Vec<MessageSearchHit>, AppError> {
    let query = fts_query(query);
    let mut sql = String::from(
        "SELECT m.message_id, m.thread_id, t.project_slug, m.role, m.kind, m.phase, m.timestamp,
                snippet(message_fts, 2, '', '', ' ... ', 18) AS snippet
         FROM message_fts
         JOIN messages m USING(message_id)
         JOIN threads t ON t.thread_id = m.thread_id
         WHERE message_fts MATCH ?1 AND t.default_scope = 1",
    );
    if project_slug.is_some() {
        sql.push_str(" AND t.project_slug = ?3");
    }
    sql.push_str(
        " ORDER BY bm25(message_fts), COALESCE(m.timestamp, '') DESC, m.message_id
          LIMIT ?2",
    );
    let mut hits = if let Some(slug) = project_slug {
        let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
        let rows = stmt
            .query_map(params![query, limit as i64, slug], message_search_hit_row)
            .map_err(sqlite_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
    } else {
        let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
        let rows = stmt
            .query_map(params![query, limit as i64], message_search_hit_row)
            .map_err(sqlite_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?
    };
    hits.retain(|hit| !excluded.contains(&hit.thread_id));
    Ok(hits)
}

fn message_search_hit_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MessageSearchHit> {
    Ok(MessageSearchHit {
        message_id: row.get(0)?,
        thread_id: row.get(1)?,
        project_slug: row.get(2)?,
        role: row.get(3)?,
        kind: row.get(4)?,
        phase: row.get(5)?,
        timestamp: row.get(6)?,
        snippet: row.get(7)?,
        thread_title: None,
        project_cwd: None,
        archived: None,
        path: None,
        text: None,
        context: None,
        events_summary: None,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn timeline(
    paths: &ResolvedPaths,
    thread_id: &str,
    around: Option<&str>,
    window: usize,
    cursor: usize,
    max_text_bytes: usize,
    follow_fork: bool,
    mode: ReadMode,
) -> Result<(TimelineRecord, ReadMeta), AppError> {
    let normalized_thread =
        normalize_thread_reference(thread_id).unwrap_or_else(|| thread_id.to_string());
    let normalized_around = around.and_then(normalize_message_reference);
    let limit = window.saturating_mul(80).max(80);

    if follow_fork {
        if let Some((parsed, _)) = parse_single_thread_direct_with_options(paths, thread_id, true)?
        {
            let record = build_direct_timeline(
                parsed,
                normalized_around,
                window,
                cursor,
                limit,
                max_text_bytes,
                true,
            )?;
            return Ok((
                record,
                ReadMeta {
                    auto_sync: false,
                    direct_read: true,
                },
            ));
        }
        return Err(thread_not_found_error(thread_id, &normalized_thread));
    }

    match prepare_read(paths, mode)? {
        PreparedRead::Sqlite {
            conn,
            auto_sync,
            readonly_fallback,
        } => {
            if let Some(thread) = read_thread_from_conn(&conn, &normalized_thread)? {
                let around_turn_id = normalized_around
                    .as_deref()
                    .and_then(|message_id| {
                        read_message_record_from_conn(&conn, message_id)
                            .ok()
                            .flatten()
                    })
                    .and_then(|message| message.turn_id);
                let anchor_mode = around_turn_id.is_some() && cursor == 0;
                let fetch_limit = if anchor_mode {
                    i64::MAX as usize
                } else {
                    limit + 1
                };
                let indexed =
                    indexed_events_for_thread(&conn, &thread.thread_id, fetch_limit, cursor)?;
                let missing_source = indexed.iter().any(|ev| !ev.file_path.exists());
                if readonly_fallback && missing_source {
                    if let Some((parsed, _)) = parse_single_thread_direct(paths, thread_id)? {
                        let record = build_direct_timeline(
                            parsed,
                            normalized_around,
                            window,
                            cursor,
                            limit,
                            max_text_bytes,
                            false,
                        )?;
                        return Ok((
                            record,
                            ReadMeta {
                                auto_sync: false,
                                direct_read: true,
                            },
                        ));
                    }
                }
                let compactions = read_compactions_from_conn(&conn, &thread.thread_id)?;
                let inherited_history = build_inherited_history_info(&thread, false, Vec::new());
                let record = build_timeline_from_events(
                    thread,
                    inherited_history,
                    indexed,
                    compactions,
                    normalized_around,
                    around_turn_id,
                    None,
                    anchor_mode,
                    window,
                    cursor,
                    limit,
                    max_text_bytes,
                )?;
                return Ok((
                    record,
                    ReadMeta {
                        auto_sync,
                        direct_read: false,
                    },
                ));
            }
            if readonly_fallback {
                if let Some((parsed, _)) = parse_single_thread_direct(paths, thread_id)? {
                    let record = build_direct_timeline(
                        parsed,
                        normalized_around,
                        window,
                        cursor,
                        limit,
                        max_text_bytes,
                        false,
                    )?;
                    return Ok((
                        record,
                        ReadMeta {
                            auto_sync: false,
                            direct_read: true,
                        },
                    ));
                }
            }
            Err(thread_not_found_error(thread_id, &normalized_thread))
        }
        PreparedRead::DirectOnly => {
            if let Some((parsed, _)) = parse_single_thread_direct(paths, thread_id)? {
                let record = build_direct_timeline(
                    parsed,
                    normalized_around,
                    window,
                    cursor,
                    limit,
                    max_text_bytes,
                    false,
                )?;
                return Ok((
                    record,
                    ReadMeta {
                        auto_sync: false,
                        direct_read: true,
                    },
                ));
            }
            Err(thread_not_found_error(thread_id, &normalized_thread))
        }
    }
}

fn build_direct_timeline(
    parsed: ParsedThread,
    normalized_around: Option<String>,
    window: usize,
    cursor: usize,
    limit: usize,
    max_text_bytes: usize,
    follow_fork: bool,
) -> Result<TimelineRecord, AppError> {
    let around_anchor = normalized_around.as_deref().and_then(|msg_id| {
        parsed
            .messages
            .iter()
            .find(|m| m.message_id == msg_id)
            .and_then(|m| m.turn_id.clone().map(|turn_id| (turn_id, m.inherited)))
    });
    let around_turn_id = around_anchor.as_ref().map(|(tid, _)| tid.clone());
    let around_inherited = around_anchor.as_ref().map(|(_, inh)| *inh);
    let anchor_mode = around_turn_id.is_some() && cursor == 0;
    let thread = parsed_to_thread_record(&parsed);
    let included_inherited = follow_fork && !parsed.ancestor_thread_ids.is_empty();
    let inherited_history = build_inherited_history_info(
        &thread,
        included_inherited,
        parsed.ancestor_thread_ids.clone(),
    );
    let compactions = parsed_to_compaction_records(&parsed);
    let indexed = if anchor_mode {
        parsed.events
    } else {
        parsed
            .events
            .into_iter()
            .skip(cursor)
            .take(limit + 1)
            .collect::<Vec<_>>()
    };
    build_timeline_from_events(
        thread,
        inherited_history,
        indexed,
        compactions,
        normalized_around,
        around_turn_id,
        around_inherited,
        anchor_mode,
        window,
        cursor,
        limit,
        max_text_bytes,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_timeline_from_events(
    thread: ThreadRecord,
    inherited_history: Option<InheritedHistoryInfo>,
    indexed: Vec<IndexedEvent>,
    compactions: Vec<CompactionRecord>,
    normalized_around: Option<String>,
    around_turn_id: Option<String>,
    around_inherited: Option<bool>,
    anchor_mode: bool,
    window: usize,
    cursor: usize,
    limit: usize,
    max_text_bytes: usize,
) -> Result<TimelineRecord, AppError> {
    let total_supplied_events = indexed.len();
    let (mut truncated, mut next_cursor, events_to_scan) = if anchor_mode {
        (false, None, indexed)
    } else {
        let trunc = indexed.len() > limit;
        let next = trunc.then_some(cursor + limit);
        (trunc, next, indexed.into_iter().take(limit).collect())
    };
    let mut groups = Vec::<TimelineGroup>::new();
    let mut group_event_ends = Vec::<usize>::new();
    let mut group_summaries = Vec::<Vec<ToolCallSummary>>::new();
    let mut current_group = TimelineGroup {
        group_index: 1,
        turn_id: None,
        items: Vec::new(),
    };
    let mut current_summaries = Vec::<ToolCallSummary>::new();
    let mut open_files: BTreeMap<String, File> = BTreeMap::new();
    for (event_idx, event) in events_to_scan.into_iter().enumerate() {
        let path = event.file_path.to_string();
        if !open_files.contains_key(&path) {
            let file = File::open(&event.file_path)
                .map_err(|error| io_error(&format!("failed to open {}", event.file_path), error))?;
            open_files.insert(path.clone(), file);
        }
        let file = open_files
            .get_mut(&path)
            .ok_or_else(|| internal("event source file cache disappeared"))?;
        let payload = read_payload(file, &event)?;
        let turn_id = payload
            .get("turn_id")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let role = payload
            .get("role")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let phase = payload
            .get("phase")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let is_turn_marker = matches!(
            event.payload_type.as_deref(),
            Some("user_message") | Some("turn_context") | Some("task_started")
        ) || event.record_type == "turn_context";
        let same_turn = current_group.turn_id.is_some()
            && turn_id.is_some()
            && current_group.turn_id == turn_id;
        let turn_changed = current_group.turn_id.is_some()
            && turn_id.is_some()
            && current_group.turn_id != turn_id;
        let inherited_changed = current_group
            .items
            .last()
            .is_some_and(|prev| prev.inherited.unwrap_or(false) != event.inherited);
        let starts_group = inherited_changed || turn_changed || (is_turn_marker && !same_turn);
        if starts_group && !current_group.items.is_empty() {
            groups.push(current_group);
            group_event_ends.push(event_idx);
            group_summaries.push(std::mem::take(&mut current_summaries));
            current_group = TimelineGroup {
                group_index: groups.len() + 1,
                turn_id: turn_id.clone(),
                items: Vec::new(),
            };
        }
        if current_group.turn_id.is_none() {
            current_group.turn_id = turn_id;
        }
        let tool_call = tool_summary_from_payload(&event, &payload);
        if let Some(summary) = tool_call.clone() {
            current_summaries.push(summary);
        }
        let compaction = if event.record_type == "compacted" {
            Some(CompactionRecord {
                ordinal: event.ordinal,
                event_id: event.event_id.clone(),
                timestamp: event.timestamp.clone(),
                window_number: payload.get("window_number").and_then(Value::as_i64),
                window_id: payload
                    .get("window_id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                previous_window_id: payload
                    .get("previous_window_id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                replacement_history_count: payload
                    .get("replacement_history")
                    .and_then(Value::as_array)
                    .map(|items| items.len() as i64),
                inherited: event.inherited.then_some(true),
            })
        } else {
            None
        };
        let text = if let Some(ref comp) = compaction {
            let win = comp
                .window_number
                .map(|n| format!("window #{n}"))
                .unwrap_or_else(|| "context".to_string());
            let retained = comp
                .replacement_history_count
                .map(|n| format!(", {n} retained items"))
                .unwrap_or_default();
            Some(format!("Compacted {win}{retained}"))
        } else {
            timeline_text(&payload).map(|value| truncate_text(&value, max_text_bytes).0)
        };
        current_group.items.push(TimelineItem {
            event_id: event.event_id.clone(),
            ordinal: event.ordinal,
            timestamp: event.timestamp.clone(),
            record_type: event.record_type.clone(),
            payload_type: event.payload_type.clone(),
            role,
            phase,
            text,
            tool_call,
            compaction,
            inherited: event.inherited.then_some(true),
        });
    }
    if !current_group.items.is_empty() {
        groups.push(current_group);
        group_event_ends.push(total_supplied_events);
        group_summaries.push(current_summaries);
    }

    let mut anchor_found = false;
    let mut selected_range = 0..groups.len();
    if let Some(anchor_turn_id) = around_turn_id.as_deref() {
        let anchor_index = around_inherited
            .and_then(|expected_inherited| {
                groups.iter().position(|group| {
                    group.turn_id.as_deref() == Some(anchor_turn_id)
                        && group
                            .items
                            .iter()
                            .any(|item| item.inherited.unwrap_or(false) == expected_inherited)
                })
            })
            .or_else(|| {
                groups
                    .iter()
                    .position(|group| group.turn_id.as_deref() == Some(anchor_turn_id))
            });
        if let Some(anchor_index) = anchor_index {
            anchor_found = true;
            let start = anchor_index.saturating_sub(window);
            let end = (anchor_index + window + 1).min(groups.len());
            selected_range = start..end;
            if anchor_mode {
                truncated = start > 0 || end < groups.len();
                next_cursor = (end < groups.len()).then(|| group_event_ends[end - 1]);
            }
        }
    }

    if anchor_mode && !anchor_found && total_supplied_events > limit {
        // Anchor was not found in scanned events; fall back to normal first-page slice.
        let mut kept_groups = Vec::new();
        let mut kept_summaries = Vec::new();
        let mut kept_events = 0usize;
        for (mut group, summaries) in groups.into_iter().zip(group_summaries.into_iter()) {
            if kept_events >= limit {
                break;
            }
            let remaining = limit - kept_events;
            if group.items.len() > remaining {
                group.items.truncate(remaining);
            }
            kept_events += group.items.len();
            kept_groups.push(group);
            kept_summaries.extend(summaries);
        }
        truncated = true;
        next_cursor = Some(cursor + limit);
        return Ok(TimelineRecord {
            thread,
            inherited_history,
            around: normalized_around,
            window,
            groups: kept_groups,
            events_summary: kept_summaries,
            compactions,
            truncated,
            truncate_policy: format!(
                "limit={}, cursor={}, max_text_bytes={}",
                limit, cursor, max_text_bytes
            ),
            next_cursor,
        });
    }

    let groups = groups[selected_range.clone()].to_vec();
    let summaries = group_summaries[selected_range]
        .iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();

    Ok(TimelineRecord {
        thread,
        inherited_history,
        around: normalized_around,
        window,
        groups,
        events_summary: summaries,
        compactions,
        truncated,
        truncate_policy: format!(
            "limit={}, cursor={}, max_text_bytes={}",
            limit, cursor, max_text_bytes
        ),
        next_cursor,
    })
}

fn timeline_text(payload: &Value) -> Option<String> {
    if let Some(message) = payload.get("message").and_then(Value::as_str) {
        if !message.is_empty() {
            return Some(message.to_string());
        }
    }
    if let Some(text) = payload.get("text").and_then(Value::as_str) {
        if !text.is_empty() {
            return Some(text.to_string());
        }
    }
    if let Some(content) = payload.get("content").and_then(Value::as_array) {
        let text = content
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .or_else(|| item.get("input_text"))
                    .and_then(Value::as_str)
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            return Some(text);
        }
    }
    None
}

pub fn read_events(
    paths: &ResolvedPaths,
    thread_id: &str,
    limit: usize,
    ascending: bool,
    mode: ReadMode,
) -> Result<(Vec<EventRecord>, ReadMeta), AppError> {
    let normalized = normalize_thread_reference(thread_id).unwrap_or_else(|| thread_id.to_string());
    let direct_slice = |mut events: Vec<IndexedEvent>| -> Vec<IndexedEvent> {
        events.sort_by_key(|ev| ev.ordinal);
        if !ascending {
            events.reverse();
        }
        events.truncate(limit);
        events
    };
    match prepare_read(paths, mode)? {
        PreparedRead::Sqlite {
            conn,
            auto_sync,
            readonly_fallback,
        } => {
            let resolved_id = resolve_logical_thread_id_from_conn(&conn, &normalized)?
                .unwrap_or_else(|| normalized.clone());
            let indexed =
                indexed_events_for_thread_ordered(&conn, &resolved_id, limit, 0, ascending)?;
            let missing_source = indexed.iter().any(|ev| !ev.file_path.exists());
            if indexed.is_empty() || (readonly_fallback && missing_source) {
                if readonly_fallback {
                    if let Some((parsed, _)) = parse_single_thread_direct(paths, thread_id)? {
                        let subset = direct_slice(parsed.events);
                        let records = rehydrate_events(subset)?;
                        return Ok((
                            records,
                            ReadMeta {
                                auto_sync: false,
                                direct_read: true,
                            },
                        ));
                    }
                }
                if indexed.is_empty() {
                    return Err(thread_not_found_error(thread_id, &normalized));
                }
            }
            let records = rehydrate_events(indexed)?;
            Ok((
                records,
                ReadMeta {
                    auto_sync,
                    direct_read: false,
                },
            ))
        }
        PreparedRead::DirectOnly => {
            let Some((parsed, _)) = parse_single_thread_direct(paths, thread_id)? else {
                return Err(thread_not_found_error(thread_id, &normalized));
            };
            let subset = direct_slice(parsed.events);
            let records = rehydrate_events(subset)?;
            Ok((
                records,
                ReadMeta {
                    auto_sync: false,
                    direct_read: true,
                },
            ))
        }
    }
}

fn rehydrate_events(indexed: Vec<IndexedEvent>) -> Result<Vec<EventRecord>, AppError> {
    let mut open_files: BTreeMap<String, File> = BTreeMap::new();
    let mut records = Vec::with_capacity(indexed.len());
    for event in indexed {
        let path = event.file_path.to_string();
        if !open_files.contains_key(&path) {
            let file = File::open(&event.file_path)
                .map_err(|error| io_error(&format!("failed to open {}", event.file_path), error))?;
            open_files.insert(path.clone(), file);
        }
        let file = open_files
            .get_mut(&path)
            .ok_or_else(|| internal("event source file cache disappeared"))?;
        let payload = read_payload(file, &event)?;
        records.push(EventRecord {
            event_id: event.event_id,
            thread_id: event.thread_id,
            ordinal: event.ordinal,
            timestamp: event.timestamp,
            record_type: event.record_type,
            payload_type: event.payload_type,
            payload,
        });
    }
    Ok(records)
}

pub fn doctor(paths: &ResolvedPaths) -> Result<DoctorRecord, AppError> {
    let sessions_root_exists = paths.sessions_root.exists();
    let archived_root_exists = paths.archived_root.exists();
    let session_index_exists = paths.session_index_path.exists();
    let index_dir_exists = paths.index_dir.exists();
    let index_exists = paths.index_path.exists();

    let mut issues = Vec::new();

    let archive_result = discover_archives(paths);
    let archive = match &archive_result {
        Ok(inventory) => DoctorArchiveState {
            ok: true,
            discovered_files: Some(inventory.files.len()),
            session_index_mtime_ns: inventory.session_index_mtime_ns,
            error: None,
        },
        Err(error) => {
            issues.push(error.to_string());
            DoctorArchiveState {
                ok: false,
                discovered_files: None,
                session_index_mtime_ns: None,
                error: Some(error_value(error)),
            }
        }
    };

    let sync_progress = if index_exists {
        match open_readonly_connection(paths) {
            Ok(conn) => match load_sync_progress(&conn) {
                Ok(progress) => progress.map(|value| value.to_doctor_view()),
                Err(error) => {
                    issues.push(error.to_string());
                    None
                }
            },
            Err(_) => None,
        }
    } else {
        None
    };

    let index = if !index_exists {
        issues.push("derived index does not exist yet".to_string());
        DoctorIndexState {
            openable: false,
            schema_version: None,
            schema_current: None,
            last_sync_at: None,
            source_file_count: None,
            skipped_file_count: None,
            project_count: None,
            thread_count: None,
            message_count: None,
            event_count: None,
            error: None,
        }
    } else {
        match open_readonly_connection(paths) {
            Ok(conn) => {
                let schema_version = state_value(&conn, "schema_version")?;
                let last_sync_at = state_value(&conn, "last_sync_at")?;
                let schema_current = Some(!index_schema_mismatch(&conn)?);
                if schema_current == Some(false) {
                    issues.push("derived index schema is stale and should be rebuilt".to_string());
                }
                let source_file_count = count_source_files(&conn)?;
                let skipped_file_count = scalar_count(&conn, "skipped_files")?;
                let project_count = scalar_count(&conn, "projects")?;
                let thread_count = scalar_count(&conn, "threads")?;
                let message_count = scalar_count(&conn, "messages")?;
                let event_count = scalar_count(&conn, "events")?;
                DoctorIndexState {
                    openable: true,
                    schema_version,
                    schema_current,
                    last_sync_at,
                    source_file_count: Some(source_file_count),
                    skipped_file_count: Some(skipped_file_count),
                    project_count: Some(project_count),
                    thread_count: Some(thread_count),
                    message_count: Some(message_count),
                    event_count: Some(event_count),
                    error: None,
                }
            }
            Err(error) => {
                issues.push(error.to_string());
                DoctorIndexState {
                    openable: false,
                    schema_version: None,
                    schema_current: None,
                    last_sync_at: None,
                    source_file_count: None,
                    skipped_file_count: None,
                    project_count: None,
                    thread_count: None,
                    message_count: None,
                    event_count: None,
                    error: Some(error_value(&error)),
                }
            }
        }
    };

    let sync_required = if index_exists {
        match &archive_result {
            Ok(inventory) => match needs_sync(paths, inventory) {
                Ok(value) => {
                    if value {
                        issues.push("derived index is stale and a sync is required".to_string());
                    }
                    Some(value)
                }
                Err(error) => {
                    issues.push(error.to_string());
                    None
                }
            },
            Err(_) => None,
        }
    } else {
        Some(true)
    };

    if !sessions_root_exists && !archived_root_exists {
        issues.push("no Codex archive roots were found".to_string());
    }
    if let Some(progress) = &sync_progress {
        match progress.status.as_str() {
            "in_progress" => issues.push(format!(
                "sync is in progress: {:.1}% complete",
                progress.percent_complete
            )),
            "failed" => issues.push(
                progress
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "previous sync attempt failed".to_string()),
            ),
            _ => {}
        }
    }
    if index.skipped_file_count.unwrap_or(0) > 0 {
        issues.push(format!(
            "{} malformed or unsupported archive files were skipped",
            index.skipped_file_count.unwrap_or(0)
        ));
        if let Ok(conn) = open_connection(paths, false) {
            if let Ok(skipped) = load_skipped_files(&conn) {
                if let Some(first) = skipped.first() {
                    issues.push(format!(
                        "first skipped file: {} [thread {}] ({})",
                        first.path, first.thread_id, first.reason
                    ));
                }
            }
        }
    }

    Ok(DoctorRecord {
        codex_home: paths.codex_home.to_string(),
        sessions_root: paths.sessions_root.to_string(),
        archived_root: paths.archived_root.to_string(),
        session_index_path: paths.session_index_path.to_string(),
        index_dir: paths.index_dir.to_string(),
        index_path: paths.index_path.to_string(),
        sessions_root_exists,
        archived_root_exists,
        session_index_exists,
        index_dir_exists,
        index_exists,
        archive,
        index,
        sync: DoctorSyncState {
            required: sync_required,
            auto_sync_on_reads: true,
            progress: sync_progress,
        },
        issues,
    })
}

pub fn stats(paths: &ResolvedPaths, mode: ReadMode) -> Result<(StatsRecord, bool), AppError> {
    let (conn, auto_sync) = open_for_index_query(paths, mode)?;
    let last_sync_at: Option<String> = conn
        .query_row(
            "SELECT value FROM state WHERE key = 'last_sync_at'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(sqlite_err)?;
    let source_file_count = count_source_files(&conn)?;
    let skipped_file_count = scalar_count(&conn, "skipped_files")?;
    let project_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM projects", [], |row| row.get(0))
        .map_err(sqlite_err)?;
    let thread_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM threads", [], |row| row.get(0))
        .map_err(sqlite_err)?;
    let message_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
        .map_err(sqlite_err)?;
    let event_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
        .map_err(sqlite_err)?;

    Ok((
        StatsRecord {
            index_path: paths.index_path.to_string(),
            last_sync_at,
            source_file_count,
            skipped_file_count,
            project_count,
            thread_count,
            message_count,
            event_count,
            sessions_root: paths.sessions_root.to_string(),
            archived_root: paths.archived_root.to_string(),
        },
        auto_sync,
    ))
}

pub fn index_health(paths: &ResolvedPaths) -> Result<IndexHealthRecord, AppError> {
    if !paths.index_path.exists() {
        return Ok(IndexHealthRecord {
            sync_required: Some(true),
            index_last_sync_at: None,
            skipped_file_count: None,
            stale_index_possible: true,
        });
    }

    let conn = open_readonly_connection(paths)?;
    let index_last_sync_at = state_value(&conn, "last_sync_at").ok().flatten();
    let skipped_file_count = scalar_count(&conn, "skipped_files").ok();
    let schema_stale = index_schema_mismatch(&conn).unwrap_or(true);
    let sync_required = if schema_stale {
        Some(true)
    } else {
        match discover_archives(paths) {
            Ok(inventory) => needs_sync(paths, &inventory).ok(),
            Err(_) => None,
        }
    };
    Ok(IndexHealthRecord {
        sync_required,
        index_last_sync_at,
        skipped_file_count,
        stale_index_possible: sync_required.unwrap_or(true),
    })
}

fn needs_sync(paths: &ResolvedPaths, inventory: &ArchiveInventory) -> Result<bool, AppError> {
    if !paths.index_path.exists() {
        return Ok(true);
    }

    let conn = open_readonly_connection(paths)?;
    if index_schema_mismatch(&conn)? {
        return Ok(true);
    }
    if load_sync_progress(&conn)?.is_some() {
        return Ok(true);
    }
    let db_files = load_file_state(&conn)?;
    if db_files.len() != inventory.files.len() {
        return Ok(true);
    }
    let current_paths = inventory
        .files
        .iter()
        .map(|item| item.path.as_str())
        .collect::<BTreeSet<_>>();
    let indexed_paths = db_files.keys().map(String::as_str).collect::<BTreeSet<_>>();
    if current_paths != indexed_paths {
        return Ok(true);
    }
    for item in &inventory.files {
        let Some(state) = db_files.get(item.path.as_str()) else {
            return Ok(true);
        };
        if state.thread_id != item.thread_id
            || state.size != item.size
            || state.mtime_ns != item.mtime_ns
        {
            return Ok(true);
        }
    }

    let indexed_session_index_mtime_ns: Option<i64> = conn
        .query_row(
            "SELECT value FROM state WHERE key = 'session_index_mtime_ns'",
            [],
            |row| {
                let value: String = row.get(0)?;
                Ok(value.parse::<i64>().ok())
            },
        )
        .optional()
        .map_err(sqlite_err)?
        .flatten();
    Ok(indexed_session_index_mtime_ns != inventory.session_index_mtime_ns)
}

fn sync_with_inventory(
    paths: &ResolvedPaths,
    inventory: ArchiveInventory,
    rebuild: bool,
) -> Result<SyncSummary, AppError> {
    paths.ensure_index_dir()?;
    let mut conn = open_connection(paths, true)?;
    if rebuild {
        reset_schema(&conn)?;
    }
    init_schema(&conn)?;

    let existing = load_file_state(&conn)?;
    let current_paths = inventory
        .files
        .iter()
        .map(|item| item.path.to_string())
        .collect::<BTreeSet<_>>();
    let mut removed = Vec::new();
    let mut removed_by_thread: BTreeMap<String, usize> = BTreeMap::new();
    let mut changed_by_thread: BTreeMap<String, usize> = BTreeMap::new();
    let mut affected_threads: BTreeSet<String> = BTreeSet::new();
    for (path, state) in &existing {
        if !current_paths.contains(path) {
            removed.push(path.clone());
            *removed_by_thread
                .entry(state.thread_id.clone())
                .or_default() += 1;
            affected_threads.insert(state.thread_id.clone());
        }
    }
    let mut updated_file_count = 0usize;
    for item in &inventory.files {
        let changed = existing
            .get(item.path.as_str())
            .map(|state| {
                state.thread_id != item.thread_id
                    || state.size != item.size
                    || state.mtime_ns != item.mtime_ns
            })
            .unwrap_or(true);
        if changed {
            updated_file_count += 1;
            *changed_by_thread.entry(item.thread_id.clone()).or_default() += 1;
            affected_threads.insert(item.thread_id.clone());
        }
    }

    let mut files_by_thread: BTreeMap<String, Vec<DiscoveredFile>> = BTreeMap::new();
    for item in &inventory.files {
        files_by_thread
            .entry(item.thread_id.clone())
            .or_default()
            .push(item.clone());
    }

    let mut threads_to_remove = Vec::new();
    let mut threads_to_index = Vec::new();
    for thread_id in affected_threads {
        if let Some(group) = files_by_thread.get(&thread_id) {
            threads_to_index.push((thread_id, group.clone()));
        } else {
            threads_to_remove.push(thread_id);
        }
    }

    let mut progress = SyncProgressState::new(
        inventory.files.len(),
        removed.len(),
        updated_file_count,
        rebuild,
    );
    write_sync_progress(&conn, &progress)?;

    for batch in threads_to_remove.chunks(SYNC_BATCH_SIZE) {
        if batch.is_empty() {
            continue;
        }
        let transaction = conn.transaction().map_err(sqlite_err)?;
        let mut batch_removed_files = 0usize;
        for thread_id in batch {
            delete_thread_records(&transaction, thread_id)?;
            batch_removed_files += removed_by_thread.get(thread_id).copied().unwrap_or(0);
        }
        transaction.commit().map_err(sqlite_err)?;
        progress.processed_removed_files =
            (progress.processed_removed_files + batch_removed_files).min(removed.len());
        progress.checkpoint("removing", batch.last().cloned());
        write_sync_progress(&conn, &progress)?;
    }

    for batch in threads_to_index.chunks(SYNC_BATCH_SIZE) {
        if batch.is_empty() {
            continue;
        }
        let transaction = conn.transaction().map_err(sqlite_err)?;
        let mut last_path = None;
        let mut batch_changed_files = 0usize;
        let mut batch_removed_files = 0usize;
        for (thread_id, group_files) in batch {
            delete_thread_records(&transaction, thread_id)?;
            last_path = group_files.last().map(|file| file.path.to_string());
            batch_changed_files += changed_by_thread.get(thread_id).copied().unwrap_or(0);
            batch_removed_files += removed_by_thread.get(thread_id).copied().unwrap_or(0);
            match parse_thread_group(group_files, inventory.titles.get(thread_id)) {
                Ok(parsed) => insert_parsed_thread(&transaction, &parsed)?,
                Err(error) if matches!(error.code(), ErrorCode::SyncFailed) => {
                    let reason = error.to_string();
                    for file in group_files {
                        insert_skipped_file(&transaction, file, &reason)?;
                    }
                }
                Err(error) => return Err(error),
            }
        }
        transaction.commit().map_err(sqlite_err)?;
        progress.processed_updated_files =
            (progress.processed_updated_files + batch_changed_files).min(updated_file_count);
        progress.processed_removed_files =
            (progress.processed_removed_files + batch_removed_files).min(removed.len());
        progress.checkpoint("indexing", last_path);
        write_sync_progress(&conn, &progress)?;
    }

    progress.checkpoint("finalizing", None);
    write_sync_progress(&conn, &progress)?;

    let transaction = conn.transaction().map_err(sqlite_err)?;
    apply_title_updates(&transaction, &inventory.titles)?;
    refresh_projects(&transaction)?;
    update_state(&transaction, &inventory)?;
    clear_sync_progress(&transaction)?;
    transaction.commit().map_err(sqlite_err)?;

    let skipped_files = scalar_count(&conn, "skipped_files")? as usize;
    let project_count = conn
        .query_row("SELECT COUNT(*) FROM projects", [], |row| row.get(0))
        .map_err(sqlite_err)?;
    let thread_count = conn
        .query_row("SELECT COUNT(*) FROM threads", [], |row| row.get(0))
        .map_err(sqlite_err)?;
    let message_count = conn
        .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
        .map_err(sqlite_err)?;
    let event_count = conn
        .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
        .map_err(sqlite_err)?;

    Ok(SyncSummary {
        discovered_files: inventory.files.len(),
        updated_files: updated_file_count,
        skipped_files,
        removed_files: removed.len(),
        project_count,
        thread_count,
        message_count,
        event_count,
        rebuilt: rebuild,
    })
}

fn schema_requires_rebuild(paths: &ResolvedPaths) -> Result<bool, AppError> {
    if !paths.index_path.exists() {
        return Ok(false);
    }
    let conn = open_readonly_connection(paths)?;
    index_schema_mismatch(&conn)
}

fn index_schema_mismatch(conn: &Connection) -> Result<bool, AppError> {
    let has_state: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'state'
             )",
            [],
            |row| row.get(0),
        )
        .map_err(sqlite_err)?;
    if !has_state {
        return Ok(true);
    }
    let schema_version: Option<String> = conn
        .query_row(
            "SELECT value FROM state WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(sqlite_err)?;
    Ok(schema_version.as_deref() != Some(SCHEMA_VERSION))
}

fn open_connection(paths: &ResolvedPaths, create_dirs: bool) -> Result<Connection, AppError> {
    if create_dirs {
        paths.ensure_index_dir()?;
    }
    let conn = Connection::open(&paths.index_path).map_err(sqlite_err)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(sqlite_err)?;
    Ok(conn)
}

fn open_readonly_connection(paths: &ResolvedPaths) -> Result<Connection, AppError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    match Connection::open_with_flags(&paths.index_path, flags) {
        Ok(conn) => {
            let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
            // Probe that the DB is readable; WAL DBs in read-only dirs may fail on first query.
            if conn
                .query_row("SELECT 1 FROM sqlite_master LIMIT 1", [], |_| Ok(()))
                .is_ok()
            {
                return Ok(conn);
            }
        }
        Err(_) => {}
    }
    let encoded = paths
        .index_path
        .as_str()
        .replace('?', "%3F")
        .replace('#', "%23");
    let uri = format!("file:{encoded}?immutable=1");
    let conn = Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(sqlite_err)?;
    Ok(conn)
}

fn init_schema(conn: &Connection) -> Result<(), AppError> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        CREATE TABLE IF NOT EXISTS state (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS files (
            path TEXT PRIMARY KEY,
            thread_id TEXT NOT NULL,
            archived INTEGER NOT NULL,
            size INTEGER NOT NULL,
            mtime_ns INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS skipped_files (
            path TEXT PRIMARY KEY,
            thread_id TEXT NOT NULL,
            archived INTEGER NOT NULL,
            size INTEGER NOT NULL,
            mtime_ns INTEGER NOT NULL,
            reason TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS projects (
            project_slug TEXT PRIMARY KEY,
            project_cwd TEXT,
            thread_count INTEGER NOT NULL,
            last_seen_at TEXT
        );
        CREATE TABLE IF NOT EXISTS threads (
            thread_id TEXT PRIMARY KEY,
            project_slug TEXT,
            project_cwd TEXT,
            path TEXT NOT NULL,
            archived INTEGER NOT NULL,
            default_scope INTEGER NOT NULL,
            title TEXT,
            updated_at TEXT,
            started_at TEXT,
            source_kind TEXT NOT NULL,
            thread_source TEXT,
            is_side_chat INTEGER NOT NULL DEFAULT 0,
            cwd TEXT,
            cli_version TEXT,
            has_subagents INTEGER NOT NULL,
            message_count INTEGER NOT NULL,
            event_count INTEGER NOT NULL,
            search_text TEXT NOT NULL,
            forked_from_id TEXT,
            forked_from_ordinal_exclusive INTEGER,
            active_segment_id TEXT,
            segment_count INTEGER NOT NULL DEFAULT 1,
            abandoned_branch_count INTEGER NOT NULL DEFAULT 0,
            compaction_count INTEGER NOT NULL DEFAULT 0,
            last_status TEXT,
            has_incomplete_history INTEGER NOT NULL DEFAULT 0,
            branch_ambiguous INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS thread_segments (
            segment_id TEXT PRIMARY KEY,
            thread_id TEXT NOT NULL,
            path TEXT NOT NULL,
            parent_segment_id TEXT,
            base_thread_id TEXT,
            base_end_byte_offset INTEGER,
            base_end_ordinal_exclusive INTEGER,
            effective_read_byte_limit INTEGER,
            is_active INTEGER NOT NULL,
            is_leaf INTEGER NOT NULL,
            chain_order INTEGER,
            started_at TEXT,
            archived INTEGER NOT NULL,
            size INTEGER NOT NULL,
            mtime_ns INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS thread_compactions (
            thread_id TEXT NOT NULL,
            ordinal INTEGER NOT NULL,
            event_id TEXT NOT NULL,
            timestamp TEXT,
            window_number INTEGER,
            window_id TEXT,
            previous_window_id TEXT,
            replacement_history_count INTEGER,
            PRIMARY KEY (thread_id, ordinal)
        );
        CREATE TABLE IF NOT EXISTS messages (
            message_id TEXT PRIMARY KEY,
            thread_id TEXT NOT NULL,
            ordinal INTEGER NOT NULL,
            turn_id TEXT,
            role TEXT NOT NULL,
            kind TEXT NOT NULL,
            phase TEXT,
            timestamp TEXT,
            text TEXT NOT NULL,
            snippet TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS events (
            event_id TEXT PRIMARY KEY,
            thread_id TEXT NOT NULL,
            ordinal INTEGER NOT NULL,
            timestamp TEXT,
            record_type TEXT NOT NULL,
            payload_type TEXT,
            file_path TEXT NOT NULL,
            byte_start INTEGER NOT NULL,
            byte_len INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_messages_thread_id ON messages(thread_id, ordinal);
        CREATE INDEX IF NOT EXISTS idx_events_thread_id ON events(thread_id, ordinal);
        CREATE INDEX IF NOT EXISTS idx_threads_project ON threads(project_slug, updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_thread_segments_thread_id
            ON thread_segments(thread_id, is_active DESC, chain_order ASC);
        CREATE VIRTUAL TABLE IF NOT EXISTS thread_fts USING fts5(
            thread_id UNINDEXED,
            title,
            search_text
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS message_fts USING fts5(
            message_id UNINDEXED,
            thread_id UNINDEXED,
            text
        );
        ",
    )
    .map_err(sqlite_err)
}

fn reset_schema(conn: &Connection) -> Result<(), AppError> {
    conn.execute_batch(
        "
        DROP TABLE IF EXISTS state;
        DROP TABLE IF EXISTS files;
        DROP TABLE IF EXISTS skipped_files;
        DROP TABLE IF EXISTS projects;
        DROP TABLE IF EXISTS threads;
        DROP TABLE IF EXISTS thread_segments;
        DROP TABLE IF EXISTS thread_compactions;
        DROP TABLE IF EXISTS messages;
        DROP TABLE IF EXISTS events;
        DROP TABLE IF EXISTS thread_fts;
        DROP TABLE IF EXISTS message_fts;
        ",
    )
    .map_err(sqlite_err)
}

fn load_file_state(conn: &Connection) -> Result<BTreeMap<String, FileState>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT path, thread_id, size, mtime_ns FROM files
             UNION ALL
             SELECT path, thread_id, size, mtime_ns FROM skipped_files",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(FileState {
                path: row.get(0)?,
                thread_id: row.get(1)?,
                size: row.get(2)?,
                mtime_ns: row.get(3)?,
            })
        })
        .map_err(sqlite_err)?;
    let states = rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?;
    Ok(states
        .into_iter()
        .map(|state| (state.path.clone(), state))
        .collect())
}

fn load_skipped_files(conn: &Connection) -> Result<Vec<SkippedFileRecord>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT path, thread_id, reason
             FROM skipped_files
             ORDER BY path",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(SkippedFileRecord {
                path: row.get(0)?,
                thread_id: row.get(1)?,
                reason: row.get(2)?,
            })
        })
        .map_err(sqlite_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)
}

fn delete_thread_records(tx: &Transaction<'_>, thread_id: &str) -> Result<(), AppError> {
    tx.execute("DELETE FROM message_fts WHERE thread_id = ?1", [thread_id])
        .map_err(sqlite_err)?;
    tx.execute("DELETE FROM thread_fts WHERE thread_id = ?1", [thread_id])
        .map_err(sqlite_err)?;
    tx.execute("DELETE FROM messages WHERE thread_id = ?1", [thread_id])
        .map_err(sqlite_err)?;
    tx.execute("DELETE FROM events WHERE thread_id = ?1", [thread_id])
        .map_err(sqlite_err)?;
    tx.execute(
        "DELETE FROM thread_segments WHERE thread_id = ?1",
        [thread_id],
    )
    .map_err(sqlite_err)?;
    tx.execute(
        "DELETE FROM thread_compactions WHERE thread_id = ?1",
        [thread_id],
    )
    .map_err(sqlite_err)?;
    tx.execute("DELETE FROM threads WHERE thread_id = ?1", [thread_id])
        .map_err(sqlite_err)?;
    tx.execute("DELETE FROM files WHERE thread_id = ?1", [thread_id])
        .map_err(sqlite_err)?;
    tx.execute(
        "DELETE FROM skipped_files WHERE thread_id = ?1",
        [thread_id],
    )
    .map_err(sqlite_err)?;
    Ok(())
}

fn insert_parsed_thread(tx: &Transaction<'_>, parsed: &ParsedThread) -> Result<(), AppError> {
    let thread = &parsed.thread;
    for file in &parsed.indexed_files {
        tx.execute(
            "INSERT OR REPLACE INTO files(path, thread_id, archived, size, mtime_ns)
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![
                file.path.as_str(),
                file.thread_id,
                bool_to_i64(file.archived),
                file.size,
                file.mtime_ns
            ],
        )
        .map_err(sqlite_err)?;
    }
    for (file, reason) in &parsed.skipped_files {
        insert_skipped_file(tx, file, reason)?;
    }
    tx.execute(
        "INSERT INTO threads(
            thread_id, project_slug, project_cwd, path, archived, default_scope, title,
            updated_at, started_at, source_kind, thread_source, is_side_chat, cwd, cli_version,
            has_subagents, message_count, event_count, search_text,
            forked_from_id, forked_from_ordinal_exclusive, active_segment_id,
            segment_count, abandoned_branch_count, compaction_count, last_status,
            has_incomplete_history, branch_ambiguous
         ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                  ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27)",
        params![
            thread.thread_id,
            thread.project_slug,
            thread.project_cwd,
            thread.path.as_str(),
            bool_to_i64(thread.archived),
            bool_to_i64(thread.default_scope),
            thread.title,
            thread.updated_at,
            thread.started_at,
            thread.source_kind,
            thread.thread_source,
            bool_to_i64(thread.is_side_chat),
            thread.cwd,
            thread.cli_version,
            bool_to_i64(thread.has_subagents),
            thread.message_count,
            thread.event_count,
            thread.search_text,
            thread.forked_from_id,
            thread.forked_from_ordinal_exclusive,
            thread.active_segment_id,
            thread.segment_count,
            thread.abandoned_branch_count,
            thread.compaction_count,
            thread.last_status,
            bool_to_i64(thread.has_incomplete_history),
            bool_to_i64(thread.branch_ambiguous)
        ],
    )
    .map_err(sqlite_err)?;
    tx.execute(
        "INSERT INTO thread_fts(thread_id, title, search_text) VALUES(?1, ?2, ?3)",
        params![thread.thread_id, thread.title, thread.search_text],
    )
    .map_err(sqlite_err)?;
    insert_segments(tx, &parsed.segments)?;
    insert_compactions(tx, &parsed.compactions)?;
    insert_messages(tx, &parsed.messages)?;
    insert_events(tx, &parsed.events)?;
    Ok(())
}

fn insert_segments(tx: &Transaction<'_>, segments: &[IndexedSegment]) -> Result<(), AppError> {
    let mut insert = tx
        .prepare(
            "INSERT OR REPLACE INTO thread_segments(
                segment_id, thread_id, path, parent_segment_id, base_thread_id,
                base_end_byte_offset, base_end_ordinal_exclusive, effective_read_byte_limit,
                is_active, is_leaf, chain_order, started_at, archived, size, mtime_ns
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        )
        .map_err(sqlite_err)?;
    for seg in segments {
        insert
            .execute(params![
                seg.segment_id,
                seg.thread_id,
                seg.path.as_str(),
                seg.parent_segment_id,
                seg.base_thread_id,
                seg.base_end_byte_offset,
                seg.base_end_ordinal_exclusive,
                seg.effective_read_byte_limit,
                bool_to_i64(seg.is_active),
                bool_to_i64(seg.is_leaf),
                seg.chain_order,
                seg.started_at,
                bool_to_i64(seg.archived),
                seg.size,
                seg.mtime_ns
            ])
            .map_err(sqlite_err)?;
    }
    Ok(())
}

fn insert_compactions(
    tx: &Transaction<'_>,
    compactions: &[IndexedCompaction],
) -> Result<(), AppError> {
    let mut insert = tx
        .prepare(
            "INSERT OR REPLACE INTO thread_compactions(
                thread_id, ordinal, event_id, timestamp,
                window_number, window_id, previous_window_id, replacement_history_count
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .map_err(sqlite_err)?;
    for comp in compactions {
        insert
            .execute(params![
                comp.thread_id,
                comp.ordinal,
                comp.event_id,
                comp.timestamp,
                comp.window_number,
                comp.window_id,
                comp.previous_window_id,
                comp.replacement_history_count
            ])
            .map_err(sqlite_err)?;
    }
    Ok(())
}

fn insert_skipped_file(
    tx: &Transaction<'_>,
    file: &crate::archive::DiscoveredFile,
    reason: &str,
) -> Result<(), AppError> {
    tx.execute(
        "INSERT OR REPLACE INTO skipped_files(path, thread_id, archived, size, mtime_ns, reason)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            file.path.as_str(),
            file.thread_id,
            bool_to_i64(file.archived),
            file.size,
            file.mtime_ns,
            reason
        ],
    )
    .map_err(sqlite_err)?;
    Ok(())
}

fn insert_messages(tx: &Transaction<'_>, messages: &[IndexedMessage]) -> Result<(), AppError> {
    let mut insert = tx
        .prepare(
            "INSERT INTO messages(
                message_id, thread_id, ordinal, turn_id, role, kind, phase, timestamp, text, snippet
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .map_err(sqlite_err)?;
    let mut insert_fts = tx
        .prepare("INSERT INTO message_fts(message_id, thread_id, text) VALUES(?1, ?2, ?3)")
        .map_err(sqlite_err)?;
    for message in messages {
        insert
            .execute(params![
                message.message_id,
                message.thread_id,
                message.ordinal,
                message.turn_id,
                message.role,
                message.kind,
                message.phase,
                message.timestamp,
                message.text,
                message.snippet
            ])
            .map_err(sqlite_err)?;
        insert_fts
            .execute(params![message.message_id, message.thread_id, message.text])
            .map_err(sqlite_err)?;
    }
    Ok(())
}

fn insert_events(tx: &Transaction<'_>, events: &[IndexedEvent]) -> Result<(), AppError> {
    let mut insert = tx
        .prepare(
            "INSERT INTO events(
                event_id, thread_id, ordinal, timestamp, record_type, payload_type,
                file_path, byte_start, byte_len
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .map_err(sqlite_err)?;
    for event in events {
        insert
            .execute(params![
                event.event_id,
                event.thread_id,
                event.ordinal,
                event.timestamp,
                event.record_type,
                event.payload_type,
                event.file_path.as_str(),
                event.byte_start,
                event.byte_len
            ])
            .map_err(sqlite_err)?;
    }
    Ok(())
}

fn refresh_projects(tx: &Transaction<'_>) -> Result<(), AppError> {
    tx.execute("DELETE FROM projects", []).map_err(sqlite_err)?;
    tx.execute(
        "INSERT INTO projects(project_slug, project_cwd, thread_count, last_seen_at)
         SELECT project_slug,
                MAX(project_cwd),
                COUNT(*) FILTER (WHERE default_scope = 1),
                MAX(updated_at) FILTER (WHERE default_scope = 1)
         FROM threads
         WHERE project_slug IS NOT NULL
         GROUP BY project_slug
         HAVING COUNT(*) FILTER (WHERE default_scope = 1) > 0",
        [],
    )
    .map_err(sqlite_err)?;
    Ok(())
}

fn apply_title_updates(
    tx: &Transaction<'_>,
    titles: &BTreeMap<String, crate::archive::TitleInfo>,
) -> Result<(), AppError> {
    let mut update = tx
        .prepare(
            "UPDATE threads
             SET title = ?2,
                 updated_at = CASE
                     WHEN ?3 IS NOT NULL AND (updated_at IS NULL OR ?3 > updated_at) THEN ?3
                     ELSE updated_at
                 END
             WHERE thread_id = ?1",
        )
        .map_err(sqlite_err)?;
    let mut update_fts = tx
        .prepare("UPDATE thread_fts SET title = ?2 WHERE thread_id = ?1")
        .map_err(sqlite_err)?;
    for (thread_id, title_info) in titles {
        update
            .execute(params![
                thread_id,
                title_info.thread_name,
                title_info.updated_at
            ])
            .map_err(sqlite_err)?;
        update_fts
            .execute(params![thread_id, title_info.thread_name])
            .map_err(sqlite_err)?;
    }
    Ok(())
}

fn update_state(tx: &Transaction<'_>, inventory: &ArchiveInventory) -> Result<(), AppError> {
    let now = crate::envelope::now_rfc3339();
    tx.execute(
        "INSERT INTO state(key, value) VALUES('last_sync_at', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [now],
    )
    .map_err(sqlite_err)?;
    tx.execute(
        "INSERT INTO state(key, value) VALUES('session_index_mtime_ns', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [inventory
            .session_index_mtime_ns
            .map(|value| value.to_string())
            .unwrap_or_default()],
    )
    .map_err(sqlite_err)?;
    tx.execute(
        "INSERT INTO state(key, value) VALUES('schema_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [SCHEMA_VERSION],
    )
    .map_err(sqlite_err)?;
    Ok(())
}

fn write_sync_progress(conn: &Connection, progress: &SyncProgressState) -> Result<(), AppError> {
    let value = serde_json::to_string(progress)
        .map_err(|error| internal(format!("failed to serialize sync progress: {error}")))?;
    conn.execute(
        "INSERT INTO state(key, value) VALUES('sync_progress', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [value],
    )
    .map_err(sqlite_err)?;
    Ok(())
}

fn clear_sync_progress(tx: &Transaction<'_>) -> Result<(), AppError> {
    tx.execute("DELETE FROM state WHERE key = 'sync_progress'", [])
        .map_err(sqlite_err)?;
    Ok(())
}

fn load_sync_progress(conn: &Connection) -> Result<Option<SyncProgressState>, AppError> {
    let value: Option<String> = state_value(conn, "sync_progress")?;
    match value {
        Some(value) => serde_json::from_str(&value)
            .map(Some)
            .map_err(|error| internal(format!("failed to parse sync progress state: {error}"))),
        None => Ok(None),
    }
}

fn mark_sync_failed(paths: &ResolvedPaths, error: &AppError) -> Result<(), AppError> {
    if !paths.index_path.exists() {
        return Ok(());
    }
    let conn = open_connection(paths, false)?;
    if let Some(mut progress) = load_sync_progress(&conn)? {
        progress.mark_failed(error);
        write_sync_progress(&conn, &progress)?;
    }
    Ok(())
}

fn exact_title_matches(conn: &Connection, query: &str) -> Result<Vec<String>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT thread_id FROM threads
             WHERE default_scope = 1
               AND lower(COALESCE(title, '')) = lower(?1)
             ORDER BY COALESCE(updated_at, '') DESC, thread_id",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map([query], |row| row.get(0))
        .map_err(sqlite_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)
}

fn thread_hits_for_ids(
    conn: &Connection,
    thread_ids: &[String],
) -> Result<Vec<ThreadSearchHit>, AppError> {
    let mut hits = Vec::with_capacity(thread_ids.len());
    let mut stmt = conn
        .prepare(
            "SELECT thread_id, project_slug, title, updated_at, started_at, source_kind, cwd
             FROM threads
             WHERE thread_id = ?1",
        )
        .map_err(sqlite_err)?;
    for thread_id in thread_ids {
        let hit = stmt
            .query_row([thread_id], |row| {
                let title: Option<String> = row.get(2)?;
                Ok(ThreadSearchHit {
                    thread_id: row.get(0)?,
                    project_slug: row.get(1)?,
                    title: title.clone(),
                    updated_at: row.get(3)?,
                    started_at: row.get(4)?,
                    source_kind: row.get(5)?,
                    cwd: row.get(6)?,
                    snippet: title.unwrap_or_default(),
                    project_cwd: None,
                    archived: None,
                    path: None,
                    events_summary: None,
                })
            })
            .optional()
            .map_err(sqlite_err)?;
        if let Some(hit) = hit {
            hits.push(hit);
        }
    }
    Ok(hits)
}

fn search_threads_inner(
    conn: &Connection,
    query: &str,
    limit: usize,
) -> Result<Vec<ThreadSearchHit>, AppError> {
    let query = fts_query(query);
    let mut stmt = conn
        .prepare(
            "SELECT t.thread_id, t.project_slug, t.title, t.updated_at, t.started_at,
                    t.source_kind, t.cwd,
                    snippet(thread_fts, 1, '', '', ' ... ', 14) AS snippet
             FROM thread_fts
             JOIN threads t USING(thread_id)
             WHERE thread_fts MATCH ?1 AND t.default_scope = 1
             ORDER BY bm25(thread_fts), COALESCE(t.updated_at, '') DESC, t.thread_id
             LIMIT ?2",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map(params![query, limit as i64], thread_search_hit_row)
        .map_err(sqlite_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)
}

fn thread_search_hit_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadSearchHit> {
    Ok(ThreadSearchHit {
        thread_id: row.get(0)?,
        project_slug: row.get(1)?,
        title: row.get(2)?,
        updated_at: row.get(3)?,
        started_at: row.get(4)?,
        source_kind: row.get(5)?,
        cwd: row.get(6)?,
        snippet: row.get(7)?,
        project_cwd: None,
        archived: None,
        path: None,
        events_summary: None,
    })
}

#[derive(Debug)]
struct MessageRecordWithOrdinal {
    ordinal: i64,
    record: MessageRecord,
}

const THREAD_SELECT_COLUMNS: &str =
    "thread_id, project_slug, project_cwd, title, updated_at, started_at,
                    source_kind, thread_source, is_side_chat, cwd, cli_version, has_subagents,
                    message_count, event_count, archived, default_scope, path, forked_from_id,
                    forked_from_ordinal_exclusive, active_segment_id, segment_count,
                    abandoned_branch_count, compaction_count, last_status,
                    has_incomplete_history, branch_ambiguous";

fn thread_record_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadRecord> {
    Ok(ThreadRecord {
        thread_id: row.get(0)?,
        project_slug: row.get(1)?,
        project_cwd: row.get(2)?,
        title: row.get(3)?,
        updated_at: row.get(4)?,
        started_at: row.get(5)?,
        source_kind: row.get(6)?,
        thread_source: row.get(7)?,
        is_side_chat: row.get::<_, i64>(8)? != 0,
        cwd: row.get(9)?,
        cli_version: row.get(10)?,
        has_subagents: row.get::<_, i64>(11)? != 0,
        message_count: row.get(12)?,
        event_count: row.get(13)?,
        archived: row.get::<_, i64>(14)? != 0,
        default_scope: row.get::<_, i64>(15)? != 0,
        path: row.get(16)?,
        forked_from_id: row.get(17)?,
        forked_from_ordinal_exclusive: row.get(18)?,
        active_segment_id: row.get(19)?,
        segment_count: row.get(20)?,
        abandoned_branch_count: row.get(21)?,
        compaction_count: row.get(22)?,
        last_status: row.get(23)?,
        has_incomplete_history: row.get::<_, i64>(24)? != 0,
        branch_ambiguous: row.get::<_, i64>(25)? != 0,
    })
}

fn message_record_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MessageRecord> {
    Ok(MessageRecord {
        message_id: row.get(0)?,
        thread_id: row.get(1)?,
        project_slug: row.get(2)?,
        turn_id: row.get(3)?,
        role: row.get(4)?,
        kind: row.get(5)?,
        phase: row.get(6)?,
        timestamp: row.get(7)?,
        text: row.get(8)?,
        snippet: row.get(9)?,
        inherited: None,
        source_thread_id: None,
    })
}

fn message_record_with_ordinal_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<MessageRecordWithOrdinal> {
    Ok(MessageRecordWithOrdinal {
        ordinal: row.get(0)?,
        record: MessageRecord {
            message_id: row.get(1)?,
            thread_id: row.get(2)?,
            project_slug: row.get(3)?,
            turn_id: row.get(4)?,
            role: row.get(5)?,
            kind: row.get(6)?,
            phase: row.get(7)?,
            timestamp: row.get(8)?,
            text: row.get(9)?,
            snippet: row.get(10)?,
            inherited: None,
            source_thread_id: None,
        },
    })
}

fn resolve_logical_thread_id_from_conn(
    conn: &Connection,
    input: &str,
) -> Result<Option<String>, AppError> {
    let direct: Option<String> = conn
        .query_row(
            "SELECT thread_id FROM threads WHERE thread_id = ?1",
            [input],
            |row| row.get(0),
        )
        .optional()
        .map_err(sqlite_err)?;
    if direct.is_some() {
        return Ok(direct);
    }
    conn.query_row(
        "SELECT thread_id FROM thread_segments WHERE segment_id = ?1",
        [input],
        |row| row.get(0),
    )
    .optional()
    .map_err(sqlite_err)
}

fn read_thread_from_conn(
    conn: &Connection,
    thread_id: &str,
) -> Result<Option<ThreadRecord>, AppError> {
    let Some(resolved_id) = resolve_logical_thread_id_from_conn(conn, thread_id)? else {
        return Ok(None);
    };
    let sql = format!("SELECT {THREAD_SELECT_COLUMNS} FROM threads WHERE thread_id = ?1");
    let mut stmt = conn.prepare(&sql).map_err(sqlite_err)?;
    stmt.query_row([resolved_id.as_str()], thread_record_row)
        .optional()
        .map_err(sqlite_err)
}

fn read_forked_children_from_conn(
    conn: &Connection,
    parent_thread_id: &str,
) -> Result<Vec<ChildThreadSummary>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT thread_id, title, is_side_chat, updated_at
             FROM threads
             WHERE forked_from_id = ?1
             ORDER BY COALESCE(updated_at, started_at, '') DESC, thread_id ASC",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map([parent_thread_id], |row| {
            Ok(ChildThreadSummary {
                thread_id: row.get(0)?,
                title: row.get(1)?,
                is_side_chat: row.get::<_, i64>(2)? != 0,
                updated_at: row.get(3)?,
            })
        })
        .map_err(sqlite_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)
}

fn read_segments_from_conn(
    conn: &Connection,
    thread_id: &str,
) -> Result<Vec<SegmentRecord>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT segment_id, thread_id, path, parent_segment_id, base_thread_id,
                    base_end_byte_offset, base_end_ordinal_exclusive, effective_read_byte_limit,
                    is_active, is_leaf, chain_order, started_at, archived, size
             FROM thread_segments
             WHERE thread_id = ?1
             ORDER BY is_active DESC, chain_order ASC, path ASC",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map([thread_id], |row| {
            Ok(SegmentRecord {
                segment_id: row.get(0)?,
                thread_id: row.get(1)?,
                path: row.get(2)?,
                parent_segment_id: row.get(3)?,
                base_thread_id: row.get(4)?,
                base_end_byte_offset: row.get(5)?,
                base_end_ordinal_exclusive: row.get(6)?,
                effective_read_byte_limit: row.get(7)?,
                is_active: row.get::<_, i64>(8)? != 0,
                is_leaf: row.get::<_, i64>(9)? != 0,
                chain_order: row.get(10)?,
                started_at: row.get(11)?,
                archived: row.get::<_, i64>(12)? != 0,
                size: row.get(13)?,
            })
        })
        .map_err(sqlite_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)
}

fn read_compactions_from_conn(
    conn: &Connection,
    thread_id: &str,
) -> Result<Vec<CompactionRecord>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT ordinal, event_id, timestamp, window_number, window_id,
                    previous_window_id, replacement_history_count
             FROM thread_compactions
             WHERE thread_id = ?1
             ORDER BY ordinal ASC",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map([thread_id], |row| {
            Ok(CompactionRecord {
                ordinal: row.get(0)?,
                event_id: row.get(1)?,
                timestamp: row.get(2)?,
                window_number: row.get(3)?,
                window_id: row.get(4)?,
                previous_window_id: row.get(5)?,
                replacement_history_count: row.get(6)?,
                inherited: None,
            })
        })
        .map_err(sqlite_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)
}

fn read_project_from_conn(
    conn: &Connection,
    project_slug: &str,
) -> Result<Option<ProjectRecord>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT project_slug, project_cwd, thread_count, last_seen_at
             FROM projects
             WHERE project_slug = ?1",
        )
        .map_err(sqlite_err)?;
    stmt.query_row([project_slug], |row| {
        Ok(ProjectRecord {
            project_slug: row.get(0)?,
            project_cwd: row.get(1)?,
            thread_count: row.get(2)?,
            last_seen_at: row.get(3)?,
        })
    })
    .optional()
    .map_err(sqlite_err)
}

fn read_message_with_ordinal(
    conn: &Connection,
    message_id: &str,
) -> Result<Option<MessageRecordWithOrdinal>, AppError> {
    let mut stmt = conn
        .prepare(
            "SELECT m.ordinal, m.message_id, m.thread_id, t.project_slug, m.turn_id, m.role,
                    m.kind, m.phase, m.timestamp, m.text, m.snippet
             FROM messages m
             JOIN threads t ON t.thread_id = m.thread_id
             WHERE m.message_id = ?1 AND t.default_scope = 1",
        )
        .map_err(sqlite_err)?;
    stmt.query_row([message_id], message_record_with_ordinal_row)
        .optional()
        .map_err(sqlite_err)
}

fn read_context_window(
    conn: &Connection,
    thread_id: &str,
    start_ordinal: i64,
    end_ordinal: i64,
) -> Result<Vec<MessageRecord>, AppError> {
    if start_ordinal > end_ordinal {
        return Ok(Vec::new());
    }
    let mut stmt = conn
        .prepare(
            "SELECT m.message_id, m.thread_id, t.project_slug, m.turn_id, m.role, m.kind,
                    m.phase, m.timestamp, m.text, m.snippet
             FROM messages m
             JOIN threads t ON t.thread_id = m.thread_id
             WHERE m.thread_id = ?1
               AND t.default_scope = 1
               AND m.ordinal >= ?2
               AND m.ordinal <= ?3
             ORDER BY m.ordinal ASC",
        )
        .map_err(sqlite_err)?;
    let rows = stmt
        .query_map(
            params![thread_id, start_ordinal, end_ordinal],
            message_record_row,
        )
        .map_err(sqlite_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)
}

fn resolve_project_filter(
    conn: &Connection,
    project: Option<&str>,
) -> Result<Option<String>, AppError> {
    let Some(query) = project else {
        return Ok(None);
    };
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let mut by_slug = conn
        .prepare("SELECT project_slug FROM projects WHERE project_slug = ?1")
        .map_err(sqlite_err)?;
    if let Some(slug) = by_slug
        .query_row([trimmed], |row| row.get::<_, String>(0))
        .optional()
        .map_err(sqlite_err)?
    {
        return Ok(Some(slug));
    }

    let mut by_cwd = conn
        .prepare("SELECT project_slug FROM projects WHERE project_cwd = ?1")
        .map_err(sqlite_err)?;
    if let Some(slug) = by_cwd
        .query_row([trimmed], |row| row.get::<_, String>(0))
        .optional()
        .map_err(sqlite_err)?
    {
        return Ok(Some(slug));
    }

    let mut by_substring = conn
        .prepare(
            "SELECT project_slug FROM projects
             WHERE project_slug LIKE ?1 OR project_cwd LIKE ?1
             ORDER BY thread_count DESC, project_slug
             LIMIT 5",
        )
        .map_err(sqlite_err)?;
    let pattern = format!("%{trimmed}%");
    let rows = by_substring
        .query_map([pattern], |row| row.get::<_, String>(0))
        .map_err(sqlite_err)?;
    let mut matches = rows.collect::<Result<Vec<_>, _>>().map_err(sqlite_err)?;
    if matches.is_empty() {
        return Err(AppError::with_details(
            ErrorCode::NotFound,
            format!("no project matched '{trimmed}'"),
            serde_json::json!({ "project": trimmed }),
        ));
    }
    if matches.len() > 1 {
        return Err(AppError::with_details(
            ErrorCode::Ambiguous,
            format!("multiple projects matched '{trimmed}'"),
            serde_json::json!({ "candidates": matches }),
        ));
    }
    Ok(Some(matches.remove(0)))
}

fn read_payload(file: &mut File, event: &IndexedEvent) -> Result<Value, AppError> {
    file.seek(SeekFrom::Start(event.byte_start as u64))
        .map_err(|error| io_error("failed to seek within event source file", error))?;
    let mut buffer = vec![0_u8; event.byte_len as usize];
    file.read_exact(&mut buffer)
        .map_err(|error| io_error("failed to read event source bytes", error))?;
    let line = String::from_utf8(buffer)
        .map_err(|error| internal(format!("event bytes were not valid UTF-8: {error}")))?;
    let value: Value = serde_json::from_str(line.trim_end())
        .map_err(|error| internal(format!("failed to re-parse indexed event: {error}")))?;
    Ok(value
        .get("payload")
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default())))
}

fn sqlite_err(error: rusqlite::Error) -> AppError {
    AppError::with_details(
        ErrorCode::InternalError,
        format!("sqlite error: {error}"),
        serde_json::json!({ "sqlite_error": error.to_string() }),
    )
}

fn scalar_count(conn: &Connection, table: &str) -> Result<i64, AppError> {
    let sql = format!("SELECT COUNT(*) FROM {table}");
    conn.query_row(&sql, [], |row| row.get(0))
        .map_err(sqlite_err)
}

fn count_source_files(conn: &Connection) -> Result<i64, AppError> {
    Ok(scalar_count(conn, "files")? + scalar_count(conn, "skipped_files")?)
}

fn state_value(conn: &Connection, key: &str) -> Result<Option<String>, AppError> {
    conn.query_row("SELECT value FROM state WHERE key = ?1", [key], |row| {
        row.get(0)
    })
    .optional()
    .map_err(sqlite_err)
}

fn error_value(error: &AppError) -> Value {
    serde_json::to_value(error.body()).unwrap_or_else(|_| {
        serde_json::json!({
            "code": error.code().as_str(),
            "message": error.to_string(),
        })
    })
}

fn bool_to_i64(value: bool) -> i64 {
    if value { 1 } else { 0 }
}

fn fts_query(input: &str) -> String {
    let terms = input
        .split_whitespace()
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect::<Vec<_>>();
    if terms.is_empty() {
        format!("\"{}\"", input.replace('"', "\"\""))
    } else {
        terms.join(" ")
    }
}

pub fn normalize_thread_reference(input: &str) -> Option<String> {
    extract_uuid(input)
}

pub fn normalize_message_reference(input: &str) -> Option<String> {
    if is_message_id(input.trim()) {
        return Some(input.trim().to_string());
    }
    let text = input.trim();
    let bytes = text.as_bytes();
    for start in 0..bytes.len() {
        if let Some(uuid) = extract_uuid(&text[start..]) {
            let uuid_start = text[start..].find(&uuid).map(|offset| start + offset)?;
            let after_uuid = uuid_start + uuid.len();
            let suffix = &text[after_uuid..];
            if let Some(rest) = suffix.strip_prefix(":m:") {
                let digits = rest
                    .chars()
                    .take_while(|ch| ch.is_ascii_digit())
                    .collect::<String>();
                if !digits.is_empty() {
                    return Some(format!("{uuid}:m:{digits}"));
                }
            } else if let Some(after_at) = suffix.strip_prefix('@') {
                if let Some((seg_part, rest)) = after_at.split_once(":m:") {
                    if !seg_part.is_empty()
                        && seg_part
                            .chars()
                            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
                    {
                        let digits = rest
                            .chars()
                            .take_while(|ch| ch.is_ascii_digit())
                            .collect::<String>();
                        if !digits.is_empty() {
                            return Some(format!("{uuid}@{seg_part}:m:{digits}"));
                        }
                    }
                }
            }
        }
    }
    None
}

fn is_message_id(value: &str) -> bool {
    let Some((prefix, ordinal)) = value.split_once(":m:") else {
        return false;
    };
    if ordinal.is_empty() || !ordinal.chars().all(|ch| ch.is_ascii_digit()) {
        return false;
    }
    if is_uuid(prefix) {
        return true;
    }
    if let Some((thread_id, seg_id)) = prefix.split_once('@') {
        return is_uuid(thread_id)
            && !seg_id.is_empty()
            && seg_id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    }
    false
}

fn extract_uuid(input: &str) -> Option<String> {
    let chars = input.char_indices().collect::<Vec<_>>();
    for (idx, _) in &chars {
        let candidate = input.get(*idx..(*idx + 36));
        if let Some(candidate) = candidate {
            if is_uuid(candidate) {
                return Some(candidate.to_string());
            }
        }
    }
    None
}

fn is_uuid(value: &str) -> bool {
    if value.len() != 36 {
        return false;
    }
    for (index, ch) in value.chars().enumerate() {
        match index {
            8 | 13 | 18 | 23 => {
                if ch != '-' {
                    return false;
                }
            }
            _ => {
                if !ch.is_ascii_hexdigit() {
                    return false;
                }
            }
        }
    }
    true
}

fn truncate_text(value: &str, max_bytes: usize) -> (String, bool) {
    if max_bytes == 0 || value.len() <= max_bytes {
        return (value.to_string(), false);
    }
    let mut end = 0;
    for (index, _) in value.char_indices() {
        if index <= max_bytes {
            end = index;
        } else {
            break;
        }
    }
    if end == 0 {
        return (String::new(), true);
    }
    (value[..end].to_string(), true)
}
