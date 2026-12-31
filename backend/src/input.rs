use anyhow::{Context, Result, ensure};
use idevice::{
    ReadWrite, RsdService,
    core_device::{
        ButtonState, CallInfoBlob, DisplayServiceClient, IndigoHidClient, TouchscreenContact,
        UniversalHidServiceClient, build_screen_audio_offer, build_screen_video_offer,
        build_start_audio_parameters, build_start_video_parameters,
    },
    rsd::RsdHandshake,
    tcp::handle::{AdapterHandle, UdpSocketHandle},
};
use serde::Deserialize;
use std::time::Duration;
use tokio::{
    task::JoinHandle,
    time::{Instant, sleep, sleep_until, timeout},
};
use uuid::Uuid;

const STREAM_TIMEOUT: Duration = Duration::from_secs(4);
const DISPLAY_FEATURES: u64 = 140;
const SHIFT: u64 = 0xe1;

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub fn validate(self) -> Result<()> {
        ensure!(
            (0.0..=1.0).contains(&self.x) && (0.0..=1.0).contains(&self.y),
            "touch coordinates must be between 0 and 1"
        );
        Ok(())
    }

    fn report_position(self) -> (u16, u16) {
        let scale = f64::from(u16::MAX);
        (
            (self.x * scale).round() as u16,
            (self.y * scale).round() as u16,
        )
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finger {
    pub from: Point,
    pub to: Point,
}

impl Finger {
    pub fn validate(self) -> Result<()> {
        self.from.validate()?;
        self.to.validate()
    }

    fn position(self, progress: f64) -> Point {
        Point {
            x: self.from.x + progress * (self.to.x - self.from.x),
            y: self.from.y + progress * (self.to.y - self.from.y),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Home,
    Lock,
    VolumeUp,
    VolumeDown,
    PlayPause,
    NextTrack,
    PreviousTrack,
}

impl Button {
    fn usage(self) -> (u64, u64) {
        match self {
            Self::Home => (0x40, 80),
            Self::Lock => (0x30, 200),
            Self::VolumeUp => (0xe9, 80),
            Self::VolumeDown => (0xea, 80),
            Self::PlayPause => (0xcd, 80),
            Self::NextTrack => (0xb5, 80),
            Self::PreviousTrack => (0xb6, 80),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Enter,
    Escape,
    Backspace,
    Delete,
    Tab,
    Space,
    Left,
    Right,
    Up,
    Down,
}

impl Key {
    fn usage(self) -> u64 {
        match self {
            Self::Enter => 0x28,
            Self::Escape => 0x29,
            Self::Backspace => 0x2a,
            Self::Tab => 0x2b,
            Self::Space => 0x2c,
            Self::Delete => 0x4c,
            Self::Right => 0x4f,
            Self::Left => 0x50,
            Self::Down => 0x51,
            Self::Up => 0x52,
        }
    }
}

fn key_for_byte(byte: u8) -> Option<(u64, bool)> {
    let letters = b"abcdefghijklmnopqrstuvwxyz";
    if let Some(index) = letters.iter().position(|&c| c == byte.to_ascii_lowercase()) {
        return Some((4 + index as u64, byte.is_ascii_uppercase()));
    }
    let unshifted = b"1234567890 -=[]\\;'\x60,./";
    let shifted = b"!@#$%^&*() _+{}|:\"~<>?";
    let usages = [
        0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2c, 0x2d, 0x2e, 0x2f, 0x30,
        0x31, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38,
    ];
    unshifted
        .iter()
        .position(|&c| c == byte)
        .map(|index| (usages[index], false))
        .or_else(|| {
            shifted
                .iter()
                .position(|&c| c == byte)
                .map(|index| (usages[index], true))
        })
}

pub fn validate_text(text: &str) -> Result<()> {
    ensure!(
        (1..=500).contains(&text.len()) && text.bytes().all(|byte| key_for_byte(byte).is_some()),
        "use 1 to 500 printable US keyboard characters"
    );
    Ok(())
}

pub struct InputSession {
    display: DisplayServiceClient<Box<dyn ReadWrite>>,
    drain: [JoinHandle<()>; 2],
    pub pointer: Option<UniversalHidServiceClient<Box<dyn ReadWrite>>>,
    pub keys: Option<IndigoHidClient<Box<dyn ReadWrite>>>,
}

fn discard_media(socket: UdpSocketHandle) -> JoinHandle<()> {
    tokio::spawn(async move { while socket.recv().await.is_ok() {} })
}

impl InputSession {
    pub async fn start(
        transport: &mut AdapterHandle,
        discovery: &mut RsdHandshake,
    ) -> Result<Self> {
        let display = DisplayServiceClient::connect_rsd(transport, discovery)
            .await
            .context("connect the iPhone remote display service")?;
        let audio = transport.bind_udp(0).await?;
        let video = transport.bind_udp(0).await?;
        let host = transport.host_ip().to_string();
        let device = transport.peer_ip().to_string();
        let session = Uuid::new_v4();
        let endpoint = CallInfoBlob {
            client_version: 1,
            device_type: "Mac".into(),
            framework_version: "2205.3.1".into(),
            os_version: "25F71".into(),
            ..CallInfoBlob::default()
        };

        // Both offers share a display session. Only the private USB tunnel
        // receives the media, and the recorder discards every packet.
        let audio_params = build_start_audio_parameters(
            &host,
            audio.local_port(),
            &device,
            50000,
            build_screen_audio_offer(&Uuid::new_v4().to_string().to_uppercase(), &endpoint)?,
            DISPLAY_FEATURES,
            session,
        );
        let video_params = build_start_video_parameters(
            &host,
            video.local_port(),
            &device,
            50001,
            build_screen_video_offer(
                &Uuid::new_v4().to_string().to_uppercase(),
                &endpoint,
                Uuid::new_v4().as_u128() as u32,
            )?,
            DISPLAY_FEATURES,
            1,
            session,
        );

        let mut input = Self {
            display,
            drain: [discard_media(audio), discard_media(video)],
            pointer: None,
            keys: None,
        };
        timeout(
            STREAM_TIMEOUT,
            input.display.start_media_stream(audio_params),
        )
        .await
        .context("iPhone display session negotiation timed out")?
        .context("iPhone refused the display session")?;
        let result = timeout(
            STREAM_TIMEOUT,
            input.display.start_media_stream(video_params),
        )
        .await;
        if !matches!(result, Ok(Ok(_))) {
            let _ = input.stop().await;
            result
                .context("iPhone display video negotiation timed out")?
                .context("iPhone refused the display video stream")?;
        }
        sleep(Duration::from_millis(300)).await;
        Ok(input)
    }

    pub async fn stop(&mut self) -> Result<()> {
        timeout(Duration::from_secs(2), self.display.stop_media_stream())
            .await
            .context("display session stop timed out")?
            .context("iPhone did not acknowledge display session stop")?;
        Ok(())
    }
}

impl Drop for InputSession {
    fn drop(&mut self) {
        for task in &self.drain {
            task.abort();
        }
    }
}

pub async fn touch(
    client: &mut UniversalHidServiceClient<Box<dyn ReadWrite>>,
    fingers: &[Finger],
    duration_ms: u64,
) -> Result<()> {
    let frames = duration_ms.div_ceil(16);
    let started = Instant::now();
    let mut contacts = Vec::with_capacity(fingers.len());
    let result = async {
        for frame in 0..=frames {
            let progress = frame as f64 / frames as f64;
            sleep_until(started + Duration::from_millis(frame * duration_ms / frames)).await;
            contacts.clear();
            contacts.extend(fingers.iter().enumerate().map(|(identity, finger)| {
                let (x, y) = finger.position(progress).report_position();
                TouchscreenContact {
                    identity: identity as u8,
                    touching: true,
                    x,
                    y,
                }
            }));
            client.send_multitouch(&contacts, None).await?;
        }
        Ok::<_, idevice::IdeviceError>(())
    }
    .await;
    for contact in &mut contacts {
        contact.touching = false;
    }
    let release = client.send_multitouch(&contacts, None).await;
    result?;
    release?;
    Ok(())
}

pub async fn tap(
    client: &mut UniversalHidServiceClient<Box<dyn ReadWrite>>,
    point: Point,
) -> Result<()> {
    let (x, y) = point.report_position();
    client.tap(x, y).await?;
    Ok(())
}

pub async fn button(
    client: &mut IndigoHidClient<Box<dyn ReadWrite>>,
    button: Button,
) -> Result<()> {
    let (usage, duration_ms) = button.usage();
    client.send_button(0x0c, usage, ButtonState::Down).await?;
    sleep(Duration::from_millis(duration_ms)).await;
    client.send_button(0x0c, usage, ButtonState::Up).await?;
    Ok(())
}

pub async fn key(client: &mut IndigoHidClient<Box<dyn ReadWrite>>, key: Key) -> Result<()> {
    send_key(client, key.usage(), false).await
}

pub async fn type_text(client: &mut IndigoHidClient<Box<dyn ReadWrite>>, text: &str) -> Result<()> {
    validate_text(text)?;
    for byte in text.bytes() {
        let (key, shift) = key_for_byte(byte).context("unsupported keyboard character")?;
        send_key(client, key, shift).await?;
        sleep(Duration::from_millis(12)).await;
    }
    Ok(())
}

async fn send_key(
    client: &mut IndigoHidClient<Box<dyn ReadWrite>>,
    key: u64,
    shift: bool,
) -> Result<()> {
    if shift {
        client.send_keyboard(SHIFT, ButtonState::Down).await?;
    }
    let down = client.send_keyboard(key, ButtonState::Down).await;
    let up = client.send_keyboard(key, ButtonState::Up).await;
    let modifier_up = if shift {
        client.send_keyboard(SHIFT, ButtonState::Up).await
    } else {
        Ok(())
    };
    down?;
    up?;
    modifier_up?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_covers_printable_us_layout_without_submitting() {
        assert!((0x20..=0x7e).all(|byte| key_for_byte(byte).is_some()));
        assert_eq!(key_for_byte(b'A'), Some((0x04, true)));
        assert_eq!(key_for_byte(b'@'), Some((0x1f, true)));
        assert!(validate_text("draft\n").is_err());
        assert!(validate_text("한글").is_err());
    }

    #[test]
    fn relative_points_map_to_the_device_range() {
        assert_eq!(Point { x: 0.5, y: 1.0 }.report_position(), (32768, 65535));
        assert!(
            Point {
                x: f64::NAN,
                y: 0.0
            }
            .validate()
            .is_err()
        );
    }
}
