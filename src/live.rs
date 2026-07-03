use crate::error::{AppError, ErrorCode};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

pub const TRANSPORT: &str = "stdio_spawn";

#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub codex_bin: String,
    pub timeout: Duration,
}

pub fn request(options: &ClientOptions, method: &str, params: Value) -> Result<Value, AppError> {
    let mut client = AppServerClient::spawn(options)?;
    client.initialize()?;
    client.request(method, params)
}

struct AppServerClient {
    child: Child,
    stdin: ChildStdin,
    incoming: Receiver<Incoming>,
    timeout: Duration,
    next_request_id: i64,
}

enum Incoming {
    Message(Value),
    ReadError(String),
    Eof,
}

impl AppServerClient {
    fn spawn(options: &ClientOptions) -> Result<Self, AppError> {
        let mut child = Command::new(&options.codex_bin)
            .args(["app-server", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| {
                AppError::with_details(
                    ErrorCode::LiveFailed,
                    format!(
                        "failed to spawn app-server via '{}': {error}",
                        options.codex_bin
                    ),
                    json!({
                        "codex_bin": options.codex_bin,
                        "transport": TRANSPORT,
                    }),
                )
            })?;

        let stdin = child.stdin.take().ok_or_else(|| {
            AppError::new(
                ErrorCode::LiveFailed,
                "spawned app-server did not expose stdin",
            )
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            AppError::new(
                ErrorCode::LiveFailed,
                "spawned app-server did not expose stdout",
            )
        })?;

        let (tx, incoming) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => match serde_json::from_str::<Value>(&line) {
                        Ok(value) => {
                            if tx.send(Incoming::Message(value)).is_err() {
                                return;
                            }
                        }
                        Err(error) => {
                            let _ = tx.send(Incoming::ReadError(format!(
                                "failed to parse app-server JSON line: {error}"
                            )));
                            return;
                        }
                    },
                    Err(error) => {
                        let _ = tx.send(Incoming::ReadError(format!(
                            "failed to read app-server stdout: {error}"
                        )));
                        return;
                    }
                }
            }
            let _ = tx.send(Incoming::Eof);
        });

        Ok(Self {
            child,
            stdin,
            incoming,
            timeout: options.timeout,
            next_request_id: 0,
        })
    }

    fn initialize(&mut self) -> Result<(), AppError> {
        let request_id = self.next_id();
        self.send(json!({
            "id": request_id,
            "method": "initialize",
            "params": {
                "clientInfo": {
                    "name": "codex_threads",
                    "title": "codex-threads",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": {
                    "experimentalApi": false,
                    "requestAttestation": false,
                },
            },
        }))?;
        self.wait_for_response(request_id)?;
        self.send(json!({ "method": "initialized" }))?;
        Ok(())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, AppError> {
        let request_id = self.next_id();
        self.send(json!({
            "id": request_id,
            "method": method,
            "params": params,
        }))?;
        self.wait_for_response(request_id)
    }

    fn next_id(&mut self) -> i64 {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        request_id
    }

    fn send(&mut self, value: Value) -> Result<(), AppError> {
        serde_json::to_writer(&mut self.stdin, &value).map_err(|error| {
            AppError::with_details(
                ErrorCode::LiveFailed,
                format!("failed to serialize app-server request: {error}"),
                json!({ "transport": TRANSPORT }),
            )
        })?;
        self.stdin.write_all(b"\n").map_err(|error| {
            AppError::with_details(
                ErrorCode::LiveFailed,
                format!("failed to write app-server request: {error}"),
                json!({ "transport": TRANSPORT }),
            )
        })?;
        self.stdin.flush().map_err(|error| {
            AppError::with_details(
                ErrorCode::LiveFailed,
                format!("failed to flush app-server request: {error}"),
                json!({ "transport": TRANSPORT }),
            )
        })
    }

    fn wait_for_response(&mut self, request_id: i64) -> Result<Value, AppError> {
        loop {
            let incoming = self.incoming.recv_timeout(self.timeout).map_err(|error| {
                AppError::with_details(
                    ErrorCode::LiveFailed,
                    format!("timed out waiting for app-server response: {error}"),
                    json!({
                        "request_id": request_id,
                        "timeout_ms": self.timeout.as_millis(),
                        "transport": TRANSPORT,
                    }),
                )
            })?;

            match incoming {
                Incoming::Message(value) => {
                    if value.get("id").and_then(Value::as_i64) == Some(request_id) {
                        if let Some(result) = value.get("result") {
                            return Ok(result.clone());
                        }
                        if let Some(error) = value.get("error") {
                            return Err(AppError::with_details(
                                ErrorCode::LiveFailed,
                                "app-server returned an error",
                                json!({
                                    "request_id": request_id,
                                    "app_server_error": error,
                                    "transport": TRANSPORT,
                                }),
                            ));
                        }
                        return Err(AppError::with_details(
                            ErrorCode::LiveFailed,
                            "app-server response did not contain result or error",
                            json!({
                                "request_id": request_id,
                                "response": value,
                                "transport": TRANSPORT,
                            }),
                        ));
                    }

                    if value.get("id").is_some() && value.get("method").is_some() {
                        self.reject_server_request(&value)?;
                    }
                }
                Incoming::ReadError(message) => {
                    return Err(AppError::with_details(
                        ErrorCode::LiveFailed,
                        message,
                        json!({ "transport": TRANSPORT }),
                    ));
                }
                Incoming::Eof => {
                    return Err(AppError::with_details(
                        ErrorCode::LiveFailed,
                        "app-server closed stdout before returning a response",
                        json!({
                            "request_id": request_id,
                            "transport": TRANSPORT,
                        }),
                    ));
                }
            }
        }
    }

    fn reject_server_request(&mut self, request: &Value) -> Result<(), AppError> {
        let Some(request_id) = request.get("id").cloned() else {
            return Ok(());
        };
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("<unknown>");
        self.send(json!({
            "id": request_id,
            "error": {
                "code": -32000,
                "message": format!("codex-threads live does not support app-server server request `{method}` in this command"),
            }
        }))
    }
}

impl Drop for AppServerClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
