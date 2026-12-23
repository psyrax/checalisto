//! Argon2id hashing for passwords, PINs and the recovery code.

use crate::{Error, Result};
use argon2::{Argon2, PasswordHasher, PasswordVerifier, password_hash::phc::PasswordHash};

pub fn hash(secret: &str) -> Result<String> {
    Argon2::default()
        .hash_password(secret.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| Error::invalid(format!("No se pudo proteger la clave: {e}")))
}

pub fn verify(secret: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|h| Argon2::default().verify_password(secret.as_bytes(), &h).is_ok())
}

pub fn check_pin(pin: &str) -> Result<()> {
    let digits = pin.as_bytes();
    if !(4..=6).contains(&digits.len()) || !digits.iter().all(u8::is_ascii_digit) {
        return Err(Error::invalid("El PIN debe tener de 4 a 6 números."));
    }
    let step = |d: i16| digits.windows(2).all(|w| w[1] as i16 - w[0] as i16 == d);
    if step(0) || step(1) || step(-1) {
        return Err(Error::invalid("Ese PIN es muy fácil de adivinar. Elige otro."));
    }
    Ok(())
}

pub fn check_password(password: &str) -> Result<()> {
    if password.chars().count() < 8 {
        return Err(Error::invalid("La contraseña debe tener 8 caracteres o más."));
    }
    Ok(())
}

fn random_chars(alphabet: &[u8], n: usize) -> Result<String> {
    // Rejection sampling keeps every character equally likely.
    let limit = 256 / alphabet.len() * alphabet.len();
    let mut out = String::new();
    while out.len() < n {
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).map_err(|e| Error::invalid(format!("El sistema no dio números al azar: {e}")))?;
        for x in b {
            if (x as usize) < limit && out.len() < n {
                out.push(alphabet[x as usize % alphabet.len()] as char);
            }
        }
    }
    Ok(out)
}

pub fn random_pin() -> Result<String> {
    loop {
        let pin = random_chars(b"0123456789", 4)?;
        if check_pin(&pin).is_ok() {
            return Ok(pin);
        }
    }
}

/// 16 characters without look-alikes (no 0/O, 1/I/L), grouped for copying by hand.
pub fn random_recovery_code() -> Result<String> {
    let s = random_chars(b"ABCDEFGHJKMNPQRSTUVWXYZ23456789", 16)?;
    Ok(format!("{}-{}-{}-{}", &s[0..4], &s[4..8], &s[8..12], &s[12..16]))
}

pub fn normalize_recovery_code(code: &str) -> String {
    let s: String = code.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase();
    s.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
}
