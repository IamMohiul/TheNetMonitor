//! Sends alert and report emails over SMTP.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message, SmtpTransport, Transport};
use netmon_core::model::{EmailSettings, SmtpSecurity};

pub fn is_configured(e: &EmailSettings) -> bool {
    !e.smtp_host.trim().is_empty() && !e.from.trim().is_empty() && !e.to.trim().is_empty()
}

pub fn send(e: &EmailSettings, subject: &str, body: &str, attachments: &[PathBuf]) -> Result<()> {
    if !is_configured(e) {
        bail!("Email is not set up (server, sender and recipient are needed).");
    }
    let from: Mailbox = e.from.trim().parse().map_err(|_| anyhow!("Invalid sender address: {}", e.from))?;
    let mut builder = Message::builder().from(from).subject(subject);
    for addr in e.to.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
        let mb: Mailbox = addr.parse().map_err(|_| anyhow!("Invalid recipient address: {addr}"))?;
        builder = builder.to(mb);
    }

    let message = if attachments.is_empty() {
        builder.header(ContentType::TEXT_PLAIN).body(body.to_string())?
    } else {
        let mut mp = MultiPart::mixed().singlepart(SinglePart::plain(body.to_string()));
        for path in attachments {
            let bytes = std::fs::read(path)?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let ct = if name.ends_with(".pdf") {
                ContentType::parse("application/pdf")?
            } else {
                ContentType::parse("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")?
            };
            mp = mp.singlepart(Attachment::new(name).body(bytes, ct));
        }
        builder.multipart(mp)?
    };

    let host = e.smtp_host.trim();
    let mut transport = match e.security {
        SmtpSecurity::Tls => SmtpTransport::relay(host)?,
        SmtpSecurity::Starttls => SmtpTransport::starttls_relay(host)?,
        SmtpSecurity::None => SmtpTransport::builder_dangerous(host),
    }
    .port(e.smtp_port)
    .timeout(Some(Duration::from_secs(30)));
    if !e.username.trim().is_empty() {
        let password = crate::settings::password().unwrap_or_default();
        transport = transport.credentials(Credentials::new(e.username.trim().to_string(), password));
    }
    transport.build().send(&message)?;
    Ok(())
}
