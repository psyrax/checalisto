//! Signs an installer for release. The private key comes in CHECALISTO_SIGNING_KEY and is never printed.
//!
//! release-sign public                    public key that belongs to the private one
//! release-sign sign <version> <file>     signature, to publish as <file>.sig

use checalisto_update::{hex, semver::Version, sign, unhex};
use ed25519_dalek::SigningKey;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let secret = std::env::var("CHECALISTO_SIGNING_KEY").map_err(|_| "set CHECALISTO_SIGNING_KEY (64 hex digits)")?;
    let key = SigningKey::from_bytes(&unhex(&secret).ok_or("CHECALISTO_SIGNING_KEY must be 64 hex digits")?);
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["public"] => println!("{}", hex(key.verifying_key().as_bytes())),
        ["sign", version, file] => {
            // A signature nobody can verify would only be noticed by the clinics.
            if key.verifying_key() != checalisto_update::release_key() {
                return Err("this key does not match crates/update/release-key.pub".into());
            }
            println!("{}", sign(&key, &Version::parse(version)?, std::fs::File::open(file)?)?);
        }
        _ => return Err("usage: release-sign public | sign <version> <file>".into()),
    }
    Ok(())
}
