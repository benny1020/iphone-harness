use crate::device::Usb;
use crate::lease::Lease;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::NamedTempFile;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::time::timeout;

const PORT: u16 = 43125;
const HEADER_LIMIT: u64 = 4096;
const CAPTURE_LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Operation {
    Status,
    Photo,
    Audio,
    Video,
    Stop,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u8,
    operation: Operation,
    code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    camera: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    microphone: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    request: Request,
    output: Option<PathBuf>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Header {
    ok: bool,
    bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    mime: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    camera_allowed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    microphone_allowed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recording: Option<bool>,
}

impl Operation {
    pub(crate) fn output(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Photo => Some(("image/jpeg", "jpg")),
            Self::Audio => Some(("audio/mp4", "m4a")),
            Self::Video => Some(("video/quicktime", "mov")),
            Self::Status | Self::Stop => None,
        }
    }
}

impl Input {
    fn validate(&self) -> Result<()> {
        let r = &self.request;
        ensure!(r.version == 1, "unsupported media protocol");
        ensure!(
            r.code.len() == 8 && r.code.bytes().all(|b| b.is_ascii_digit()),
            "expected the companion's eight-digit code"
        );
        match r.camera.as_deref() {
            Some("front" | "back")
                if matches!(r.operation, Operation::Photo | Operation::Video) => {}
            None => {}
            _ => bail!("camera must be front or back for a photo or video"),
        }
        match r.operation {
            Operation::Video | Operation::Audio => ensure!(
                r.seconds.is_some_and(|n| (1..=120).contains(&n)),
                "recordings require 1 to 120 seconds"
            ),
            _ => ensure!(r.seconds.is_none(), "only a recording takes a duration"),
        }
        ensure!(
            r.microphone.is_none() || matches!(r.operation, Operation::Video),
            "microphone applies to video"
        );
        match (r.operation.output(), self.output.as_deref()) {
            (Some((_, expected)), Some(path)) => {
                ensure!(
                    path.extension().and_then(|p| p.to_str()) == Some(expected),
                    "expected a .{expected} output file"
                );
                ensure!(!path.symlink_metadata().is_ok(), "output already exists");
            }
            (None, None) => {}
            _ => bail!("capture requires a new output path; status and stop use no output path"),
        }
        Ok(())
    }
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    input: &Input,
) -> Result<Header> {
    let mut request = serde_json::to_vec(&input.request)?;
    request.push(b'\n');
    stream
        .write_all(&request)
        .await
        .context("send media request")?;

    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    (&mut reader)
        .take(HEADER_LIMIT + 1)
        .read_until(b'\n', &mut line)
        .await?;
    ensure!(
        line.last() == Some(&b'\n') && line.len() as u64 <= HEADER_LIMIT,
        "invalid media response header"
    );
    let header: Header = serde_json::from_slice(&line)
        .map_err(|_| anyhow::anyhow!("invalid media response header"))?;
    if !header.ok {
        let message = match header.error.as_deref() {
            Some("code") => "the companion rejected the session code",
            Some("permission") => {
                "grant the required camera or microphone permission on the iPhone"
            }
            Some("busy") => "a capture is already active",
            Some("no_capture") => "there is no recording to stop",
            Some("unavailable") => "the requested camera or microphone is unavailable",
            Some("capture_failed") => "the companion could not finish the capture",
            Some("inactive") => "open the Media companion and enable USB control on the iPhone",
            _ => "the companion rejected the request",
        };
        bail!("{message}");
    }
    if let Some((mime, _)) = input.request.operation.output() {
        ensure!(
            header.mime.as_deref() == Some(mime),
            "unexpected capture format"
        );
        ensure!(
            (1..=CAPTURE_LIMIT).contains(&header.bytes),
            "invalid capture length"
        );
        save(
            reader,
            input.output.as_deref().context("missing output path")?,
            header.bytes,
        )
        .await?;
    } else {
        ensure!(header.bytes == 0, "unexpected capture payload");
    }
    Ok(header)
}

async fn save(reader: impl AsyncRead + Unpin, path: &Path, length: u64) -> Result<()> {
    let directory = path
        .parent()
        .filter(|part| !part.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = NamedTempFile::new_in(directory).context("create a private output file")?;
    let mut file = tokio::fs::File::from_std(temp.reopen()?);
    let received = tokio::io::copy(&mut reader.take(length), &mut file)
        .await
        .context("receive capture")?;
    ensure!(
        received == length,
        "capture ended before the full file arrived"
    );
    file.sync_all().await?;
    drop(file);
    temp.persist_noclobber(path)
        .context("save the new capture")?;
    Ok(())
}

pub async fn run() -> Result<()> {
    let mut stdin = tokio::io::stdin().take(HEADER_LIMIT + 1);
    let mut payload = Vec::new();
    stdin.read_to_end(&mut payload).await?;
    ensure!(
        payload.len() as u64 <= HEADER_LIMIT,
        "media request is too large"
    );
    let input: Input =
        serde_json::from_slice(&payload).map_err(|_| anyhow::anyhow!("invalid media request"))?;
    println!("{}", serde_json::to_string(&execute(input).await?)?);
    Ok(())
}

async fn execute(input: Input) -> Result<Header> {
    input.validate()?;
    let usb = Usb::local();
    let stream = timeout(Duration::from_secs(8), usb.app_socket(PORT))
        .await
        .context("USB media connection timed out")??;
    let duration = input.request.seconds.unwrap_or(0) + 25;
    timeout(Duration::from_secs(duration), exchange(stream, &input))
        .await
        .context("media operation timed out")?
}

pub(crate) async fn capture(
    operation: Operation,
    camera: Option<String>,
    seconds: Option<u64>,
    microphone: bool,
    output: Option<PathBuf>,
    code_stdin: bool,
) -> Result<()> {
    let recording = matches!(operation, Operation::Audio | Operation::Video);
    let code = if code_stdin {
        let mut code = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(std::io::Read::take(std::io::stdin(), 32)),
            &mut code,
        )?;
        code.trim_end().to_owned()
    } else {
        rpassword::prompt_password("iPhone Media session code: ")?
    };
    let input = Input {
        request: Request {
            version: 1,
            operation,
            code,
            camera,
            seconds: seconds.or(recording.then_some(10)),
            microphone: microphone.then_some(true),
        },
        output,
    };
    input.validate()?;
    let _lease = if operation.output().is_some() {
        Some(Lease::acquire()?)
    } else {
        None
    };
    println!("{}", serde_json::to_string_pretty(&execute(input).await?)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(output: PathBuf) -> Input {
        Input {
            request: Request {
                version: 1,
                operation: Operation::Photo,
                code: "12345678".into(),
                camera: Some("back".into()),
                seconds: None,
                microphone: None,
            },
            output: Some(output),
        }
    }

    async fn simulated_peer(response: &[u8], input: Input) -> Result<Header> {
        let (client, server) = tokio::io::duplex(4096);
        let receive = async {
            let mut peer = BufReader::new(server);
            let mut line = String::new();
            peer.read_line(&mut line).await.unwrap();
            let req: Request = serde_json::from_str(&line).unwrap();
            assert_eq!(req.version, 1);
            assert!(!line.contains("output"));
            peer.get_mut().write_all(response).await.unwrap();
        };
        let (_, result) = tokio::join!(receive, exchange(client, &input));
        result
    }

    #[tokio::test]
    async fn capture_is_saved_with_private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("photo.jpg");
        let request = photo(output.clone());
        request.validate().unwrap();
        simulated_peer(
            b"{\"ok\":true,\"bytes\":3,\"mime\":\"image/jpeg\"}\nabc",
            request,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"abc");
        assert_eq!(
            std::fs::metadata(&output).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(photo(output).validate().is_err());
    }

    #[tokio::test]
    async fn incomplete_capture_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("photo.jpg");
        assert!(
            simulated_peer(
                b"{\"ok\":true,\"bytes\":4,\"mime\":\"image/jpeg\"}\nabc",
                photo(output.clone())
            )
            .await
            .is_err()
        );
        assert!(!output.exists());
    }

    #[tokio::test]
    async fn invalid_response_format_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("photo.jpg");
        assert!(
            simulated_peer(
                b"{\"ok\":true,\"bytes\":1,\"mime\":\"video/quicktime\"}\nx",
                photo(output.clone())
            )
            .await
            .is_err()
        );
        assert!(!output.exists());
    }
}
