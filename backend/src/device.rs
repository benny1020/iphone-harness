use anyhow::{Context, Result, bail};
use idevice::core_device::{AppServiceClient, ImageFormat, ScreenCaptureServiceClient};
use idevice::core_device_proxy::CoreDeviceProxy;
use idevice::lockdown::LockdownClient;
use idevice::provider::{IdeviceProvider, RsdProvider};
use idevice::rsd::RsdHandshake;
use idevice::tcp::handle::AdapterHandle;
use idevice::usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdDevice};
use idevice::{IdeviceService, IdeviceSocket, RsdService};
use serde::Serialize;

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
        if let Ok(model) = std::env::var("IPHONE_HARNESS_MODEL") {
            if !model.is_empty() && self.info(selected).await?.model != model {
                bail!("selected device model does not match");
            }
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
        })
    }
}

pub struct ConnectionSession {
    transport: AdapterHandle,
    discovery: RsdHandshake,
    capture: Option<ScreenCaptureServiceClient<IdeviceSocket>>,
    apps: Option<AppServiceClient<IdeviceSocket>>,
}

impl ConnectionSession {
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
