use crate::{
    lease::{self, Lease},
    mcp::{self, Engine},
    media::{self, Operation},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

const LIMIT: u64 = 1024 * 1024;

#[derive(Parser)]
#[command(name = "iphone-harness", version, about = "Local USB iPhone control")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check the selected iPhone and shared lease
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Show machine-readable connection diagnostics
    Doctor,
    /// List tool names or schemas
    Tools {
        #[arg(long)]
        json: bool,
    },
    /// Print one tool schema
    Describe { tool: String },
    /// Read visible screen text with Apple Vision
    Observe {
        #[arg(long, default_value = "")]
        filter: String,
        #[arg(long, default_value_t = 25)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Call a tool with JSON arguments
    Call {
        tool: String,
        #[arg(long, default_value = "{}")]
        args: String,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Validate and run a batch with one device lease
    Flow {
        file: PathBuf,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        inspect: bool,
        #[arg(long)]
        json: bool,
    },
    /// Run JSON Lines requests in one device session
    Session,
    /// Serve local MCP with the same shared device lease
    Mcp,
    /// Open a loopback browser console for a USB iPhone
    Studio {
        /// Run an interactive example without accessing an iPhone
        #[arg(long)]
        demo: bool,
        /// Local port (0 chooses an available port)
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
    /// Save a short USB screen recording as a local GIF
    Record {
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t = 6, value_parser = clap::value_parser!(u64).range(1..=20))]
        seconds: u64,
        #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u8).range(1..=5))]
        fps: u8,
        #[arg(long, default_value_t = 360, value_parser = clap::value_parser!(u32).range(160..=640))]
        width: u32,
    },
    /// Manage signed apps and open links with Apple's devicectl
    App {
        #[command(subcommand)]
        action: crate::app::AppAction,
    },
    /// Operate the USB Media companion
    Media {
        #[arg(value_enum)]
        operation: MediaOperation,
        #[arg(long, value_enum, default_value = "usb")]
        via: MediaRoute,
        #[arg(long, value_parser = ["front", "back"])]
        camera: Option<String>,
        #[arg(long)]
        seconds: Option<u64>,
        #[arg(long)]
        microphone: bool,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        code_stdin: bool,
    },
}

#[derive(Clone, ValueEnum)]
enum MediaOperation {
    Status,
    Photo,
    Audio,
    Video,
    Stop,
}

#[derive(Clone, ValueEnum)]
enum MediaRoute {
    Usb,
    Continuity,
}

impl From<MediaOperation> for Operation {
    fn from(operation: MediaOperation) -> Self {
        match operation {
            MediaOperation::Status => Self::Status,
            MediaOperation::Photo => Self::Photo,
            MediaOperation::Audio => Self::Audio,
            MediaOperation::Video => Self::Video,
            MediaOperation::Stop => Self::Stop,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flow {
    steps: Vec<Value>,
}

fn pretty(value: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn verify_output(path: &Path) -> Result<&Path> {
    ensure!(
        !path.symlink_metadata().is_ok(),
        "the output file already exists"
    );
    let parent = path
        .parent()
        .filter(|part| !part.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure!(parent.is_dir(), "the output directory does not exist");
    Ok(parent)
}

fn save_image(result: &mut Value, path: &Path) -> Result<()> {
    let parent = verify_output(path)?;
    let mut images = result["content"]
        .as_array_mut()
        .context("missing tool content")?
        .iter_mut()
        .filter(|item| item["type"] == "image");
    let image = images.next().context("the tool returned no image")?;
    ensure!(images.next().is_none(), "the tool returned multiple images");
    let data = image["data"].as_str().context("missing PNG data")?;
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(&STANDARD.decode(data)?)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    image.as_object_mut().unwrap().remove("data");
    image["path"] = json!(path);
    Ok(())
}

fn succeeded(result: &Value) -> bool {
    let details = &result["structuredContent"];
    result["isError"] != true
        && !matches!(details["delivery"].as_str(), Some("unknown" | "not_sent"))
        && details["readback"]["screen"] != "failed"
}

fn print_call(result: &Value, json_output: bool) -> Result<bool> {
    if json_output
        || result["content"].as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| item["type"] == "image" && item["data"].is_string())
        })
    {
        pretty(result)?;
    } else if let Some(items) = result["content"].as_array() {
        for item in items {
            if let Some(text) = item["text"].as_str().or_else(|| item["path"].as_str()) {
                println!("{text}");
            }
        }
    }
    Ok(succeeded(result))
}

fn tool_request(tool: &str, args: Value) -> Value {
    json!({"name": tool, "arguments": args})
}

async fn read_json(args: &str) -> Result<Value> {
    if args != "-" {
        return Ok(serde_json::from_str(args)?);
    }
    let mut bytes = Vec::new();
    tokio::io::stdin()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .await?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        "tool arguments exceed size limit"
    );
    Ok(serde_json::from_slice(&bytes)?)
}

async fn session(engine: &mut Engine) -> Result<bool> {
    let mut stdin = BufReader::new(tokio::io::stdin());
    let mut line = Vec::new();
    let mut lease = None;
    let mut sequence = 0;
    loop {
        line.clear();
        if (&mut stdin)
            .take(LIMIT + 1)
            .read_until(b'\n', &mut line)
            .await?
            == 0
        {
            return Ok(true);
        }
        ensure!(
            line.len() as u64 <= LIMIT,
            "session request exceeds size limit"
        );
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        sequence += 1;
        let input: Value = serde_json::from_slice(&line)?;
        let id = input.get("id").cloned().unwrap_or(json!(sequence));
        let tool = input["tool"].as_str().context("expected a tool name")?;
        let output = input["output"].as_str().map(Path::new);
        if let Some(path) = output {
            verify_output(path)?;
        }
        let request = tool_request(tool, input.get("arguments").cloned().unwrap_or(json!({})));
        if lease.is_none() && mcp::needs_lease(&request) {
            mcp::validate(&request)?;
            lease = Some(Lease::acquire()?);
        }
        let started = std::time::Instant::now();
        let mut result = mcp::call(engine, &request, false).await;
        let success = succeeded(&result);
        if success && let Some(path) = output {
            save_image(&mut result, path)?;
        }
        println!(
            "{}",
            json!({"id":id,"result":result,"elapsed_ms":started.elapsed().as_millis()})
        );
        std::io::stdout().flush()?;
        if !success {
            return Ok(false);
        }
    }
}

pub async fn run() -> Result<bool> {
    let mut engine = Engine::new();
    match Cli::parse().command {
        Command::Status { json } => return status(&mut engine, json).await,
        Command::Doctor => return status(&mut engine, true).await,
        Command::Tools { json } => {
            let list = mcp::tool_list();
            if json {
                pretty(&list)?;
            } else {
                for tool in list["tools"].as_array().unwrap() {
                    println!(
                        "{}  {}",
                        tool["name"].as_str().unwrap(),
                        tool["description"].as_str().unwrap()
                    );
                }
            }
        }
        Command::Describe { tool } => {
            let list = mcp::tool_list();
            let schema = list["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["name"] == tool)
                .context("unknown tool")?;
            pretty(schema)?;
        }
        Command::Observe {
            filter,
            limit,
            json,
        } => {
            let request = tool_request(
                "iphone_list_elements",
                json!({"filter":filter,"limit":limit}),
            );
            return print_call(&mcp::call(&mut engine, &request, true).await, json);
        }
        Command::Call {
            tool,
            args,
            output,
            json,
        } => {
            if let Some(path) = &output {
                verify_output(path)?;
            }
            let request = tool_request(&tool, read_json(&args).await?);
            let mut result = mcp::call(&mut engine, &request, true).await;
            if succeeded(&result)
                && let Some(path) = &output
            {
                save_image(&mut result, path)?;
            }
            return print_call(&result, json);
        }
        Command::Flow {
            file,
            dry_run,
            inspect,
            json,
        } => {
            let input = tokio::fs::read(file).await?;
            ensure!(input.len() as u64 <= LIMIT, "flow exceeds size limit");
            let plan: Flow = serde_json::from_slice(&input)?;
            let args = json!({"steps":plan.steps,"then":if inspect {"elements"} else {"none"}});
            let request = tool_request("iphone_batch", args);
            mcp::validate(&request)?;
            if dry_run {
                pretty(&request["arguments"])?;
            } else {
                return print_call(&mcp::call(&mut engine, &request, true).await, json);
            }
        }
        Command::Session => return session(&mut engine).await,
        Command::Mcp => mcp::serve(engine, true).await?,
        Command::Studio { demo, port } => crate::studio::run(demo, port).await?,
        Command::Record {
            output,
            seconds,
            fps,
            width,
        } => {
            return interruptible(async {
                crate::raster::record(&mut engine, &output, seconds, fps, width).await?;
                println!("Saved {}", output.display());
                Ok(())
            })
            .await;
        }
        Command::App { action } => {
            return interruptible(crate::app::run(&mut engine, action)).await;
        }
        Command::Media {
            operation,
            via,
            camera,
            seconds,
            microphone,
            output,
            code_stdin,
        } => {
            let media = async {
                match via {
                    MediaRoute::Usb => {
                        media::capture(
                            operation.into(),
                            camera,
                            seconds,
                            microphone,
                            output,
                            code_stdin,
                        )
                        .await
                    }
                    MediaRoute::Continuity => {
                        #[cfg(target_os = "macos")]
                        return pretty(
                            &crate::continuity::run(
                                operation.into(),
                                camera,
                                seconds,
                                microphone,
                                output,
                                code_stdin,
                            )
                            .await?,
                        );
                        #[cfg(not(target_os = "macos"))]
                        anyhow::bail!("Continuity Camera requires macOS");
                    }
                }
            };
            return interruptible(media).await;
        }
    }
    Ok(true)
}

async fn interruptible(command: impl std::future::Future<Output = Result<()>>) -> Result<bool> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    tokio::select! {
        result = command => result.map(|()| true),
        _ = terminate.recv() => Ok(false),
        _ = interrupt.recv() => Ok(false),
    }
}

async fn status(engine: &mut Engine, output_json: bool) -> Result<bool> {
    let checked = tokio::time::timeout(Duration::from_secs(8), engine.status()).await;
    let mut data = match checked {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => json!({"ready":false,"error":error.to_string()}),
        Err(_) => json!({"ready":false,"error":"USB status timed out"}),
    };
    data["lease_held"] = json!(lease::path()?.exists());
    let ready = data["ready"] == true;
    if output_json {
        pretty(&data)?;
    } else if ready {
        println!("Device: {} via USB", data["model"].as_str().unwrap());
        println!(
            "Lease: {}",
            if data["lease_held"] == true {
                "held"
            } else {
                "free"
            }
        );
    } else {
        println!("{}", data["error"].as_str().unwrap());
    }
    Ok(ready)
}
