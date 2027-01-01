//! GitHub is the release authority. The UI never supplies URLs, paths or hashes.
use crate::desktop::Ui;
use crate::protocol::{Action, Request, failure};
use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use tao::event_loop::EventLoopProxy;
use uuid::Uuid;

const REPO: &str = "stayanowas/simulator-game-for-orbs-discord";
const MAX: u64 = 128 * 1024 * 1024;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone)]
struct Release {
    version: Version,
    tag: String,
    bytes: u64,
    digest: String,
}
fn parse(row: &Value, beta: bool) -> Option<Release> {
    let tag = row["tag_name"].as_str()?;
    let version = Version::parse(tag.strip_prefix('v')?).ok()?;
    if row["draft"] != false || (!beta && (row["prerelease"] != false || !version.pre.is_empty())) {
        return None;
    }
    let asset = row["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == "Orbs.exe" && a["state"] == "uploaded")?;
    let bytes = asset["size"].as_u64()?;
    if !(1..=MAX).contains(&bytes) {
        return None;
    }
    let digest = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    if digest.len() != 64 || !digest.bytes().all(|x| x.is_ascii_hexdigit()) {
        return None;
    }
    Some(Release {
        version,
        tag: tag.to_owned(),
        bytes,
        digest: digest.to_ascii_lowercase(),
    })
}

fn fetch(url: &str, seconds: u64) -> Result<ureq::Response> {
    let client = ureq::AgentBuilder::new()
        .tls_connector(Arc::new(native_tls::TlsConnector::new()?))
        .user_agent(concat!("Orbs/", env!("CARGO_PKG_VERSION")))
        .redirects(0)
        .build();
    let mut address = url.to_string();
    for _ in 0..4 {
        let response = client
            .get(&address)
            .timeout(Duration::from_secs(seconds))
            .call()?;
        if response.status() == 200 {
            return Ok(response);
        }
        let location = response.header("Location").ok_or("missing redirect")?;
        if ![
            "https://release-assets.githubusercontent.com/",
            "https://objects.githubusercontent.com/",
        ]
        .iter()
        .any(|prefix| location.starts_with(prefix))
        {
            return Err("unexpected redirect".into());
        }
        address = location.to_owned();
    }
    Err("redirect limit".into())
}

fn check(beta: bool) -> Result<(Value, Option<Release>)> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
    let rows: Vec<Value> = serde_json::from_reader(fetch(&url, 12)?.into_reader().take(4_000_000))?;
    let installed = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let mut history = Vec::new();
    let mut available = None;
    for row in rows {
        if row["draft"] != false || (!beta && row["prerelease"] != false) {
            continue;
        }
        if history.len() < 8 {
            history.push(json!({"tag":row["tag_name"],"notes":row["body"].as_str().unwrap_or("").chars().take(3500).collect::<String>()}));
        }
        if let Some(release) = parse(&row, beta) {
            if release.version > installed
                && available
                    .as_ref()
                    .is_none_or(|x: &Release| x.version < release.version)
            {
                available = Some(release)
            }
        }
    }
    Ok((
        json!({"ok":true,"history":history,"tag":available.as_ref().map(|r|&r.tag)}),
        available,
    ))
}

pub(crate) struct Package {
    path: PathBuf,
    release: Release,
}
impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
fn verify(path: &Path, release: &Release) -> Result<()> {
    let mut file = fs::File::open(path)?;
    if file.metadata()?.len() != release.bytes {
        return Err("length mismatch".into());
    }
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    if format!("{:x}", hash.finalize()) != release.digest {
        return Err("digest mismatch".into());
    }
    Ok(())
}
fn download(release: Release, events: &EventLoopProxy<Ui>) -> Result<Package> {
    let path = std::env::current_exe()?.with_file_name(format!("Orbs-{}.part", Uuid::new_v4()));
    let mut file = fs::File::create_new(&path)?;
    let package = Package { path, release };
    let url = format!(
        "https://github.com/{REPO}/releases/download/{}/Orbs.exe",
        package.release.tag
    );
    let mut stream = fetch(&url, 90)?.into_reader();
    let mut buffer = [0; 65536];
    let mut count = 0;
    let mut last = 0;
    loop {
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > package.release.bytes {
            return Err("oversized".into());
        }
        file.write_all(&buffer[..n])?;
        let progress = count * 100 / package.release.bytes;
        if progress != last {
            let _ = events.send_event(Ui::Progress(progress));
            last = progress;
        }
    }
    file.sync_all()?;
    drop(file);
    verify(&package.path, &package.release)?;
    Ok(package)
}

pub(crate) fn worker(events: EventLoopProxy<Ui>) -> std::sync::mpsc::SyncSender<Request> {
    let (send, recv) = std::sync::mpsc::sync_channel::<Request>(1);
    thread::spawn(move || {
        let mut offer = None;
        let mut ready: Option<Package> = None;
        for req in recv {
            let response = match req.method {
                Action::Updates => {
                    offer = None;
                    ready = None;
                    match check(req.first() == true) {
                        Ok((info, release)) => {
                            offer = release;
                            info
                        }
                        Err(_) => failure("network"),
                    }
                }
                Action::Download => {
                    if let Some(release) = offer.clone().filter(|r: &Release| r.tag == req.text()) {
                        match download(release, &events) {
                            Ok(package) => {
                                ready = Some(package);
                                json!({"ok":true})
                            }
                            Err(_) => failure("download"),
                        }
                    } else {
                        failure("stale")
                    }
                }
                Action::ApplyUpdate => {
                    if let Some(package) = ready.take().filter(|p| p.release.tag == req.text()) {
                        if verify(&package.path, &package.release).is_ok() {
                            let _ = events.send_event(Ui::Install(package));
                            break;
                        }
                    }
                    failure("stale")
                }
                _ => failure("invalid_request"),
            };
            let _ = events.send_event(Ui::Reply(req.id, response));
        }
    });
    send
}

fn marker(id: Uuid) -> Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(format!(".orbs-{id}.ready")))
}
pub fn healthy() {
    if let Some(id) = std::env::var("ORBS_BOOT_ID")
        .ok()
        .and_then(|s| Uuid::parse_str(&s).ok())
    {
        if let Ok(path) = marker(id) {
            let _ = fs::File::create_new(path);
        }
    }
}

fn boot(path: &Path) -> Result<()> {
    let id = Uuid::new_v4();
    let signal = marker(id)?;
    let mut child = Command::new(path)
        .env_remove("ORBS_RECOVERY")
        .env("ORBS_BOOT_ID", id.to_string())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(40);
    while Instant::now() < deadline {
        if child.try_wait()?.is_some() {
            return Err("startup failed".into());
        }
        if signal.exists() {
            let _ = fs::remove_file(signal);
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    child.kill()?;
    child.wait()?;
    Err("startup timeout".into())
}

fn swap(path: &Path, package: Package, launch: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    verify(&package.path, &package.release)?;
    let backup = path.with_extension(format!("{}.previous.exe", Uuid::new_v4()));
    fs::rename(path, &backup)?;
    let outcome = fs::rename(&package.path, path)
        .map_err(Into::into)
        .and_then(|_| launch(path));
    if outcome.is_err() {
        fs::rename(&backup, path)?;
    }
    outcome
}

pub fn install(package: Package) -> Result<()> {
    let path = std::env::current_exe()?;
    let previous = Sha256::digest(fs::read(&path)?);
    if let Err(error) = swap(&path, package, boot) {
        if Sha256::digest(fs::read(&path)?) != previous {
            return Err(error);
        }
        Command::new(&path)
            .env_remove("ORBS_BOOT_ID")
            .env("ORBS_RECOVERY", "1")
            .spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    // Run a copy of the test binary in a fresh directory, never the developer's
    // installation. The replacement is the locally built Windows release.
    #[test]
    #[ignore = "Interactive Windows smoke test for executable replacement"]
    fn windows_swap() {
        let path = std::env::current_exe().unwrap();
        if path.file_name().unwrap() != "OrbsSwapTest.exe" {
            let folder = std::env::temp_dir().join(Uuid::new_v4().to_string());
            fs::create_dir(&folder).unwrap();
            let test = folder.join("OrbsSwapTest.exe");
            fs::copy(path, &test).unwrap();
            let binary = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/Orbs.exe");
            fs::copy(binary, folder.join("local.part")).unwrap();
            let result = Command::new(test)
                .args([
                    "--ignored",
                    "--exact",
                    "updates::tests::windows_swap",
                    "--nocapture",
                ])
                .env("LOCALAPPDATA", &folder)
                .status()
                .unwrap();
            assert!(result.success());
            println!("Isolated profile: {}", folder.display());
            return;
        }
        let incoming = path.with_file_name("local.part");
        let bytes = fs::read(&incoming).unwrap();
        let release = Release {
            version: Version::new(5, 1, 0),
            tag: "v5.1.0".into(),
            bytes: bytes.len() as u64,
            digest: format!("{:x}", Sha256::digest(&bytes)),
        };
        swap(
            &path,
            Package {
                path: incoming,
                release,
            },
            boot,
        )
        .unwrap();
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn channels_and_digest() {
        let mut item = json!({"tag_name":"v5.2.0-beta.2","draft":false,"prerelease":true,"assets":[{"name":"Orbs.exe","size":12,"state":"uploaded","digest":format!("sha256:{}","e".repeat(64))}]});
        assert!(parse(&item, false).is_none());
        assert!(parse(&item, true).is_some());
        item["draft"] = json!(true);
        assert!(parse(&item, true).is_none());
        item["draft"] = json!(false);
        item["assets"][0]["digest"] = Value::Null;
        assert!(parse(&item, true).is_none());
    }
    #[test]
    fn install_and_recovery() {
        for (valid, starts) in [(true, true), (true, false), (false, false)] {
            let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
            fs::create_dir(&dir).unwrap();
            let exe = dir.join("test.exe");
            fs::write(&exe, b"old").unwrap();
            let path = dir.join("incoming.part");
            fs::write(&path, if valid { b"new" } else { b"bad" }).unwrap();
            let mut launched = false;
            let release = Release {
                version: Version::new(6, 0, 0),
                tag: "v6.0.0".into(),
                bytes: 3,
                digest: format!("{:x}", Sha256::digest(b"new")),
            };
            let result = swap(&exe, Package { path, release }, |file| {
                launched = true;
                assert_eq!(fs::read(file)?, b"new");
                if starts {
                    Ok(())
                } else {
                    Err("simulated failure".into())
                }
            });
            assert_eq!(result.is_ok(), starts);
            assert_eq!(launched, valid);
            assert_eq!(fs::read(exe).unwrap(), if starts { b"new" } else { b"old" });
            fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]
    #[ignore = "Uses public GitHub releases and verifies the published binary without running it"]
    fn public_release() {
        let (info, _) = check(false).unwrap();
        assert!(!info["history"].as_array().unwrap().is_empty());
        let release: Value = serde_json::from_reader(
            fetch(
                &format!("https://api.github.com/repos/{REPO}/releases/latest"),
                15,
            )
            .unwrap()
            .into_reader(),
        )
        .unwrap();
        let metadata = parse(&release, false).unwrap();
        let mut resp = fetch(
            &format!(
                "https://github.com/{REPO}/releases/download/{}/Orbs.exe",
                metadata.tag
            ),
            30,
        )
        .unwrap()
        .into_reader();
        let mut hash = Sha256::new();
        assert_eq!(std::io::copy(&mut resp, &mut hash).unwrap(), metadata.bytes);
        assert_eq!(format!("{:x}", hash.finalize()), metadata.digest);
    }
}
