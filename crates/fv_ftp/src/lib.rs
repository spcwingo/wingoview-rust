use fv_core::{Error, Result};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct FtpOptions {
    pub username: String,
    pub password: String,
    pub require_tls: bool,
    pub timeout: Duration,
}

impl Default for FtpOptions {
    fn default() -> Self {
        Self {
            username: "anonymous".into(),
            password: String::new(),
            require_tls: false,
            timeout: Duration::from_secs(60),
        }
    }
}

pub fn upload(url: &str, source: &Path, options: &FtpOptions) -> Result<()> {
    run(url, options, Operation::Upload(source))
}

pub fn download(url: &str, destination: &Path, options: &FtpOptions) -> Result<()> {
    let result = run(url, options, Operation::Download(destination));
    if result.is_err() {
        let _ = fs::remove_file(destination);
    }
    result
}

enum Operation<'a> {
    Upload(&'a Path),
    Download(&'a Path),
}

fn run(url: &str, options: &FtpOptions, operation: Operation<'_>) -> Result<()> {
    if !(url.starts_with("ftp://") || url.starts_with("ftps://")) {
        return Err(Error::Invalid("FTP URL must use ftp:// or ftps://".into()));
    }
    if options.timeout.is_zero() {
        return Err(Error::Invalid("FTP timeout must be positive".into()));
    }
    let mut configuration =
        String::from("silent\nshow-error\nfail\nftp-pasv\nconnect-timeout = \"10\"\n");
    configuration.push_str(&format!(
        "max-time = \"{}\"\n",
        options.timeout.as_secs().max(1)
    ));
    configuration.push_str(&format!(
        "user = \"{}:{}\"\n",
        config_value(&options.username)?,
        config_value(&options.password)?
    ));
    if options.require_tls {
        configuration.push_str("ssl-reqd\n");
    }
    let mut command = Command::new("curl");
    command.arg("--config").arg("-");
    match operation {
        Operation::Upload(path) => {
            command.arg("--upload-file").arg(path).arg(url);
        }
        Operation::Download(path) => {
            command.arg("--output").arg(path).arg(url);
        }
    }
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
            "FTP operation failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

fn config_value(value: &str) -> Result<String> {
    if value.contains(['\0', '\r', '\n']) {
        return Err(Error::Invalid(
            "FTP credentials cannot contain NUL or newlines".into(),
        ));
    }
    Ok(value.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    struct Server {
        url: String,
        received: Arc<Mutex<Vec<u8>>>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl Server {
        fn start(upload: bool, payload: &'static [u8]) -> Self {
            let control = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let data = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = control.local_addr().unwrap().port();
            let data_port = data.local_addr().unwrap().port();
            let received = Arc::new(Mutex::new(Vec::new()));
            let shared = Arc::clone(&received);
            let thread = thread::spawn(move || {
                let (mut stream, _) = control.accept().unwrap();
                stream.write_all(b"220 test FTP server\r\n").unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap() == 0 {
                        break;
                    }
                    let command = line.trim_end().to_ascii_uppercase();
                    match command.as_str() {
                        value if value.starts_with("USER ") => {
                            stream.write_all(b"331 password required\r\n").unwrap()
                        }
                        value if value == "PASS" || value.starts_with("PASS ") => {
                            stream.write_all(b"230 logged in\r\n").unwrap()
                        }
                        "TYPE I" | "TYPE A" | "PBSZ 0" | "PROT P" | "STRU F" => {
                            stream.write_all(b"200 okay\r\n").unwrap()
                        }
                        "PWD" => stream
                            .write_all(b"257 \"/\" is current directory\r\n")
                            .unwrap(),
                        value if value.starts_with("CWD ") => {
                            stream.write_all(b"250 directory changed\r\n").unwrap()
                        }
                        "REST 0" => stream.write_all(b"350 restart accepted\r\n").unwrap(),
                        "EPSV" => {
                            write!(
                                stream,
                                "229 Entering Extended Passive Mode (|||{data_port}|)\r\n"
                            )
                            .unwrap();
                        }
                        value if value.starts_with("OPTS ") || value.starts_with("NOOP") => {
                            stream.write_all(b"200 okay\r\n").unwrap();
                        }
                        value if !upload && value.starts_with("SIZE ") => {
                            write!(stream, "213 {}\r\n", payload.len()).unwrap();
                        }
                        value if value.starts_with("SIZE ") || value.starts_with("MDTM ") => {
                            stream.write_all(b"550 unavailable\r\n").unwrap();
                        }
                        value if upload && value.starts_with("STOR ") => {
                            stream.write_all(b"150 sending data\r\n").unwrap();
                            let (mut data_stream, _) = data.accept().unwrap();
                            let mut bytes = Vec::new();
                            std::io::Read::read_to_end(&mut data_stream, &mut bytes).unwrap();
                            *shared.lock().unwrap() = bytes;
                            stream.write_all(b"226 transfer complete\r\n").unwrap();
                        }
                        value if !upload && value.starts_with("RETR ") => {
                            stream.write_all(b"150 sending data\r\n").unwrap();
                            let (mut data_stream, _) = data.accept().unwrap();
                            data_stream.write_all(payload).unwrap();
                            drop(data_stream);
                            stream.write_all(b"226 transfer complete\r\n").unwrap();
                        }
                        "QUIT" => {
                            stream.write_all(b"221 goodbye\r\n").unwrap();
                            break;
                        }
                        other => {
                            eprintln!("unsupported test FTP command: {other}");
                            stream.write_all(b"500 unsupported\r\n").unwrap();
                        }
                    }
                }
            });
            Self {
                url: format!("ftp://127.0.0.1:{port}/image.bin"),
                received,
                thread: Some(thread),
            }
        }

        fn finish(mut self) {
            let _ = self.thread.take().unwrap().join();
        }
    }

    fn temp_dir() -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("iv-ftp-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn uploads_real_bytes_to_ftp_server() {
        let directory = temp_dir();
        let source = directory.join("source.bin");
        let bytes = b"FTP upload payload\0\xff";
        fs::write(&source, bytes).unwrap();
        let server = Server::start(true, b"");
        upload(
            &server.url,
            &source,
            &FtpOptions {
                timeout: Duration::from_secs(5),
                ..FtpOptions::default()
            },
        )
        .unwrap();
        assert_eq!(&*server.received.lock().unwrap(), bytes);
        server.finish();
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn downloads_real_bytes_from_ftp_server() {
        let directory = temp_dir();
        let destination = directory.join("download.bin");
        let server = Server::start(false, b"FTP download payload\0\xff");
        download(
            &server.url,
            &destination,
            &FtpOptions {
                timeout: Duration::from_secs(5),
                ..FtpOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            fs::read(&destination).unwrap(),
            b"FTP download payload\0\xff"
        );
        server.finish();
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_urls_and_credentials_are_rejected_before_network_access() {
        let directory = temp_dir();
        let source = directory.join("source.bin");
        fs::write(&source, b"data").unwrap();
        assert!(upload("file:///tmp/source", &source, &FtpOptions::default()).is_err());
        assert!(
            upload(
                "ftp://localhost/image",
                &source,
                &FtpOptions {
                    username: "bad\nuser".into(),
                    ..FtpOptions::default()
                }
            )
            .is_err()
        );
        fs::remove_dir_all(directory).unwrap();
    }
}
