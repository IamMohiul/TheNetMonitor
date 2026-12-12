//! Named-pipe server the desktop app talks to (one JSON request per line).

use std::sync::Arc;

use anyhow::{anyhow, Result};
use netmon_core::ipc::{cmd, RangeArgs, Request, Response, SetSettingsArgs, TimelineArgs, PIPE_NAME};
use netmon_core::timeutil::{local_secs, now_unix};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows::core::w;
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};

use crate::engine::Engine;

/// SYSTEM and Administrators: full access. Signed-in (interactive) users:
/// read and write, so the app works without administrator rights.
fn security_attributes() -> Result<usize> {
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)"),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )?;
    }
    let sa = Box::new(SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    });
    // Lives for the whole process.
    Ok(Box::into_raw(sa) as usize)
}

pub async fn serve(engine: Arc<Engine>) -> Result<()> {
    let sa = security_attributes()?;
    let mut first = true;
    loop {
        let server = unsafe {
            ServerOptions::new()
                .first_pipe_instance(first)
                .create_with_security_attributes_raw(PIPE_NAME, sa as *mut core::ffi::c_void)?
        };
        first = false;
        server.connect().await?;
        let e = engine.clone();
        tokio::spawn(async move {
            let _ = handle(server, e).await;
        });
    }
}

async fn handle(pipe: NamedPipeServer, engine: Arc<Engine>) -> Result<()> {
    let (rd, mut wr) = tokio::io::split(pipe);
    let mut lines = BufReader::new(rd).lines();
    while let Some(line) = lines.next_line().await? {
        let resp = match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                let id = req.id;
                let e = engine.clone();
                let result = tokio::task::spawn_blocking(move || dispatch(&e, req))
                    .await
                    .map_err(|e| anyhow!("internal error: {e}"))
                    .and_then(|r| r);
                match result {
                    Ok(data) => Response { id, ok: true, data, error: None },
                    Err(err) => Response { id, ok: false, data: Value::Null, error: Some(err.to_string()) },
                }
            }
            Err(err) => Response { id: 0, ok: false, data: Value::Null, error: Some(format!("bad request: {err}")) },
        };
        let mut out = serde_json::to_string(&resp)?;
        out.push('\n');
        wr.write_all(out.as_bytes()).await?;
    }
    Ok(())
}

fn dispatch(e: &Engine, req: Request) -> Result<Value> {
    Ok(match req.cmd.as_str() {
        cmd::PING => json!(netmon_core::VERSION),
        cmd::LIVE => serde_json::to_value(&e.collector.lock().live)?,
        cmd::SERIES => {
            let seconds = req.args.get("seconds").and_then(Value::as_u64).unwrap_or(120) as usize;
            serde_json::to_value(e.collector.lock().series_since(seconds))?
        }
        cmd::USAGE => {
            let a: RangeArgs = serde_json::from_value(req.args)?;
            e.flush();
            serde_json::to_value(e.db.lock().usage(a.from, a.to)?)?
        }
        cmd::TIMELINE => {
            let a: TimelineArgs = serde_json::from_value(req.args)?;
            e.flush();
            serde_json::to_value(e.db.lock().timeline(a.from, a.to, a.bucket)?)?
        }
        cmd::GET_SETTINGS => {
            let mut s = e.settings.lock().clone();
            s.email.password_set = crate::settings::password().is_some();
            serde_json::to_value(s)?
        }
        cmd::SET_SETTINGS => {
            let a: SetSettingsArgs = serde_json::from_value(req.args)?;
            if let Some(pw) = &a.new_password {
                crate::settings::set_password(pw)?;
            }
            crate::settings::save(&a.settings)?;
            let mut saved = crate::settings::load();
            let old_plan = std::mem::replace(&mut *e.settings.lock(), saved.clone()).plan;
            // A changed limit re-arms the alerts for this period.
            let p = &saved.plan;
            if (old_plan.enabled, old_plan.limit_bytes, old_plan.reset_day, old_plan.warn_percent, old_plan.count_upload)
                != (p.enabled, p.limit_bytes, p.reset_day, p.warn_percent, p.count_upload)
            {
                e.plan.lock().reset_alerts(&e.db.lock());
            }
            // Lift the block if it no longer applies (plan off, cut-off off, or limit raised).
            {
                let mut plan = e.plan.lock();
                if plan.blocked {
                    let used = plan.used(&saved);
                    if !saved.plan.enabled || !saved.plan.cut_off || used < saved.plan.limit_bytes {
                        crate::plan::unblock_internet()?;
                        plan.blocked = false;
                    }
                }
            }
            saved.email.password_set = crate::settings::password().is_some();
            crate::info!("settings updated");
            serde_json::to_value(saved)?
        }
        cmd::RESTORE_NETWORK => {
            crate::plan::unblock_internet()?;
            e.plan.lock().blocked = false;
            crate::info!("internet restored from the app");
            Value::Bool(true)
        }
        cmd::TEST_EMAIL => {
            let s = e.settings.lock().clone();
            let body = format!(
                "This is a test message from TheNetMonitor on {} ({}).\n\nEmail alerts are working.",
                std::env::var("COMPUTERNAME").unwrap_or_default(),
                chrono::Local::now().format("%Y-%m-%d %H:%M"),
            );
            crate::mailer::send(&s.email, "TheNetMonitor: test email", &body, &[])?;
            Value::Bool(true)
        }
        cmd::RUN_REPORT => {
            let files = e.run_scheduled_report(true)?;
            json!(files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>())
        }
        other => return Err(anyhow!("unknown command: {other}")),
    })
}

#[allow(dead_code)]
fn now_local() -> i64 {
    local_secs(now_unix())
}
