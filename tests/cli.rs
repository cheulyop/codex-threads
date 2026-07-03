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

#[cfg(unix)]
fn fake_app_server(temp: &TempDir, mode: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = temp.path().join(format!("fake-codex-{mode}"));
    let script = format!(
        r#"#!/bin/sh
mode="{mode}"
: > "$FAKE_APP_SERVER_LOG"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$FAKE_APP_SERVER_LOG"
  case "$line" in
    *'"method":"initialize"'*)
      printf '%s\n' '{{"id":0,"result":{{"userAgent":"fake-codex","codexHome":"/tmp/codex","platformFamily":"unix","platformOs":"macos"}}}}'
      ;;
    *'"method":"thread/list"'*)
      if [ "$mode" != "list" ]; then
        printf '%s\n' '{{"id":1,"error":{{"code":-32000,"message":"unexpected list"}}}}'
        exit 0
      fi
      printf '%s\n' '{{"id":1,"result":{{"data":[{{"id":"live-thread-1","sessionId":"live-thread-1","forkedFromId":null,"parentThreadId":null,"preview":"Live preview","ephemeral":false,"modelProvider":"openai","createdAt":1780000000,"updatedAt":1780000100,"recencyAt":1780000100,"status":"notLoaded","path":"/tmp/live.jsonl","cwd":"/tmp/project","cliVersion":"0.1.0","source":"appServer","threadSource":null,"agentNickname":null,"agentRole":null,"gitInfo":null,"name":"Live thread","turns":[]}}],"nextCursor":"cursor-next","backwardsCursor":"cursor-prev"}}}}'
      exit 0
      ;;
    *'"method":"thread/read"'*)
      if [ "$mode" != "read" ]; then
        printf '%s\n' '{{"id":1,"error":{{"code":-32000,"message":"unexpected read"}}}}'
        exit 0
      fi
      printf '%s\n' '{{"id":1,"result":{{"thread":{{"id":"live-thread-1","sessionId":"live-thread-1","forkedFromId":null,"parentThreadId":null,"preview":"Live preview","ephemeral":false,"modelProvider":"openai","createdAt":1780000000,"updatedAt":1780000100,"recencyAt":1780000100,"status":"notLoaded","path":"/tmp/live.jsonl","cwd":"/tmp/project","cliVersion":"0.1.0","source":"appServer","threadSource":null,"agentNickname":null,"agentRole":null,"gitInfo":null,"name":"Live thread","turns":[{{"id":"turn-1","items":[],"itemsView":"full","status":"completed","error":null,"startedAt":1780000001,"completedAt":1780000002,"durationMs":1000}}]}}}}}}'
      exit 0
      ;;
    *'"method":"turn/start"'*)
      if [ "$mode" != "send" ]; then
        printf '%s\n' '{{"id":1,"error":{{"code":-32000,"message":"unexpected turn start"}}}}'
        exit 0
      fi
      printf '%s\n' '{{"id":1,"result":{{"turn":{{"id":"turn-send-1","items":[],"itemsView":"full","status":"running","error":null,"startedAt":1780000200,"completedAt":null,"durationMs":null}}}}}}'
      exit 0
      ;;
  esac
done
"#
    );
    fs::write(&path, script).expect("write fake app-server");
    let mut permissions = fs::metadata(&path).expect("fake metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("chmod fake app-server");
    path
}

#[cfg(unix)]
fn read_fake_app_server_log(path: &Path) -> Vec<Value> {
    fs::read_to_string(path)
        .expect("read fake app-server log")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("fake app-server JSON line"))
        .collect()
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

#[cfg(unix)]
#[test]
fn live_threads_list_uses_app_server_thread_list() {
    let temp = copied_fixture_home();
    let codex_bin = fake_app_server(&temp, "list");
    let log_path = temp.path().join("fake-app-server-list.log");

    let output = bin(&temp)
        .env("FAKE_APP_SERVER_LOG", &log_path)
        .args([
            "--json",
            "live",
            "--codex-bin",
            codex_bin.to_str().expect("utf8 fake path"),
            "threads",
            "list",
            "--limit",
            "3",
            "--order",
            "asc",
            "--cwd",
            "/tmp/project",
            "--search-term",
            "needle",
            "--archived",
            "--use-state-db-only",
        ])
        .output()
        .expect("live list output");
    let status = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let json = serde_json::from_str::<Value>(&stdout).expect("json stdout");

    assert_eq!(status, 0);
    assert_eq!(json["ok"], true);
    assert_eq!(json["command"], "live threads list");
    assert_eq!(json["data"]["backend"], "app_server");
    assert_eq!(json["data"]["transport"], "stdio_spawn");
    assert_eq!(json["data"]["next_cursor"], "cursor-next");
    assert_eq!(json["data"]["backwards_cursor"], "cursor-prev");
    assert_eq!(json["data"]["items"][0]["id"], "live-thread-1");

    let log = read_fake_app_server_log(&log_path);
    assert_eq!(log[0]["method"], "initialize");
    assert_eq!(log[0]["params"]["clientInfo"]["name"], "codex_threads");
    assert_eq!(log[1]["method"], "initialized");
    assert_eq!(log[2]["method"], "thread/list");
    assert_eq!(log[2]["params"]["limit"], 3);
    assert_eq!(log[2]["params"]["sortDirection"], "asc");
    assert_eq!(log[2]["params"]["cwd"], "/tmp/project");
    assert_eq!(log[2]["params"]["searchTerm"], "needle");
    assert_eq!(log[2]["params"]["archived"], true);
    assert_eq!(log[2]["params"]["useStateDbOnly"], true);
}

#[cfg(unix)]
#[test]
fn live_threads_read_uses_app_server_thread_read() {
    let temp = copied_fixture_home();
    let codex_bin = fake_app_server(&temp, "read");
    let log_path = temp.path().join("fake-app-server-read.log");

    let output = bin(&temp)
        .env("FAKE_APP_SERVER_LOG", &log_path)
        .args([
            "--json",
            "live",
            "--codex-bin",
            codex_bin.to_str().expect("utf8 fake path"),
            "threads",
            "read",
            "live-thread-1",
            "--include-turns",
        ])
        .output()
        .expect("live read output");
    let status = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let json = serde_json::from_str::<Value>(&stdout).expect("json stdout");

    assert_eq!(status, 0);
    assert_eq!(json["ok"], true);
    assert_eq!(json["command"], "live threads read");
    assert_eq!(json["data"]["thread"]["id"], "live-thread-1");
    assert_eq!(json["data"]["thread"]["turns"][0]["id"], "turn-1");
    assert_eq!(json["data"]["include_turns"], true);

    let log = read_fake_app_server_log(&log_path);
    assert_eq!(log[0]["method"], "initialize");
    assert_eq!(log[1]["method"], "initialized");
    assert_eq!(log[2]["method"], "thread/read");
    assert_eq!(log[2]["params"]["threadId"], "live-thread-1");
    assert_eq!(log[2]["params"]["includeTurns"], true);
}

#[cfg(unix)]
#[test]
fn live_messages_send_requires_yes_before_spawning_app_server() {
    let temp = copied_fixture_home();
    let codex_bin = fake_app_server(&temp, "send");
    let log_path = temp.path().join("fake-app-server-send-without-yes.log");

    let output = bin(&temp)
        .env("FAKE_APP_SERVER_LOG", &log_path)
        .args([
            "--json",
            "live",
            "--codex-bin",
            codex_bin.to_str().expect("utf8 fake path"),
            "messages",
            "send",
            "--thread",
            "live-thread-1",
            "--text",
            "Hello from CLI",
        ])
        .output()
        .expect("live send without yes output");
    let status = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let json = serde_json::from_str::<Value>(&stdout).expect("json stdout");

    assert_eq!(status, 2);
    assert_eq!(json["ok"], false);
    assert_eq!(json["command"], "live messages send");
    assert_eq!(json["error"]["code"], "usage_error");
    assert_eq!(json["error"]["details"]["retry_with"], "--yes");
    assert!(
        !log_path.exists(),
        "app-server should not be spawned until --yes is present"
    );
}

#[cfg(unix)]
#[test]
fn live_messages_send_detach_uses_app_server_turn_start() {
    let temp = copied_fixture_home();
    let codex_bin = fake_app_server(&temp, "send");
    let log_path = temp.path().join("fake-app-server-send.log");

    let output = bin(&temp)
        .env("FAKE_APP_SERVER_LOG", &log_path)
        .args([
            "--json",
            "live",
            "--codex-bin",
            codex_bin.to_str().expect("utf8 fake path"),
            "messages",
            "send",
            "--thread",
            "live-thread-1",
            "--text",
            "Hello from CLI",
            "--client-user-message-id",
            "client-msg-1",
            "--detach",
            "--yes",
        ])
        .output()
        .expect("live send output");
    let status = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let json = serde_json::from_str::<Value>(&stdout).expect("json stdout");

    assert_eq!(status, 0);
    assert_eq!(json["ok"], true);
    assert_eq!(json["command"], "live messages send");
    assert_eq!(json["data"]["backend"], "app_server");
    assert_eq!(json["data"]["transport"], "stdio_spawn");
    assert_eq!(json["data"]["thread_id"], "live-thread-1");
    assert_eq!(json["data"]["turn_id"], "turn-send-1");
    assert_eq!(json["data"]["client_user_message_id"], "client-msg-1");
    assert_eq!(json["data"]["submitted"], true);
    assert_eq!(json["data"]["mode"], "detach");
    assert_eq!(json["data"]["turn"]["id"], "turn-send-1");

    let log = read_fake_app_server_log(&log_path);
    assert_eq!(log[0]["method"], "initialize");
    assert_eq!(log[1]["method"], "initialized");
    assert_eq!(log[2]["method"], "turn/start");
    assert_eq!(log[2]["params"]["threadId"], "live-thread-1");
    assert_eq!(log[2]["params"]["clientUserMessageId"], "client-msg-1");
    assert_eq!(log[2]["params"]["input"][0]["type"], "text");
    assert_eq!(log[2]["params"]["input"][0]["text"], "Hello from CLI");
    assert_eq!(
        log[2]["params"]["input"][0]["text_elements"]
            .as_array()
            .expect("text_elements array")
            .len(),
        0
    );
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
