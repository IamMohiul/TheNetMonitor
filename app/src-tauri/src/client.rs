//! Talks to the background service over its named pipe.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use netmon_core::ipc::{Request, Response, PIPE_NAME};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use tokio::sync::Mutex;

const ERROR_PIPE_BUSY: i32 = 231;

pub struct Client {
    conn: Mutex<Option<BufReader<NamedPipeClient>>>,
    next_id: AtomicU64,
}

impl Client {
    pub fn new() -> Self {
        Self { conn: Mutex::new(None), next_id: AtomicU64::new(1) }
    }

    async fn connect() -> Result<NamedPipeClient> {
        for _ in 0..20 {
            match ClientOptions::new().open(PIPE_NAME) {
                Ok(c) => return Ok(c),
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
        bail!("the service is busy")
    }

    /// Sends one command and waits for its answer.
    pub async fn call<T: DeserializeOwned>(&self, cmd: &str, args: Value) -> Result<T> {
        let timeout = match cmd {
            "test_email" | "run_report" => Duration::from_secs(90),
            _ => Duration::from_secs(10),
        };
        let mut guard = self.conn.lock().await;
        let mut last_err = anyhow!("not connected");
        for _attempt in 0..2 {
            if guard.is_none() {
                match Self::connect().await {
                    Ok(c) => *guard = Some(BufReader::new(c)),
                    Err(e) => return Err(e.context("the background service is not running")),
                }
            }
            let conn = guard.as_mut().expect("connected");
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let req = Request { id, cmd: cmd.to_string(), args: args.clone() };
            let exchange = async {
                let mut line = serde_json::to_string(&req)?;
                line.push('\n');
                conn.get_mut().write_all(line.as_bytes()).await?;
                let mut reply = String::new();
                loop {
                    reply.clear();
                    if conn.read_line(&mut reply).await? == 0 {
                        bail!("the service closed the connection");
                    }
                    let resp: Response = serde_json::from_str(&reply)?;
                    if resp.id == id {
                        return Ok::<Response, anyhow::Error>(resp);
                    }
                }
            };
            match tokio::time::timeout(timeout, exchange).await {
                Ok(Ok(resp)) => {
                    if resp.ok {
                        return Ok(serde_json::from_value(resp.data)?);
                    }
                    bail!(resp.error.unwrap_or_else(|| "the service reported an error".into()));
                }
                Ok(Err(e)) => {
                    *guard = None; // broken pipe (service restarted): reconnect once
                    last_err = e;
                }
                Err(_) => {
                    *guard = None;
                    last_err = anyhow!("the service did not answer in time");
                }
            }
        }
        Err(last_err)
    }
}
