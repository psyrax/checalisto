//! Against a real local HTTP server: what a clinic would see with good, bad and missing downloads.

use checalisto_update::{Client, Error, newest, release_key, semver::Version, sign};
use ed25519_dalek::SigningKey;
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::TcpListener,
};

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

fn key() -> SigningKey {
    let mut b = [0; 32];
    getrandom::fill(&mut b).unwrap();
    SigningKey::from_bytes(&b)
}

fn release(base: &str, version: &str, prerelease: bool) -> String {
    let n = format!("Instalar-Checalisto-{version}.exe");
    format!(
        r#"{{"tag_name":"v{version}","draft":false,"prerelease":{prerelease},"assets":[
        {{"name":"{n}","browser_download_url":"{base}/exe"}},{{"name":"{n}.sig","browser_download_url":"{base}/sig"}}]}}"#
    )
}

/// Serves fixed answers; `cut` promises more bytes than it sends, like a dropped connection.
fn serve(files: impl FnOnce(&str) -> HashMap<&'static str, Vec<u8>>, cut: bool) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let files = files(&base);
    std::thread::spawn(move || {
        for s in l.incoming() {
            let (mut s, mut buf) = (s.unwrap(), [0; 4096]);
            let n = s.read(&mut buf).unwrap();
            let path = String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).unwrap_or("").to_string();
            let (status, body) = files.get(path.as_str()).map_or((404, &[][..]), |b| (200, b));
            let extra = if cut && path == "/exe" { 1000 } else { 0 };
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len() + extra);
            let _ = s.write_all(body);
        }
    });
    base
}

fn scenario(k: &SigningKey, offered: &str, signed_as: &str, sent: &[u8], signed: &[u8], cut: bool) -> Result<Vec<u8>, Error> {
    let base = serve(
        |b| {
            HashMap::from([
                ("/r", format!("[{}]", release(b, offered, true)).into_bytes()),
                ("/exe", sent.to_vec()),
                ("/sig", sign(k, &v(signed_as), signed).unwrap().into_bytes()),
            ])
        },
        cut,
    );
    let c = Client::new(format!("{base}/r"), k.verifying_key(), false);
    let up = c.check(&v("0.2.0-beta.1"))?.expect("an update is offered");
    let mut last = 0.0;
    let got = c.download(&up, |p| {
        last = p;
        true
    })?;
    assert_eq!(last, 1.0);
    Ok(std::fs::read(&got.path).unwrap())
}

#[test]
fn a_genuine_update_downloads() {
    let file = vec![7; 300_000];
    assert_eq!(scenario(&key(), "0.2.0-beta.2", "0.2.0-beta.2", &file, &file, false).unwrap(), file);
}

#[test]
fn tampered_foreign_or_relabelled_files_are_refused() {
    let (k, file) = (key(), vec![7; 300_000]);
    let mut evil = file.clone();
    evil[299_999] ^= 1;
    let refused = |r| assert!(matches!(r, Err(Error::NotAuthentic)), "{r:?}");
    refused(scenario(&k, "0.2.0", "0.2.0", &evil, &file, false));
    refused(scenario(&k, "0.2.0", "0.1.0", &file, &file, false)); // old release sold as new
    let base = serve(
        |b| {
            HashMap::from([
                ("/r", format!("[{}]", release(b, "0.3.0", false)).into_bytes()),
                ("/exe", file.clone()),
                ("/sig", sign(&key(), &v("0.3.0"), &file[..]).unwrap().into_bytes()),
            ])
        },
        false,
    );
    let c = Client::new(format!("{base}/r"), k.verifying_key(), false);
    refused(c.download(&c.check(&v("0.2.0")).unwrap().unwrap(), |_| true).map(|_| vec![])); // someone else's key
}

#[test]
fn cancelling_stops_the_download() {
    let (k, file) = (key(), vec![7; 300_000]);
    let sig = sign(&k, &v("0.3.0"), &file[..]).unwrap().into_bytes();
    let base = serve(|b| HashMap::from([("/r", format!("[{}]", release(b, "0.3.0", false)).into_bytes()), ("/exe", file), ("/sig", sig)]), false);
    let c = Client::new(format!("{base}/r"), k.verifying_key(), false);
    let r = c.download(&c.check(&v("0.2.0")).unwrap().unwrap(), |_| false).map(|_| ());
    assert!(matches!(r, Err(Error::Cancelled)), "{r:?}");
}

#[test]
fn network_trouble_is_explained() {
    let (k, file) = (key(), vec![7; 100_000]);
    let cut = scenario(&k, "0.2.0", "0.2.0", &file, &file, true);
    assert!(matches!(cut, Err(Error::Offline(_))), "{cut:?}");
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let nobody = Client::new(format!("http://127.0.0.1:{port}/r"), k.verifying_key(), false).check(&v("0.1.0"));
    assert!(matches!(nobody, Err(Error::Offline(_))), "{nobody:?}");
    let missing = Client::new(serve(|_| HashMap::new(), false), k.verifying_key(), false).check(&v("0.1.0"));
    assert!(matches!(missing, Err(Error::BadAnswer(_))), "{missing:?}");
    let plain = Client::new(serve(|_| HashMap::from([("/", b"[]".to_vec())]), false), k.verifying_key(), true).check(&v("0.1.0"));
    assert!(plain.is_err(), "production only speaks HTTPS");
}

#[test]
fn only_newer_versions_of_the_same_channel_are_offered() {
    let list = |r: &[(&str, bool)]| format!("[{}]", r.iter().map(|(v, p)| release("x", v, *p)).collect::<Vec<_>>().join(","));
    let pick = |json: &str, cur: &str| newest(json, &v(cur)).unwrap().map(|u| u.version.to_string());
    let all = list(&[("0.2.0-beta.2", true), ("0.2.0-beta.10", true), ("0.1.0", false)]);
    assert_eq!(pick(&all, "0.2.0-beta.1").as_deref(), Some("0.2.0-beta.10"), "10 is after 2");
    assert_eq!(pick(&all, "0.1.0"), None, "stable users are not offered tests");
    assert_eq!(pick(&all, "0.2.0"), None, "never downgrades");
    assert_eq!(pick(&list(&[("0.2.0", false)]), "0.2.0-beta.10").as_deref(), Some("0.2.0"));
    assert_eq!(pick(&list(&[("0.3.0", true)]), "0.2.0"), None, "GitHub's own mark counts too");
    assert_eq!(pick("[]", "0.1.0"), None);
    assert_eq!(pick(r#"[{"tag_name":"v9.0.0","assets":[]},{"tag_name":"nightly","assets":[]}]"#, "0.1.0"), None);
    assert!(newest("<html>", &v("0.1.0")).is_err());
}

#[test]
fn the_shipped_public_key_is_valid() {
    release_key();
}
