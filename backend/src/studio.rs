use crate::{
    lease::Lease,
    mcp::{self, Engine},
};
use anyhow::Result;
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{Mutex, mpsc, oneshot},
    task::LocalSet,
    time::timeout,
};
use uuid::Uuid;

const DEMO_APPS: &[(&str, &str)] = &[
    ("Weather", "dev.iphoneharness.demo.weather"),
    ("Notes", "dev.iphoneharness.demo.notes"),
    ("Settings", "dev.iphoneharness.demo.settings"),
    ("Photos", "dev.iphoneharness.demo.photos"),
];

#[derive(Default)]
struct Demo {
    page: &'static str,
    note: String,
}

impl Demo {
    fn page(&self) -> &str {
        if self.page.is_empty() {
            "home"
        } else {
            self.page
        }
    }

    fn state(&self) -> Value {
        json!({"page": self.page(), "note": self.note, "demo": true, "ready": true})
    }

    fn labels(&self) -> &'static [&'static str] {
        match self.page() {
            "weather" => &[
                "Weather",
                "Cupertino",
                "21°",
                "Partly cloudy",
                "Hourly forecast",
            ],
            "notes" => &["Notes", "Field notes"],
            "photos" => &["Photos", "Recents"],
            "settings" => &["Settings", "General", "Display", "Privacy"],
            "locked" => &["Locked"],
            _ => &["Weather", "Notes", "Settings", "Photos"],
        }
    }

    fn call(&mut self, tool: &Value) -> Value {
        let args = &tool["arguments"];
        let mut content = json!({"delivery": "sent", "demo": true});
        let message = match tool["name"].as_str() {
            Some("iphone_list_apps") => {
                content = json!({"apps": DEMO_APPS.iter().map(|(name, id)| json!({"name":name,"bundle_id":id})).collect::<Vec<_>>()});
                "Four demo apps loaded."
            }
            Some("iphone_list_elements") => {
                content = json!({"items": self.labels().iter().map(|word| json!({"text":word,"confidence":1})).collect::<Vec<_>>()});
                "Demo screen text read."
            }
            Some("iphone_wait_for") => {
                let text = args["text"].as_str().unwrap_or_default();
                let present = self
                    .labels()
                    .iter()
                    .any(|label| label.eq_ignore_ascii_case(text));
                if present == (args["disappeared"] == true) {
                    return json!({"isError":true,"content":[{"type":"text","text":"Expected screen text was not found."}]});
                }
                "Demo screen text checked."
            }
            Some("iphone_batch") => {
                let steps = args["steps"].as_array().unwrap();
                for (index, step) in steps.iter().enumerate() {
                    let mut arguments = step.as_object().unwrap().clone();
                    let name = arguments.remove("tool").unwrap();
                    let result = self.call(&json!({"name": name, "arguments": arguments}));
                    if result["isError"] == true {
                        let text = result["content"][0]["text"]
                            .as_str()
                            .unwrap_or("Action failed.");
                        return json!({"isError":true,"content":[{"type":"text","text":format!("Stopped at step {}: {text}", index + 1)}],
                            "structuredContent":{"failed_step":index + 1,"completed_steps":index}});
                    }
                }
                content = json!({"completed_steps": steps.len()});
                "Demo flow passed."
            }
            Some("iphone_launch_app") => {
                if let Some((name, _)) = DEMO_APPS.iter().find(|(_, id)| args["app"] == *id) {
                    self.page = match *name {
                        "Weather" => "weather",
                        "Notes" => "notes",
                        "Settings" => "settings",
                        _ => "photos",
                    };
                } else {
                    return json!({"isError":true,"content":[{"type":"text","text":"Choose an app from the demo list."}]});
                }
                "Demo app opened."
            }
            Some("iphone_press_button") => {
                match args["button"].as_str() {
                    Some("home") => self.page = "home",
                    Some("lock") => self.page = "locked",
                    _ => {}
                }
                "Demo button pressed."
            }
            Some("iphone_type_text") if self.page == "notes" => {
                self.note
                    .push_str(args["text"].as_str().unwrap_or_default());
                "Text added to the demo note."
            }
            Some("iphone_press_key") if self.page == "notes" => {
                match args["key"].as_str() {
                    Some("backspace" | "delete") => {
                        self.note.pop();
                    }
                    Some("enter") => self.note.push('\n'),
                    Some("space") => self.note.push(' '),
                    _ => {}
                }
                "Demo key pressed."
            }
            _ => "Demo input received.",
        };
        json!({"content":[{"type":"text","text":message}],"structuredContent":content})
    }
}

enum Target {
    Phone(Box<Engine>),
    Demo(Demo),
}

struct Studio {
    authority: String,
    origin: String,
    token: String,
    work: mpsc::Sender<Job>,
    gate: Mutex<()>,
}

type Shared = Arc<Studio>;

enum RequestKind {
    Status,
    Frame(HeaderMap),
    Action(Value),
}

struct Job {
    request: RequestKind,
    response: oneshot::Sender<Response>,
}

impl Studio {
    async fn request(&self, request: RequestKind) -> Response {
        let Ok(_gate) = self.gate.try_lock() else {
            return error(
                StatusCode::CONFLICT,
                "The iPhone is handling another request.",
            );
        };
        let (response, wait) = oneshot::channel();
        if self.work.try_send(Job { request, response }).is_err() {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "The Studio control session is busy.",
            );
        }
        wait.await.unwrap_or_else(|_| {
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "The Studio control session closed.",
            )
        })
    }
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error":message}))).into_response()
}

async fn protect(State(studio): State<Shared>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    if headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        != Some(&studio.authority)
    {
        return error(
            StatusCode::MISDIRECTED_REQUEST,
            "Open the exact localhost address printed by Studio.",
        );
    }
    if request.uri().path().starts_with("/api/") {
        if let Some(origin) = headers.get(header::ORIGIN)
            && origin.as_bytes() != studio.origin.as_bytes()
        {
            return error(
                StatusCode::FORBIDDEN,
                "This request must come from the Studio page.",
            );
        }
        if headers.get("x-harness-session").map(HeaderValue::as_bytes)
            != Some(studio.token.as_bytes())
        {
            return error(
                StatusCode::UNAUTHORIZED,
                "Open the Studio link from the terminal.",
            );
        }
    }
    let mut response = next.run(request).await;
    response.headers_mut().extend([
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        (header::REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
        (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(
            "default-src 'self'; img-src 'self' blob:; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
        )),
    ]);
    response
}

async fn status(target: &mut Target) -> Response {
    match target {
        Target::Demo(demo) => Json(demo.state()).into_response(),
        Target::Phone(engine) => match timeout(Duration::from_secs(5), engine.status()).await {
            Ok(Ok(status)) => Json(status).into_response(),
            Ok(Err(reason)) => error(StatusCode::SERVICE_UNAVAILABLE, &reason.to_string()),
            Err(_) => error(StatusCode::GATEWAY_TIMEOUT, "The iPhone did not respond."),
        },
    }
}

async fn frame(target: &mut Target, headers: HeaderMap) -> Response {
    let Target::Phone(engine) = target else {
        return error(
            StatusCode::NOT_FOUND,
            "Demo screen is rendered in the browser.",
        );
    };
    let _lease = match Lease::acquire() {
        Ok(lease) => lease,
        Err(reason) => return error(StatusCode::CONFLICT, &reason.to_string()),
    };
    match engine.screen_frame().await {
        Ok((bytes, _, _)) => {
            let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
            let hash = u64::from_be_bytes(digest.as_ref()[..8].try_into().unwrap());
            let tag = format!("\"{hash:016x}\"");
            if headers
                .get(header::IF_NONE_MATCH)
                .is_some_and(|value| value.as_bytes() == tag.as_bytes())
            {
                return StatusCode::NOT_MODIFIED.into_response();
            }
            (
                [(header::CONTENT_TYPE, "image/png"), (header::ETAG, &tag)],
                Body::from(bytes),
            )
                .into_response()
        }
        Err(reason) => error(StatusCode::SERVICE_UNAVAILABLE, &reason.to_string()),
    }
}

async fn action(target: &mut Target, request: Value) -> Response {
    if !matches!(
        request["name"].as_str(),
        Some(
            "iphone_list_apps"
                | "iphone_list_elements"
                | "iphone_launch_app"
                | "iphone_tap"
                | "iphone_gesture"
                | "iphone_press_button"
                | "iphone_press_key"
                | "iphone_type_text"
                | "iphone_tap_text"
                | "iphone_scroll_to_text"
                | "iphone_wait_for"
                | "iphone_batch"
        )
    ) {
        return error(StatusCode::BAD_REQUEST, "Choose a Studio control.");
    }
    if let Err(reason) = mcp::validate(&request) {
        return error(StatusCode::BAD_REQUEST, &reason.to_string());
    }
    if request["arguments"]["then"]
        .as_str()
        .is_some_and(|value| value != "none")
    {
        return error(
            StatusCode::BAD_REQUEST,
            "Studio refreshes the screen separately.",
        );
    }
    match target {
        Target::Demo(demo) => Json(demo.call(&request)).into_response(),
        Target::Phone(engine) => Json(mcp::call(engine, &request, true).await).into_response(),
    }
}

async fn drive(mut target: Target, mut work: mpsc::Receiver<Job>) {
    while let Some(job) = work.recv().await {
        if job.response.is_closed() {
            continue;
        }
        let result = match job.request {
            RequestKind::Status => status(&mut target).await,
            RequestKind::Frame(headers) => frame(&mut target, headers).await,
            RequestKind::Action(request) => action(&mut target, request).await,
        };
        let _ = job.response.send(result);
    }
}

async fn shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut term) => {
            tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
        }
        Err(_) => {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

pub async fn run(demo: bool, port: u16) -> Result<()> {
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)).await?;
    let authority = listener.local_addr()?.to_string();
    let origin = format!("http://{authority}");
    let (work, jobs) = mpsc::channel(1);
    let studio = Arc::new(Studio {
        authority,
        origin,
        token: Uuid::new_v4().simple().to_string(),
        work,
        gate: Mutex::new(()),
    });
    let router =
        Router::new()
            .route(
                "/",
                get(|| async { axum::response::Html(include_str!("../studio/index.html")) }),
            )
            .route(
                "/studio.css",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                        include_str!("../studio/studio.css"),
                    )
                }),
            )
            .route(
                "/studio.js",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                        include_str!("../studio/studio.js"),
                    )
                }),
            )
            .route(
                "/api/status",
                get(|State(studio): State<Shared>| async move {
                    studio.request(RequestKind::Status).await
                }),
            )
            .route(
                "/api/screen",
                get(
                    |State(studio): State<Shared>, headers: HeaderMap| async move {
                        studio.request(RequestKind::Frame(headers)).await
                    },
                ),
            )
            .route(
                "/api/action",
                post(
                    |State(studio): State<Shared>, Json(request): Json<Value>| async move {
                        studio.request(RequestKind::Action(request)).await
                    },
                ),
            )
            .layer(DefaultBodyLimit::max(16 * 1024))
            .layer(middleware::from_fn_with_state(studio.clone(), protect))
            .with_state(studio.clone());
    println!("Studio  {}/#{}", studio.origin, studio.token);
    use std::io::Write;
    std::io::stdout().flush()?;
    drop(studio);
    let target = if demo {
        Target::Demo(Demo::default())
    } else {
        Target::Phone(Box::new(Engine::new()))
    };
    LocalSet::new()
        .run_until(async move {
            let driver = tokio::task::spawn_local(drive(target, jobs));
            let result = axum::serve(listener, router)
                .with_graceful_shutdown(shutdown())
                .await;
            let _ = driver.await;
            result
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_flow_stops_at_a_failed_screen_expectation() {
        let mut demo = Demo::default();
        let result = demo.call(&json!({"name":"iphone_batch","arguments":{"steps":[
            {"tool":"iphone_launch_app","app":"dev.iphoneharness.demo.notes"},
            {"tool":"iphone_wait_for","text":"Privacy"},
            {"tool":"iphone_press_button","button":"home"}
        ]}}));
        assert_eq!(result["structuredContent"]["failed_step"], 2);
        assert_eq!(demo.page(), "notes");
    }
}
