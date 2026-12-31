use crate::{lease::Lease, mcp::Engine};
use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::{process::Command, time::timeout};

#[derive(Subcommand)]
pub enum AppAction {
    /// Install a local development-signed .app bundle
    Install { path: PathBuf },
    /// Remove an installed app and its data
    Remove {
        bundle: String,
        #[arg(long)]
        confirm: bool,
    },
    /// Stop a running app by its bundle identifier
    Stop { bundle: String },
    /// Open a URL in a named app using devicectl
    Open {
        url: String,
        #[arg(long, default_value = "com.apple.mobilesafari")]
        app: String,
    },
}

pub fn validate_bundle(bundle: &str) -> Result<()> {
    ensure!(
        bundle.len() <= 255
            && bundle.contains('.')
            && bundle.split('.').all(|part| !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')),
        "expected an app bundle identifier"
    );
    Ok(())
}

fn validate_url(url: &str) -> Result<()> {
    let (scheme, value) = url
        .split_once("://")
        .context("use an absolute URL with a scheme")?;
    ensure!(
        url.len() <= 2048
            && !value.is_empty()
            && !url
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
            && scheme
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic)
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte)),
        "use a valid URL without whitespace"
    );
    Ok(())
}

pub async fn run(engine: &mut Engine, action: AppAction) -> Result<()> {
    ensure!(
        cfg!(target_os = "macos"),
        "app management through devicectl requires macOS"
    );
    let (group, operation, arguments) = match action {
        AppAction::Install { path } => {
            ensure!(
                path.extension().is_some_and(|part| part == "app")
                    && path.is_dir()
                    && path.join("Info.plist").is_file(),
                "choose a development-signed .app bundle"
            );
            (
                "install",
                "app",
                vec![path.canonicalize()?.into_os_string()],
            )
        }
        AppAction::Remove { bundle, confirm } => {
            validate_bundle(&bundle)?;
            ensure!(
                confirm,
                "app removal deletes its data; use --confirm to remove the named app"
            );
            ("uninstall", "app", vec![bundle.into()])
        }
        AppAction::Stop { bundle } => {
            validate_bundle(&bundle)?;
            (
                "process",
                "terminate",
                vec!["--bundle-identifier".into(), bundle.into()],
            )
        }
        AppAction::Open { url, app } => {
            validate_url(&url)?;
            validate_bundle(&app)?;
            (
                "process",
                "launch",
                vec!["--payload-url".into(), url.into(), app.into()],
            )
        }
    };
    let installed = timeout(
        Duration::from_secs(5),
        Command::new("/usr/bin/xcrun")
            .args(["--find", "devicectl"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .context("looking up devicectl timed out")??;
    ensure!(
        installed.success(),
        "the selected Xcode installation does not provide devicectl"
    );

    let _lease = Lease::acquire()?;
    let device = timeout(Duration::from_secs(8), engine.selected_id())
        .await
        .context("USB device selection timed out")??;
    let status = timeout(
        Duration::from_secs(120),
        Command::new("/usr/bin/xcrun")
            .args(["devicectl", "device", group, operation, "--device", &device])
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .context("devicectl timed out; inspect the app before retrying")??;
    ensure!(
        status.success(),
        "devicectl could not complete the app operation"
    );
    println!("App operation completed.");
    Ok(())
}
