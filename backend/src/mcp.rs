use crate::{
    device::{ConnectionSession, DeviceInfo, Usb},
    input::{self, Button, Finger, Key, Point},
    lease::Lease,
    raster::{self, Region},
    vision,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use idevice::core_device::RotationDirection;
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
#[serde(rename_all = "snake_case")]
enum Rotation {
    Left,
    Right,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Scroll {
    #[default]
    Down,
    Up,
}

#[derive(Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    IphoneListDevices,
    IphoneStatus,
    IphoneCapabilities,
    IphoneDeviceDetails,
    IphoneListApps {
        #[serde(default)]
        include_system: bool,
    },
    IphoneScreenshot {
        region: Option<Region>,
    },
    IphoneListElements {
        #[serde(default)]
        filter: String,
        #[serde(default = "element_limit")]
        limit: usize,
    },
    IphoneLaunchApp {
        app: String,
        #[serde(default)]
        restart: bool,
        #[serde(default)]
        then: Readback,
    },
    IphoneTap {
        x: f64,
        y: f64,
        #[serde(default = "tap_count")]
        count: u8,
        #[serde(default)]
        then: Readback,
    },
    IphoneTapText {
        text: String,
        index: Option<usize>,
        #[serde(default)]
        then: Readback,
    },
    IphoneScrollToText {
        text: String,
        #[serde(default)]
        direction: Scroll,
        #[serde(default = "scroll_limit")]
        max_swipes: u8,
        #[serde(default)]
        tap: bool,
        #[serde(default)]
        then: Readback,
    },
    IphoneRotate {
        direction: Rotation,
        #[serde(default)]
        then: Readback,
    },
    IphoneGesture {
        fingers: Vec<Finger>,
        #[serde(default = "gesture_duration")]
        duration_ms: u64,
        #[serde(default)]
        then: Readback,
    },
    IphonePressButton {
        button: Button,
        #[serde(default)]
        then: Readback,
    },
    IphonePressKey {
        key: Key,
        #[serde(default)]
        then: Readback,
    },
    IphoneTypeText {
        text: String,
        #[serde(default)]
        then: Readback,
    },
    IphoneWaitFor {
        text: String,
        #[serde(default = "wait_limit")]
        timeout: f64,
        #[serde(default)]
        disappeared: bool,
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
fn tap_count() -> u8 {
    1
}
fn gesture_duration() -> u64 {
    350
}
fn scroll_limit() -> u8 {
    4
}

impl Action {
    fn validate(&self) -> Result<()> {
        match self {
            Self::IphoneScreenshot {
                region: Some(region),
            } => region.validate()?,
            Self::IphoneListElements { limit, .. } => {
                ensure!((1..=150).contains(limit), "limit must be 1 to 150")
            }
            Self::IphoneLaunchApp { app, .. } => crate::app::validate_bundle(app)?,
            Self::IphoneWaitFor { text, timeout, .. } => {
                validate_query(text)?;
                ensure!(
                    (0.0..=20.0).contains(timeout),
                    "timeout must be 0 to 20 seconds"
                );
            }
            Self::IphoneTap { x, y, count, .. } => {
                Point { x: *x, y: *y }.validate()?;
                ensure!((1..=10).contains(count), "tap count must be 1 to 10");
            }
            Self::IphoneTapText { text, index, .. } => {
                validate_query(text)?;
                ensure!(
                    index.is_none_or(|index| index < 150),
                    "text index must be 0 to 149"
                );
            }
            Self::IphoneScrollToText {
                text, max_swipes, ..
            } => {
                validate_query(text)?;
                ensure!((1..=8).contains(max_swipes), "use 1 to 8 swipes");
            }
            Self::IphoneGesture {
                fingers,
                duration_ms,
                ..
            } => {
                ensure!((1..=5).contains(&fingers.len()), "use one to five fingers");
                ensure!(
                    (50..=3000).contains(duration_ms),
                    "gesture duration must be 50 to 3000 ms"
                );
                for finger in fingers {
                    finger.validate()?;
                }
            }
            Self::IphoneTypeText { text, .. } => input::validate_text(text)?,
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
                            } | Self::IphoneTap {
                                then: Readback::None,
                                ..
                            } | Self::IphoneTapText {
                                then: Readback::None,
                                ..
                            } | Self::IphoneGesture {
                                then: Readback::None,
                                ..
                            } | Self::IphoneScrollToText {
                                then: Readback::None,
                                ..
                            } | Self::IphoneRotate {
                                then: Readback::None,
                                ..
                            } | Self::IphonePressButton {
                                then: Readback::None,
                                ..
                            } | Self::IphonePressKey {
                                then: Readback::None,
                                ..
                            } | Self::IphoneTypeText {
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
            Self::IphoneLaunchApp { .. }
            | Self::IphoneTap { .. }
            | Self::IphoneTapText { .. }
            | Self::IphoneScrollToText { .. }
            | Self::IphoneRotate { .. }
            | Self::IphoneGesture { .. }
            | Self::IphonePressButton { .. }
            | Self::IphonePressKey { .. }
            | Self::IphoneTypeText { .. } => true,
            Self::IphoneBatch { steps, .. } => steps.iter().any(Self::can_change_screen),
            _ => false,
        }
    }
}

fn validate_query(text: &str) -> Result<()> {
    ensure!(
        !text.trim().is_empty() && text.len() <= 1024,
        "use visible text of up to 1024 bytes"
    );
    Ok(())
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

    pub async fn selected_id(&mut self) -> Result<String> {
        Ok(self.pin().await?.id.clone())
    }

    async fn text_regions(&mut self) -> Result<Vec<vision::TextRegion>> {
        let image = self.connection().await?.screenshot().await?;
        vision::recognize(&image)
    }

    async fn tap_text_point(&mut self, target: &str, index: Option<usize>) -> Result<Point> {
        let image = self.connection().await?.screenshot().await?;
        let (width, height) = png_size(&image)?;
        ensure!(height >= width, "text taps require the portrait display");
        let query = target.to_lowercase();
        let regions = vision::recognize(&image)?;
        let matches: Vec<_> = regions
            .iter()
            .filter(|region| region.confidence >= 0.65 && region.text.to_lowercase() == query)
            .collect();
        ensure!(
            index.is_some() || matches.len() <= 1,
            "more than one text region matched; use an index"
        );
        let region = matches
            .get(index.unwrap_or_default())
            .context("no matching visible text region")?;
        let point = Point {
            x: region.x,
            y: region.y,
        };
        point.validate()?;
        Ok(point)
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

    async fn screenshot(&mut self, region: Option<Region>) -> Result<Value> {
        let (full, width, height) = self.screen_frame().await?;
        let (image, x, y, image_width, image_height) = match region {
            Some(region) => (
                raster::crop(&full, region)?,
                region.x,
                region.y,
                region.width,
                region.height,
            ),
            None => (full, 0, 0, width, height),
        };
        Ok(json!({
            "content": [{"type": "image", "data": STANDARD.encode(image), "mimeType": "image/png"}],
            "structuredContent": {"width": image_width, "height": image_height, "coordinate_origin": "top_left",
                                  "offset_x":x,"offset_y":y,"screen_width":width,"screen_height":height},
        }))
    }

    pub async fn screen_frame(&mut self) -> Result<(Vec<u8>, u32, u32)> {
        let result = timeout(Duration::from_secs(8), async {
            let image = self.connection().await?.screenshot().await?;
            let (width, height) = png_size(&image)?;
            Ok::<_, anyhow::Error>((image, width, height))
        })
        .await;
        match result {
            Ok(Ok(frame)) => Ok(frame),
            failure => {
                self.connection = None;
                failure.context("USB screen capture timed out")?
            }
        }
    }

    async fn input_result(&mut self, then: Readback) -> Value {
        if let Some(connection) = &mut self.connection {
            connection.input_sent();
        }
        if !matches!(then, Readback::None) {
            sleep(Duration::from_millis(220)).await;
        }
        self.add_readback(
            structured(
                "Input sent to the selected iPhone.",
                json!({"delivery":"sent"}),
            ),
            then,
        )
        .await
    }

    async fn scroll_to_text(
        &mut self,
        target: &str,
        direction: Scroll,
        max_swipes: u8,
        tap: bool,
        then: Readback,
    ) -> Result<Value> {
        let query = target.to_lowercase();
        let (start, end) = match direction {
            Scroll::Down => (0.78, 0.32),
            Scroll::Up => (0.32, 0.78),
        };
        let gesture = Finger {
            from: Point { x: 0.5, y: start },
            to: Point { x: 0.5, y: end },
        };
        let mut previous = Vec::new();
        if tap {
            self.connection().await?.pointer().await?;
        }
        for swipes in 0..=max_swipes {
            let (image, width, height) = self.screen_frame().await?;
            ensure!(height >= width, "scroll to text requires a portrait screen");
            ensure!(
                image != previous,
                "the screen stopped changing before a text match appeared"
            );
            let regions = vision::recognize(&image)?;
            let matches = regions
                .iter()
                .filter(|region| region.confidence >= 0.65 && region.text.to_lowercase() == query)
                .collect::<Vec<_>>();
            if let Some(region) = matches.first() {
                if tap {
                    ensure!(
                        matches.len() == 1,
                        "more than one visible text match; use a targeted tap instead"
                    );
                    let point = Point {
                        x: region.x,
                        y: region.y,
                    };
                    point.validate()?;
                    input::tap(self.connection().await?.pointer().await?, point).await?;
                    sleep(Duration::from_millis(220)).await;
                }
                let result = structured(
                    "Expected screen text found.",
                    json!({"found":true,"tapped":tap,"swipes":swipes,"matches":matches}),
                );
                return Ok(self.add_readback(result, then).await);
            }
            ensure!(
                swipes < max_swipes,
                "the text did not appear within the swipe limit"
            );
            previous = image;
            input::touch(self.connection().await?.pointer().await?, &[gesture], 360).await?;
            sleep(Duration::from_millis(320)).await;
        }
        unreachable!("the final swipe iteration returns a result")
    }

    async fn add_readback(&mut self, mut response: Value, then: Readback) -> Value {
        let capture = match then {
            Readback::None => return response,
            Readback::Elements => self.observe("", 25).await,
            Readback::Screenshot => self.screenshot(None).await,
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
            Action::IphoneCapabilities => {
                let services = self.connection().await?.capabilities();
                Ok(structured(
                    "CoreDevice capabilities advertised over USB.",
                    services,
                ))
            }
            Action::IphoneDeviceDetails => {
                let mut status = self.status().await?;
                let device = &self.target.as_ref().unwrap().0;
                let details = self.usb.details(device).await?;
                status["details"] = details;
                Ok(structured("Trusted USB device details.", status))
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
                let inventory = apps.iter().filter(|app| include_system || app.is_removable).map(|app| {
                    json!({"name": app.name, "bundle_id": app.bundle_identifier, "version": app.version})
                }).collect::<Vec<_>>();
                Ok(structured(&listed.join("\n"), json!({"apps": inventory})))
            }
            Action::IphoneScreenshot { region } => self.screenshot(region).await,
            Action::IphoneListElements { filter, limit } => self.observe(&filter, limit).await,
            Action::IphoneLaunchApp { app, restart, then } => {
                let service = self.connection().await?.apps().await?;
                service
                    .launch_application(&app, &[], restart, false, None, None, None)
                    .await?;
                let result = structured(
                    &format!("Launch accepted: {app}"),
                    json!({"delivery": "sent"}),
                );
                Ok(self.add_readback(result, then).await)
            }
            Action::IphoneTap { x, y, count, then } => {
                let client = self.connection().await?.pointer().await?;
                let point = Point { x, y };
                for index in 0..count {
                    if index > 0 {
                        sleep(Duration::from_millis(60)).await;
                    }
                    input::tap(client, point).await?;
                }
                Ok(self.input_result(then).await)
            }
            Action::IphoneTapText { text, index, then } => {
                self.connection().await?.pointer().await?;
                let point = self.tap_text_point(&text, index).await?;
                let client = self.connection().await?.pointer().await?;
                input::tap(client, point).await?;
                Ok(self.input_result(then).await)
            }
            Action::IphoneScrollToText {
                text,
                direction,
                max_swipes,
                tap,
                then,
            } => {
                self.scroll_to_text(&text, direction, max_swipes, tap, then)
                    .await
            }
            Action::IphoneRotate { direction, then } => {
                let direction = match direction {
                    Rotation::Left => RotationDirection::Left,
                    Rotation::Right => RotationDirection::Right,
                };
                let state = self
                    .connection()
                    .await?
                    .orientation()
                    .await?
                    .rotate(direction)
                    .await?;
                let result = structured(
                    "Device replied to rotation.",
                    json!({"delivery":"sent", "orientation": format!("{:?}", state.orientation),"rotation_locked":state.locked}),
                );
                Ok(self.add_readback(result, then).await)
            }
            Action::IphoneGesture {
                fingers,
                duration_ms,
                then,
            } => {
                let client = self.connection().await?.pointer().await?;
                input::touch(client, &fingers, duration_ms).await?;
                Ok(self.input_result(then).await)
            }
            Action::IphonePressButton { button, then } => {
                input::button(self.connection().await?.keys().await?, button).await?;
                Ok(self.input_result(then).await)
            }
            Action::IphonePressKey { key, then } => {
                input::key(self.connection().await?.keys().await?, key).await?;
                Ok(self.input_result(then).await)
            }
            Action::IphoneTypeText { text, then } => {
                input::type_text(self.connection().await?.keys().await?, &text).await?;
                Ok(self.input_result(then).await)
            }
            Action::IphoneWaitFor {
                text: target,
                timeout: seconds,
                disappeared,
            } => {
                let deadline = Instant::now() + Duration::from_secs_f64(seconds);
                let query = target.to_lowercase();
                let mut previous_image = Vec::new();
                let mut found = false;
                loop {
                    let image = self.connection().await?.screenshot().await?;
                    png_size(&image)?;
                    if image != previous_image {
                        found = vision::recognize(&image)?
                            .iter()
                            .any(|r| r.text.to_lowercase() == query);
                        previous_image = image;
                    }
                    if found != disappeared {
                        return Ok(message(if disappeared {
                            "Screen text is absent."
                        } else {
                            "Expected screen text appeared."
                        }));
                    }
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    ensure!(
                        !remaining.is_zero(),
                        "the expected screen text state was not observed"
                    );
                    sleep(remaining.min(Duration::from_millis(250))).await;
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
                let mutating = step.can_change_screen();
                match self.perform_one(step).await {
                    Ok(result) => completed.push(result),
                    Err(error) => {
                        let failure = json!({
                            "isError": true,
                            "content": [text(&format!("Stopped at step {}: {error}", index + 1))],
                            "structuredContent": {"completed_steps": completed.len(), "failed_step": index + 1,
                                                  "failed_step_delivery": if mutating { "unknown" } else { "not_sent" }},
                        });
                        return Ok(self.add_readback(failure, then).await);
                    }
                }
            }
            let result = structured(
                &format!("Completed {} steps.", completed.len()),
                json!({"steps": completed}),
            );
            if !matches!(then, Readback::None) {
                sleep(Duration::from_millis(220)).await;
            }
            return Ok(self.add_readback(result, then).await);
        }
        self.perform_one(action).await
    }
}

fn png_size(image: &[u8]) -> Result<(u32, u32)> {
    ensure!(
        image.len() >= 24
            && image.len() <= 16 * 1024 * 1024
            && image.starts_with(b"\x89PNG\r\n\x1a\n")
            && &image[12..16] == b"IHDR",
        "the device did not return a supported PNG image"
    );
    let width = u32::from_be_bytes(image[16..20].try_into()?);
    let height = u32::from_be_bytes(image[20..24].try_into()?);
    ensure!(
        (1..=8192).contains(&width) && (1..=8192).contains(&height),
        "unsupported PNG dimensions"
    );
    Ok((width, height))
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

pub fn tool_list() -> Value {
    let coordinate = json!({"type":"number","minimum":0,"maximum":1});
    let point = json!({"type":"object","additionalProperties":false,
                       "properties":{"x":coordinate,"y":coordinate},"required":["x","y"]});
    let readback = json!({"enum":["none","elements","screenshot"]});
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
            "iphone_capabilities",
            "Check which control services the selected USB device advertises.",
            json!({}),
            &[],
        ),
        tool(
            "iphone_device_details",
            "Read battery and data storage values exposed by the trusted device.",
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
            "Capture the display as PNG with an optional pixel crop.",
            json!({"region":{"type":"object","additionalProperties":false,"required":["x","y","width","height"],
                "properties":{"x":{"type":"integer","minimum":0,"maximum":8191},"y":{"type":"integer","minimum":0,"maximum":8191},
                "width":{"type":"integer","minimum":1,"maximum":8192},"height":{"type":"integer","minimum":1,"maximum":8192}}}}),
            &[],
        ),
        tool(
            "iphone_rotate",
            "Request a quarter-turn using the phone's remote orientation service.",
            json!({"direction":{"enum":["left","right"]},"then":readback}),
            &["direction"],
        ),
        tool(
            "iphone_launch_app",
            "Launch an installed app by bundle identifier.",
            json!({
                "app": {"type":"string"}, "restart":{"type":"boolean","description":"Close the running app before relaunching."},
                "then":{"enum":["none","elements","screenshot"]}
            }),
            &["app"],
        ),
        tool(
            "iphone_batch",
            "Run validated controls, app launches, waits and text checks in one USB session.",
            json!({
                "steps":{"type":"array","minItems":1,"maxItems":20,"items":{"type":"object"}},
                "then":{"enum":["none","elements","screenshot"]}
            }),
            &["steps"],
        ),
        tool(
            "iphone_tap",
            "Tap relative portrait coordinates with an optional repeat count.",
            json!({"x":coordinate,"y":coordinate,"count":{"type":"integer","minimum":1,"maximum":10},"then":readback}),
            &["x", "y"],
        ),
        tool(
            "iphone_gesture",
            "Hold, drag, swipe or pinch with one to five contacts in portrait coordinates.",
            json!({"fingers":{"type":"array","minItems":1,"maxItems":5,"items":{
                 "type":"object","additionalProperties":false,"required":["from","to"],"properties":{"from":point,"to":point}}},
                 "duration_ms":{"type":"integer","minimum":50,"maximum":3000},"then":readback}),
            &["fingers"],
        ),
        tool(
            "iphone_press_button",
            "Press Home, lock, volume or media buttons.",
            json!({"button":{"enum":["home","lock","volume_up","volume_down","play_pause","next_track","previous_track"]},"then":readback}),
            &["button"],
        ),
        tool(
            "iphone_press_key",
            "Press a named key. Enter may submit the active field.",
            json!({"key":{"enum":["enter","escape","backspace","delete","tab","space","left","right","up","down"]},"then":readback}),
            &["key"],
        ),
        tool(
            "iphone_type_text",
            "Type printable US keyboard characters into the focused field.",
            json!({"text":{"type":"string","minLength":1,"maxLength":500,"pattern":"^[ -~]+$"},"then":readback}),
            &["text"],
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
                    "text":{"type":"string"},"timeout":{"type":"number","minimum":0,"maximum":20},
                    "disappeared":{"type":"boolean"}
                }),
                &["text"],
            ),
            tool("iphone_tap_text", "Tap an exact visible OCR match on the portrait screen. Ambiguous matches require an index.",
                 json!({"text":{"type":"string","minLength":1,"maxLength":1024},"index":{"type":"integer","minimum":0,"maximum":149},"then":readback}), &["text"]),
            tool("iphone_scroll_to_text", "Scroll until an exact OCR label is visible. Optionally tap one unique match.",
                 json!({"text":{"type":"string","minLength":1,"maxLength":1024},"direction":{"enum":["down","up"]},
                      "max_swipes":{"type":"integer","minimum":1,"maximum":8},"tap":{"type":"boolean"},"then":readback}), &["text"]),
        ]);
    }
    json!({"tools": tools})
}

fn parse_action(request: &Value) -> Result<Action> {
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
}

pub fn validate(request: &Value) -> Result<()> {
    parse_action(request).map(|_| ())
}

pub fn needs_lease(request: &Value) -> bool {
    !matches!(
        request["name"].as_str(),
        Some("iphone_list_devices" | "iphone_status")
    )
}

pub async fn call(engine: &mut Engine, request: &Value, managed: bool) -> Value {
    let action = match parse_action(request) {
        Ok(action) => action,
        Err(error) => {
            return json!({"isError":true,"content":[text(&error.to_string())],
            "structuredContent":{"delivery":"not_sent"}});
        }
    };
    let _lease = if managed && needs_lease(request) {
        match Lease::acquire() {
            Ok(lease) => Some(lease),
            Err(error) => {
                return json!({"isError":true,"content":[text(&error.to_string())],
                                       "structuredContent":{"delivery":"not_sent"}});
            }
        }
    } else {
        None
    };
    let delivery = if action.can_change_screen() {
        "unknown"
    } else {
        "not_sent"
    };
    let result = timeout(Duration::from_secs(45), engine.perform(action)).await;
    if let Some(connection) = &mut engine.connection
        && let Err(error) = connection.stop_input().await
    {
        engine.connection = None;
        return json!({"isError":true,"content":[text(&format!("Could not finish the remote input session: {error}"))],
                          "structuredContent":{"delivery":"unknown"}});
    }
    let error = match result {
        Ok(Ok(value)) => return value,
        Ok(Err(error)) => error.to_string(),
        Err(_) => "USB request timed out. Observe the phone before retrying an action.".to_owned(),
    };
    engine.connection = None;
    json!({"isError":true,"content":[text(&error)],"structuredContent":{"delivery":delivery}})
}

pub async fn serve(mut engine: Engine, managed: bool) -> Result<()> {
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
            Some("tools/call") => {
                json!({"result":call(&mut engine, &request["params"], managed).await})
            }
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
