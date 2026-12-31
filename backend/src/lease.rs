use anyhow::{Context, Result, bail};
use std::{
    fs::{self, DirBuilder, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
};
use uuid::Uuid;

pub fn path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("IPHONE_HARNESS_LOCK") {
        return Ok(path.into());
    }
    let home = std::env::var_os("HOME").context("set HOME or IPHONE_HARNESS_LOCK")?;
    Ok(PathBuf::from(home).join(".local/share/iphone-harness/phone.lock"))
}

pub struct Lease {
    directory: PathBuf,
    token: String,
}

impl Lease {
    pub fn acquire() -> Result<Self> {
        let directory = path()?;
        if let Some(parent) = directory
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(parent)?;
        }
        if let Err(error) = DirBuilder::new().mode(0o700).create(&directory) {
            if error.kind() == ErrorKind::AlreadyExists {
                bail!("the selected device is leased by another process");
            }
            return Err(error).context("create the shared device lease");
        }
        let lease = Self {
            directory,
            token: format!("cli-{} {}\n", std::process::id(), Uuid::new_v4()),
        };
        let owner = lease.directory.join("owner");
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&owner)
            .and_then(|mut file| file.write_all(lease.token.as_bytes()));
        if let Err(error) = written {
            let _ = fs::remove_file(owner);
            let _ = fs::remove_dir(&lease.directory);
            return Err(error).context("write the device lease owner");
        }
        Ok(lease)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let owner = self.directory.join("owner");
        if fs::read(&owner).is_ok_and(|bytes| bytes == self.token.as_bytes()) {
            let _ = fs::remove_file(owner);
            let _ = fs::remove_dir(&self.directory);
        }
    }
}
