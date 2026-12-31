use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

use libsodium_rs::{crypto_aead::xchacha20poly1305 as aead, crypto_pwhash as kdf, random};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const MAX_DATA: u64 = 2 * 1024 * 1024;
const MAGIC: &[u8] = b"IPHONE-VAULT\x01";
const SALT_END: usize = MAGIC.len() + kdf::SALTBYTES;
const HEADER_SIZE: usize = SALT_END + aead::NPUBBYTES;
const MAX_FILE: u64 = MAX_DATA + (HEADER_SIZE + aead::ABYTES) as u64;

struct Cipher {
    salt: [u8; kdf::SALTBYTES],
    key: aead::Key,
}

impl Cipher {
    fn derive(salt: [u8; kdf::SALTBYTES], passphrase: &str) -> Result<Self> {
        // These parameters are fixed by version 1 of the on-disk format.
        let bytes = Zeroizing::new(
            kdf::pwhash(
                aead::KEYBYTES,
                passphrase.as_bytes(),
                &salt,
                3,
                256 * 1024 * 1024,
                kdf::ALG_ARGON2ID13,
            )
            .map_err(|_| "The vault key could not be derived.")?,
        );
        let key = aead::Key::from_bytes(&bytes).map_err(|_| "Invalid vault key.")?;
        Ok(Self { salt, key })
    }
}

pub struct Session {
    pub contents: Contents,
    cipher: Cipher,
}

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub service: String,
    pub username: String,
    pub password: String,
}

#[derive(Default, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
pub struct Contents {
    pub entries: Vec<Entry>,
}

pub struct Vault {
    folder: PathBuf,
    _lock: File,
}

fn owned_private(metadata: &fs::Metadata) -> bool {
    metadata.uid() == unsafe { libc::geteuid() } && metadata.permissions().mode() & 0o077 == 0
}

impl Vault {
    pub fn connect(folder: PathBuf) -> Result<Self> {
        libsodium_rs::ensure_init().map_err(|_| "Vault encryption could not start.")?;
        match DirBuilder::new().mode(0o700).create(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err("The private vault directory could not be created."),
        }
        let meta = fs::symlink_metadata(&folder)
            .map_err(|_| "The private vault directory could not be checked.")?;
        if !meta.is_dir() || !owned_private(&meta) {
            return Err(
                "The vault directory must be owned by you with private permissions and no symlink.",
            );
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(folder.join("vault.lock"))
            .map_err(|_| "The vault lock could not be opened.")?;
        let meta = lock
            .metadata()
            .map_err(|_| "The vault lock could not be checked.")?;
        if !meta.is_file() || !owned_private(&meta) {
            return Err("The vault lock must be a private regular file.");
        }
        lock.try_lock()
            .map_err(|_| "Another vault window is already open.")?;
        Ok(Self {
            folder,
            _lock: lock,
        })
    }

    fn path(&self) -> PathBuf {
        self.folder.join("credentials.vault")
    }

    pub fn exists(&self) -> Result<bool> {
        match fs::symlink_metadata(self.path()) {
            Ok(meta) if meta.is_file() && owned_private(&meta) => Ok(true),
            Ok(_) => Err("The vault must be a private regular file."),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err("The vault could not be checked."),
        }
    }

    pub fn create(&self, passphrase: &str) -> Result<Session> {
        let mut salt = [0; kdf::SALTBYTES];
        random::fill_bytes(&mut salt);
        let session = Session {
            contents: Contents::default(),
            cipher: Cipher::derive(salt, passphrase)?,
        };
        self.write(&session.contents, &session.cipher, true)?;
        Ok(session)
    }

    pub fn read(&self, passphrase: &str) -> Result<Session> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.path())
            .map_err(|_| "The vault could not be opened.")?;
        let meta = file
            .metadata()
            .map_err(|_| "The vault could not be checked.")?;
        if !meta.is_file() || !owned_private(&meta) || meta.len() > MAX_FILE {
            return Err("The vault is not a private regular file of the expected size.");
        }
        let mut encrypted = Vec::new();
        file.take(MAX_FILE + 1)
            .read_to_end(&mut encrypted)
            .map_err(|_| "The encrypted vault could not be read.")?;
        if !(HEADER_SIZE + aead::ABYTES..=MAX_FILE as usize).contains(&encrypted.len())
            || !encrypted.starts_with(MAGIC)
        {
            return Err("The vault format is invalid or unsupported.");
        }
        let (header, ciphertext) = encrypted.split_at(HEADER_SIZE);
        let salt = header[MAGIC.len()..SALT_END]
            .try_into()
            .map_err(|_| "Invalid salt.")?;
        let nonce =
            aead::Nonce::try_from_slice(&header[SALT_END..]).map_err(|_| "Invalid nonce.")?;
        let cipher = Cipher::derive(salt, passphrase)?;
        let plain = Zeroizing::new(
            aead::decrypt(ciphertext, Some(header), &nonce, &cipher.key).map_err(
                |_| "The passphrase is incorrect or the vault failed its integrity check.",
            )?,
        );
        let contents =
            serde_json::from_slice(&plain).map_err(|_| "The vault contents are invalid.")?;
        Ok(Session { contents, cipher })
    }

    pub fn save(&self, session: &mut Session, contents: Contents) -> Result<()> {
        self.write(&contents, &session.cipher, false)?;
        session.contents = contents;
        Ok(())
    }

    fn write(&self, contents: &Contents, cipher: &Cipher, create: bool) -> Result<()> {
        if self.exists()? == create {
            return Err("The vault changed on disk. Reopen it before saving.");
        }
        let plain = Zeroizing::new(
            serde_json::to_vec(contents).map_err(|_| "The vault could not be encoded.")?,
        );
        if plain.len() as u64 > MAX_DATA {
            return Err("The vault exceeds its size limit.");
        }
        let nonce = aead::Nonce::generate();
        let mut header = Vec::with_capacity(HEADER_SIZE);
        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&cipher.salt);
        header.extend_from_slice(nonce.as_bytes());
        let ciphertext = aead::encrypt(&plain, Some(&header), &nonce, &cipher.key)
            .map_err(|_| "Vault encryption failed.")?;
        let mut file = NamedTempFile::new_in(&self.folder)
            .map_err(|_| "A private save file could not be created.")?;
        file.write_all(&header)
            .and_then(|()| file.write_all(&ciphertext))
            .map_err(|_| "The encrypted file could not be written.")?;
        file.as_file()
            .sync_all()
            .map_err(|_| "The encrypted file could not be synced.")?;
        if create {
            file.persist_noclobber(self.path())
                .map_err(|_| "The new vault could not be saved.")?;
        } else {
            file.persist(self.path())
                .map_err(|_| "The vault could not be replaced.")?;
        }
        Ok(())
    }
}

pub fn default_folder() -> Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("The user home directory could not be located.")?;
    #[cfg(target_os = "macos")]
    let parent = home.join(Path::new("Library/Application Support"));
    #[cfg(not(target_os = "macos"))]
    let parent = home.join(Path::new(".local/share"));
    Ok(parent.join("iPhone Harness Vault"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_round_trip_never_replaces_on_create_and_rejects_tampering() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("private");
        let vault = Vault::connect(folder.clone()).unwrap();
        assert!(Vault::connect(folder).is_err());
        let mut contents = Contents::default();
        contents.entries.push(Entry {
            service: "demo".into(),
            username: "synthetic-user".into(),
            password: "synthetic-entry".into(),
        });
        let phrase = "synthetic round trip phrase";
        let mut session = vault.create(phrase).unwrap();
        let first = fs::read(vault.path()).unwrap();
        assert!(vault.create(phrase).is_err());
        vault.save(&mut session, contents).unwrap();
        let mut blob = fs::read(vault.path()).unwrap();
        assert_ne!(first[SALT_END..HEADER_SIZE], blob[SALT_END..HEADER_SIZE]);
        assert!(
            !blob
                .windows(b"synthetic-entry".len())
                .any(|bytes| bytes == b"synthetic-entry")
        );
        assert_eq!(
            fs::metadata(vault.path()).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(vault.read("different synthetic phrase").is_err());
        assert_eq!(
            vault.read(phrase).unwrap().contents.entries[0].username,
            "synthetic-user"
        );
        let last = blob.last_mut().unwrap();
        *last ^= 1;
        fs::write(vault.path(), blob).unwrap();
        assert!(vault.read(phrase).is_err());
    }
}
