//! Updates from GitHub releases: find, download, verify, install. Knows nothing about employees or punches.
//!
//! The installer runs with administrator rights, so a download is only trusted when it carries our own
//! Ed25519 signature over *both* its version and its SHA-256. Whoever controls the GitHub account still
//! cannot ship their own file, nor pass an old release off as a new one.

mod install;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, Write},
    path::PathBuf,
    time::Duration,
};

pub use install::install;
pub use semver;

pub const RELEASES: &str = "https://api.github.com/repos/psyrax/checalisto/releases?per_page=20";
/// The private half never touches this repository.
const PUBLIC_KEY: &str = include_str!("../release-key.pub");
/// Far above any real installer; stops a runaway download from filling the disk.
const MAX_SIZE: u64 = 100 << 20;

pub type Result<T> = std::result::Result<T, Error>;

/// Shown to clinic staff as they are.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("No se pudo conectar con GitHub. Revisa el internet e inténtalo más tarde. ({0})")]
    Offline(String),
    #[error("GitHub no respondió como se esperaba. Inténtalo más tarde. ({0})")]
    BadAnswer(String),
    #[error("La descarga no es auténtica o llegó dañada, así que se descartó. No se cambió nada.")]
    NotAuthentic,
    #[error("No se pudo guardar la descarga: {0}")]
    Io(#[from] std::io::Error),
    #[error("Se canceló la actualización. No se cambió nada.")]
    Cancelled,
    #[error("No se dio el permiso para instalar. No se cambió nada.")]
    NotAllowed,
    #[error("El instalador no pudo terminar (código {0}). Sigues con la versión anterior.")]
    InstallerFailed(u32),
    /// This copy cannot replace itself; says what to do instead.
    #[error("{0}")]
    #[cfg_attr(windows, allow(dead_code))]
    ByHand(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub version: Version,
    pub installer: String,
    pub signature: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// The package for the system this was compiled for. Releases without one are not offered.
pub fn installer_name(v: &Version) -> String {
    if cfg!(windows) {
        format!("Instalar-Checalisto-{v}.exe")
    } else if cfg!(target_os = "macos") {
        format!("Checalisto-{v}-mac.dmg")
    } else {
        let arch = if cfg!(target_arch = "x86_64") { "amd64" } else { std::env::consts::ARCH };
        format!("Checalisto-{v}-linux-{arch}.deb")
    }
}

/// The newest release above `current`. Test versions are only offered to those already on one.
pub fn newest(releases_json: &str, current: &Version) -> Result<Option<Update>> {
    let all: Vec<Release> = serde_json::from_str(releases_json).map_err(|e| Error::BadAnswer(e.to_string()))?;
    let testing = !current.pre.is_empty();
    let candidate = |r: Release| {
        let version = Version::parse(r.tag_name.strip_prefix('v')?).ok()?;
        let test_release = r.prerelease || !version.pre.is_empty();
        if r.draft || version <= *current || (test_release && !testing) {
            return None;
        }
        let name = installer_name(&version);
        let url = |n: &str| r.assets.iter().find(|a| a.name == n).map(|a| a.browser_download_url.clone());
        Some(Update { installer: url(&name)?, signature: url(&format!("{name}.sig"))?, version })
    };
    Ok(all.into_iter().filter_map(candidate).max_by(|a, b| a.version.cmp(&b.version)))
}

fn message(version: &Version, sha256: &[u8]) -> Vec<u8> {
    format!("checalisto-release-v1\n{version}\n{}\n", hex(sha256)).into_bytes()
}

pub fn sign(key: &SigningKey, version: &Version, file: impl Read) -> std::io::Result<String> {
    Ok(hex(&key.sign(&message(version, &sha256(file)?)).to_bytes()))
}

pub fn verify(key: &VerifyingKey, version: &Version, file: impl Read, signature: &str) -> Result<()> {
    let bytes = unhex::<64>(signature).ok_or(Error::NotAuthentic)?;
    key.verify_strict(&message(version, &sha256(file)?), &Signature::from_bytes(&bytes)).map_err(|_| Error::NotAuthentic)
}

pub fn release_key() -> VerifyingKey {
    unhex(PUBLIC_KEY).and_then(|b| VerifyingKey::from_bytes(&b).ok()).expect("release-key.pub is checked by a test")
}

fn sha256(mut file: impl Read) -> std::io::Result<Vec<u8>> {
    let (mut hash, mut buf) = (Sha256::new(), vec![0; 64 << 10]);
    loop {
        match file.read(&mut buf)? {
            0 => return Ok(hash.finalize().to_vec()),
            n => hash.update(&buf[..n]),
        }
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.trim();
    if s.len() != N * 2 || !s.is_ascii() {
        return None;
    }
    let mut out = [0; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Talks to the releases page. Sends nothing but the request itself.
pub struct Client {
    agent: ureq::Agent,
    url: String,
    key: VerifyingKey,
}

/// A verified installer. The open handle keeps anyone from changing the file before it runs.
pub struct Installer {
    pub path: PathBuf,
    _lock: File,
    _dir: tempfile::TempDir,
}

impl Client {
    pub fn github() -> Self {
        // The override exists for tests; the signature is still checked against the release key.
        match std::env::var("CHECALISTO_UPDATE_URL") {
            Ok(url) => Self::new(url, release_key(), false),
            Err(_) => Self::new(RELEASES.into(), release_key(), true),
        }
    }

    pub fn new(url: String, key: VerifyingKey, https_only: bool) -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(https_only)
            .user_agent("Checalisto")
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build()
            .into();
        Client { agent, url, key }
    }

    fn get(&self, url: &str, limit: Duration) -> Result<ureq::Body> {
        match self.agent.get(url).config().timeout_global(Some(limit)).build().call() {
            Ok(r) => Ok(r.into_body()),
            Err(ureq::Error::StatusCode(c)) => Err(Error::BadAnswer(c.to_string())),
            Err(e) => Err(Error::Offline(e.to_string())),
        }
    }

    fn text(&self, url: &str, limit: u64) -> Result<String> {
        self.get(url, Duration::from_secs(40))?.with_config().limit(limit).read_to_string().map_err(|e| Error::Offline(e.to_string()))
    }

    pub fn check(&self, current: &Version) -> Result<Option<Update>> {
        newest(&self.text(&self.url, 4 << 20)?, current)
    }

    /// Downloads into a new folder only this Windows user can write to, then verifies.
    /// `progress` returns whether to go on.
    pub fn download(&self, up: &Update, mut progress: impl FnMut(f32) -> bool) -> Result<Installer> {
        let signature = self.text(&up.signature, 1024)?;
        let body = self.get(&up.installer, Duration::from_secs(900))?;
        let total = body.content_length();
        if total.is_some_and(|t| t > MAX_SIZE) {
            return Err(Error::NotAuthentic);
        }
        let dir = tempfile::Builder::new().prefix("checalisto-").tempdir()?;
        let path = dir.path().join(installer_name(&up.version));
        let mut file = File::create_new(&path)?;
        let (mut from, mut buf, mut done) = (body.into_reader().take(MAX_SIZE), vec![0; 64 << 10], 0u64);
        loop {
            let n = from.read(&mut buf).map_err(|e| Error::Offline(e.to_string()))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
            done += n as u64;
            if !progress(total.map_or(0.0, |t| done as f32 / t.max(1) as f32)) {
                return Err(Error::Cancelled);
            }
        }
        file.sync_all()?;
        drop(file);
        let mut lock = install::open_locked(&path)?;
        verify(&self.key, &up.version, &mut lock, &signature)?;
        lock.rewind()?;
        Ok(Installer { path, _lock: lock, _dir: dir })
    }
}
