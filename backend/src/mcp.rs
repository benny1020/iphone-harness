use crate::{
    device::{ConnectionSession, DeviceInfo, Usb},
    vision,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use idevice::usbmuxd::UsbmuxdDevice;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::time::{Instant, sleep, timeout};

const STEP_LIMIT: usize = 20;
const REQUEST_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Readback {
    #[default]
    None,
    Elements,
    Screenshot,
}

#[derive(Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    IphoneListDevices,
    IphoneStatus,
    IphoneListApps {
        #[serde(default)]
        include_system: bool,
    },
    IphoneScreenshot,
    IphoneListElements {
        #[serde(default)]
        filter: String,
        #[serde(default = "element_limit")]
        limit: usize,
    },
    IphoneLaunchApp {
        app: String,
        #[serde(default)]
        then: Readback,
    },
    IphoneWaitFor {
        text: String,
        #[serde(default = "wait_limit")]
        timeout: f64,
    },
    Wait {
        seconds: f64,
    },
    IphoneBatch {
        steps: Vec<Action>,
        #[serde(default)]
        then: Readback,
    },
}

fn element_limit() -> usize {
    25
}
fn wait_limit() -> f64 {
    5.0
}

impl Action {
    fn validate(&self) -> Result<()> {
        match self {
            Self::IphoneListElements { limit, .. } => {
                ensure!((1..=150).contains(limit), "limit must be 1 to 150")
            }
            Self::IphoneLaunchApp { app, .. } => {
                ensure!(
                    app.len() <= 255
                        && app.split('.').count() > 1
                        && app.split('.').all(|label| !label.is_empty()
                            && label
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || c == b'-')),
                    "expected an app bundle identifier"
                );
            }
            Self::IphoneWaitFor { text, timeout } => {
                ensure!(!text.trim().is_empty(), "expected visible text");
                ensure!(
                    (0.0..=20.0).contains(timeout),
                    "timeout must be 0 to 20 seconds"
                );
            }
            Self::Wait { seconds } => {
                ensure!((0.0..=5.0).contains(seconds), "seconds must be 0 to 5")
            }
            Self::IphoneBatch { steps, .. } => {
                ensure!(
                    (1..=STEP_LIMIT).contains(&steps.len()),
                    "batch must contain 1 to 20 steps"
                );
                for (index, step) in steps.iter().enumerate() {
                    ensure!(
                        matches!(
                            step,
                            Self::IphoneLaunchApp {
                                then: Readback::None,
                                ..
                            } | Self::IphoneWaitFor { .. }
                                | Self::Wait { .. }
                        ),
                        "unsupported batch step {}",
                        index + 1
                    );
                    step.validate()
                        .with_context(|| format!("step {}", index + 1))?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn can_change_screen(&self) -> bool {
        match self {
            Self::IphoneLaunchApp { .. } => true,
            Self::IphoneBatch { steps, .. } => steps.iter().any(Self::can_change_screen),
            _ => false,
        }
    }
}

pub struct Engine {
    usb: Usb,
    target: Option<(UsbmuxdDevice, DeviceInfo)>,
    connection: Option<ConnectionSession>,
}

impl Engine {
    pub fn new() -> Self {
        Self {
            usb: Usb::local(),
            target: None,
            connection: None,
        }
    }

    async fn pin(&mut self) -> Result<&DeviceInfo> {
        let devices = self.usb.devices().await?;
        let selected = self.usb.select(&devices)?;
        if let Some((previous, _)) = &self.target {
            ensure!(
                previous.udid == selected.udid && previous.device_id == selected.device_id,
                "USB attachment changed; start a new session"
            );
        } else {
            let info = self.usb.info(selected).await?;
            if let Ok(model) = std::env::var("IPHONE_HARNESS_MODEL") {
                ensure!(
                    model.is_empty() || info.model == model,
                    "selected device model does not match"
                );
            }
            self.target = Some((selected.clone(), info));
        }
        Ok(&self.target.as_ref().unwrap().1)
    }

    async fn connection(&mut self) -> Result<&mut ConnectionSession> {
        self.pin().await?;
        if self.connection.is_none() {
            let device = &self.target.as_ref().unwrap().0;
            self.connection = Some(self.usb.connect(device).await?);
        }
        Ok(self.connection.as_mut().unwrap())
    }

    pub async fn status(&mut self) -> Result<Value> {
        let model = self.pin().await?;
        Ok(
            json!({"ready": true, "model": model.model, "os_version": model.os_version, "transport": "usb"}),
        )
    }

    async fn text_regions(&mut self) -> Result<Vec<vision::TextRegion>> {
        let image = self.connection().await?.screenshot().await?;
        vision::recognize(&image)
    }

    async fn observe(&mut self, filter: &str, limit: usize) -> Result<Value> {
        let filter = filter.to_lowercase();
        let regions: Vec<_> = self
            .text_regions()
            .await?
            .into_iter()
            .filter(|region| region.text.to_lowercase().contains(&filter))
            .take(limit)
            .collect();
        let text = regions
            .iter()
            .map(|region| format!("{} @({:.3}, {:.3})", region.text, region.x, region.y))
            .collect::<Vec<_>>()
            .join("\n");
        Ok(structured(
            &text,
            json!({"source": "screen_ocr", "items": regions}),
        ))
    }

    async fn screenshot(&mut self) -> Result<Value> {
        let image = self.connection().await?.screenshot().await?;
        ensure!(
            image.starts_with(b"\x89PNG\r\n\x1a\n") && image.len() <= 16 * 1024 * 1024,
            "the device did not return a supported PNG image"
        );
        Ok(json!({
            "content": [{"type": "image", "data": STANDARD.encode(image), "mimeType": "image/png"}],
        }))
    }

    async fn add_readback(&mut self, mut response: Value, then: Readback) -> Value {
        let capture = match then {
            Readback::None => return response,
            Readback::Elements => self.observe("", 25).await,
            Readback::Screenshot => self.screenshot().await,
        };
        match capture {
            Ok(mut capture) => {
                response["content"]
                    .as_array_mut()
                    .unwrap()
                    .append(capture["content"].as_array_mut().unwrap());
                if let Some(details) = capture.get("structuredContent") {
                    response["structuredContent"]["observation"] = details.clone();
                }
            }
            Err(error) => {
                response["structuredContent"]["readback"] = json!({"screen": "failed"});
                response["content"]
                    .as_array_mut()
                    .unwrap()
                    .push(text(&format!("Screen read failed: {error}")));
            }
        }
        response
    }

    async fn perform_one(&mut self, action: Action) -> Result<Value> {
        match action {
            Action::IphoneListDevices => {
                let devices = self.usb.devices().await?;
                let inventory = devices
                    .iter()
                    .map(|d| json!({"id": d.udid, "transport": "usb"}))
                    .collect::<Vec<_>>();
                let labels = devices
                    .iter()
                    .map(|d| d.udid.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                Ok(structured(&labels, json!({"devices": inventory})))
            }
            Action::IphoneStatus => {
                let status = self.status().await?;
                Ok(structured(
                    &format!("USB connected: {}", status["model"].as_str().unwrap()),
                    status,
                ))
            }
            Action::IphoneListApps { include_system } => {
                let apps = self
                    .connection()
                    .await?
                    .apps()
                    .await?
                    .list_apps(false, true, false, false, include_system)
                    .await?;
                let listed = apps
                    .iter()
                    .filter(|a| include_system || a.is_removable)
                    .map(|a| format!("{} ({})", a.name, a.bundle_identifier))
                    .collect::<Vec<_>>();
                Ok(message(&listed.join("\n")))
            }
            Action::IphoneScreenshot => self.screenshot().await,
            Action::IphoneListElements { filter, limit } => self.observe(&filter, limit).await,
            Action::IphoneLaunchApp { app, then } => {
                let service = self.connection().await?.apps().await?;
                service
                    .launch_application(&app, &[], false, false, None, None, None)
                    .await?;
                let result = structured(
                    &format!("Launch accepted: {app}"),
                    json!({"delivery": "sent"}),
                );
                Ok(self.add_readback(result, then).await)
            }
            Action::IphoneWaitFor {
                text: target,
                timeout: seconds,
            } => {
                let deadline = Instant::now() + Duration::from_secs_f64(seconds);
                let query = target.to_lowercase();
                loop {
                    let regions = self.text_regions().await?;
                    if regions.iter().any(|r| r.text.to_lowercase() == query) {
                        return Ok(message("Expected screen text appeared."));
                    }
                    ensure!(Instant::now() < deadline, "expected text did not appear");
                    sleep(Duration::from_millis(250)).await;
                }
            }
            Action::Wait { seconds } => {
                sleep(Duration::from_secs_f64(seconds)).await;
                Ok(message("Wait complete."))
            }
            Action::IphoneBatch { .. } => bail!("nested batches are not supported"),
        }
    }

    async fn perform(&mut self, action: Action) -> Result<Value> {
        if let Action::IphoneBatch { steps, then } = action {
            let mut completed = Vec::with_capacity(steps.len());
            for (index, step) in steps.into_iter().enumerate() {
                match self.perform_one(step).await {
                    Ok(result) => completed.push(result),
                    Err(error) => {
                        return Ok(json!({
                            "isError": true,
                            "content": [text(&format!("Stopped at step {}: {error}", index + 1))],
                            "structuredContent": {"completed_steps": completed.len()},
                        }));
                    }
                }
            }
            let result = structured(
                &format!("Completed {} steps.", completed.len()),
                json!({"steps": completed}),
            );
            return Ok(self.add_readback(result, then).await);
        }
        self.perform_one(action).await
    }
}

fn text(value: &str) -> Value {
    json!({"type": "text", "text": value})
}
fn message(value: &str) -> Value {
    json!({"content": [text(value)]})
}
fn structured(value: &str, details: Value) -> Value {
    json!({"content": [text(value)], "structuredContent": details})
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description, "inputSchema": {
        "type": "object", "additionalProperties": false, "properties": properties, "required": required
    }})
}

fn tool_list() -> Value {
    let mut tools = vec![
        tool(
            "iphone_list_devices",
            "List USB device identifiers.",
            json!({}),
            &[],
        ),
        tool(
            "iphone_status",
            "Check the selected USB device.",
            json!({}),
            &[],
        ),
        tool(
            "iphone_list_apps",
            "List installed apps and bundle identifiers.",
            json!({"include_system":{"type":"boolean"}}),
            &[],
        ),
        tool(
            "iphone_screenshot",
            "Capture the primary display as PNG.",
            json!({}),
            &[],
        ),
        tool(
            "iphone_launch_app",
            "Launch an installed app by bundle identifier.",
            json!({
                "app": {"type":"string"}, "then":{"enum":["none","elements","screenshot"]}
            }),
            &["app"],
        ),
        tool(
            "iphone_batch",
            "Run validated app launches, waits and text checks in one USB session.",
            json!({
                "steps":{"type":"array","minItems":1,"maxItems":20,"items":{"type":"object"}},
                "then":{"enum":["none","elements","screenshot"]}
            }),
            &["steps"],
        ),
    ];
    if cfg!(target_os = "macos") {
        tools.extend([
            tool(
                "iphone_list_elements",
                "Read visible text using Apple Vision OCR.",
                json!({
                    "filter":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":150}
                }),
                &[],
            ),
            tool(
                "iphone_wait_for",
                "Wait for an exact screen-text match using Apple Vision OCR.",
                json!({
                    "text":{"type":"string"},"timeout":{"type":"number","minimum":0,"maximum":20}
                }),
                &["text"],
            ),
        ]);
    }
    json!({"tools": tools})
}

async fn call(engine: &mut Engine, request: &Value) -> Value {
    let build_action = || -> Result<Action> {
        let name = request["name"].as_str().context("expected a tool name")?;
        ensure!(name != "wait", "wait is only available inside a batch");
        let args = request
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let mut args = args
            .as_object()
            .cloned()
            .context("expected a JSON object for arguments")?;
        ensure!(
            !args.contains_key("tool"),
            "tool must be supplied as the request name"
        );
        args.insert("tool".into(), json!(name));
        let action: Action = serde_json::from_value(Value::Object(args))?;
        action.validate()?;
        Ok(action)
    };
    let action = match build_action() {
        Ok(action) => action,
        Err(error) => {
            return json!({"isError":true,"content":[text(&error.to_string())],
            "structuredContent":{"delivery":"not_sent"}});
        }
    };
    let delivery = if action.can_change_screen() {
        "unknown"
    } else {
        "not_sent"
    };
    let result = timeout(Duration::from_secs(45), engine.perform(action)).await;
    let error = match result {
        Ok(Ok(value)) => return value,
        Ok(Err(error)) => error.to_string(),
        Err(_) => "USB request timed out. Observe the phone before retrying an action.".to_owned(),
    };
    engine.connection = None;
    json!({"isError":true,"content":[text(&error)],"structuredContent":{"delivery":delivery}})
}

pub async fn serve(mut engine: Engine) -> Result<()> {
    let mut stdin = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut stdin)
            .take(REQUEST_BYTES + 1)
            .read_until(b'\n', &mut line)
            .await?
            == 0
        {
            break;
        }
        ensure!(
            line.len() as u64 <= REQUEST_BYTES,
            "MCP request exceeds size limit"
        );
        let request: Value = serde_json::from_slice(&line).context("invalid MCP JSON")?;
        let Some(id) = request.get("id") else {
            continue;
        };
        let response = match request["method"].as_str() {
            Some("initialize") => {
                json!({"result": {"protocolVersion":"2025-06-18","capabilities":{"tools":{}},
                "serverInfo":{"name":"iphone-harness","version":env!("CARGO_PKG_VERSION")}}})
            }
            Some("ping") => json!({"result":{}}),
            Some("tools/list") => json!({"result":tool_list()}),
            Some("tools/call") => json!({"result":call(&mut engine, &request["params"]).await}),
            _ => json!({"error":{"code":-32601,"message":"Method not found"}}),
        };
        let mut response = response.as_object().cloned().unwrap();
        response.insert("jsonrpc".into(), json!("2.0"));
        response.insert("id".into(), id.clone());
        let mut bytes = serde_json::to_vec(&response)?;
        bytes.push(b'\n');
        stdout.write_all(&bytes).await?;
        stdout.flush().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_all_batch_steps_before_execution() {
        let request = json!({"tool":"iphone_batch", "steps":[
            {"tool":"iphone_launch_app","app":"com.example.Test"},
            {"tool":"wait","seconds":6}
        ]});
        assert!(
            serde_json::from_value::<Action>(request)
                .unwrap()
                .validate()
                .is_err()
        );
    }

    #[test]
    fn rejects_a_bundle_name_instead_of_an_identifier() {
        let request = json!({"tool":"iphone_launch_app","app":"Settings"});
        assert!(
            serde_json::from_value::<Action>(request)
                .unwrap()
                .validate()
                .is_err()
        );
    }
}
