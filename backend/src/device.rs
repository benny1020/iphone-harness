use crate::input::InputSession;
use anyhow::{Context, Result, bail, ensure};
use idevice::core_device::{
    AppServiceClient, DisplayServiceClient, ImageFormat, IndigoHidClient, OrientationServiceClient,
    ScreenCaptureServiceClient, UniversalHidServiceClient,
};
use idevice::core_device_proxy::CoreDeviceProxy;
use idevice::lockdown::LockdownClient;
use idevice::provider::{IdeviceProvider, RsdProvider};
use idevice::rsd::RsdHandshake;
use idevice::tcp::handle::AdapterHandle;
use idevice::usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdDevice};
use idevice::{IdeviceService, IdeviceSocket, ReadWrite, RsdService};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::{Instant, sleep_until};

pub struct Usb {
    address: UsbmuxdAddr,
    expected: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub model: String,
    pub os_version: String,
}

impl Usb {
    pub fn local() -> Self {
        Self {
            address: UsbmuxdAddr::UnixSocket("/var/run/usbmuxd".into()),
            expected: std::env::var("IPHONE_HARNESS_DEVICE")
                .ok()
                .filter(|v| !v.is_empty()),
        }
    }

    pub async fn devices(&self) -> Result<Vec<UsbmuxdDevice>> {
        let mut usb = self
            .address
            .connect(0)
            .await
            .context("connect to local usbmuxd")?;
        let devices = usb.get_devices().await.context("enumerate USB devices")?;
        Ok(devices
            .into_iter()
            .filter(|d| d.connection_type == Connection::Usb)
            .collect())
    }

    pub fn select<'a>(&self, devices: &'a [UsbmuxdDevice]) -> Result<&'a UsbmuxdDevice> {
        if let Some(expected) = &self.expected {
            return devices
                .iter()
                .find(|d| d.udid.eq_ignore_ascii_case(expected))
                .context("the selected iPhone is not connected over USB");
        }
        match devices {
            [device] => Ok(device),
            [] => bail!("connect one trusted iPhone over USB"),
            _ => bail!("multiple USB devices; set IPHONE_HARNESS_DEVICE to the intended ID"),
        }
    }

    pub async fn info(&self, device: &UsbmuxdDevice) -> Result<DeviceInfo> {
        let provider = device.to_provider(self.address.clone(), "iPhone Harness");
        let mut client = LockdownClient::connect(&provider)
            .await
            .context("read device info")?;
        let model = client.get_value(Some("ProductType"), None).await?;
        let version = client.get_value(Some("ProductVersion"), None).await?;
        Ok(DeviceInfo {
            id: device.udid.clone(),
            model: model
                .as_string()
                .context("missing device model")?
                .to_owned(),
            os_version: version
                .as_string()
                .context("missing OS version")?
                .to_owned(),
        })
    }

    pub async fn app_socket(&self, port: u16) -> Result<IdeviceSocket> {
        let devices = self.devices().await?;
        let selected = self.select(&devices)?;
        if let Ok(model) = std::env::var("IPHONE_HARNESS_MODEL")
            && !model.is_empty()
            && self.info(selected).await?.model != model
        {
            bail!("selected device model does not match");
        }
        let provider = selected.to_provider(self.address.clone(), "iPhone Harness Media");
        let handle = provider
            .connect(port)
            .await
            .context("open the Media companion on the trusted USB iPhone")?;
        handle
            .get_socket()
            .context("media companion socket is closed")
    }

    pub async fn details(&self, device: &UsbmuxdDevice) -> Result<Value> {
        let provider = device.to_provider(self.address.clone(), "iPhone Harness");
        let mut client = LockdownClient::connect(&provider).await?;
        let pairing = provider
            .get_pairing_file()
            .await
            .context("read the existing USB pairing")?;
        client
            .start_session(&pairing)
            .await
            .context("open the trusted device session")?;
        let battery = client
            .get_value(None, Some("com.apple.mobile.battery"))
            .await
            .ok();
        let capacity = client
            .get_value(None, Some("com.apple.disk_usage"))
            .await
            .ok();
        let battery = battery.as_ref().and_then(|value| value.as_dictionary());
        let capacity = capacity.as_ref().and_then(|value| value.as_dictionary());
        Ok(json!({
            "battery_percent": battery.and_then(|info| info.get("BatteryCurrentCapacity")).and_then(|value| value.as_unsigned_integer()).filter(|value| *value <= 100),
            "charging": battery.and_then(|info| info.get("BatteryIsCharging")).and_then(|value| value.as_boolean()),
            "data_total_bytes": capacity.and_then(|info| info.get("TotalDataCapacity")).and_then(|value| value.as_unsigned_integer()),
            "data_available_bytes": capacity.and_then(|info| info.get("TotalDataAvailable")).and_then(|value| value.as_unsigned_integer()),
        }))
    }

    pub async fn connect(&self, device: &UsbmuxdDevice) -> Result<ConnectionSession> {
        let provider = device.to_provider(self.address.clone(), "iPhone Harness");
        let proxy = CoreDeviceProxy::connect(&provider)
            .await
            .context("open CoreDevice; verify Trust This Computer and Developer Mode")?;
        let port = proxy.tunnel_info().server_rsd_port;
        let adapter = proxy
            .create_software_tunnel()
            .context("create USB tunnel")?;
        let mut transport = adapter.to_async_handle();
        let service_stream = transport
            .connect_to_service_port(port)
            .await
            .context("connect to device service discovery")?;
        let discovery = RsdHandshake::new(service_stream)
            .await
            .context("read device services")?;
        Ok(ConnectionSession {
            transport,
            discovery,
            capture: None,
            apps: None,
            orientation: None,
            input: None,
            input_settle_until: None,
        })
    }
}

pub struct ConnectionSession {
    transport: AdapterHandle,
    discovery: RsdHandshake,
    capture: Option<ScreenCaptureServiceClient<IdeviceSocket>>,
    apps: Option<AppServiceClient<IdeviceSocket>>,
    orientation: Option<OrientationServiceClient<IdeviceSocket>>,
    input: Option<InputSession>,
    input_settle_until: Option<Instant>,
}

impl ConnectionSession {
    pub fn capabilities(&self) -> Value {
        let services = &self.discovery.services;
        let display = services.contains_key(DisplayServiceClient::rsd_service_name().as_ref());
        let screenshot =
            services.contains_key(ScreenCaptureServiceClient::rsd_service_name().as_ref());
        json!({
            "app_service_advertised": services.contains_key(AppServiceClient::rsd_service_name().as_ref()),
            "screenshot_service_advertised": screenshot,
            "screen_ocr_available": screenshot && cfg!(target_os = "macos"),
            "touch_services_advertised": display && services.contains_key(UniversalHidServiceClient::rsd_service_name().as_ref()),
            "button_and_keyboard_services_advertised": display && services.contains_key(IndigoHidClient::rsd_service_name().as_ref()),
            "orientation_service_advertised": services.contains_key(OrientationServiceClient::rsd_service_name().as_ref()),
        })
    }

    pub async fn orientation(&mut self) -> Result<&mut OrientationServiceClient<IdeviceSocket>> {
        ensure!(
            self.capabilities()["orientation_service_advertised"] == true,
            "the selected iPhone does not advertise remote rotation"
        );
        if self.orientation.is_none() {
            self.orientation = Some(
                OrientationServiceClient::connect_rsd(&mut self.transport, &mut self.discovery)
                    .await?,
            );
        }
        Ok(self.orientation.as_mut().unwrap())
    }

    pub async fn pointer(&mut self) -> Result<&mut UniversalHidServiceClient<Box<dyn ReadWrite>>> {
        ensure!(
            self.capabilities()["touch_services_advertised"] == true,
            "the selected iPhone does not advertise remote touch services"
        );
        if self.input.is_none() {
            self.input = Some(InputSession::start(&mut self.transport, &mut self.discovery).await?);
        }
        let input = self.input.as_mut().unwrap();
        if input.pointer.is_none() {
            input.pointer = Some(
                UniversalHidServiceClient::connect_rsd(&mut self.transport, &mut self.discovery)
                    .await?,
            );
        }
        Ok(input.pointer.as_mut().unwrap())
    }

    pub async fn keys(&mut self) -> Result<&mut IndigoHidClient<Box<dyn ReadWrite>>> {
        ensure!(
            self.capabilities()["button_and_keyboard_services_advertised"] == true,
            "the selected iPhone does not advertise remote button and keyboard services"
        );
        if self.input.is_none() {
            self.input = Some(InputSession::start(&mut self.transport, &mut self.discovery).await?);
        }
        let input = self.input.as_mut().unwrap();
        if input.keys.is_none() {
            input.keys =
                Some(IndigoHidClient::connect_rsd(&mut self.transport, &mut self.discovery).await?);
        }
        Ok(input.keys.as_mut().unwrap())
    }

    pub async fn stop_input(&mut self) -> Result<()> {
        if let Some(mut input) = self.input.take() {
            if let Some(settled_at) = self.input_settle_until.take() {
                sleep_until(settled_at).await;
            }
            input.stop().await?;
        }
        Ok(())
    }

    pub fn input_sent(&mut self) {
        // Let the device consume the final HID report while its input stream is still active.
        self.input_settle_until = Some(Instant::now() + Duration::from_millis(220));
    }

    pub async fn screenshot(&mut self) -> Result<Vec<u8>> {
        if self.capture.is_none() {
            self.capture = Some(
                ScreenCaptureServiceClient::connect_rsd(&mut self.transport, &mut self.discovery)
                    .await?,
            );
        }
        Ok(self
            .capture
            .as_mut()
            .unwrap()
            .take_screenshot(None, ImageFormat::Png)
            .await?)
    }

    pub async fn apps(&mut self) -> Result<&mut AppServiceClient<IdeviceSocket>> {
        if self.apps.is_none() {
            self.apps = Some(
                AppServiceClient::connect_rsd(&mut self.transport, &mut self.discovery).await?,
            );
        }
        Ok(self.apps.as_mut().unwrap())
    }
}
