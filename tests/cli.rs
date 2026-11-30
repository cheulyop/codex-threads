use assert_cmd::Command;
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const THREAD_ONE: &str = "11111111-1111-4111-8111-111111111111";
const THREAD_TWO: &str = "22222222-2222-4222-8222-222222222222";
const SUBAGENT_THREAD: &str = "33333333-3333-4333-8333-333333333333";
const THREAD_EARLY: &str = "12121212-1212-4121-8121-121212121212";
const THREAD_LATE: &str = "13131313-1313-4131-8131-131313131313";
const THREAD_UNTIMESTAMPED: &str = "14141414-1414-4141-8141-141414141414";
const THREAD_CONTEXT: &str = "15151515-1515-4151-8151-151515151515";

const PROJECT_CODEX_CWD: &str = "/workspace/codex-threads";
const PROJECT_ARCHIVE_CWD: &str = "/workspace/archive";

const PROJECT_CODEX_SLUG: &str = "~2Fworkspace~2Fcodex~2Dthreads";
const PROJECT_IDEAS_SLUG: &str = "~2Fworkspace~2Fideas";
const PROJECT_ARCHIVE_SLUG: &str = "~2Fworkspace~2Farchive";

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex-home")
}

fn copied_fixture_home() -> TempDir {
    let temp = tempfile::tempdir().expect("tempdir");
    copy_dir_all(&fixture_root(), temp.path());
    temp
}

fn copy_dir_all(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create fixture dir");
    for entry in fs::read_dir(from).expect("read fixture dir") {
        let entry = entry.expect("fixture entry");
        let file_type = entry.file_type().expect("fixture type");
        let dest = to.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_all(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).expect("copy fixture file");
        }
    }
}

fn bin(temp: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("codex-threads").expect("cargo bin");
    cmd.env("CODEX_HOME", temp.path());
    cmd
}

fn run_json(temp: &TempDir, args: &[&str]) -> (i32, Value, String) {
    let output = bin(temp).args(args).output().expect("command output");
    let status = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let stderr = String::from_utf8(output.stderr).expect("utf8 stderr");
    let value = serde_json::from_str::<Value>(&stdout).expect("json stdout");
    (status, value, stderr)
}

fn write_session(temp: &TempDir, relative_path: &str, contents: &str) {
    let path = temp.path().join(relative_path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create session parent");
    }
    fs::write(path, contents).expect("write session");
}

fn append_session_index(temp: &TempDir, line: &str) {
    let path = temp.path().join("session_index.jsonl");
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open session index");
    writeln!(file, "{line}").expect("append session index");
}

#[test]
fn root_help_defines_the_archive_retrieval_boundary() {
    let output = Command::cargo_bin("codex-threads")
        .expect("cargo bin")
        .arg("--help")
        .output()
        .expect("help output");
    assert!(output.status.success());

    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let normalized = stdout.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(normalized.contains("Read-only archive retrieval and analysis"));
    assert!(
        normalized.contains("Live task status and lifecycle operations are intentionally outside")
    );
    assert!(!stdout.contains("\n  live"));
}

fn add_same_project_ordering_threads(temp: &TempDir) {
    write_session(
        temp,
        "sessions/2026/04/11/rollout-2026-04-11T09-00-00-12121212-1212-4121-8121-121212121212.jsonl",
        "{\"timestamp\":\"2026-04-11T09:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"12121212-1212-4121-8121-121212121212\",\"timestamp\":\"2026-04-11T09:00:00Z\",\"cwd\":\"/workspace/codex-threads\",\"cli_version\":\"0.120.0\",\"source\":\"cli\"}}\n{\"timestamp\":\"2026-04-11T09:00:01Z\",\"type\":\"turn_context\",\"payload\":{\"turn_id\":\"turn-early\",\"cwd\":\"/workspace/codex-threads\",\"model\":\"gpt-5.4\",\"summary\":\"earliest\"}}\n{\"timestamp\":\"2026-04-11T09:00:02Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"turn_id\":\"turn-early\",\"message\":\"first project question from the codex workspace\",\"images\":[],\"local_images\":[],\"text_elements\":[]}}\n{\"timestamp\":\"2026-04-11T09:00:03Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Earliest reply for the codex workspace.\"}]}}\n",
    );
    write_session(
        temp,
        "sessions/2026/04/11/rollout-2026-04-11T12-30-00-13131313-1313-4131-8131-131313131313.jsonl",
        "{\"timestamp\":\"2026-04-11T12:30:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"13131313-1313-4131-8131-131313131313\",\"timestamp\":\"2026-04-11T12:30:00Z\",\"cwd\":\"/workspace/codex-threads\",\"cli_version\":\"0.120.0\",\"source\":\"cli\"}}\n{\"timestamp\":\"2026-04-11T12:30:01Z\",\"type\":\"turn_context\",\"payload\":{\"turn_id\":\"turn-late\",\"cwd\":\"/workspace/codex-threads\",\"model\":\"gpt-5.4\",\"summary\":\"latest\"}}\n{\"timestamp\":\"2026-04-11T12:30:02Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"turn_id\":\"turn-late\",\"message\":\"last project question from the codex workspace\",\"images\":[],\"local_images\":[],\"text_elements\":[]}}\n{\"timestamp\":\"2026-04-11T12:30:03Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Latest reply for the codex workspace.\"}]}}\n",
    );
    append_session_index(
        temp,
        "{\"id\":\"12121212-1212-4121-8121-121212121212\",\"thread_name\":\"Earliest codex thread\",\"updated_at\":\"2026-04-11T09:00:04Z\"}",
    );
    append_session_index(
        temp,
        "{\"id\":\"13131313-1313-4131-8131-131313131313\",\"thread_name\":\"Latest codex thread\",\"updated_at\":\"2026-04-11T12:30:04Z\"}",
    );
}

fn add_same_project_untimestamped_thread(temp: &TempDir) {
    write_session(
        temp,
        "sessions/2026/04/11/rollout-2026-04-11T13-30-00-14141414-1414-4141-8141-141414141414.jsonl",
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"14141414-1414-4141-8141-141414141414\",\"cwd\":\"/workspace/codex-threads\",\"cli_version\":\"0.120.0\",\"source\":\"cli\"}}\n{\"type\":\"turn_context\",\"payload\":{\"turn_id\":\"turn-untimed\",\"cwd\":\"/workspace/codex-threads\",\"model\":\"gpt-5.4\",\"summary\":\"untimestamped\"}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"turn_id\":\"turn-untimed\",\"message\":\"untimestamped project question from the codex workspace\",\"images\":[],\"local_images\":[],\"text_elements\":[]}}\n{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Untimestamped reply for the codex workspace.\"}]}}\n",
    );
}

fn add_context_thread(temp: &TempDir) {
    write_session(
        temp,
        "sessions/2026/04/11/rollout-2026-04-11T14-00-00-15151515-1515-4151-8151-151515151515.jsonl",
        "{\"timestamp\":\"2026-04-11T14:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"15151515-1515-4151-8151-151515151515\",\"timestamp\":\"2026-04-11T14:00:00Z\",\"cwd\":\"/workspace/codex-threads\",\"cli_version\":\"0.120.0\",\"source\":\"cli\"}}\n{\"timestamp\":\"2026-04-11T14:00:01Z\",\"type\":\"turn_context\",\"payload\":{\"turn_id\":\"turn-context-1\",\"cwd\":\"/workspace/codex-threads\",\"model\":\"gpt-5.4\",\"summary\":\"context turn one\"}}\n{\"timestamp\":\"2026-04-11T14:00:02Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"turn_id\":\"turn-context-1\",\"message\":\"first context question\",\"images\":[],\"local_images\":[],\"text_elements\":[]}}\n{\"timestamp\":\"2026-04-11T14:00:03Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"first context answer\"}]}}\n{\"timestamp\":\"2026-04-11T14:00:04Z\",\"type\":\"turn_context\",\"payload\":{\"turn_id\":\"turn-context-2\",\"cwd\":\"/workspace/codex-threads\",\"model\":\"gpt-5.4\",\"summary\":\"context turn two\"}}\n{\"timestamp\":\"2026-04-11T14:00:05Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"turn_id\":\"turn-context-2\",\"message\":\"second context question\",\"images\":[],\"local_images\":[],\"text_elements\":[]}}\n{\"timestamp\":\"2026-04-11T14:00:06Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"second context answer\"}]}}\n",
    );
    append_session_index(
        temp,
        "{\"id\":\"15151515-1515-4151-8151-151515151515\",\"thread_name\":\"Context window thread\",\"updated_at\":\"2026-04-11T14:00:07Z\"}",
    );
}

#[test]
fn sync_indexes_fixture_archives() {
    let temp = copied_fixture_home();
    let (status, json, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["discovered_files"], 4);
    assert_eq!(json["data"]["skipped_files"], 0);
    assert_eq!(json["data"]["project_count"], 3);
    assert_eq!(json["data"]["thread_count"], 4);
    assert_eq!(json["data"]["message_count"], 9);
    assert_eq!(json["data"]["event_count"], 17);
}

#[test]
fn projects_list_returns_known_projects_in_recency_order() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);
    let (status, json, _stderr) = run_json(&temp, &["--json", "projects", "list"]);
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["project_slug"], PROJECT_IDEAS_SLUG);
    assert_eq!(items[1]["project_slug"], PROJECT_CODEX_SLUG);
    assert_eq!(items[2]["project_slug"], PROJECT_ARCHIVE_SLUG);
    assert_eq!(items[2]["project_cwd"], PROJECT_ARCHIVE_CWD);
    assert_eq!(items[2]["thread_count"], 1);
}

#[test]
fn threads_list_project_filter_orders_chronologically() {
    let temp = copied_fixture_home();
    add_same_project_ordering_threads(&temp);
    add_same_project_untimestamped_thread(&temp);
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "list",
            "--project",
            PROJECT_CODEX_SLUG,
            "--order",
            "asc",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["data"]["order"], "asc");
    let items = json["data"]["items"].as_array().expect("items array");
    let thread_ids = items
        .iter()
        .map(|item| item["thread_id"].as_str().expect("thread id"))
        .collect::<Vec<_>>();
    assert_eq!(
        thread_ids,
        vec![THREAD_EARLY, THREAD_ONE, THREAD_LATE, THREAD_UNTIMESTAMPED]
    );

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "list",
            "--project",
            PROJECT_CODEX_SLUG,
            "--order",
            "desc",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["data"]["order"], "desc");
    let items = json["data"]["items"].as_array().expect("items array");
    let thread_ids = items
        .iter()
        .map(|item| item["thread_id"].as_str().expect("thread id"))
        .collect::<Vec<_>>();
    assert_eq!(
        thread_ids,
        vec![THREAD_LATE, THREAD_ONE, THREAD_EARLY, THREAD_UNTIMESTAMPED]
    );
    assert!(
        items
            .iter()
            .all(|item| item["thread_id"] != SUBAGENT_THREAD && item["default_scope"] == true)
    );
}

#[test]
fn messages_list_project_filter_supports_first_and_last_user_queries() {
    let temp = copied_fixture_home();
    add_same_project_ordering_threads(&temp);
    add_same_project_untimestamped_thread(&temp);
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--project",
            PROJECT_CODEX_CWD,
            "--role",
            "user",
            "--order",
            "asc",
            "--limit",
            "1",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["data"]["order"], "asc");
    assert_eq!(json["data"]["role"], "user");
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["thread_id"], THREAD_EARLY);
    assert_eq!(
        items[0]["text"],
        "first project question from the codex workspace"
    );

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--project",
            PROJECT_CODEX_CWD,
            "--role",
            "user",
            "--order",
            "desc",
            "--limit",
            "1",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["data"]["order"], "desc");
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["thread_id"], THREAD_LATE);
    assert_eq!(
        items[0]["text"],
        "last project question from the codex workspace"
    );

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--project",
            PROJECT_CODEX_CWD,
            "--role",
            "user",
            "--order",
            "asc",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    let thread_ids = items
        .iter()
        .map(|item| item["thread_id"].as_str().expect("thread id"))
        .collect::<Vec<_>>();
    assert_eq!(
        thread_ids,
        vec![THREAD_EARLY, THREAD_ONE, THREAD_LATE, THREAD_UNTIMESTAMPED]
    );
}

#[test]
fn messages_list_excludes_subagent_messages_and_accepts_slug_filters() {
    let temp = copied_fixture_home();
    add_same_project_ordering_threads(&temp);
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--project",
            PROJECT_CODEX_SLUG,
            "--order",
            "asc",
            "--limit",
            "20",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .all(|item| item["project_slug"] == PROJECT_CODEX_SLUG)
    );
    assert!(
        items
            .iter()
            .all(|item| item["thread_id"] != SUBAGENT_THREAD)
    );
}

#[test]
fn threads_search_lazy_sync_filters_out_subagents() {
    let temp = copied_fixture_home();
    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "build a CLI",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["ok"], true);
    assert_eq!(json["meta"]["auto_sync_performed"], true);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["thread_id"], THREAD_ONE);
    assert_eq!(items[0]["project_slug"], PROJECT_CODEX_SLUG);
}

#[test]
fn threads_search_project_filter_accepts_slug_and_full_cwd() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "tweet idea",
            "--project",
            PROJECT_IDEAS_SLUG,
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["thread_id"], THREAD_TWO);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "build a CLI",
            "--project",
            PROJECT_CODEX_CWD,
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["thread_id"], THREAD_ONE);
}

#[test]
fn threads_search_project_filter_reports_ambiguous_and_unknown_queries() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "tweet idea",
            "--project",
            "workspace",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 6);
    let candidates = json["error"]["details"]["candidates"]
        .as_array()
        .expect("candidate array");
    assert_eq!(candidates[0], PROJECT_ARCHIVE_SLUG);
    assert_eq!(candidates[1], PROJECT_CODEX_SLUG);
    assert_eq!(candidates[2], PROJECT_IDEAS_SLUG);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "tweet idea",
            "--project",
            "does-not-exist",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 5);
    assert_eq!(json["error"]["code"], "not_found");
}

#[test]
fn threads_resolve_reports_ambiguity() {
    let temp = copied_fixture_home();
    let (status, json, _stderr) = run_json(&temp, &["--json", "threads", "resolve", "tweet idea"]);
    assert_eq!(status, 6);
    assert_eq!(json["error"]["code"], "ambiguous");
    let candidates = json["error"]["details"]["candidates"]
        .as_array()
        .expect("candidate array");
    assert_eq!(candidates.len(), 2);
    assert!(
        candidates
            .iter()
            .all(|candidate| candidate["thread_id"].is_string())
    );
    assert!(
        candidates
            .iter()
            .all(|candidate| candidate["title"] == "Tweet idea")
    );
}

#[test]
fn threads_read_returns_exact_thread() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);
    let (status, json, _stderr) = run_json(&temp, &["--json", "threads", "read", THREAD_ONE]);
    assert_eq!(status, 0);
    assert_eq!(json["data"]["thread"]["thread_id"], THREAD_ONE);
    assert_eq!(json["data"]["thread"]["title"], "Design codex-threads CLI");
    assert_eq!(json["data"]["thread"]["has_subagents"], true);
    assert_eq!(json["data"]["thread"]["project_slug"], PROJECT_CODEX_SLUG);
    assert_eq!(json["data"]["thread"]["project_cwd"], PROJECT_CODEX_CWD);
    assert_eq!(json["data"]["thread"]["cwd"], PROJECT_CODEX_CWD);
}

#[test]
fn messages_search_and_read_return_normalized_messages() {
    let temp = copied_fixture_home();
    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "search",
            "archive format",
            "--limit",
            "5",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    let message_id = items[0]["message_id"].as_str().expect("message id");
    assert!(message_id.starts_with(THREAD_ONE));

    let (read_status, read_json, _stderr) =
        run_json(&temp, &["--json", "messages", "read", message_id]);
    assert_eq!(read_status, 0);
    assert_eq!(read_json["data"]["message"]["role"], "assistant");
    assert_eq!(
        read_json["data"]["message"]["project_slug"],
        PROJECT_CODEX_SLUG
    );
    assert!(
        read_json["data"]["message"]["text"]
            .as_str()
            .expect("message text")
            .contains("inspect the archive format")
    );
}

#[test]
fn messages_search_project_filter_excludes_other_projects() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "search",
            "tweet",
            "--project",
            PROJECT_IDEAS_SLUG,
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .all(|item| item["thread_id"] == THREAD_TWO
                && item["project_slug"] == PROJECT_IDEAS_SLUG)
    );

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "search",
            "tweet",
            "--project",
            PROJECT_CODEX_SLUG,
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert!(items.is_empty());
}

#[test]
fn events_read_returns_payloads_and_limit() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);
    let (status, json, _stderr) = run_json(
        &temp,
        &["--json", "events", "read", THREAD_ONE, "--limit", "3"],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["payload"]["id"], THREAD_ONE);
}

#[test]
fn index_stats_and_debug_paths_are_available() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);
    let (stats_status, stats_json, _stderr) = run_json(&temp, &["--json", "index", "stats"]);
    assert_eq!(stats_status, 0);
    assert_eq!(stats_json["meta"]["auto_sync_performed"], false);
    assert_eq!(stats_json["data"]["source_file_count"], 4);
    assert_eq!(stats_json["data"]["skipped_file_count"], 0);
    assert_eq!(stats_json["data"]["project_count"], 3);
    assert_eq!(stats_json["data"]["thread_count"], 4);

    let (debug_status, debug_json, _stderr) = run_json(&temp, &["--json", "debug", "paths"]);
    assert_eq!(debug_status, 0);
    assert_eq!(debug_json["data"]["sessions_root_exists"], true);
    assert_eq!(debug_json["data"]["index_exists"], true);
}

#[test]
fn malformed_jsonl_is_skipped_and_sync_still_succeeds() {
    let temp = copied_fixture_home();
    let broken = temp
        .path()
        .join("sessions/2026/04/11/rollout-2026-04-11T13-00-00-55555555-5555-4555-8555-555555555555.jsonl");
    fs::write(
        broken,
        "{\"timestamp\":\"2026-04-11T13:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"55555555-5555-4555-8555-555555555555\",\"source\":\"cli\"}}\nnot-json\n",
    )
    .expect("write broken fixture");

    let (status, json, _stderr) = run_json(&temp, &["--json", "sync", "--rebuild"]);
    assert_eq!(status, 0);
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["discovered_files"], 5);
    assert_eq!(json["data"]["skipped_files"], 1);
    assert_eq!(json["data"]["thread_count"], 4);

    let (doctor_status, doctor_json, _stderr) = run_json(&temp, &["--json", "doctor"]);
    assert_eq!(doctor_status, 0);
    assert_eq!(doctor_json["data"]["index"]["source_file_count"], 5);
    assert_eq!(doctor_json["data"]["index"]["skipped_file_count"], 1);
    assert!(
        doctor_json["data"]["issues"]
            .as_array()
            .expect("issues array")
            .iter()
            .any(|issue| issue.as_str().unwrap_or("").contains("skipped"))
    );
}

#[test]
fn malformed_session_index_is_ignored_as_enrichment_only() {
    let temp = copied_fixture_home();
    let session_index = temp.path().join("session_index.jsonl");
    fs::write(
        &session_index,
        format!(
            "{}\nnot-json\n",
            fs::read_to_string(&session_index).expect("read session index")
        ),
    )
    .expect("write malformed session index");

    let (status, json, stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "build a CLI",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["ok"], true);
    assert!(stderr.contains("ignoring malformed session_index.jsonl line"));
}

#[test]
fn exact_reads_return_not_found_with_stable_exit_code() {
    let temp = copied_fixture_home();
    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "read",
            "99999999-9999-4999-8999-999999999999",
        ],
    );
    assert_eq!(status, 5);
    assert_eq!(json["error"]["code"], "not_found");
}

#[test]
fn search_results_do_not_include_subagent_thread() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);
    let (status, json, _stderr) = run_json(
        &temp,
        &["--json", "threads", "search", "review", "--limit", "10"],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert!(
        items
            .iter()
            .all(|item| item["thread_id"] != SUBAGENT_THREAD)
    );
}

#[test]
fn subagent_exact_reads_do_not_include_parent_turn_content() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);
    let (thread_status, thread_json, _stderr) =
        run_json(&temp, &["--json", "threads", "read", SUBAGENT_THREAD]);
    assert_eq!(thread_status, 0);
    assert_eq!(thread_json["data"]["thread"]["message_count"], 2);
    assert_eq!(thread_json["data"]["thread"]["event_count"], 4);

    let (events_status, events_json, _stderr) = run_json(
        &temp,
        &["--json", "events", "read", SUBAGENT_THREAD, "--limit", "10"],
    );
    assert_eq!(events_status, 0);
    let payloads = events_json["data"]["items"]
        .as_array()
        .expect("event array");
    assert!(payloads.iter().all(|item| {
        !item["payload"]
            .to_string()
            .contains("must not leak into subagent reads")
    }));
}

#[test]
fn explicit_sync_then_search_is_not_stale() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);
    let (status, json, _stderr) = run_json(
        &temp,
        &["--json", "threads", "search", "tweet idea", "--limit", "10"],
    );
    assert_eq!(status, 0);
    assert_eq!(json["meta"]["auto_sync_performed"], false);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 2);
    assert!(items.iter().any(|item| item["thread_id"] == THREAD_TWO));
}

#[test]
fn session_meta_missing_cwd_falls_back_to_turn_context_project() {
    let temp = copied_fixture_home();
    let thread_id = "55555555-5555-4555-8555-555555555555";
    write_session(
        &temp,
        "sessions/2026/04/11/rollout-2026-04-11T13-00-00-55555555-5555-4555-8555-555555555555.jsonl",
        "{\"timestamp\":\"2026-04-11T13:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"55555555-5555-4555-8555-555555555555\",\"timestamp\":\"2026-04-11T13:00:00Z\",\"cli_version\":\"0.120.0\",\"source\":\"cli\"}}\n{\"timestamp\":\"2026-04-11T13:00:01Z\",\"type\":\"turn_context\",\"payload\":{\"turn_id\":\"turn-5\",\"cwd\":\"/workspace/fallback-project\",\"model\":\"gpt-5.4\",\"summary\":\"fallback\"}}\n{\"timestamp\":\"2026-04-11T13:00:02Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"turn_id\":\"turn-5\",\"message\":\"fallback project search term\",\"images\":[],\"local_images\":[],\"text_elements\":[]}}\n",
    );
    append_session_index(
        &temp,
        "{\"id\":\"55555555-5555-4555-8555-555555555555\",\"thread_name\":\"Fallback cwd thread\",\"updated_at\":\"2026-04-11T13:00:03Z\"}",
    );

    let (status, json, _stderr) = run_json(&temp, &["--json", "threads", "read", thread_id]);
    assert_eq!(status, 0);
    let thread = &json["data"]["thread"];
    assert_eq!(thread["project_slug"], "~2Fworkspace~2Ffallback~2Dproject");
    assert_eq!(thread["project_cwd"], "/workspace/fallback-project");
    assert_eq!(thread["cwd"], "/workspace/fallback-project");

    let (status, json, _stderr) = run_json(&temp, &["--json", "projects", "list"]);
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert!(
        items
            .iter()
            .any(|item| item["project_slug"] == "~2Fworkspace~2Ffallback~2Dproject")
    );
}

#[test]
fn session_without_any_cwd_stays_searchable_but_absent_from_projects() {
    let temp = copied_fixture_home();
    let thread_id = "66666666-6666-4666-8666-666666666666";
    write_session(
        &temp,
        "sessions/2026/04/11/rollout-2026-04-11T14-00-00-66666666-6666-4666-8666-666666666666.jsonl",
        "{\"timestamp\":\"2026-04-11T14:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"66666666-6666-4666-8666-666666666666\",\"timestamp\":\"2026-04-11T14:00:00Z\",\"cli_version\":\"0.120.0\",\"source\":\"cli\"}}\n{\"timestamp\":\"2026-04-11T14:00:01Z\",\"type\":\"turn_context\",\"payload\":{\"turn_id\":\"turn-6\",\"model\":\"gpt-5.4\",\"summary\":\"no cwd\"}}\n{\"timestamp\":\"2026-04-11T14:00:02Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"turn_id\":\"turn-6\",\"message\":\"no cwd special search term\",\"images\":[],\"local_images\":[],\"text_elements\":[]}}\n",
    );

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "no cwd special search term",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["thread_id"], thread_id);
    assert!(items[0]["project_slug"].is_null());

    let (status, json, _stderr) = run_json(&temp, &["--json", "threads", "read", thread_id]);
    assert_eq!(status, 0);
    let thread = &json["data"]["thread"];
    assert!(thread["project_slug"].is_null());
    assert!(thread["project_cwd"].is_null());
    assert!(thread["cwd"].is_null());

    let (status, json, _stderr) = run_json(&temp, &["--json", "projects", "list"]);
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 3);
}

#[test]
fn distinct_cwds_with_separator_vs_hyphen_get_distinct_project_slugs() {
    let temp = copied_fixture_home();

    write_session(
        &temp,
        "sessions/2026/04/11/rollout-2026-04-11T15-00-00-77777777-7777-4777-8777-777777777777.jsonl",
        "{\"timestamp\":\"2026-04-11T15:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"77777777-7777-4777-8777-777777777777\",\"timestamp\":\"2026-04-11T15:00:00Z\",\"cwd\":\"/workspace/foo-bar\",\"cli_version\":\"0.120.0\",\"source\":\"cli\"}}\n{\"timestamp\":\"2026-04-11T15:00:01Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"turn_id\":\"turn-7\",\"message\":\"slug collision alpha\",\"images\":[],\"local_images\":[],\"text_elements\":[]}}\n",
    );
    write_session(
        &temp,
        "sessions/2026/04/11/rollout-2026-04-11T16-00-00-88888888-8888-4888-8888-888888888888.jsonl",
        "{\"timestamp\":\"2026-04-11T16:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"88888888-8888-4888-8888-888888888888\",\"timestamp\":\"2026-04-11T16:00:00Z\",\"cwd\":\"/workspace/foo/bar\",\"cli_version\":\"0.120.0\",\"source\":\"cli\"}}\n{\"timestamp\":\"2026-04-11T16:00:01Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"turn_id\":\"turn-8\",\"message\":\"slug collision beta\",\"images\":[],\"local_images\":[],\"text_elements\":[]}}\n",
    );

    let (status, json, _stderr) = run_json(&temp, &["--json", "projects", "list"]);
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert!(
        items
            .iter()
            .any(|item| item["project_slug"] == "~2Fworkspace~2Ffoo~2Dbar")
    );
    assert!(
        items
            .iter()
            .any(|item| item["project_slug"] == "~2Fworkspace~2Ffoo~2Fbar")
    );

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "slug collision",
            "--project",
            "~2Fworkspace~2Ffoo~2Dbar",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0]["thread_id"],
        "77777777-7777-4777-8777-777777777777"
    );
}

#[test]
fn schema_version_mismatch_triggers_auto_rebuild() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);

    let index_path = temp.path().join("codex-threads/index.sqlite");
    let conn = Connection::open(index_path).expect("open sqlite");
    conn.execute("DELETE FROM state WHERE key = 'schema_version'", [])
        .expect("delete schema version");

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "build a CLI",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["meta"]["auto_sync_performed"], true);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items[0]["thread_id"], THREAD_ONE);
}

#[test]
fn search_uses_existing_index_when_auto_sync_writer_is_locked() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);

    let session_index = temp.path().join("session_index.jsonl");
    let session_index_contents = fs::read_to_string(&session_index).expect("read session index");
    fs::write(&session_index, session_index_contents).expect("touch session index");

    let index_path = temp.path().join("codex-threads/index.sqlite");
    let conn = Connection::open(index_path).expect("open sqlite");
    conn.execute_batch("PRAGMA journal_mode = WAL; BEGIN IMMEDIATE;")
        .expect("lock sqlite writer");

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "build a CLI",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["ok"], true);
    assert_eq!(json["meta"]["auto_sync_performed"], false);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["thread_id"], THREAD_ONE);

    conn.execute_batch("ROLLBACK;").expect("unlock sqlite");
}

#[test]
fn doctor_reports_archive_health_before_and_after_sync() {
    let temp = copied_fixture_home();

    let (status, json, _stderr) = run_json(&temp, &["--json", "doctor"]);
    assert_eq!(status, 0);
    assert_eq!(json["data"]["sessions_root_exists"], true);
    assert_eq!(json["data"]["archived_root_exists"], true);
    assert_eq!(json["data"]["index_exists"], false);
    assert_eq!(json["data"]["archive"]["ok"], true);
    assert_eq!(json["data"]["archive"]["discovered_files"], 4);
    assert_eq!(json["data"]["sync"]["required"], true);

    let _ = run_json(&temp, &["--json", "sync"]);
    let (status, json, _stderr) = run_json(&temp, &["--json", "doctor"]);
    assert_eq!(status, 0);
    assert_eq!(json["data"]["index_exists"], true);
    assert_eq!(json["data"]["index"]["openable"], true);
    assert_eq!(json["data"]["index"]["schema_current"], true);
    assert_eq!(json["data"]["index"]["source_file_count"], 4);
    assert_eq!(json["data"]["index"]["skipped_file_count"], 0);
    assert_eq!(json["data"]["index"]["thread_count"], 4);
    assert_eq!(json["data"]["sync"]["required"], false);
}

#[test]
fn doctor_surfaces_sync_progress_state() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);

    let index_path = temp.path().join("codex-threads/index.sqlite");
    let conn = Connection::open(index_path).expect("open sqlite");
    conn.execute(
        "INSERT INTO state(key, value) VALUES('sync_progress', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [r#"{"status":"in_progress","phase":"indexing","started_at":"2026-04-11T10:00:00Z","updated_at":"2026-04-11T10:05:00Z","rebuilt":true,"discovered_files":4,"removed_files":0,"updated_files":4,"processed_removed_files":0,"processed_updated_files":2,"current_path":"/workspace/codex-threads/session.jsonl","last_error":null}"#],
    )
    .expect("insert sync progress");

    let (status, json, _stderr) = run_json(&temp, &["--json", "doctor"]);
    assert_eq!(status, 0);
    assert_eq!(json["data"]["sync"]["required"], true);
    assert_eq!(json["data"]["sync"]["progress"]["status"], "in_progress");
    assert_eq!(json["data"]["sync"]["progress"]["phase"], "indexing");
    assert_eq!(json["data"]["sync"]["progress"]["updated_files"], 4);
    assert_eq!(
        json["data"]["sync"]["progress"]["processed_updated_files"],
        2
    );
    assert_eq!(json["data"]["sync"]["progress"]["percent_complete"], 50.0);
}

#[test]
fn projects_recent_returns_latest_threads_for_one_project() {
    let temp = copied_fixture_home();
    add_same_project_ordering_threads(&temp);
    add_same_project_untimestamped_thread(&temp);
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "projects",
            "recent",
            "--project",
            PROJECT_CODEX_CWD,
            "--limit",
            "4",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["data"]["project"]["project_slug"], PROJECT_CODEX_SLUG);
    assert_eq!(json["data"]["project"]["project_cwd"], PROJECT_CODEX_CWD);
    let items = json["data"]["items"].as_array().expect("items array");
    let thread_ids = items
        .iter()
        .map(|item| item["thread_id"].as_str().expect("thread id"))
        .collect::<Vec<_>>();
    assert_eq!(
        thread_ids,
        vec![THREAD_LATE, THREAD_ONE, THREAD_EARLY, THREAD_UNTIMESTAMPED]
    );
}

#[test]
fn messages_context_returns_anchor_with_neighbors() {
    let temp = copied_fixture_home();
    add_context_thread(&temp);
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "context",
            &format!("{THREAD_CONTEXT}:m:2"),
            "--before",
            "1",
            "--after",
            "2",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["data"]["thread"]["thread_id"], THREAD_CONTEXT);
    assert_eq!(
        json["data"]["anchor"]["message_id"],
        format!("{THREAD_CONTEXT}:m:2")
    );
    assert_eq!(json["data"]["anchor"]["text"], "first context answer");
    let before = json["data"]["before"].as_array().expect("before array");
    let after = json["data"]["after"].as_array().expect("after array");
    assert_eq!(before.len(), 1);
    assert_eq!(after.len(), 2);
    assert_eq!(before[0]["message_id"], format!("{THREAD_CONTEXT}:m:1"));
    assert_eq!(before[0]["text"], "first context question");
    assert_eq!(after[0]["message_id"], format!("{THREAD_CONTEXT}:m:3"));
    assert_eq!(after[0]["text"], "second context question");
    assert_eq!(after[1]["message_id"], format!("{THREAD_CONTEXT}:m:4"));
    assert_eq!(after[1]["text"], "second context answer");
}

#[test]
fn thread_and_message_references_accept_codex_uris_and_rollout_paths() {
    let temp = copied_fixture_home();
    add_context_thread(&temp);
    let _ = run_json(&temp, &["--json", "sync"]);

    let thread_uri = format!("codex://threads/{THREAD_ONE}");
    let (status, json, _stderr) = run_json(&temp, &["--json", "threads", "read", &thread_uri]);
    assert_eq!(status, 0);
    assert_eq!(json["data"]["thread"]["thread_id"], THREAD_ONE);

    let rollout_path = format!("/tmp/rollout-2026-04-11T10-00-00-{THREAD_ONE}.jsonl");
    let (status, json, _stderr) = run_json(
        &temp,
        &["--json", "events", "read", &rollout_path, "--limit", "1"],
    );
    assert_eq!(status, 0);
    assert_eq!(json["data"]["items"][0]["thread_id"], THREAD_ONE);

    let message_uri = format!("codex://threads/{THREAD_CONTEXT}:m:2");
    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "context",
            &message_uri,
            "--before",
            "1",
            "--after",
            "1",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(
        json["data"]["anchor"]["message_id"],
        format!("{THREAD_CONTEXT}:m:2")
    );
}

#[test]
fn messages_list_can_filter_by_exact_thread() {
    let temp = copied_fixture_home();
    add_context_thread(&temp);
    let _ = run_json(&temp, &["--json", "sync"]);

    let thread_uri = format!("codex://threads/{THREAD_CONTEXT}");
    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--thread",
            &thread_uri,
            "--order",
            "asc",
            "--limit",
            "10",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items array");
    assert_eq!(items.len(), 4);
    assert!(items.iter().all(|item| item["thread_id"] == THREAD_CONTEXT));
}

#[test]
fn recall_groups_multiple_message_hits_by_thread_and_returns_agent_context() {
    let temp = copied_fixture_home();
    add_context_thread(&temp);
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "recall",
            "context question",
            "--project",
            PROJECT_CODEX_CWD,
            "--limit-threads",
            "5",
            "--context-window",
            "1",
            "--include",
            "events-summary,text",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["meta"]["sync_required"], false);
    let candidates = json["data"]["candidates"].as_array().expect("candidates");
    let candidate = candidates
        .iter()
        .find(|candidate| candidate["thread"]["thread_id"] == THREAD_CONTEXT)
        .expect("context thread candidate");
    let matched = candidate["matched_messages"].as_array().expect("matched");
    assert_eq!(matched.len(), 2);
    assert_eq!(candidate["context_windows"].as_array().unwrap().len(), 2);
    assert!(candidate["score"].as_f64().unwrap() > 0.0);
    assert_eq!(
        candidate["suggested_next_commands"][0]["command"],
        "threads read"
    );
}

#[test]
fn recall_can_exclude_current_or_explicit_threads() {
    let temp = copied_fixture_home();
    add_context_thread(&temp);
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "recall",
            "context question",
            "--project",
            PROJECT_CODEX_CWD,
            "--limit-threads",
            "5",
            "--exclude-thread",
            &format!("codex://threads/{THREAD_CONTEXT}"),
        ],
    );
    assert_eq!(status, 0);
    let candidates = json["data"]["candidates"].as_array().expect("candidates");
    assert!(
        candidates
            .iter()
            .all(|candidate| { candidate["thread"]["thread_id"] != THREAD_CONTEXT })
    );

    let output = bin(&temp)
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CODEX_SESSION_ID")
        .args(["--json", "recall", "context", "--exclude-current"])
        .output()
        .expect("exclude-current output");
    let status = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let json = serde_json::from_str::<Value>(&stdout).expect("json stdout");
    assert_eq!(status, 2);
    assert_eq!(json["error"]["code"], "usage_error");
    assert_eq!(
        json["error"]["details"]["retry_with"],
        "--exclude-thread <thread-id>"
    );

    let output = bin(&temp)
        .env("CODEX_THREAD_ID", THREAD_CONTEXT)
        .args([
            "--json",
            "recall",
            "context question",
            "--project",
            PROJECT_CODEX_CWD,
            "--exclude-current",
        ])
        .output()
        .expect("exclude-current with env output");
    let status = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let json = serde_json::from_str::<Value>(&stdout).expect("json stdout");
    assert_eq!(status, 0);
    let candidates = json["data"]["candidates"].as_array().expect("candidates");
    assert!(
        candidates
            .iter()
            .all(|candidate| candidate["thread"]["thread_id"] != THREAD_CONTEXT)
    );
}

#[test]
fn rich_message_search_includes_thread_context_text_and_tool_summaries() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "search",
            "archive format",
            "--limit",
            "5",
            "--include",
            "thread,context,text,events-summary",
        ],
    );
    assert_eq!(status, 0);
    let items = json["data"]["items"].as_array().expect("items");
    let hit = &items[0];
    assert_eq!(hit["thread_title"], "Design codex-threads CLI");
    assert_eq!(hit["project_cwd"], PROJECT_CODEX_CWD);
    assert!(hit["text"].as_str().unwrap().contains("archive format"));
    assert!(hit["context"]["anchor"]["message_id"].is_string());
    assert!(
        hit["events_summary"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "function_call")
    );
}

#[test]
fn timeline_returns_turn_groups_and_tool_call_summaries() {
    let temp = copied_fixture_home();
    let _ = run_json(&temp, &["--json", "sync"]);

    let (status, json, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "timeline",
            THREAD_ONE,
            "--around",
            &format!("{THREAD_ONE}:m:1"),
            "--window",
            "2",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(json["data"]["thread"]["thread_id"], THREAD_ONE);
    let groups = json["data"]["groups"].as_array().expect("groups");
    assert!(!groups.is_empty());
    assert!(
        json["data"]["events_summary"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "function_call" && item["command"] == "codex --help")
    );
}

#[test]
fn ambiguous_errors_include_agent_action_fields() {
    let temp = copied_fixture_home();
    let (status, json, _stderr) = run_json(&temp, &["--json", "threads", "resolve", "tweet idea"]);
    assert_eq!(status, 6);
    assert_eq!(json["error"]["code"], "ambiguous");
    assert!(json["error"]["details"]["candidate_ids"].is_array());
    assert_eq!(
        json["error"]["details"]["retry_with"],
        "threads read <thread-id>"
    );
    assert!(json["error"]["details"]["suggested_next_commands"].is_array());
}

#[test]
fn paginated_segments_reconstruct_canonical_chain_and_expose_branches() {
    let temp = copied_fixture_home();
    let main_id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let seg_parent = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    let seg_leaf = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

    // Abandoned root segment (interrupted)
    write_session(
        &temp,
        &format!("sessions/2026/11/26/rollout-2026-11-26T18-14-03-{main_id}.jsonl"),
        &format!(
            "{{\"timestamp\":\"2026-11-26T09:14:03Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{main_id}\",\"forked_from_id\":\"{THREAD_ONE}\",\"forked_from_ordinal_exclusive\":9268,\"history_mode\":\"paginated\",\"history_base\":{{\"thread_id\":\"{THREAD_ONE}\",\"end_ordinal_exclusive\":9268,\"end_byte_offset\":100}},\"timestamp\":\"2026-11-26T09:14:03Z\",\"cwd\":\"/workspace/paginated\",\"cli_version\":\"0.171.0-alpha.13.2\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-26T09:14:04Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"turn_aborted\",\"reason\":\"interrupted\"}}}}\n"
        ),
    );

    // Active chain parent segment: first turn kept, second turn truncated by child end_byte_offset
    let parent_kept = format!(
        "{{\"timestamp\":\"2026-11-26T09:17:36Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{main_id}\",\"forked_from_id\":\"{THREAD_ONE}\",\"forked_from_ordinal_exclusive\":9227,\"history_mode\":\"paginated\",\"history_base\":{{\"thread_id\":\"{THREAD_ONE}\",\"end_ordinal_exclusive\":9227,\"end_byte_offset\":100}},\"timestamp\":\"2026-11-26T09:17:36Z\",\"cwd\":\"/workspace/paginated\",\"cli_version\":\"0.171.0-alpha.13.2\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-26T09:17:37Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"turn-p1\",\"cwd\":\"/workspace/paginated\"}}}}\n{{\"timestamp\":\"2026-11-26T09:17:38Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"first canonical question\"}}]}}}}\n{{\"timestamp\":\"2026-11-26T09:17:39Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"first canonical answer\"}}]}}}}\n"
    );
    let cutoff = parent_kept.len();
    let parent_abandoned_tail = "{\"timestamp\":\"2026-11-26T10:09:03Z\",\"type\":\"turn_context\",\"payload\":{\"turn_id\":\"turn-abandoned\",\"cwd\":\"/workspace/paginated\"}}\n{\"timestamp\":\"2026-11-26T10:09:04Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"abandoned typo question that was rewound\"}]}}\n";
    write_session(
        &temp,
        &format!("sessions/2026/11/26/rollout-2026-11-26T18-17-36-{main_id}_{seg_parent}.jsonl"),
        &format!("{parent_kept}{parent_abandoned_tail}"),
    );

    // Active leaf segment continuing from parent_kept cutoff
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_session(
        &temp,
        &format!("sessions/2026/11/27/rollout-2026-11-27T00-31-29-{main_id}_{seg_leaf}.jsonl"),
        &format!(
            "{{\"timestamp\":\"2026-11-27T00:31:29Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{main_id}\",\"forked_from_id\":\"{THREAD_ONE}\",\"forked_from_ordinal_exclusive\":9227,\"history_mode\":\"paginated\",\"history_base\":{{\"thread_id\":\"{seg_parent}\",\"end_ordinal_exclusive\":4,\"end_byte_offset\":{cutoff}}},\"timestamp\":\"2026-11-27T00:31:29Z\",\"cwd\":\"/workspace/paginated\",\"cli_version\":\"0.171.0-alpha.13.2\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-27T00:31:30Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"turn-p2\",\"cwd\":\"/workspace/paginated\"}}}}\n{{\"timestamp\":\"2026-11-27T00:31:31Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"edited follow-up question\"}}]}}}}\n{{\"timestamp\":\"2026-11-27T00:31:35Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"edited follow-up answer referencing /workspace/paginated/report.md\"}}]}}}}\n{{\"timestamp\":\"2026-11-27T00:31:36Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\"}}}}\n"
        ),
    );

    let (status, sync_json, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);
    // 4 original fixture threads + 1 logical paginated thread = 5 threads (not 7!)
    assert_eq!(sync_json["data"]["thread_count"], 5);

    let (status, read_json, _stderr) = run_json(&temp, &["--json", "threads", "read", main_id]);
    assert_eq!(status, 0);
    assert_eq!(read_json["data"]["thread"]["thread_id"], main_id);
    assert_eq!(read_json["data"]["thread"]["segment_count"], 3);
    assert_eq!(read_json["data"]["thread"]["abandoned_branch_count"], 1);
    assert_eq!(read_json["data"]["thread"]["active_segment_id"], seg_leaf);
    assert_eq!(read_json["data"]["thread"]["forked_from_id"], THREAD_ONE);
    assert_eq!(
        read_json["data"]["thread"]["forked_from_ordinal_exclusive"],
        9227
    );
    assert_eq!(read_json["data"]["thread"]["last_status"], "task_complete");

    // Reading by segment ID resolves to the logical thread
    let (status, seg_read, _stderr) = run_json(&temp, &["--json", "threads", "read", seg_leaf]);
    assert_eq!(status, 0);
    assert_eq!(seg_read["data"]["thread"]["thread_id"], main_id);

    // Canonical messages include parent pre-cutoff + leaf, and EXCLUDE abandoned tail
    let (status, msgs_json, _stderr) = run_json(
        &temp,
        &[
            "--json", "messages", "list", "--thread", main_id, "--order", "asc", "--limit", "20",
        ],
    );
    assert_eq!(status, 0);
    let items = msgs_json["data"]["items"].as_array().expect("items");
    assert_eq!(items.len(), 4);
    assert_eq!(items[0]["text"], "first canonical question");
    assert_eq!(items[1]["text"], "first canonical answer");
    assert_eq!(items[2]["text"], "edited follow-up question");
    assert!(
        items
            .iter()
            .all(|item| !item["text"].as_str().unwrap().contains("abandoned typo"))
    );

    // Branches view shows active chain (2) and abandoned segments (1)
    let (status, branches_json, _stderr) =
        run_json(&temp, &["--json", "threads", "branches", main_id]);
    assert_eq!(status, 0);
    assert_eq!(
        branches_json["data"]["active_chain"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        branches_json["data"]["abandoned_segments"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Events read spans across both active segment files cleanly
    let (status, events_json, _stderr) = run_json(
        &temp,
        &["--json", "events", "read", main_id, "--limit", "50"],
    );
    assert_eq!(status, 0);
    assert_eq!(events_json["data"]["items"].as_array().unwrap().len(), 9);
}

#[test]
fn modern_response_item_phase_annotations_and_compaction() {
    let temp = copied_fixture_home();
    let tid = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T10-00-00-{tid}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{tid}\",\"timestamp\":\"2026-11-28T10:00:00Z\",\"cwd\":\"/workspace/modern\",\"cli_version\":\"0.171.0-alpha.13.2\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"# AGENTS.md instructions for /workspace/modern\\nsecret boilerplate\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"<environment_context><cwd>/workspace/modern</cwd></environment_context>\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:03Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"turn-m1\",\"cwd\":\"/workspace/modern\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:04Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"check compaction handling\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:05Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"commentary\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Scanning compaction records now.\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:06Z\",\"type\":\"compacted\",\"payload\":{{\"message\":\"\",\"window_number\":5,\"window_id\":\"win-5\",\"previous_window_id\":\"win-4\",\"replacement_history\":[{{\"type\":\"message\",\"role\":\"user\"}},{{\"type\":\"compaction\",\"encrypted_content\":\"abc\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:07Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Compaction preserves raw events and appends a compacted snapshot in /workspace/modern/out.md.\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:01:00Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"turn-m2\",\"cwd\":\"/workspace/modern\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:01:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"# Response annotations:\\n<response-annotations>\\n[{{\\\"id\\\":\\\"ann-1\\\",\\\"text\\\":\\\"snapshot\\\",\\\"annotation\\\":\\\"What about equivalence testing?\\\"}}]\\n</response-annotations>\\n\\n## My request:\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:01:05Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\":codex-annotation{{index=\\\"1\\\" id=\\\"ann-1\\\"}} Use a non-inferiority margin before scaling.\\n<oai-mem-citation>note</oai-mem-citation>\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:01:06Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\"}}}}\n"
            ),
            tid = tid
        ),
    );

    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    // System-injected user messages excluded; annotations cleanly extracted
    let (status, msgs, _stderr) = run_json(
        &temp,
        &[
            "--json", "messages", "list", "--thread", tid, "--order", "asc", "--limit", "20",
        ],
    );
    assert_eq!(status, 0);
    let items = msgs["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 5);
    assert_eq!(items[0]["text"], "check compaction handling");
    assert_eq!(items[1]["phase"], "commentary");
    assert_eq!(items[2]["phase"], "final_answer");
    assert_eq!(items[3]["kind"], "user_annotation");
    assert_eq!(items[3]["text"], "What about equivalence testing?");
    assert_eq!(items[4]["phase"], "final_answer");

    // --phase final_answer filter
    let (status, finals, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--thread",
            tid,
            "--phase",
            "final_answer",
            "--order",
            "asc",
        ],
    );
    assert_eq!(status, 0);
    let final_items = finals["data"]["items"].as_array().unwrap();
    assert_eq!(final_items.len(), 2);
    assert!(final_items.iter().all(|m| m["phase"] == "final_answer"));

    // --phase commentary filter on messages search
    let (status, commentary_hits, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "search",
            "compaction",
            "--phase",
            "commentary",
        ],
    );
    assert_eq!(status, 0);
    let hits = commentary_hits["data"]["items"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["phase"], "commentary");

    // Timeline surfaces compaction boundaries
    let (status, tl, _stderr) = run_json(&temp, &["--json", "threads", "timeline", tid]);
    assert_eq!(status, 0);
    assert_eq!(tl["data"]["thread"]["compaction_count"], 1);
    assert_eq!(tl["data"]["compactions"].as_array().unwrap().len(), 1);
    assert_eq!(tl["data"]["compactions"][0]["window_number"], 5);
    assert_eq!(tl["data"]["compactions"][0]["replacement_history_count"], 2);
}

#[test]
fn threads_overview_summarizes_turns_compactions_and_fork_parent() {
    let temp = copied_fixture_home();
    let tid = "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee";

    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T11-00-00-{tid}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T11:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{tid}\",\"forked_from_id\":\"{parent}\",\"forked_from_ordinal_exclusive\":42,\"timestamp\":\"2026-11-28T11:00:00Z\",\"cwd\":\"/workspace/overview\",\"cli_version\":\"0.171.0-alpha.13.2\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T11:00:01Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"t1\",\"cwd\":\"/workspace/overview\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T11:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"first turn question\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T11:00:03Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"commentary\",\"content\":[{{\"type\":\"output_text\",\"text\":\"working on turn 1\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T11:00:04Z\",\"type\":\"compacted\",\"payload\":{{\"message\":\"\",\"window_number\":2,\"replacement_history\":[{{}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T11:00:05Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Done with turn 1, see /workspace/overview/summary.md\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T11:01:00Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"t2\",\"cwd\":\"/workspace/overview\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T11:01:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"second turn question\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T11:01:05Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Done with turn 2\"}}]}}}}\n"
            ),
            tid = tid,
            parent = THREAD_ONE
        ),
    );

    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    let (status, ov, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "overview",
            tid,
            "--follow-fork",
            "--max-turns",
            "1",
            "--cursor",
            "0",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(ov["data"]["turn_count"], 2);
    assert_eq!(ov["data"]["truncated"], true);
    assert_eq!(ov["data"]["next_cursor"], 1);
    assert_eq!(ov["data"]["parent_thread"]["thread_id"], THREAD_ONE);
    assert_eq!(ov["data"]["parent_thread"]["found"], true);
    assert_eq!(
        ov["data"]["parent_thread"]["title"],
        "Design codex-threads CLI"
    );
    let turns = ov["data"]["turns"].as_array().unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["turn_index"], 1);
    assert_eq!(turns[0]["commentary_count"], 1);
    assert_eq!(turns[0]["compacted_during_turn"], true);
    assert_eq!(
        turns[0]["referenced_paths"][0],
        "/workspace/overview/summary.md"
    );
}

#[test]
fn no_sync_direct_reads_exact_thread_without_creating_index() {
    let temp = copied_fixture_home();
    let index_path = temp.path().join("codex-threads/index.sqlite");
    assert!(!index_path.exists());

    // Exact thread commands work via direct archive parsing with --no-sync
    let (status, ov, _stderr) = run_json(
        &temp,
        &["--json", "--no-sync", "threads", "overview", THREAD_ONE],
    );
    assert_eq!(status, 0);
    assert_eq!(ov["data"]["thread"]["thread_id"], THREAD_ONE);
    assert_eq!(ov["meta"]["direct_read"], true);
    assert_eq!(ov["meta"]["auto_sync_performed"], false);
    assert!(!index_path.exists());

    let (status, rd, _stderr) = run_json(
        &temp,
        &["--json", "--no-sync", "threads", "read", THREAD_ONE],
    );
    assert_eq!(status, 0);
    assert_eq!(rd["meta"]["direct_read"], true);
    assert!(!index_path.exists());

    let (status, msgs, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "messages",
            "list",
            "--thread",
            THREAD_ONE,
            "--order",
            "asc",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(msgs["meta"]["direct_read"], true);
    assert_eq!(msgs["data"]["items"].as_array().unwrap().len(), 3);
    assert!(!index_path.exists());

    let (status, tl, _stderr) = run_json(
        &temp,
        &["--json", "--no-sync", "threads", "timeline", THREAD_ONE],
    );
    assert_eq!(status, 0);
    assert_eq!(tl["meta"]["direct_read"], true);
    assert!(!index_path.exists());

    let (status, ev, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "events",
            "read",
            THREAD_ONE,
            "--limit",
            "5",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(ev["meta"]["direct_read"], true);
    assert_eq!(ev["data"]["items"].as_array().unwrap().len(), 5);
    assert!(!index_path.exists());

    // Index-wide recall without an index returns index_missing cleanly
    let (status, rec, _stderr) = run_json(&temp, &["--json", "--no-sync", "recall", "build a CLI"]);
    assert_eq!(status, 4);
    assert_eq!(rec["error"]["code"], "index_missing");
    assert!(!index_path.exists());
}

#[test]
fn follow_fork_stitches_ancestors_and_detects_side_chats() {
    let temp = copied_fixture_home();
    let parent_id = "1111aaaa-1111-4111-8111-111111111111";
    let side_id = "2222bbbb-2222-4222-8222-222222222222";

    let parent_kept = format!(
        concat!(
            "{{\"timestamp\":\"2026-11-20T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{parent}\",\"timestamp\":\"2026-11-20T10:00:00Z\",\"cwd\":\"/workspace/forked\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\",\"thread_source\":\"user\",\"history_mode\":\"paginated\"}}}}\n",
            "{{\"timestamp\":\"2026-11-20T10:00:01Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"p-turn-1\",\"cwd\":\"/workspace/forked\"}}}}\n",
            "{{\"timestamp\":\"2026-11-20T10:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"parent inherited question\"}}]}}}}\n",
            "{{\"timestamp\":\"2026-11-20T10:00:03Z\",\"type\":\"compacted\",\"payload\":{{\"message\":\"\",\"window_number\":1,\"replacement_history\":[{{}}]}}}}\n",
            "{{\"timestamp\":\"2026-11-20T10:00:04Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"parent inherited answer\"}}]}}}}\n"
        ),
        parent = parent_id
    );
    let fork_cutoff = parent_kept.len();
    let parent_after_fork = "{\"timestamp\":\"2026-11-20T10:05:00Z\",\"type\":\"turn_context\",\"payload\":{\"turn_id\":\"p-turn-2\",\"cwd\":\"/workspace/forked\"}}\n{\"timestamp\":\"2026-11-20T10:05:01Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"parent post-fork question that must not leak\"}]}}\n";
    write_session(
        &temp,
        &format!("sessions/2026/11/20/rollout-2026-11-20T10-00-00-{parent_id}.jsonl"),
        &format!("{parent_kept}{parent_after_fork}"),
    );

    write_session(
        &temp,
        &format!("sessions/2026/11/20/rollout-2026-11-20T10-02-00-{side_id}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-20T10:02:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{side}\",\"forked_from_id\":\"{parent}\",\"forked_from_ordinal_exclusive\":5,\"history_mode\":\"paginated\",\"history_base\":{{\"thread_id\":\"{parent}\",\"end_ordinal_exclusive\":5,\"end_byte_offset\":{cutoff}}},\"timestamp\":\"2026-11-20T10:02:00Z\",\"cwd\":\"/workspace/forked\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\",\"thread_source\":\"user\"}}}}\n",
                "{{\"timestamp\":\"2026-11-20T10:02:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"Side conversation boundary.\\n\\nEverything before this boundary is inherited history.\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-20T10:02:02Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"s-turn-1\",\"cwd\":\"/workspace/forked\"}}}}\n",
                "{{\"timestamp\":\"2026-11-20T10:02:03Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"quick side question\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-20T10:02:05Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"quick side answer\"}}]}}}}\n"
            ),
            side = side_id,
            parent = parent_id,
            cutoff = fork_cutoff
        ),
    );

    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    // Default overview on side chat shows only own turns, marks is_side_chat, and flags omitted inherited history
    let (status, ov_default, _stderr) =
        run_json(&temp, &["--json", "threads", "overview", side_id]);
    assert_eq!(status, 0);
    assert_eq!(ov_default["data"]["thread"]["is_side_chat"], true);
    assert_eq!(ov_default["data"]["turn_count"], 1);
    assert_eq!(
        ov_default["data"]["turns"][0]["user_preview"],
        "quick side question"
    );
    assert_eq!(ov_default["data"]["inherited_history"]["omitted"], true);
    assert_eq!(ov_default["data"]["inherited_history"]["included"], false);

    // --follow-fork stitches parent turns up to fork_cutoff and preserves owner message IDs
    let (status, ov_fork, _stderr) = run_json(
        &temp,
        &["--json", "threads", "overview", side_id, "--follow-fork"],
    );
    assert_eq!(status, 0);
    assert_eq!(ov_fork["data"]["turn_count"], 2);
    assert_eq!(ov_fork["data"]["inherited_history"]["included"], true);
    assert_eq!(ov_fork["data"]["inherited_history"]["omitted"], false);
    assert_eq!(ov_fork["data"]["turns"][0]["inherited"], true);
    assert_eq!(ov_fork["data"]["turns"][0]["source_thread_id"], parent_id);
    assert_eq!(
        ov_fork["data"]["turns"][0]["user_preview"],
        "parent inherited question"
    );
    assert_eq!(
        ov_fork["data"]["turns"][0]["user_message_id"],
        format!("{parent_id}@{parent_id}:m:1")
    );
    assert_eq!(
        ov_fork["data"]["turns"][1]["user_message_id"],
        format!("{side_id}:m:1")
    );
    assert_eq!(ov_fork["data"]["compactions"].as_array().unwrap().len(), 1);
    assert_eq!(ov_fork["data"]["compactions"][0]["inherited"], true);

    // Parent overview lists the side chat in forked_children
    let (status, parent_ov, _stderr) =
        run_json(&temp, &["--json", "threads", "overview", parent_id]);
    assert_eq!(status, 0);
    let children = parent_ov["data"]["forked_children"].as_array().unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0]["thread_id"], side_id);
    assert_eq!(children[0]["is_side_chat"], true);

    // messages list --thread --follow-fork includes inherited messages without post-fork tail
    let (status, msgs, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--thread",
            side_id,
            "--follow-fork",
            "--order",
            "asc",
        ],
    );
    assert_eq!(status, 0);
    let items = msgs["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(items[0]["text"], "parent inherited question");
    assert_eq!(items[0]["inherited"], true);
    assert_eq!(items[2]["text"], "quick side question");
}

#[test]
fn overview_and_timeline_handle_replies_commentary_dedupe_and_overflow() {
    let temp = copied_fixture_home();
    let tid = "3333cccc-3333-4333-8333-333333333333";

    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T12-00-00-{tid}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T12:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{tid}\",\"timestamp\":\"2026-11-28T12:00:00Z\",\"cwd\":\"/workspace/edge\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:00:01Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\",\"turn_id\":\"t1\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:00:01Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"t1\",\"cwd\":\"/workspace/edge\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"initial prompt\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:00:03Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"commentary\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Same summary line\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:00:04Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"<send_user_message_question_reply>[{{\\\"question\\\":\\\"Proceed?\\\",\\\"answer\\\":\\\"Yes\\\"}}]</send_user_message_question_reply>\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:00:05Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Same summary line\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:01:00Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"t2\",\"cwd\":\"/workspace/edge\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:01:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"interrupted prompt\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:01:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"commentary\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Still investigating...\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T12:01:03Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"turn_aborted\",\"reason\":\"interrupted\"}}}}\n"
            ),
            tid = tid
        ),
    );

    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    let (status, ov, _stderr) = run_json(&temp, &["--json", "threads", "overview", tid]);
    assert_eq!(status, 0);
    assert_eq!(ov["data"]["turn_count"], 2);
    let turns = ov["data"]["turns"].as_array().unwrap();
    assert_eq!(turns[0]["user_preview"], "initial prompt");
    assert_eq!(turns[0]["final_answer_preview"], "Same summary line");
    assert_eq!(turns[0]["commentary_count"], 1);
    assert_eq!(turns[1]["user_preview"], "interrupted prompt");
    assert!(turns[1].get("final_answer_preview").is_none());
    assert_eq!(turns[1]["commentary_count"], 1);

    let (status, finals, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--thread",
            tid,
            "--phase",
            "final_answer",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(finals["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(finals["data"]["items"][0]["text"], "Same summary line");

    let (status, tl, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "timeline",
            tid,
            "--around",
            &format!("{tid}:m:1"),
            "--window",
            "0",
        ],
    );
    assert_eq!(status, 0);
    let groups = tl["data"]["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["turn_id"], "t1");
    assert!(
        groups[0]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["text"] == "initial prompt")
    );

    let max_u = usize::MAX.to_string();
    let (status, ov_max, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "overview",
            tid,
            "--cursor",
            "1",
            "--max-turns",
            &max_u,
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(ov_max["data"]["turns"].as_array().unwrap().len(), 1);
}

#[test]
fn review_edge_cases_direct_filters_utf8_duplicates_corruption_and_branch_selection() {
    let temp = copied_fixture_home();

    // 1. Direct-read messages list enforces --project filter with same semantics as indexed path
    let (status, unknown_proj, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "messages",
            "list",
            "--thread",
            THREAD_ONE,
            "--project",
            "/unrelated/project",
        ],
    );
    assert_eq!(status, 5);
    assert_eq!(unknown_proj["error"]["code"], "not_found");

    let (status, wrong_proj, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "messages",
            "list",
            "--thread",
            THREAD_ONE,
            "--project",
            PROJECT_IDEAS_SLUG,
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(wrong_proj["data"]["items"].as_array().unwrap().len(), 0);

    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    // 2. --no-sync messages list --thread falls back to archive when new thread is not yet indexed
    let new_tid = "4444dddd-4444-4444-8444-444444444444";
    write_session(
        &temp,
        &format!("sessions/2026/11/29/rollout-2026-11-29T10-00-00-{new_tid}.jsonl"),
        &format!(
            "{{\"timestamp\":\"2026-11-29T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{new_tid}\",\"timestamp\":\"2026-11-29T10:00:00Z\",\"cwd\":\"/workspace/new\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-29T10:00:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"fresh unindexed question\"}}]}}}}\n"
        ),
    );
    let (status, fresh_msgs, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "messages",
            "list",
            "--thread",
            new_tid,
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(fresh_msgs["meta"]["direct_read"], true);
    assert_eq!(fresh_msgs["data"]["items"].as_array().unwrap().len(), 1);

    // 3. Multibyte UTF-8 filename crossing 73-byte suffix boundary must not panic
    let utf8_tid = "5555eeee-5555-4555-8555-555555555555";
    write_session(
        &temp,
        &format!(
            "sessions/2026/11/29/한글파일이름테스트가나다라마바사아자차카타파하-{utf8_tid}.jsonl"
        ),
        &format!(
            "{{\"timestamp\":\"2026-11-29T10:05:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{utf8_tid}\",\"timestamp\":\"2026-11-29T10:05:00Z\",\"cwd\":\"/workspace/utf8\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-29T10:05:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"utf8 filename ok\"}}]}}}}\n"
        ),
    );

    // 4. Duplicate copy of same segment in both sessions/ and archived_sessions/
    let dup_tid = "6666ffff-6666-4666-8666-666666666666";
    let dup_body = format!(
        "{{\"timestamp\":\"2026-11-29T11:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{dup_tid}\",\"timestamp\":\"2026-11-29T11:00:00Z\",\"cwd\":\"/workspace/dup\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-29T11:00:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"duplicated segment\"}}]}}}}\n"
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/29/rollout-2026-11-29T11-00-00-{dup_tid}.jsonl"),
        &dup_body,
    );
    write_session(
        &temp,
        &format!("archived_sessions/2026/11/29/rollout-2026-11-29T11-00-00-{dup_tid}.jsonl"),
        &dup_body,
    );

    // 5. Partial corruption in child segment preserves readable parent history
    let corr_tid = "7777aaaa-7777-4777-8777-777777777777";
    let corr_child = "8888bbbb-8888-4888-8888-888888888888";
    let parent_ok = format!(
        "{{\"timestamp\":\"2026-11-29T12:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{corr_tid}\",\"timestamp\":\"2026-11-29T12:00:00Z\",\"cwd\":\"/workspace/corr\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\",\"history_mode\":\"paginated\"}}}}\n{{\"timestamp\":\"2026-11-29T12:00:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"preserved parent message\"}}]}}}}\n"
    );
    let parent_len = parent_ok.len();
    write_session(
        &temp,
        &format!("sessions/2026/11/29/rollout-2026-11-29T12-00-00-{corr_tid}.jsonl"),
        &parent_ok,
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/29/rollout-2026-11-29T12-01-00-{corr_tid}_{corr_child}.jsonl"),
        &format!(
            "{{\"timestamp\":\"2026-11-29T12:01:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{corr_tid}\",\"timestamp\":\"2026-11-29T12:01:00Z\",\"cwd\":\"/workspace/corr\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\",\"history_mode\":\"paginated\",\"history_base\":{{\"thread_id\":\"{corr_tid}\",\"end_ordinal_exclusive\":2,\"end_byte_offset\":{parent_len}}}}}}}\nnot-valid-json\n"
        ),
    );

    // 6. Active leaf selected by persisted JSONL timestamp even when abandoned leaf has newer mtime
    let mtime_tid = "9999aaaa-9999-4999-8999-999999999999";
    let active_seg = "9999bbbb-9999-4999-8999-999999999999";
    let abandoned_seg = "9999cccc-9999-4999-8999-999999999999";
    write_session(
        &temp,
        &format!("sessions/2026/11/29/rollout-2026-11-29T15-00-00-{mtime_tid}_{active_seg}.jsonl"),
        &format!(
            "{{\"timestamp\":\"2026-11-29T15:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{mtime_tid}\",\"timestamp\":\"2026-11-29T15:00:00Z\",\"cwd\":\"/workspace/mtime\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-29T15:05:00Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"true newer active branch\"}}]}}}}\n"
        ),
    );
    std::thread::sleep(std::time::Duration::from_millis(30));
    write_session(
        &temp,
        &format!(
            "sessions/2026/11/29/rollout-2026-11-29T14-00-00-{mtime_tid}_{abandoned_seg}.jsonl"
        ),
        &format!(
            "{{\"timestamp\":\"2026-11-29T14:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{mtime_tid}\",\"timestamp\":\"2026-11-29T14:00:00Z\",\"cwd\":\"/workspace/mtime\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-29T14:01:00Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"older restored abandoned branch\"}}]}}}}\n"
        ),
    );

    let (status, _sync2, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    let (status, dup_br, _stderr) = run_json(&temp, &["--json", "threads", "branches", dup_tid]);
    assert_eq!(status, 0);
    assert_eq!(dup_br["data"]["active_chain"].as_array().unwrap().len(), 1);
    assert_eq!(
        dup_br["data"]["abandoned_segments"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    let (status, corr_rd, _stderr) = run_json(&temp, &["--json", "threads", "read", corr_tid]);
    assert_eq!(status, 0);
    assert_eq!(corr_rd["data"]["thread"]["has_incomplete_history"], true);
    assert_eq!(corr_rd["data"]["thread"]["message_count"], 1);
    let (status, corr_br, _stderr) = run_json(&temp, &["--json", "threads", "branches", corr_tid]);
    assert_eq!(status, 0);
    assert_eq!(
        corr_br["data"]["active_chain"][0]["effective_read_byte_limit"],
        parent_len
    );
    assert_eq!(
        corr_br["data"]["active_chain"][1]["base_end_byte_offset"],
        parent_len
    );

    let (status, mtime_rd, _stderr) = run_json(&temp, &["--json", "threads", "read", mtime_tid]);
    assert_eq!(status, 0);
    assert_eq!(mtime_rd["data"]["thread"]["active_segment_id"], active_seg);
}

#[test]
fn v2_review_regressions_fork_ids_subagent_turns_corrupt_and_tail_timestamp() {
    let temp = copied_fixture_home();

    // 1. Rewound parent + child --follow-fork uses branch-aware inherited IDs that never alias canonical parent IDs
    let parent_id = "aaaa1111-1111-4111-8111-111111111111";
    let old_seg = "aaaa2222-1111-4111-8111-111111111111";
    let new_seg = "aaaa3333-1111-4111-8111-111111111111";
    let child_id = "aaaa4444-1111-4111-8111-111111111111";

    let old_branch_body = format!(
        concat!(
            "{{\"timestamp\":\"2026-11-25T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{parent}\",\"timestamp\":\"2026-11-25T10:00:00Z\",\"cwd\":\"/workspace/rewind\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\",\"history_mode\":\"paginated\"}}}}\n",
            "{{\"timestamp\":\"2026-11-25T10:00:01Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"old-t1\",\"cwd\":\"/workspace/rewind\"}}}}\n",
            "{{\"timestamp\":\"2026-11-25T10:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"original pre-rewind prompt\"}}]}}}}\n",
            "{{\"timestamp\":\"2026-11-25T10:00:03Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"original pre-rewind answer\"}}]}}}}\n"
        ),
        parent = parent_id
    );
    let old_cutoff = old_branch_body.len();
    write_session(
        &temp,
        &format!("sessions/2026/11/25/rollout-2026-11-25T10-00-00-{parent_id}_{old_seg}.jsonl"),
        &old_branch_body,
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/25/rollout-2026-11-25T10-05-00-{parent_id}_{new_seg}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-25T10:05:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{parent}\",\"timestamp\":\"2026-11-25T10:05:00Z\",\"cwd\":\"/workspace/rewind\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\",\"history_mode\":\"paginated\"}}}}\n",
                "{{\"timestamp\":\"2026-11-25T10:05:01Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"new-t1\",\"cwd\":\"/workspace/rewind\"}}}}\n",
                "{{\"timestamp\":\"2026-11-25T10:05:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"rewound replacement prompt\"}}]}}}}\n"
            ),
            parent = parent_id
        ),
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/25/rollout-2026-11-25T10-02-00-{child_id}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-25T10:02:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{child}\",\"forked_from_id\":\"{parent}\",\"forked_from_ordinal_exclusive\":4,\"history_mode\":\"paginated\",\"history_base\":{{\"thread_id\":\"{old_seg}\",\"end_ordinal_exclusive\":4,\"end_byte_offset\":{cutoff}}},\"timestamp\":\"2026-11-25T10:02:00Z\",\"cwd\":\"/workspace/rewind\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-25T10:02:01Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"child-t1\",\"cwd\":\"/workspace/rewind\"}}}}\n",
                "{{\"timestamp\":\"2026-11-25T10:02:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"child follow up\"}}]}}}}\n"
            ),
            child = child_id,
            parent = parent_id,
            old_seg = old_seg,
            cutoff = old_cutoff
        ),
    );

    // 2. Identical user prompts in different explicit turns must not be deduplicated
    let dup_turn_tid = "bbbb1111-2222-4222-8222-222222222222";
    write_session(
        &temp,
        &format!("sessions/2026/11/25/rollout-2026-11-25T11-00-00-{dup_turn_tid}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-25T11:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{tid}\",\"timestamp\":\"2026-11-25T11:00:00Z\",\"cwd\":\"/workspace/turns\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-25T11:00:01Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"user_message\",\"turn_id\":\"turn-A\",\"message\":\"retry please\"}}}}\n",
                "{{\"timestamp\":\"2026-11-25T11:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"answer A\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-25T11:00:03Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"user_message\",\"turn_id\":\"turn-B\",\"message\":\"retry please\"}}}}\n",
                "{{\"timestamp\":\"2026-11-25T11:00:04Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"answer B\"}}]}}}}\n"
            ),
            tid = dup_turn_tid
        ),
    );

    // 3. Corrupt ancestor JSONL keeps child readable under --follow-fork with has_incomplete_history
    let bad_anc_id = "cccc1111-3333-4333-8333-333333333333";
    let bad_anc_child = "cccc2222-3333-4333-8333-333333333333";
    let bad_anc_body = format!(
        "{{\"timestamp\":\"2026-11-25T12:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{anc}\",\"timestamp\":\"2026-11-25T12:00:00Z\",\"cwd\":\"/workspace/corrupt-anc\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{not-valid-json\n",
        anc = bad_anc_id
    );
    let bad_anc_len = bad_anc_body.len();
    write_session(
        &temp,
        &format!("sessions/2026/11/25/rollout-2026-11-25T12-00-00-{bad_anc_id}.jsonl"),
        &bad_anc_body,
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/25/rollout-2026-11-25T12-01-00-{bad_anc_child}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-25T12:01:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{child}\",\"forked_from_id\":\"{anc}\",\"history_base\":{{\"thread_id\":\"{anc}\",\"end_ordinal_exclusive\":2,\"end_byte_offset\":{cutoff}}},\"timestamp\":\"2026-11-25T12:01:00Z\",\"cwd\":\"/workspace/corrupt-anc\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-25T12:01:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"child still readable\"}}]}}}}\n"
            ),
            child = bad_anc_child,
            anc = bad_anc_id,
            cutoff = bad_anc_len
        ),
    );

    // 4. Truncated ancestor file (EOF before declared end_byte_offset) sets has_incomplete_history
    let trunc_anc_id = "dddd1111-4444-4444-8444-444444444444";
    let trunc_child_id = "dddd2222-4444-4444-8444-444444444444";
    let trunc_anc_body = format!(
        "{{\"timestamp\":\"2026-11-25T12:10:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{anc}\",\"timestamp\":\"2026-11-25T12:10:00Z\",\"cwd\":\"/workspace/trunc\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-25T12:10:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"partial ancestor\"}}]}}}}\n",
        anc = trunc_anc_id
    );
    let oversized_cutoff = trunc_anc_body.len() + 500;
    write_session(
        &temp,
        &format!("sessions/2026/11/25/rollout-2026-11-25T12-10-00-{trunc_anc_id}.jsonl"),
        &trunc_anc_body,
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/25/rollout-2026-11-25T12-11-00-{trunc_child_id}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-25T12:11:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{child}\",\"forked_from_id\":\"{anc}\",\"history_base\":{{\"thread_id\":\"{anc}\",\"end_ordinal_exclusive\":5,\"end_byte_offset\":{cutoff}}},\"timestamp\":\"2026-11-25T12:11:00Z\",\"cwd\":\"/workspace/trunc\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-25T12:11:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"child after truncated ancestor\"}}]}}}}\n"
            ),
            child = trunc_child_id,
            anc = trunc_anc_id,
            cutoff = oversized_cutoff
        ),
    );

    // 5. Trailing JSONL record larger than 64 KiB still ranks active leaf accurately
    let big_tid = "eeee1111-5555-4555-8555-555555555555";
    let big_active_seg = "eeee2222-5555-4555-8555-555555555555";
    let big_older_seg = "eeee3333-5555-4555-8555-555555555555";
    let big_payload = "x".repeat(80_000);
    write_session(
        &temp,
        &format!(
            "sessions/2026/11/25/rollout-2026-11-25T13-00-00-{big_tid}_{big_active_seg}.jsonl"
        ),
        &format!(
            "{{\"timestamp\":\"2026-11-25T13:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{big_tid}\",\"timestamp\":\"2026-11-25T13:00:00Z\",\"cwd\":\"/workspace/big\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-25T13:10:00Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"{big_payload}\"}}]}}}}\n"
        ),
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/25/rollout-2026-11-25T13-05-00-{big_tid}_{big_older_seg}.jsonl"),
        &format!(
            "{{\"timestamp\":\"2026-11-25T13:05:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{big_tid}\",\"timestamp\":\"2026-11-25T13:05:00Z\",\"cwd\":\"/workspace/big\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-25T13:06:00Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"older leaf started later but ended earlier\"}}]}}}}\n"
        ),
    );

    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    // Verify 1: branch-aware inherited ID does not alias parent's canonical ID
    let (status, child_msgs, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--thread",
            child_id,
            "--follow-fork",
            "--order",
            "asc",
        ],
    );
    assert_eq!(status, 0);
    let items = child_msgs["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["text"], "original pre-rewind prompt");
    let inherited_id = items[0]["message_id"].as_str().unwrap();
    assert_eq!(inherited_id, format!("{parent_id}@{old_seg}:m:1"));
    assert_ne!(inherited_id, format!("{parent_id}:m:1"));
    let (status, parent_canonical, _stderr) = run_json(
        &temp,
        &["--json", "messages", "read", &format!("{parent_id}:m:1")],
    );
    assert_eq!(status, 0);
    assert_eq!(
        parent_canonical["data"]["message"]["text"],
        "rewound replacement prompt"
    );
    let (status, inherited_read, _stderr) =
        run_json(&temp, &["--json", "messages", "read", inherited_id]);
    assert_eq!(status, 5);
    assert_eq!(inherited_read["error"]["code"], "not_found");

    // Verify 2: subagent --follow-fork preserves tail scoping (no parent-only leak)
    let (status, sub_msgs, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--thread",
            SUBAGENT_THREAD,
            "--follow-fork",
            "--order",
            "asc",
        ],
    );
    assert_eq!(status, 0);
    let sub_items = sub_msgs["data"]["items"].as_array().unwrap();
    assert!(
        sub_items.iter().all(|item| {
            !item["text"]
                .as_str()
                .unwrap_or("")
                .contains("build a CLI to index and search")
        }),
        "subagent --follow-fork leaked embedded parent-only message: {sub_items:?}"
    );

    // Verify 3: identical prompts with different turn_id stay separate
    let (status, dup_msgs, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--thread",
            dup_turn_tid,
            "--order",
            "asc",
        ],
    );
    assert_eq!(status, 0);
    let dup_items = dup_msgs["data"]["items"].as_array().unwrap();
    assert_eq!(dup_items.len(), 4);
    assert_eq!(dup_items[0]["turn_id"], "turn-A");
    assert_eq!(dup_items[1]["turn_id"], "turn-A");
    assert_eq!(dup_items[2]["turn_id"], "turn-B");
    assert_eq!(dup_items[3]["turn_id"], "turn-B");

    // Verify 4: corrupt ancestor still keeps child readable
    let (status, bad_ov, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "overview",
            bad_anc_child,
            "--follow-fork",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(bad_ov["data"]["thread"]["has_incomplete_history"], true);
    assert_eq!(bad_ov["data"]["turn_count"], 1);
    assert_eq!(
        bad_ov["data"]["turns"][0]["user_preview"],
        "child still readable"
    );

    // Verify 5: truncated ancestor marks has_incomplete_history
    let (status, trunc_ov, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "overview",
            trunc_child_id,
            "--follow-fork",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(trunc_ov["data"]["thread"]["has_incomplete_history"], true);
    assert_eq!(trunc_ov["data"]["turn_count"], 2);

    // Verify 6: >64KiB trailing record wins active leaf selection
    let (status, big_rd, _stderr) = run_json(&temp, &["--json", "threads", "read", big_tid]);
    assert_eq!(status, 0);
    assert_eq!(
        big_rd["data"]["thread"]["active_segment_id"],
        big_active_seg
    );
}

#[test]
fn v2_review_regressions_exclusions_direct_reads_and_long_fork_timeline_anchor() {
    let temp = copied_fixture_home();

    // 1. Direct-read project ambiguity check matches indexed behavior without an index
    let (status, ambig, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "messages",
            "list",
            "--thread",
            THREAD_ONE,
            "--project",
            "/workspace",
        ],
    );
    assert_eq!(status, 6);
    assert_eq!(ambig["error"]["code"], "ambiguous");

    // 2. Direct-read threads branches & overview discover forked_children without an index
    let parent_id = "f1111111-1111-4111-8111-111111111111";
    let parent_seg2 = "f1112222-1111-4111-8111-111111111111";
    let side_id = "f2222222-2222-4222-8222-222222222222";
    let mut parent_lines = String::new();
    parent_lines.push_str(&format!(
        "{{\"timestamp\":\"2026-11-26T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{parent_id}\",\"timestamp\":\"2026-11-26T10:00:00Z\",\"cwd\":\"/workspace/longfork\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\",\"history_mode\":\"paginated\"}}}}\n"
    ));
    // Emit >90 events in parent before fork cutoff so inherited prefix exceeds default 80-event page
    for i in 1..=35 {
        parent_lines.push_str(&format!(
            "{{\"timestamp\":\"2026-11-26T10:00:{:02}Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"p-turn-{i}\",\"cwd\":\"/workspace/longfork\"}}}}\n",
            i % 60
        ));
        parent_lines.push_str(&format!(
            "{{\"timestamp\":\"2026-11-26T10:00:{:02}Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"parent bulk prompt {i}\"}}]}}}}\n",
            i % 60
        ));
        parent_lines.push_str(&format!(
            "{{\"timestamp\":\"2026-11-26T10:00:{:02}Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"parent bulk answer {i}\"}}]}}}}\n",
            i % 60
        ));
    }
    let parent_cutoff = parent_lines.len();
    write_session(
        &temp,
        &format!("sessions/2026/11/26/rollout-2026-11-26T10-00-00-{parent_id}.jsonl"),
        &parent_lines,
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/26/rollout-2026-11-26T10-05-00-{parent_id}_{parent_seg2}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-26T10:05:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{parent}\",\"timestamp\":\"2026-11-26T10:05:00Z\",\"cwd\":\"/workspace/longfork\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\",\"history_mode\":\"paginated\",\"history_base\":{{\"thread_id\":\"{parent}\",\"end_ordinal_exclusive\":106,\"end_byte_offset\":{cutoff}}}}}}}\n",
                "{{\"timestamp\":\"2026-11-26T10:05:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"unique_segment_exclude_needle\"}}]}}}}\n"
            ),
            parent = parent_id,
            cutoff = parent_cutoff
        ),
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/26/rollout-2026-11-26T10-02-00-{side_id}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-26T10:02:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{side}\",\"forked_from_id\":\"{parent}\",\"forked_from_ordinal_exclusive\":106,\"history_mode\":\"paginated\",\"history_base\":{{\"thread_id\":\"{parent}\",\"end_ordinal_exclusive\":106,\"end_byte_offset\":{cutoff}}},\"timestamp\":\"2026-11-26T10:02:00Z\",\"cwd\":\"/workspace/longfork\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-26T10:02:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"Side conversation boundary.\\n\\nEverything before this boundary is inherited history.\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-26T10:02:02Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"child-anchor-turn\",\"cwd\":\"/workspace/longfork\"}}}}\n",
                "{{\"timestamp\":\"2026-11-26T10:02:03Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"target child question\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-26T10:02:04Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"target child answer\"}}]}}}}\n"
            ),
            side = side_id,
            parent = parent_id,
            cutoff = parent_cutoff
        ),
    );

    // Direct-read branches & overview without an index populate forked_children
    let (status, br_direct, _stderr) = run_json(
        &temp,
        &["--json", "--no-sync", "threads", "branches", parent_id],
    );
    assert_eq!(status, 0);
    assert_eq!(br_direct["meta"]["direct_read"], true);
    let direct_children = br_direct["data"]["forked_children"].as_array().unwrap();
    assert_eq!(direct_children.len(), 1);
    assert_eq!(direct_children[0]["thread_id"], side_id);
    assert_eq!(direct_children[0]["is_side_chat"], true);

    let (status, ov_direct, _stderr) = run_json(
        &temp,
        &["--json", "--no-sync", "threads", "overview", parent_id],
    );
    assert_eq!(status, 0);
    assert_eq!(ov_direct["meta"]["direct_read"], true);
    assert_eq!(
        ov_direct["data"]["forked_children"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // 3. Long inherited prefix (>80 events) still locates child turn with --around --follow-fork
    let (status, tl, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "threads",
            "timeline",
            side_id,
            "--follow-fork",
            "--around",
            &format!("{side_id}:m:1"),
            "--window",
            "1",
        ],
    );
    assert_eq!(status, 0);
    let groups = tl["data"]["groups"].as_array().unwrap();
    assert!(
        groups.iter().any(|g| g["turn_id"] == "child-anchor-turn"),
        "expected child-anchor-turn in timeline groups: {groups:?}"
    );

    // Sync now so we can test segment-ID exclusions and read-only index fallback
    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    // 4. --exclude-thread accepts paginated segment UUID and excludes the logical thread
    let (status, rec_excl, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "recall",
            "unique_segment_exclude_needle",
            "--exclude-thread",
            &format!("codex://threads/{parent_seg2}"),
        ],
    );
    assert_eq!(status, 0);
    assert!(
        rec_excl["data"]["candidates"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let (status, ts_excl, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "search",
            "unique_segment_exclude_needle",
            "--exclude-thread",
            parent_seg2,
        ],
    );
    assert_eq!(status, 0);
    assert!(ts_excl["data"]["items"].as_array().unwrap().is_empty());

    // 5. Read-only index fallback on exact misses (without passing --no-sync)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let index_dir = temp.path().join("codex-threads");
        let index_file = index_dir.join("index.sqlite");
        fs::set_permissions(&index_file, fs::Permissions::from_mode(0o444)).unwrap();
        fs::set_permissions(&index_dir, fs::Permissions::from_mode(0o555)).unwrap();

        let fresh_tid = "f3333333-3333-4333-8333-333333333333";
        write_session(
            &temp,
            &format!("sessions/2026/11/27/rollout-2026-11-27T10-00-00-{fresh_tid}.jsonl"),
            &format!(
                "{{\"timestamp\":\"2026-11-27T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{fresh_tid}\",\"timestamp\":\"2026-11-27T10:00:00Z\",\"cwd\":\"/workspace/ro\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-27T10:00:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"created while index is readonly\"}}]}}}}\n"
            ),
        );

        let (status, ro_rd, _stderr) = run_json(&temp, &["--json", "threads", "read", fresh_tid]);
        let (status_ov, ro_ov, _stderr) =
            run_json(&temp, &["--json", "threads", "overview", fresh_tid]);
        let (status_ml, ro_ml, _stderr) = run_json(
            &temp,
            &["--json", "messages", "list", "--thread", fresh_tid],
        );

        // Restore write permissions before assertions so TempDir cleanup always succeeds
        fs::set_permissions(&index_dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&index_file, fs::Permissions::from_mode(0o644)).unwrap();

        assert_eq!(status, 0);
        assert_eq!(ro_rd["meta"]["direct_read"], true);
        assert_eq!(status_ov, 0);
        assert_eq!(ro_ov["meta"]["direct_read"], true);
        assert_eq!(status_ml, 0);
        assert_eq!(ro_ml["meta"]["direct_read"], true);
        assert_eq!(ro_ml["data"]["items"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn v3_review_regressions_cutoffs_fork_reset_commentary_ordering_moved_paths_and_phases() {
    let temp = copied_fixture_home();

    // 1a. Ordinal-only history_base cutoff enforces end_ordinal_exclusive without leaking post-cutoff records
    let ord_parent = "10101010-1111-4111-8111-111111111111";
    let ord_child = "10101010-2222-4222-8222-222222222222";
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T09-00-00-{ord_parent}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T09:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{p}\",\"timestamp\":\"2026-11-28T09:00:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:00:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"kept before ordinal cutoff\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"must NOT appear after ordinal cutoff\"}}]}}}}\n"
            ),
            p = ord_parent
        ),
    );
    // Child also repeats the exact same user prompt BEFORE any turn marker (tests P2 #2 fork boundary reset!)
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T09-01-00-{ord_child}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T09:01:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{c}\",\"forked_from_id\":\"{p}\",\"history_base\":{{\"thread_id\":\"{p}\",\"end_ordinal_exclusive\":2}},\"timestamp\":\"2026-11-28T09:01:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:01:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"kept before ordinal cutoff\"}}]}}}}\n"
            ),
            c = ord_child,
            p = ord_parent
        ),
    );

    // 1b. Byte cutoff straddling a record rejects that record and marks has_incomplete_history
    let straddle_parent = "20202020-1111-4111-8111-111111111111";
    let straddle_child = "20202020-2222-4222-8222-222222222222";
    let line1 = format!(
        "{{\"timestamp\":\"2026-11-28T09:10:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{straddle_parent}\",\"timestamp\":\"2026-11-28T09:10:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n"
    );
    let line2 = "{\"timestamp\":\"2026-11-28T09:10:01Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"straddled record must not surface\"}]}}\n";
    let mid_cutoff = line1.len() + 20;
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T09-10-00-{straddle_parent}.jsonl"),
        &format!("{line1}{line2}"),
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T09-11-00-{straddle_child}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T09:11:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{c}\",\"forked_from_id\":\"{p}\",\"history_base\":{{\"thread_id\":\"{p}\",\"end_byte_offset\":{cutoff}}},\"timestamp\":\"2026-11-28T09:11:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:11:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"straddle child prompt\"}}]}}}}\n"
            ),
            c = straddle_child,
            p = straddle_parent,
            cutoff = mid_cutoff
        ),
    );

    // 3. Missing grandparent segment sets has_incomplete_history even when parent is present
    let missing_gp = "30303030-0000-4000-8000-000000000000";
    let mid_parent = "30303030-1111-4111-8111-111111111111";
    let grand_child = "30303030-2222-4222-8222-222222222222";
    let mid_body = format!(
        "{{\"timestamp\":\"2026-11-28T09:20:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{mid_parent}\",\"forked_from_id\":\"{missing_gp}\",\"history_base\":{{\"thread_id\":\"{missing_gp}\",\"end_ordinal_exclusive\":2}},\"timestamp\":\"2026-11-28T09:20:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n{{\"timestamp\":\"2026-11-28T09:20:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"mid parent message\"}}]}}}}\n"
    );
    let mid_len = mid_body.len();
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T09-20-00-{mid_parent}.jsonl"),
        &mid_body,
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T09-21-00-{grand_child}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T09:21:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{c}\",\"forked_from_id\":\"{p}\",\"history_base\":{{\"thread_id\":\"{p}\",\"end_byte_offset\":{cutoff}}},\"timestamp\":\"2026-11-28T09:21:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:21:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"grandchild message\"}}]}}}}\n"
            ),
            c = grand_child,
            p = mid_parent,
            cutoff = mid_len
        ),
    );

    // 4. Repeated identical commentary before and after tool call in one turn keeps both messages
    let rep_tid = "40404040-1111-4111-8111-111111111111";
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T09-30-00-{rep_tid}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T09:30:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{tid}\",\"timestamp\":\"2026-11-28T09:30:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:30:01Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"rep-t1\",\"cwd\":\"/workspace/v3\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:30:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"check logs\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:30:03Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"commentary\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Checking logs now.\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:30:04Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"function_call\",\"name\":\"exec_command\",\"arguments\":\"{{\\\"cmd\\\":\\\"ls\\\"}}\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:30:05Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"function_call_output\",\"call_id\":\"c1\",\"output\":\"ok\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:30:06Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"commentary\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Checking logs now.\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:30:07Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"All good.\"}}]}}}}\n"
            ),
            tid = rep_tid
        ),
    );

    // 5. Direct messages list chronological sort puts untimestamped message last (matching SQLite)
    let unts_tid = "50505050-1111-4111-8111-111111111111";
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T09-40-00-{unts_tid}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T09:40:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{tid}\",\"timestamp\":\"2026-11-28T09:40:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T09:40:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"timestamped newest message\"}}]}}}}\n",
                "{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"untimestamped trailing message\"}}]}}}}\n"
            ),
            tid = unts_tid
        ),
    );

    // 8. Direct forked_children ranks by last persisted activity (older header with newer activity wins)
    let rank_parent = "60606060-0000-4000-8000-000000000000";
    let rank_child_older_active = "60606060-1111-4111-8111-111111111111";
    let rank_child_newer_idle = "60606060-2222-4222-8222-222222222222";
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T08-00-00-{rank_parent}.jsonl"),
        &format!(
            "{{\"timestamp\":\"2026-11-28T08:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{rank_parent}\",\"timestamp\":\"2026-11-28T08:00:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n"
        ),
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T08-01-00-{rank_child_older_active}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T08:01:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{c}\",\"forked_from_id\":\"{p}\",\"timestamp\":\"2026-11-28T08:01:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T11:00:00Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"late activity in older child\"}}]}}}}\n"
            ),
            c = rank_child_older_active,
            p = rank_parent
        ),
    );
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T08-05-00-{rank_child_newer_idle}.jsonl"),
        &format!(
            "{{\"timestamp\":\"2026-11-28T08:05:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{rank_child_newer_idle}\",\"forked_from_id\":\"{rank_parent}\",\"timestamp\":\"2026-11-28T08:05:00Z\",\"cwd\":\"/workspace/v3\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n"
        ),
    );

    // Check direct ordering BEFORE sync
    let (status, direct_unts, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "messages",
            "list",
            "--thread",
            unts_tid,
            "--order",
            "desc",
            "--limit",
            "1",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(
        direct_unts["data"]["items"][0]["text"],
        "timestamped newest message"
    );

    // Check direct forked_children activity ranking BEFORE sync
    let (status, br_rank, _stderr) = run_json(
        &temp,
        &["--json", "--no-sync", "threads", "branches", rank_parent],
    );
    assert_eq!(status, 0);
    let direct_children = br_rank["data"]["forked_children"].as_array().unwrap();
    assert_eq!(direct_children.len(), 2);
    assert_eq!(direct_children[0]["thread_id"], rank_child_older_active);
    assert_eq!(direct_children[1]["thread_id"], rank_child_newer_idle);

    // Now sync and verify all indexed + follow-fork assertions
    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    // Verify 1a & 2: ordinal cutoff honored AND fork boundary resets dedupe state
    let (status, ord_msgs, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "messages",
            "list",
            "--thread",
            ord_child,
            "--follow-fork",
            "--order",
            "asc",
        ],
    );
    assert_eq!(status, 0);
    let ord_items = ord_msgs["data"]["items"].as_array().unwrap();
    assert_eq!(ord_items.len(), 2);
    assert_eq!(ord_items[0]["text"], "kept before ordinal cutoff");
    assert_eq!(ord_items[0]["inherited"], true);
    assert_eq!(ord_items[1]["text"], "kept before ordinal cutoff");
    assert_eq!(ord_items[1]["message_id"], format!("{ord_child}:m:1"));

    // Verify 1b & 9: straddling byte cutoff rejects straddled record, marks incomplete, and stitched overview marks direct_read: true
    let (status, straddle_ov, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "overview",
            straddle_child,
            "--follow-fork",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(straddle_ov["meta"]["direct_read"], true);
    assert_eq!(
        straddle_ov["data"]["thread"]["has_incomplete_history"],
        true
    );
    assert_eq!(straddle_ov["data"]["turn_count"], 1);
    assert_eq!(
        straddle_ov["data"]["turns"][0]["user_preview"],
        "straddle child prompt"
    );

    // Verify 3: missing grandparent marks has_incomplete_history
    let (status, gp_ov, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "threads",
            "overview",
            grand_child,
            "--follow-fork",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(gp_ov["data"]["thread"]["has_incomplete_history"], true);
    assert_eq!(gp_ov["data"]["turn_count"], 2);

    // Verify 4: repeated commentary before/after tool call keeps both messages
    let (status, rep_ov, _stderr) = run_json(&temp, &["--json", "threads", "overview", rep_tid]);
    assert_eq!(status, 0);
    assert_eq!(rep_ov["data"]["turns"][0]["commentary_count"], 2);
    assert_eq!(
        rep_ov["data"]["turns"][0]["final_answer_preview"],
        "All good."
    );

    // Verify 7: THREAD_ONE (unphased message + commentary, no final_answer) has no final_answer_preview
    let (status, t1_ov, _stderr) = run_json(&temp, &["--json", "threads", "overview", THREAD_ONE]);
    assert_eq!(status, 0);
    assert!(
        t1_ov["data"]["turns"][0]
            .get("final_answer_preview")
            .is_none()
    );
    assert_eq!(t1_ov["data"]["turns"][0]["commentary_count"], 1);

    // Verify 6: moved source file (sessions -> archived_sessions) still succeeds on --no-sync events read & timeline
    let old_path = temp.path().join(format!(
        "sessions/2026/11/28/rollout-2026-11-28T09-30-00-{rep_tid}.jsonl"
    ));
    let new_path = temp.path().join(format!(
        "archived_sessions/2026/11/28/rollout-2026-11-28T09-30-00-{rep_tid}.jsonl"
    ));
    fs::create_dir_all(new_path.parent().unwrap()).unwrap();
    fs::rename(&old_path, &new_path).unwrap();

    let (status, moved_ev, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "events",
            "read",
            rep_tid,
            "--limit",
            "5",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(moved_ev["meta"]["direct_read"], true);
    assert_eq!(moved_ev["data"]["items"].as_array().unwrap().len(), 5);

    let (status, moved_tl, _stderr) = run_json(
        &temp,
        &["--json", "--no-sync", "threads", "timeline", rep_tid],
    );
    assert_eq!(status, 0);
    assert_eq!(moved_tl["meta"]["direct_read"], true);
    assert!(!moved_tl["data"]["groups"].as_array().unwrap().is_empty());
}

#[test]
fn v4_practical_regressions_image_only_turn_repeated_user_and_schema_sync_required() {
    let temp = copied_fixture_home();

    // 1. Image-only turn (no indexed user text) starts a new overview turn when assistant turn_id changes
    // 2. Repeated identical user messages ("Continue") in one turn are preserved (only paired event_msg<->response_item deduped)
    let tid = "70707070-1111-4111-8111-111111111111";
    write_session(
        &temp,
        &format!("sessions/2026/11/28/rollout-2026-11-28T10-00-00-{tid}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-28T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{tid}\",\"timestamp\":\"2026-11-28T10:00:00Z\",\"cwd\":\"/workspace/v4\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:01Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"v4-t1\",\"cwd\":\"/workspace/v4\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"Continue\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:03Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"Continue\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:00:04Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Turn 1 answer\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:01:00Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"v4-t2\",\"cwd\":\"/workspace/v4\"}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:01:01Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_image\",\"image_url\":\"data:image/png;base64,AAA\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-28T10:01:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"phase\":\"final_answer\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Turn 2 answer for image\"}}]}}}}\n"
            ),
            tid = tid
        ),
    );

    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    // Repeated user prompt in same turn kept both messages
    let (status, user_msgs, _stderr) = run_json(
        &temp,
        &[
            "--json", "messages", "list", "--thread", tid, "--role", "user", "--order", "asc",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(user_msgs["data"]["items"].as_array().unwrap().len(), 2);

    // Overview separates turn 1 and image-only turn 2 cleanly
    let (status, ov, _stderr) = run_json(&temp, &["--json", "threads", "overview", tid]);
    assert_eq!(status, 0);
    assert_eq!(ov["data"]["turn_count"], 2);
    assert_eq!(ov["data"]["turns"][0]["turn_id"], "v4-t1");
    assert_eq!(
        ov["data"]["turns"][0]["final_answer_preview"],
        "Turn 1 answer"
    );
    assert_eq!(ov["data"]["turns"][1]["turn_id"], "v4-t2");
    assert!(ov["data"]["turns"][1].get("user_preview").is_none());
    assert_eq!(
        ov["data"]["turns"][1]["final_answer_preview"],
        "Turn 2 answer for image"
    );

    // 3. Outdated schema version reports meta.sync_required = true under --no-sync
    let index_path = temp.path().join("codex-threads/index.sqlite");
    let conn = Connection::open(&index_path).expect("open sqlite");
    conn.execute(
        "UPDATE state SET value = '4' WHERE key = 'schema_version'",
        [],
    )
    .expect("downgrade schema_version");
    drop(conn);

    let (status, stale_rd, _stderr) =
        run_json(&temp, &["--json", "--no-sync", "threads", "read", tid]);
    assert_eq!(status, 0);
    assert_eq!(stale_rd["meta"]["direct_read"], true);
    assert_eq!(stale_rd["meta"]["sync_required"], true);
    assert_eq!(stale_rd["meta"]["stale_index_possible"], true);
}

#[test]
fn modern_tool_summaries_and_events_read_order_desc() {
    let temp = copied_fixture_home();
    let tid = "80808080-1111-4111-8111-111111111111";

    write_session(
        &temp,
        &format!("sessions/2026/11/29/rollout-2026-11-29T10-00-00-{tid}.jsonl"),
        &format!(
            concat!(
                "{{\"timestamp\":\"2026-11-29T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{tid}\",\"timestamp\":\"2026-11-29T10:00:00Z\",\"cwd\":\"/workspace/tools\",\"cli_version\":\"0.171.0\",\"source\":\"vscode\"}}}}\n",
                "{{\"timestamp\":\"2026-11-29T10:00:01Z\",\"type\":\"turn_context\",\"payload\":{{\"turn_id\":\"tool-t1\",\"cwd\":\"/workspace/tools\"}}}}\n",
                "{{\"timestamp\":\"2026-11-29T10:00:02Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"check x300 status\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-29T10:00:03Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"function_call\",\"call_id\":\"fc1\",\"name\":\"shell_command\",\"arguments\":\"{{\\\"command\\\":\\\"ssh x300 status\\\",\\\"cwd\\\":\\\"/workspace/tools\\\"}}\"}}}}\n",
                "{{\"timestamp\":\"2026-11-29T10:00:04Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"custom_tool_call\",\"call_id\":\"ctc1\",\"name\":\"exec\",\"status\":\"completed\",\"input\":\"await tools.mcp__codex_app__list_threads({{}})\"}}}}\n",
                "{{\"timestamp\":\"2026-11-29T10:00:05Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"item_completed\",\"turn_id\":\"tool-t1\",\"item\":{{\"type\":\"McpToolCall\",\"id\":\"mcp1\",\"server\":\"codex_app\",\"tool\":\"list_threads\",\"status\":\"completed\",\"duration\":{{\"secs\":1,\"nanos\":250000000}},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"ok threads\"}}],\"isError\":false}}}}}}}}\n",
                "{{\"timestamp\":\"2026-11-29T10:00:06Z\",\"type\":\"response_item\",\"payload\":{{\"type\":\"custom_tool_call_output\",\"call_id\":\"ctc1\",\"output\":[{{\"type\":\"input_text\",\"text\":\"Script completed\"}},{{\"type\":\"input_text\",\"text\":\"[1,2,3]\"}}]}}}}\n",
                "{{\"timestamp\":\"2026-11-29T10:00:07Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"item_completed\",\"turn_id\":\"tool-t1\",\"item\":{{\"type\":\"CommandExecution\",\"id\":\"cmd1\",\"command\":[\"ssh\",\"cheul-x300\",\"health\"],\"cwd\":\"/workspace/tools\",\"status\":\"failed\",\"exitCode\":2,\"aggregatedOutput\":\"connection refused\"}}}}}}\n"
            ),
            tid = tid
        ),
    );

    // Direct-read events --order desc before sync returns latest events first
    let (status, direct_desc, _stderr) = run_json(
        &temp,
        &[
            "--json",
            "--no-sync",
            "events",
            "read",
            tid,
            "--order",
            "desc",
            "--limit",
            "2",
        ],
    );
    assert_eq!(status, 0);
    assert_eq!(direct_desc["meta"]["direct_read"], true);
    assert_eq!(direct_desc["data"]["order"], "desc");
    let direct_items = direct_desc["data"]["items"].as_array().unwrap();
    assert_eq!(direct_items.len(), 2);
    assert_eq!(direct_items[0]["ordinal"], 8);
    assert_eq!(direct_items[1]["ordinal"], 7);

    let (status, _sync, _stderr) = run_json(&temp, &["--json", "sync"]);
    assert_eq!(status, 0);

    // Indexed events --order desc matches direct-read
    let (status, idx_desc, _stderr) = run_json(
        &temp,
        &[
            "--json", "events", "read", tid, "--order", "desc", "--limit", "2",
        ],
    );
    assert_eq!(status, 0);
    let idx_items = idx_desc["data"]["items"].as_array().unwrap();
    assert_eq!(idx_items[0]["ordinal"], 8);
    assert_eq!(idx_items[1]["ordinal"], 7);

    // Timeline surfaces modern tool calls in events_summary
    let (status, tl, _stderr) = run_json(&temp, &["--json", "threads", "timeline", tid]);
    assert_eq!(status, 0);
    let summary = tl["data"]["events_summary"].as_array().unwrap();
    assert_eq!(summary.len(), 5);
    assert_eq!(summary[0]["kind"], "function_call");
    assert_eq!(summary[0]["command"], "ssh x300 status");
    assert_eq!(summary[0]["cwd"], "/workspace/tools");
    assert_eq!(summary[1]["kind"], "custom_tool_call");
    assert_eq!(summary[1]["name"], "exec");
    assert!(
        summary[1]["command"]
            .as_str()
            .unwrap()
            .contains("list_threads")
    );
    assert_eq!(summary[2]["kind"], "mcp_tool_call");
    assert_eq!(summary[2]["name"], "codex_app.list_threads");
    assert_eq!(summary[2]["duration_ms"], 1250);
    assert_eq!(summary[2]["output_snippet"], "ok threads");
    assert_eq!(summary[3]["kind"], "custom_tool_call_output");
    assert!(
        summary[3]["output_snippet"]
            .as_str()
            .unwrap()
            .contains("[1,2,3]")
    );
    assert_eq!(summary[4]["kind"], "command_execution");
    assert_eq!(summary[4]["command"], "ssh cheul-x300 health");
    assert_eq!(summary[4]["exit_code"], 2);
    assert_eq!(summary[4]["error_classification"], "tool_failed");
}
