use crate::{
    lease::{self, Lease},
    media::Operation,
};
use anyhow::{Context, Result, bail, ensure};
use ring::digest::{Context as Digest, SHA256};
use serde_json::{Value, json};
use std::{
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    process::{ChildStdin, Command},
    time::timeout,
};

const PLIST: &[u8] = include_bytes!("../../scripts/Continuity-Info.plist");
const HELPER: &[u8] = include_bytes!("../../scripts/ContinuityCapture.swift");
const CAPTURE: &[u8] = include_bytes!("../../companion/Sources/Capture.swift");
const EXECUTABLE: &str = "Contents/MacOS/HarnessContinuity";

async fn helper() -> Result<PathBuf> {
    let home =
        PathBuf::from(std::env::var_os("HOME").context("HOME is required for Continuity Camera")?);
    let cache = home.join(".local/share/iphone-harness/continuity");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&cache)?;
    let mut digest = Digest::new(&SHA256);
    for source in [PLIST, HELPER, CAPTURE] {
        digest.update(source);
    }
    let sum = digest.finish();
    let version: String = sum.as_ref()[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let installed = cache.join(format!("{version}.app"));
    let binary = installed.join(EXECUTABLE);
    if binary.is_file() {
        return Ok(binary);
    }

    let temp = tempfile::Builder::new()
        .prefix("build-")
        .tempdir_in(cache)?;
    let bundle = temp.path().join("HarnessContinuity.app");
    let destination = bundle.join(EXECUTABLE);
    tokio::fs::create_dir_all(destination.parent().unwrap()).await?;
    tokio::fs::write(bundle.join("Contents/Info.plist"), PLIST).await?;
    let runner = temp.path().join("ContinuityCapture.swift");
    let capture = temp.path().join("Capture.swift");
    tokio::fs::write(&runner, HELPER).await?;
    tokio::fs::write(&capture, CAPTURE).await?;
    let compiled = timeout(
        Duration::from_secs(45),
        Command::new("swiftc")
            .args(["-O", "-swift-version", "5"])
            .args([runner, capture])
            .arg("-o")
            .arg(destination)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .context("Continuity helper build timed out")?
    .context("start Swift from the macOS Command Line Tools")?;
    ensure!(
        compiled.success(),
        "could not compile the macOS Continuity helper"
    );
    let signed = timeout(
        Duration::from_secs(15),
        Command::new("/usr/bin/codesign")
            .args(["--sign", "-", "--timestamp=none"])
            .arg(&bundle)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .context("Continuity helper signing timed out")??;
    ensure!(
        signed.success(),
        "could not sign the local macOS Continuity helper"
    );
    if let Err(error) = tokio::fs::rename(&bundle, &installed).await
        && !binary.is_file()
    {
        return Err(error).context("install the local Continuity helper");
    }
    Ok(binary)
}

async fn stop(endpoint: &Path) -> Result<Value> {
    timeout(Duration::from_secs(2), async {
        let mut socket = UnixStream::connect(endpoint)
            .await
            .context("there is no Continuity recording to stop")?;
        socket.write_all(b"stop\n").await?;
        let mut ack = [0; 3];
        socket.read_exact(&mut ack).await?;
        ensure!(&ack == b"ok\n", "the recording did not acknowledge stop");
        Ok(json!({"ok":true}))
    })
    .await
    .context("the recording did not acknowledge stop")?
}

struct StopSocket {
    path: PathBuf,
    listener: UnixListener,
}

impl StopSocket {
    fn bind(path: PathBuf) -> Result<Self> {
        let listener =
            UnixListener::bind(&path).context("create the local recording control socket")?;
        Ok(Self { path, listener })
    }

    async fn relay(&self, stdin: &mut ChildStdin, stopping: &mut bool) -> std::io::Result<()> {
        let (mut socket, _) = self.listener.accept().await?;
        let _ = timeout(Duration::from_millis(500), async {
            let mut request = [0; 5];
            if socket.read_exact(&mut request).await.is_ok() && &request == b"stop\n" {
                if !*stopping {
                    stdin.write_all(b"stop\n").await?;
                    *stopping = true;
                }
                socket.write_all(b"ok\n").await?;
            }
            Ok::<_, std::io::Error>(())
        })
        .await;
        Ok(())
    }
}

impl Drop for StopSocket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub async fn run(
    operation: Operation,
    camera: Option<String>,
    seconds: Option<u64>,
    microphone: bool,
    output: Option<PathBuf>,
    code_stdin: bool,
) -> Result<Value> {
    ensure!(!code_stdin, "Continuity uses macOS authorization");
    ensure!(
        camera.as_deref() != Some("front"),
        "use the USB companion for the front camera"
    );
    ensure!(
        camera.is_none() || matches!(operation, Operation::Photo | Operation::Video),
        "camera applies to photos and video"
    );
    ensure!(
        !microphone || matches!(operation, Operation::Video),
        "microphone applies to video"
    );
    let recording = matches!(operation, Operation::Audio | Operation::Video);
    ensure!(
        seconds.is_none() || recording,
        "duration applies to a recording"
    );
    let seconds = seconds.unwrap_or(10);
    ensure!(
        (1..=120).contains(&seconds),
        "recordings require 1 to 120 seconds"
    );

    if operation.output().is_none() {
        ensure!(output.is_none(), "status and stop use no output file");
        if matches!(operation, Operation::Stop) {
            return stop(&lease::path()?.join("media-stop")).await;
        }
        let status = timeout(
            Duration::from_secs(10),
            Command::new(helper().await?)
                .arg("status")
                .kill_on_drop(true)
                .output(),
        )
        .await
        .context("Continuity status timed out")??;
        ensure!(
            status.status.success(),
            "could not read macOS Continuity status"
        );
        return Ok(serde_json::from_slice(&status.stdout)?);
    }

    let destination = output.context("choose a new output file")?;
    let (_, extension) = operation.output().unwrap();
    ensure!(
        destination
            .extension()
            .is_some_and(|value| value == extension),
        "use a .{extension} output file"
    );
    ensure!(
        !destination.symlink_metadata().is_ok(),
        "the output file already exists"
    );
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let _lease = Lease::acquire()?;
    let binary = helper().await?;
    let temp = tempfile::Builder::new()
        .prefix(".harness-media-")
        .tempdir_in(parent)?;
    let capture = temp
        .path()
        .canonicalize()?
        .join(format!("capture.{extension}"));
    let control = if recording {
        Some(StopSocket::bind(lease::path()?.join("media-stop"))?)
    } else {
        None
    };
    let mut errors = tempfile::tempfile()?;
    let mut child = Command::new(binary)
        .arg("capture")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(errors.try_clone()?)
        .kill_on_drop(true)
        .spawn()?;
    let mut stdin = child.stdin.take().context("open Continuity helper input")?;
    let request =
        json!({"operation":operation,"seconds":seconds,"microphone":microphone,"path":capture});
    stdin
        .write_all(serde_json::to_string(&request)?.as_bytes())
        .await?;
    stdin.write_all(b"\n").await?;

    let mut stopping = false;
    let outcome = timeout(Duration::from_secs(seconds + 25), async {
        if let Some(control) = control.as_ref() {
            loop {
                tokio::select! {
                    status = child.wait() => break status,
                    relay = control.relay(&mut stdin, &mut stopping) => relay?,
                }
            }
        } else {
            child.wait().await
        }
    })
    .await;
    let status = match outcome {
        Ok(Ok(status)) => status,
        _ => {
            let _ = child.kill().await;
            outcome.context("Continuity capture timed out")??
        }
    };
    if !status.success() {
        use std::io::{Read, Seek};
        errors.rewind()?;
        let mut message = String::new();
        let _ = errors.take(1024).read_to_string(&mut message);
        let detail = message.lines().rev().find(|line| {
            line.starts_with("Continuity capture failed:")
                || line.starts_with("macOS camera or microphone access")
                || line.starts_with("macOS must expose")
        });
        bail!("{}", detail.unwrap_or("Continuity capture failed"));
    }
    let file = tokio::fs::File::open(&capture)
        .await
        .context("the helper produced no media file")?;
    let metadata = file.metadata().await?;
    ensure!(
        metadata.is_file() && metadata.len() > 0,
        "the helper produced no media"
    );
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .await?;
    file.sync_all().await?;
    tokio::fs::hard_link(capture, &destination)
        .await
        .context("save the new capture")?;
    Ok(json!({"ok":true,"path":destination}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn forwards_stop_and_removes_socket() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("control");
        let control = StopSocket::bind(path.clone())?;
        let mut fixture = Command::new("/bin/sh")
            .args(["-c", "read -r command && [ \"$command\" = stop ]"])
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = fixture.stdin.take().unwrap();
        let mut stopping = false;
        let (result, relayed) = tokio::join!(stop(&path), control.relay(&mut stdin, &mut stopping));
        assert_eq!(result?["ok"], true);
        relayed?;
        assert!(stopping);
        assert!(
            timeout(Duration::from_secs(2), fixture.wait())
                .await??
                .success()
        );
        drop(control);
        assert!(!path.exists());
        Ok(())
    }
}
