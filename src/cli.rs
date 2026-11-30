use crate::envelope::{Envelope, Meta};
use crate::error::{AppError, ErrorCode};
use crate::index;
use crate::paths::ResolvedPaths;
use clap::{ArgAction, Args, Parser, Subcommand};
use serde::Serialize;
use serde_json::json;
use std::env;
use std::fmt;

#[derive(Debug, Parser)]
#[command(
    name = "codex-threads",
    version,
    about = "Read-only retrieval for local Codex session archives with stable JSON.",
    long_about = "Read-only archive retrieval and analysis for persisted local Codex session records with deterministic JSON, predictable errors, and agent-friendly subcommands. Live task status and lifecycle operations are intentionally outside this CLI's scope.",
    after_help = "Examples:\n  codex-threads --json sync\n  codex-threads --json doctor\n  codex-threads --json recall \"build a CLI\" --limit-threads 8 --context-window 6\n  codex-threads --json projects list\n  codex-threads --json projects recent --project /Users/me/Projects/sweatshop --limit 5\n  codex-threads --json threads list --project /Users/me/Projects/sweatshop --order asc --limit 1\n  codex-threads --json threads search \"build a CLI\" --limit 20 --include thread,events-summary\n  codex-threads --json threads search \"refactor index\" --project /Users/me/Projects/sweatshop\n  codex-threads --json threads resolve \"tweet idea\"\n  codex-threads --json threads read <thread-id-or-uri>\n  codex-threads --json threads overview <thread-id-or-uri> --max-turns 50 --follow-fork\n  codex-threads --json threads branches <thread-id-or-uri>\n  codex-threads --json threads timeline <thread-id-or-uri> --around <message-id> --window 3\n  codex-threads --json messages list --project /Users/me/Projects/sweatshop --role user --order asc --limit 1\n  codex-threads --json messages list --thread <thread-id-or-uri> --phase final_answer --order asc --limit 200\n  codex-threads --json messages search \"archive format\" --project /Users/me/Projects/sweatshop --include thread,context,text\n  codex-threads --json messages context <message-id> --before 2 --after 2\n  codex-threads --json events read <thread-id-or-uri> --limit 50"
)]
pub struct Cli {
    #[arg(long, global = true, action = ArgAction::SetTrue, help = "Emit machine-readable JSON to stdout")]
    json: bool,

    #[arg(
        long,
        global = true,
        action = ArgAction::SetTrue,
        help = "Skip auto-sync; read from existing index read-only or parse exact thread archives directly"
    )]
    no_sync: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(about = "Recover prior context in one agent-oriented call")]
    Recall(RecallArgs),
    #[command(about = "Refresh the local derived index from Codex archives")]
    Sync(SyncArgs),
    #[command(about = "Inspect archive discovery, index health, and sync readiness")]
    Doctor,
    #[command(subcommand)]
    #[command(about = "List projects derived from indexed session archives")]
    Projects(ProjectCommand),
    #[command(subcommand)]
    #[command(about = "List, search, resolve, and inspect indexed session records")]
    Threads(ThreadCommand),
    #[command(subcommand)]
    #[command(about = "List, search, and inspect indexed archive messages")]
    Messages(MessageCommand),
    #[command(subcommand)]
    #[command(about = "Inspect indexed event streams from session archives")]
    Events(EventCommand),
    #[command(subcommand)]
    #[command(about = "Inspect index statistics")]
    Index(IndexCommand),
    #[command(subcommand)]
    #[command(about = "Show resolved archive and index paths")]
    Debug(DebugCommand),
}

#[derive(Debug, Subcommand)]
enum ProjectCommand {
    #[command(about = "List indexed projects, most recently active first")]
    List(ListProjectsArgs),
    #[command(about = "Show the most recent top-level threads for one project")]
    Recent(ProjectRecentArgs),
}

#[derive(Debug, Args)]
struct SyncArgs {
    #[arg(long, action = ArgAction::SetTrue, help = "Rebuild the derived index from scratch")]
    rebuild: bool,
}

#[derive(Debug, Subcommand)]
enum ThreadCommand {
    #[command(about = "List indexed top-level session records in chronological order")]
    List(ThreadListArgs),
    #[command(about = "Search indexed top-level session records")]
    Search(ThreadSearchArgs),
    #[command(about = "Resolve a fuzzy thread reference to one exact thread id")]
    Resolve(ResolveArgs),
    #[command(about = "Inspect one indexed session record by stable thread id")]
    Read(ReadThreadArgs),
    #[command(about = "Summarize turns, compactions, segments, and fork lineage for one thread")]
    Overview(OverviewArgs),
    #[command(about = "Inspect active segment chain and abandoned rewind branches for one thread")]
    Branches(BranchesArgs),
    #[command(about = "Inspect an archive-backed timeline for one thread")]
    Timeline(TimelineArgs),
}

#[derive(Debug, Subcommand)]
enum MessageCommand {
    #[command(about = "List normalized top-level messages in chronological order")]
    List(MessageListArgs),
    #[command(about = "Search normalized top-level messages")]
    Search(MessageSearchArgs),
    #[command(about = "Read one exact message by stable message id")]
    Read(ReadMessageArgs),
    #[command(about = "Read neighboring messages around one exact message id")]
    Context(MessageContextArgs),
}

#[derive(Debug, Subcommand)]
enum EventCommand {
    #[command(about = "Read the event stream for one exact thread id")]
    Read(ReadEventsArgs),
}

#[derive(Debug, Subcommand)]
enum IndexCommand {
    #[command(about = "Show index counts, source roots, and last sync time")]
    Stats,
}

#[derive(Debug, Subcommand)]
enum DebugCommand {
    #[command(about = "Show resolved archive discovery and index paths")]
    Paths,
}

#[derive(Debug, Args)]
struct ListProjectsArgs {
    #[arg(
        long,
        default_value_t = 50,
        help = "Maximum number of projects to return"
    )]
    limit: usize,
}

#[derive(Debug, Args)]
struct ProjectRecentArgs {
    #[arg(
        long,
        allow_hyphen_values = true,
        help = "Project slug, full cwd, or unique substring"
    )]
    project: String,
    #[arg(
        long,
        default_value_t = 5,
        help = "Maximum number of recent threads to return"
    )]
    limit: usize,
}

#[derive(Debug, Args)]
struct ThreadSearchArgs {
    #[arg(help = "Search query")]
    query: String,
    #[arg(
        long,
        default_value_t = 20,
        help = "Maximum number of results to return"
    )]
    limit: usize,
    #[arg(
        long,
        allow_hyphen_values = true,
        help = "Filter by project slug, full cwd, or substring (matches one project)"
    )]
    project: Option<String>,
    #[arg(
        long,
        value_delimiter = ',',
        help = "Rich fields to include: thread,context,text,events-summary"
    )]
    include: Vec<String>,
    #[arg(long, action = ArgAction::Append, help = "Exclude one thread id, URI, or rollout path")]
    exclude_thread: Vec<String>,
    #[arg(long, action = ArgAction::SetTrue, help = "Exclude the current thread from CODEX_THREAD_ID or CODEX_SESSION_ID")]
    exclude_current: bool,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum SortOrder {
    Asc,
    Desc,
}

impl fmt::Display for SortOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        })
    }
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum MessageRole {
    User,
    Assistant,
}

impl fmt::Display for MessageRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        })
    }
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum MessagePhase {
    Commentary,
    #[value(name = "final_answer", alias = "final-answer")]
    FinalAnswer,
}

impl fmt::Display for MessagePhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Commentary => "commentary",
            Self::FinalAnswer => "final_answer",
        })
    }
}

#[derive(Debug, Args)]
struct ThreadListArgs {
    #[arg(
        long,
        default_value_t = 20,
        help = "Maximum number of results to return"
    )]
    limit: usize,
    #[arg(
        long,
        value_enum,
        default_value_t = SortOrder::Desc,
        help = "Chronological ordering direction"
    )]
    order: SortOrder,
    #[arg(
        long,
        allow_hyphen_values = true,
        help = "Filter by project slug, full cwd, or substring (matches one project)"
    )]
    project: Option<String>,
}

#[derive(Debug, Args)]
struct MessageSearchArgs {
    #[arg(help = "Search query")]
    query: String,
    #[arg(
        long,
        default_value_t = 20,
        help = "Maximum number of results to return"
    )]
    limit: usize,
    #[arg(
        long,
        allow_hyphen_values = true,
        help = "Filter by project slug, full cwd, or substring (matches one project)"
    )]
    project: Option<String>,
    #[arg(
        long,
        value_delimiter = ',',
        help = "Rich fields to include: thread,context,text,events-summary"
    )]
    include: Vec<String>,
    #[arg(long, action = ArgAction::Append, help = "Exclude one thread id, URI, or rollout path")]
    exclude_thread: Vec<String>,
    #[arg(long, action = ArgAction::SetTrue, help = "Exclude the current thread from CODEX_THREAD_ID or CODEX_SESSION_ID")]
    exclude_current: bool,
    #[arg(
        long,
        default_value_t = 2,
        help = "Context messages before/after each rich search hit"
    )]
    context_window: usize,
    #[arg(
        long,
        default_value_t = 4000,
        help = "Maximum bytes per included message text"
    )]
    max_text_bytes: usize,
    #[arg(
        long,
        value_enum,
        help = "Filter by assistant message phase (commentary or final_answer)"
    )]
    phase: Option<MessagePhase>,
}

#[derive(Debug, Args)]
struct MessageListArgs {
    #[arg(
        long,
        default_value_t = 20,
        help = "Maximum number of results to return"
    )]
    limit: usize,
    #[arg(
        long,
        value_enum,
        default_value_t = SortOrder::Desc,
        help = "Chronological ordering direction"
    )]
    order: SortOrder,
    #[arg(
        long,
        allow_hyphen_values = true,
        help = "Filter by project slug, full cwd, or substring (matches one project)"
    )]
    project: Option<String>,
    #[arg(
        long,
        allow_hyphen_values = true,
        help = "Filter by one exact thread id, URI, or rollout path"
    )]
    thread: Option<String>,
    #[arg(long, value_enum, help = "Filter by exact message role")]
    role: Option<MessageRole>,
    #[arg(
        long,
        value_enum,
        help = "Filter by assistant message phase (commentary or final_answer)"
    )]
    phase: Option<MessagePhase>,
    #[arg(
        long,
        action = ArgAction::SetTrue,
        help = "When --thread is set on a forked thread, prepend inherited ancestor messages up to the fork cutoff"
    )]
    follow_fork: bool,
}

#[derive(Debug, Args)]
struct ResolveArgs {
    #[arg(help = "Thread id, exact title, or fuzzy thread reference")]
    query: String,
}

#[derive(Debug, Args)]
struct ReadThreadArgs {
    #[arg(help = "Stable thread id, segment id, URI, or rollout path")]
    thread_id: String,
}

#[derive(Debug, Args)]
struct OverviewArgs {
    #[arg(help = "Stable thread id, segment id, URI, or rollout path")]
    thread_id: String,
    #[arg(
        long,
        default_value_t = 50,
        help = "Maximum turns to return (0 for all turns)"
    )]
    max_turns: usize,
    #[arg(long, default_value_t = 0, help = "Turn cursor offset")]
    cursor: usize,
    #[arg(
        long,
        default_value_t = 600,
        help = "Maximum bytes per turn user/assistant preview"
    )]
    max_text_bytes: usize,
    #[arg(
        long,
        action = ArgAction::SetTrue,
        help = "Include parent thread metadata when this thread was forked"
    )]
    follow_fork: bool,
}

#[derive(Debug, Args)]
struct BranchesArgs {
    #[arg(help = "Stable thread id, segment id, URI, or rollout path")]
    thread_id: String,
}

#[derive(Debug, Args)]
struct ReadMessageArgs {
    #[arg(help = "Stable message id")]
    message_id: String,
}

#[derive(Debug, Args)]
struct MessageContextArgs {
    #[arg(help = "Stable message id")]
    message_id: String,
    #[arg(
        long,
        default_value_t = 2,
        help = "Messages to include before the anchor"
    )]
    before: usize,
    #[arg(
        long,
        default_value_t = 2,
        help = "Messages to include after the anchor"
    )]
    after: usize,
}

#[derive(Debug, Args)]
struct ReadEventsArgs {
    #[arg(help = "Stable thread id")]
    thread_id: String,
    #[arg(
        long,
        default_value_t = 50,
        help = "Maximum number of events to return"
    )]
    limit: usize,
    #[arg(
        long,
        value_enum,
        default_value_t = SortOrder::Asc,
        help = "Event ordinal ordering direction"
    )]
    order: SortOrder,
}

#[derive(Debug, Args)]
struct RecallArgs {
    #[arg(help = "Search query")]
    query: String,
    #[arg(
        long,
        allow_hyphen_values = true,
        help = "Filter by project slug, full cwd, or substring"
    )]
    project: Option<String>,
    #[arg(
        long,
        default_value_t = 8,
        help = "Maximum thread candidates to return"
    )]
    limit_threads: usize,
    #[arg(
        long,
        default_value_t = 6,
        help = "Messages before/after each matched message"
    )]
    context_window: usize,
    #[arg(long, default_value_t = 0, help = "Candidate cursor offset")]
    cursor: usize,
    #[arg(
        long,
        default_value_t = 4000,
        help = "Maximum bytes per included message text"
    )]
    max_text_bytes: usize,
    #[arg(
        long,
        default_value_t = 4000,
        help = "Maximum bytes per included context message"
    )]
    max_context_bytes: usize,
    #[arg(
        long,
        value_delimiter = ',',
        help = "Rich fields to include: thread,context,text,events-summary"
    )]
    include: Vec<String>,
    #[arg(long, action = ArgAction::Append, help = "Exclude one thread id, URI, or rollout path")]
    exclude_thread: Vec<String>,
    #[arg(long, action = ArgAction::SetTrue, help = "Exclude the current thread from CODEX_THREAD_ID or CODEX_SESSION_ID")]
    exclude_current: bool,
}

#[derive(Debug, Args)]
struct TimelineArgs {
    #[arg(help = "Stable thread id, URI, or rollout path")]
    thread_id: String,
    #[arg(long, help = "Message id to center the timeline around")]
    around: Option<String>,
    #[arg(
        long,
        default_value_t = 3,
        help = "Turn groups to include around the anchor"
    )]
    window: usize,
    #[arg(long, default_value_t = 0, help = "Event cursor offset")]
    cursor: usize,
    #[arg(
        long,
        default_value_t = 4000,
        help = "Maximum bytes per included text field"
    )]
    max_text_bytes: usize,
    #[arg(
        long,
        action = ArgAction::SetTrue,
        help = "Prepend inherited ancestor events and compactions up to the fork cutoff"
    )]
    follow_fork: bool,
}

pub fn run() -> i32 {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let _ = error.print();
            return error.exit_code();
        }
    };
    let json_mode = cli.json;

    let paths = match ResolvedPaths::discover() {
        Ok(paths) => paths,
        Err(error) => return emit_error("init", &error, json_mode, None),
    };

    match dispatch(cli, &paths) {
        Ok(code) => code,
        Err((command, error, auto_sync)) => emit_error(&command, &error, json_mode, auto_sync),
    }
}

fn dispatch(cli: Cli, paths: &ResolvedPaths) -> Result<i32, (String, AppError, Option<bool>)> {
    let mode = index::ReadMode {
        no_sync: cli.no_sync,
    };
    match cli.command {
        Command::Recall(args) => {
            let command = "recall";
            let include = parse_include_options(&args.include)?;
            let exclude_threads =
                collect_excluded_threads(args.exclude_thread, args.exclude_current)?;
            let options = index::RecallOptions {
                query: args.query,
                project: args.project,
                limit_threads: args.limit_threads,
                context_window: args.context_window,
                cursor: args.cursor,
                max_text_bytes: args.max_text_bytes,
                max_context_bytes: args.max_context_bytes,
                include,
                exclude_threads,
            };
            match index::recall(paths, options, mode) {
                Ok((record, auto_sync)) => {
                    emit_success_with_health(command, cli.json, record, Some(auto_sync), paths);
                    Ok(0)
                }
                Err(error) => Err((command.to_string(), error, None)),
            }
        }
        Command::Sync(args) => {
            let command = "sync";
            match index::sync(paths, args.rebuild) {
                Ok(summary) => {
                    emit_success(command, cli.json, summary, None);
                    Ok(0)
                }
                Err(error) => Err((command.to_string(), error, None)),
            }
        }
        Command::Doctor => {
            let command = "doctor";
            match index::doctor(paths) {
                Ok(report) => {
                    emit_success(command, cli.json, report, None);
                    Ok(0)
                }
                Err(error) => Err((command.to_string(), error, None)),
            }
        }
        Command::Projects(command) => match command {
            ProjectCommand::List(args) => {
                let command = "projects list";
                match index::list_projects(paths, args.limit, mode) {
                    Ok((items, auto_sync)) => {
                        emit_success(
                            command,
                            cli.json,
                            json!({ "items": items, "limit": args.limit }),
                            Some(auto_sync),
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            ProjectCommand::Recent(args) => {
                let command = "projects recent";
                match index::recent_threads_by_project(paths, &args.project, args.limit, mode) {
                    Ok((project, items, auto_sync)) => {
                        emit_success(
                            command,
                            cli.json,
                            json!({
                                "project": project,
                                "items": items,
                                "limit": args.limit,
                            }),
                            Some(auto_sync),
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
        },
        Command::Threads(command) => match command {
            ThreadCommand::List(args) => {
                let command = "threads list";
                match index::list_threads(
                    paths,
                    args.limit,
                    args.project.as_deref(),
                    matches!(args.order, SortOrder::Asc),
                    mode,
                ) {
                    Ok((items, auto_sync)) => {
                        emit_success(
                            command,
                            cli.json,
                            json!({
                                "items": items,
                                "limit": args.limit,
                                "project": args.project,
                                "order": args.order.to_string(),
                            }),
                            Some(auto_sync),
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            ThreadCommand::Search(args) => {
                let command = "threads search";
                let include = parse_include_options(&args.include)?;
                let exclude_threads =
                    collect_excluded_threads(args.exclude_thread, args.exclude_current)?;
                match index::search_threads(
                    paths,
                    &args.query,
                    args.limit,
                    args.project.as_deref(),
                    &exclude_threads,
                    &include,
                    mode,
                ) {
                    Ok((items, auto_sync)) => {
                        emit_success_with_health(
                            command,
                            cli.json,
                            json!({
                                "items": items,
                                "limit": args.limit,
                                "project": args.project,
                                "include": args.include,
                                "excluded_threads": exclude_threads,
                            }),
                            Some(auto_sync),
                            paths,
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            ThreadCommand::Resolve(args) => {
                let command = "threads resolve";
                match index::resolve_thread(paths, &args.query, mode) {
                    Ok((thread, auto_sync)) => {
                        emit_success_with_health(
                            command,
                            cli.json,
                            json!({ "thread": thread }),
                            Some(auto_sync),
                            paths,
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            ThreadCommand::Read(args) => {
                let command = "threads read";
                match index::read_thread(paths, &args.thread_id, mode) {
                    Ok((thread, read_meta)) => {
                        emit_success_with_read_meta(
                            command,
                            cli.json,
                            json!({ "thread": thread }),
                            read_meta,
                            paths,
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            ThreadCommand::Overview(args) => {
                let command = "threads overview";
                let options = index::OverviewOptions {
                    max_turns: args.max_turns,
                    cursor: args.cursor,
                    max_text_bytes: args.max_text_bytes,
                    follow_fork: args.follow_fork,
                };
                match index::thread_overview(paths, &args.thread_id, options, mode) {
                    Ok((overview, read_meta)) => {
                        emit_success_with_read_meta(command, cli.json, overview, read_meta, paths);
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            ThreadCommand::Branches(args) => {
                let command = "threads branches";
                match index::thread_branches(paths, &args.thread_id, mode) {
                    Ok((branches, read_meta)) => {
                        emit_success_with_read_meta(command, cli.json, branches, read_meta, paths);
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            ThreadCommand::Timeline(args) => {
                let command = "threads timeline";
                match index::timeline(
                    paths,
                    &args.thread_id,
                    args.around.as_deref(),
                    args.window,
                    args.cursor,
                    args.max_text_bytes,
                    args.follow_fork,
                    mode,
                ) {
                    Ok((timeline, read_meta)) => {
                        emit_success_with_read_meta(command, cli.json, timeline, read_meta, paths);
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
        },
        Command::Messages(command) => match command {
            MessageCommand::List(args) => {
                let command = "messages list";
                let phase = args.phase.map(|p| p.to_string());
                match index::list_messages(
                    paths,
                    args.limit,
                    args.project.as_deref(),
                    args.thread.as_deref(),
                    args.role.map(|role| role.to_string()),
                    phase.clone(),
                    matches!(args.order, SortOrder::Asc),
                    args.follow_fork,
                    mode,
                ) {
                    Ok((items, read_meta)) => {
                        emit_success_with_read_meta(
                            command,
                            cli.json,
                            json!({
                                "items": items,
                                "limit": args.limit,
                                "project": args.project,
                                "thread": args.thread,
                                "order": args.order.to_string(),
                                "role": args.role.map(|role| role.to_string()),
                                "phase": phase,
                            }),
                            read_meta,
                            paths,
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            MessageCommand::Search(args) => {
                let command = "messages search";
                let include = parse_include_options(&args.include)?;
                let exclude_threads =
                    collect_excluded_threads(args.exclude_thread, args.exclude_current)?;
                let phase = args.phase.map(|p| p.to_string());
                match index::search_messages(
                    paths,
                    &args.query,
                    args.limit,
                    args.project.as_deref(),
                    phase.as_deref(),
                    &exclude_threads,
                    &include,
                    args.context_window,
                    args.max_text_bytes,
                    mode,
                ) {
                    Ok((items, auto_sync)) => {
                        emit_success_with_health(
                            command,
                            cli.json,
                            json!({
                                "items": items,
                                "limit": args.limit,
                                "project": args.project,
                                "include": args.include,
                                "excluded_threads": exclude_threads,
                                "context_window": args.context_window,
                                "phase": phase,
                            }),
                            Some(auto_sync),
                            paths,
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            MessageCommand::Read(args) => {
                let command = "messages read";
                match index::read_message(paths, &args.message_id, mode) {
                    Ok((message, auto_sync)) => {
                        emit_success_with_health(
                            command,
                            cli.json,
                            json!({ "message": message }),
                            Some(auto_sync),
                            paths,
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
            MessageCommand::Context(args) => {
                let command = "messages context";
                match index::message_context(paths, &args.message_id, args.before, args.after, mode)
                {
                    Ok((context, auto_sync)) => {
                        emit_success_with_health(
                            command,
                            cli.json,
                            json!({
                                "thread": context.thread,
                                "anchor": context.anchor,
                                "before": context.before,
                                "after": context.after,
                                "requested_before": args.before,
                                "requested_after": args.after,
                            }),
                            Some(auto_sync),
                            paths,
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
        },
        Command::Events(command) => match command {
            EventCommand::Read(args) => {
                let command = "events read";
                match index::read_events(
                    paths,
                    &args.thread_id,
                    args.limit,
                    matches!(args.order, SortOrder::Asc),
                    mode,
                ) {
                    Ok((events, read_meta)) => {
                        emit_success_with_read_meta(
                            command,
                            cli.json,
                            json!({
                                "items": events,
                                "limit": args.limit,
                                "order": args.order.to_string(),
                            }),
                            read_meta,
                            paths,
                        );
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
        },
        Command::Index(command) => match command {
            IndexCommand::Stats => {
                let command = "index stats";
                match index::stats(paths, mode) {
                    Ok((stats, auto_sync)) => {
                        emit_success(command, cli.json, stats, Some(auto_sync));
                        Ok(0)
                    }
                    Err(error) => Err((command.to_string(), error, None)),
                }
            }
        },
        Command::Debug(command) => match command {
            DebugCommand::Paths => {
                let command = "debug paths";
                let payload = json!({
                    "codex_home": paths.codex_home,
                    "sessions_root": paths.sessions_root,
                    "archived_root": paths.archived_root,
                    "session_index_path": paths.session_index_path,
                    "index_dir": paths.index_dir,
                    "index_path": paths.index_path,
                    "sessions_root_exists": paths.sessions_root.exists(),
                    "archived_root_exists": paths.archived_root.exists(),
                    "session_index_exists": paths.session_index_path.exists(),
                    "index_exists": paths.index_path.exists(),
                });
                emit_success(command, cli.json, payload, None);
                Ok(0)
            }
        },
    }
}

fn parse_include_options(
    raw: &[String],
) -> Result<index::IncludeOptions, (String, AppError, Option<bool>)> {
    let mut options = index::IncludeOptions::default();
    for value in raw {
        match value.as_str() {
            "thread" => options.thread = true,
            "context" => options.context = true,
            "text" => options.text = true,
            "events-summary" | "events_summary" => options.events_summary = true,
            "" => {}
            other => {
                return Err((
                    "parse include".to_string(),
                    AppError::with_details(
                        ErrorCode::UsageError,
                        format!("unknown include value '{other}'"),
                        json!({
                            "retry_with": "--include thread,context,text,events-summary",
                            "allowed_values": ["thread", "context", "text", "events-summary"]
                        }),
                    ),
                    None,
                ));
            }
        }
    }
    Ok(options)
}

fn collect_excluded_threads(
    mut exclude_threads: Vec<String>,
    exclude_current: bool,
) -> Result<Vec<String>, (String, AppError, Option<bool>)> {
    if exclude_current {
        let current = env::var("CODEX_THREAD_ID")
            .or_else(|_| env::var("CODEX_SESSION_ID"))
            .ok()
            .and_then(|value| index::normalize_thread_reference(&value));
        let Some(current) = current else {
            return Err((
                "exclude current".to_string(),
                AppError::with_details(
                    ErrorCode::UsageError,
                    "--exclude-current requires CODEX_THREAD_ID or CODEX_SESSION_ID",
                    json!({
                        "retry_with": "--exclude-thread <thread-id>",
                        "suggested_next_commands": [
                            {
                                "command": "recall",
                                "args": ["<query>", "--exclude-thread", "<thread-id>"]
                            }
                        ]
                    }),
                ),
                None,
            ));
        };
        exclude_threads.push(current);
    }
    Ok(exclude_threads)
}

fn emit_success_with_read_meta<T: Serialize>(
    command: &str,
    json_mode: bool,
    data: T,
    read_meta: index::ReadMeta,
    paths: &ResolvedPaths,
) {
    if json_mode {
        let mut meta = Meta::basic(Some(read_meta.auto_sync));
        if read_meta.direct_read {
            meta.direct_read = Some(true);
        }
        if let Ok(health) = index::index_health(paths) {
            meta.sync_required = health.sync_required;
            meta.index_last_sync_at = health.index_last_sync_at;
            meta.skipped_file_count = health.skipped_file_count;
            meta.stale_index_possible = Some(health.stale_index_possible);
        }
        let envelope = Envelope::success_with_meta(command, data, meta);
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).expect("envelope serialization must succeed")
        );
    } else {
        emit_text_success(command, data);
    }
}

fn emit_success_with_health<T: Serialize>(
    command: &str,
    json_mode: bool,
    data: T,
    auto_sync: Option<bool>,
    paths: &ResolvedPaths,
) {
    if json_mode {
        let mut meta = Meta::basic(auto_sync);
        if let Ok(health) = index::index_health(paths) {
            meta.sync_required = health.sync_required;
            meta.index_last_sync_at = health.index_last_sync_at;
            meta.skipped_file_count = health.skipped_file_count;
            meta.stale_index_possible = Some(health.stale_index_possible);
        }
        let envelope = Envelope::success_with_meta(command, data, meta);
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).expect("envelope serialization must succeed")
        );
    } else {
        emit_text_success(command, data);
    }
}

fn emit_success<T: Serialize>(command: &str, json_mode: bool, data: T, auto_sync: Option<bool>) {
    if json_mode {
        let envelope = Envelope::success(command, data, auto_sync);
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).expect("envelope serialization must succeed")
        );
    } else {
        emit_text_success(command, data);
    }
}

fn emit_text_success<T: Serialize>(command: &str, data: T) {
    match command {
        "sync" | "doctor" | "index stats" | "debug paths" | "threads read" | "messages read" => {
            println!(
                "{}",
                serde_json::to_string_pretty(&data).expect("text serialization must succeed")
            );
        }
        "projects list" | "projects recent" | "threads list" | "threads search"
        | "messages list" | "messages search" | "messages context" | "events read" | "recall"
        | "threads timeline" => {
            println!(
                "{}",
                serde_json::to_string_pretty(&data).expect("text serialization must succeed")
            );
        }
        "threads resolve" => {
            println!(
                "{}",
                serde_json::to_string_pretty(&data).expect("text serialization must succeed")
            );
        }
        _ => println!(
            "{}",
            serde_json::to_string_pretty(&data).expect("text serialization must succeed")
        ),
    }
}

fn emit_error(command: &str, error: &AppError, json_mode: bool, auto_sync: Option<bool>) -> i32 {
    if json_mode {
        let envelope = Envelope::failure(command, error, auto_sync);
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope)
                .expect("error envelope serialization must succeed")
        );
    } else {
        eprintln!("{error}");
        if error.code().exit_code() == ErrorCode::Ambiguous.exit_code() {
            if let Some(details) = error.body().details {
                eprintln!(
                    "{}",
                    serde_json::to_string_pretty(&details)
                        .expect("error detail serialization must succeed")
                );
            }
        }
    }
    error.exit_code()
}
