use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use wv_core::{Error, Result};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct EmailOptions {
    pub server: String,
    pub from: String,
    pub to: Vec<String>,
    pub subject: String,
    pub username: String,
    pub password: String,
    pub require_tls: bool,
    pub timeout: Duration,
}

impl Default for EmailOptions {
    fn default() -> Self {
        Self {
            server: "smtp://localhost:25".into(),
            from: String::new(),
            to: Vec::new(),
            subject: "WingoView image".into(),
            username: String::new(),
            password: String::new(),
            require_tls: false,
            timeout: Duration::from_secs(60),
        }
    }
}

pub fn send(options: &EmailOptions, attachment: &Path) -> Result<()> {
    validate(options)?;
    let message = build_message(options, attachment)?;
    let path = temporary_message_path();
    let write_result = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(&message));
    if let Err(source) = write_result {
        return Err(Error::Io { path, source });
    }
    let result = send_message_file(options, &path);
    let _ = fs::remove_file(&path);
    result
}

pub fn build_message(options: &EmailOptions, attachment: &Path) -> Result<Vec<u8>> {
    validate(options)?;
    let bytes = fs::read(attachment).map_err(|source| Error::Io {
        path: attachment.to_owned(),
        source,
    })?;
    let filename = attachment
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_else(|| "image.bin".into())
        .replace(['\r', '\n', '\0'], "")
        .replace(['\\', '"'], "_");
    let mut message = String::new();
    message.push_str("From: ");
    message.push_str(&options.from);
    message.push_str("\r\nTo: ");
    message.push_str(&options.to.join(", "));
    message.push_str("\r\nSubject: ");
    message.push_str(&encoded_subject(&options.subject));
    message.push_str("\r\nMIME-Version: 1.0\r\n");
    message.push_str("Content-Type: multipart/mixed; boundary=\"iv-boundary\"\r\n\r\n");
    message.push_str("--iv-boundary\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n");
    message.push_str("WingoView image attachment.\r\n");
    message.push_str("--iv-boundary\r\nContent-Type: ");
    message.push_str(media_type(attachment));
    message.push_str("\r\nContent-Transfer-Encoding: base64\r\n");
    message.push_str(&format!(
        "Content-Disposition: attachment; filename=\"{filename}\"\r\n\r\n"
    ));
    let encoded = BASE64.encode(bytes);
    for chunk in encoded.as_bytes().chunks(76) {
        message.push_str(std::str::from_utf8(chunk).expect("base64 is ASCII"));
        message.push_str("\r\n");
    }
    message.push_str("--iv-boundary--\r\n.\r\n");
    Ok(message.into_bytes())
}

fn validate(options: &EmailOptions) -> Result<()> {
    if !(options.server.starts_with("smtp://") || options.server.starts_with("smtps://")) {
        return Err(Error::Invalid(
            "SMTP server must use smtp:// or smtps://".into(),
        ));
    }
    if options.to.is_empty() {
        return Err(Error::Invalid(
            "at least one email recipient is required".into(),
        ));
    }
    for value in std::iter::once(&options.from).chain(options.to.iter()) {
        if value.is_empty() || !value.is_ascii() || value.contains(['\0', '\r', '\n']) {
            return Err(Error::Invalid(
                "email addresses must be nonempty single-line ASCII".into(),
            ));
        }
    }
    if options.timeout.is_zero() {
        return Err(Error::Invalid("SMTP timeout must be positive".into()));
    }
    if options.subject.contains(['\0', '\r', '\n'])
        || options.username.contains(['\0', '\r', '\n'])
        || options.password.contains(['\0', '\r', '\n'])
    {
        return Err(Error::Invalid(
            "email fields cannot contain NUL or newlines".into(),
        ));
    }
    Ok(())
}

fn encoded_subject(subject: &str) -> String {
    if subject.is_ascii() && subject.bytes().all(|byte| (32..=126).contains(&byte)) {
        subject.to_owned()
    } else {
        format!("=?UTF-8?B?{}?=", BASE64.encode(subject))
    }
}

fn media_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "webp" => "image/webp",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

fn send_message_file(options: &EmailOptions, message: &Path) -> Result<()> {
    let mut configuration = String::from("silent\nshow-error\nfail\nconnect-timeout = \"10\"\n");
    configuration.push_str(&format!(
        "max-time = \"{}\"\n",
        options.timeout.as_secs().max(1)
    ));
    if !options.username.is_empty() {
        configuration.push_str(&format!(
            "user = \"{}:{}\"\n",
            config_value(&options.username)?,
            config_value(&options.password)?
        ));
    }
    if options.require_tls {
        configuration.push_str("ssl-reqd\n");
    }
    let mut command = Command::new("curl");
    command
        .arg("--config")
        .arg("-")
        .arg("--upload-file")
        .arg(message)
        .arg("--mail-from")
        .arg(&options.from);
    for recipient in &options.to {
        command.arg("--mail-rcpt").arg(recipient);
    }
    command.arg(&options.server);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Error::Unsupported(format!("curl is unavailable: {error}")))?;
    let write_result = child
        .stdin
        .take()
        .expect("piped curl stdin")
        .write_all(configuration.as_bytes());
    let output = child
        .wait_with_output()
        .map_err(|error| Error::Invalid(format!("could not wait for curl: {error}")))?;
    write_result.map_err(|error| Error::Invalid(format!("could not configure curl: {error}")))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "email delivery failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

fn config_value(value: &str) -> Result<String> {
    Ok(value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn temporary_message_path() -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock after Unix epoch")
        .as_nanos();
    std::env::temp_dir().join(format!("iv-email-{}-{nonce}.eml", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    fn options(server: String) -> EmailOptions {
        EmailOptions {
            server,
            from: "sender@example.test".into(),
            to: vec!["recipient@example.test".into()],
            ..EmailOptions::default()
        }
    }

    #[test]
    fn smtp_delivers_mime_attachment_to_real_server() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let received = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&received);
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(b"220 test SMTP server\r\n").unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let command = line.trim_end().to_ascii_uppercase();
                if command.starts_with("EHLO") || command.starts_with("HELO") {
                    stream.write_all(b"250 localhost\r\n").unwrap();
                } else if command.starts_with("MAIL FROM:") || command.starts_with("RCPT TO:") {
                    stream.write_all(b"250 accepted\r\n").unwrap();
                } else if command == "DATA" {
                    stream.write_all(b"354 send message\r\n").unwrap();
                    let mut message = Vec::new();
                    loop {
                        line.clear();
                        reader.read_line(&mut line).unwrap();
                        if line == ".\r\n" {
                            break;
                        }
                        message.extend_from_slice(line.as_bytes());
                    }
                    *shared.lock().unwrap() = message;
                    stream.write_all(b"250 queued\r\n").unwrap();
                } else if command == "QUIT" {
                    stream.write_all(b"221 goodbye\r\n").unwrap();
                    break;
                } else {
                    stream.write_all(b"250 okay\r\n").unwrap();
                }
            }
        });
        let directory = std::env::temp_dir().join(format!("iv-email-test-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let attachment = directory.join("pixel.png");
        fs::write(&attachment, [0, 1, 2, 253, 254, 255]).unwrap();
        send(&options(format!("smtp://127.0.0.1:{port}")), &attachment).unwrap();
        server.join().unwrap();
        let message = received.lock().unwrap();
        let text = String::from_utf8_lossy(&message);
        assert!(text.contains("Content-Disposition: attachment; filename=\"pixel.png\""));
        let encoded = text
            .split("\r\n\r\n")
            .last()
            .unwrap()
            .split("\r\n--iv-boundary--")
            .next()
            .unwrap()
            .replace("\r\n", "");
        assert_eq!(BASE64.decode(encoded).unwrap(), [0, 1, 2, 253, 254, 255]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn header_injection_and_missing_recipients_are_rejected() {
        let directory =
            std::env::temp_dir().join(format!("iv-email-invalid-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let attachment = directory.join("pixel.png");
        fs::write(&attachment, b"x").unwrap();
        let mut invalid = options("smtp://localhost:25".into());
        invalid.from = "sender@example.test\r\nBcc: other@example.test".into();
        assert!(build_message(&invalid, &attachment).is_err());
        let mut missing = options("smtp://localhost:25".into());
        missing.to.clear();
        assert!(build_message(&missing, &attachment).is_err());
        fs::remove_dir_all(directory).unwrap();
    }
}
