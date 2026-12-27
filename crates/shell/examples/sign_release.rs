//! Pure-Rust Ed25519 release signing tool for Sheen binaries.
//!
//! Reads a 32-byte hex seed from `ED25519_SIGNING_KEY`, signs `<file>`, writes `<file>.sig`,
//! and prints the derived 32-byte Ed25519 public key in lowercase hex.

use sheen_core::release::{parse_ed25519_pubkey, sign_ed25519};
use std::path::{Path, PathBuf};

const USAGE: &str = "Usage:
  sign_release <file>       Sign <file>, write <file>.sig, print public key hex
  sign_release --pubkey     Print derived public key hex from ED25519_SIGNING_KEY
  sign_release --help       Show this help";

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sig_path_for(file: &Path) -> PathBuf {
    let mut os = file.as_os_str().to_os_string();
    os.push(".sig");
    PathBuf::from(os)
}

fn sign_file(seed_hex: &str, file: &Path) -> Result<String, String> {
    let seed = parse_ed25519_pubkey(seed_hex).ok_or_else(|| "ED25519_SIGNING_KEY must be 64 hexadecimal characters (32-byte seed)".to_string())?;
    let bytes = std::fs::read(file).map_err(|e| format!("failed to read {}: {e}", file.display()))?;
    let (pubkey, sig) = sign_ed25519(&seed, &bytes);
    let sig_path = sig_path_for(file);
    std::fs::write(&sig_path, sig).map_err(|e| format!("failed to write {}: {e}", sig_path.display()))?;
    Ok(hex_encode(&pubkey))
}

fn pubkey_from_seed(seed_hex: &str) -> Result<String, String> {
    let seed = parse_ed25519_pubkey(seed_hex).ok_or_else(|| "ED25519_SIGNING_KEY must be 64 hexadecimal characters (32-byte seed)".to_string())?;
    let (pubkey, _) = sign_ed25519(&seed, &[]);
    Ok(hex_encode(&pubkey))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "--help" | "-h" | "/?")) {
        println!("{USAGE}");
        return;
    }
    let seed_hex = match std::env::var("ED25519_SIGNING_KEY") {
        Ok(v) if !v.trim().is_empty() => v,
        _ => {
            eprintln!("error: ED25519_SIGNING_KEY environment variable is not set");
            std::process::exit(1);
        }
    };
    if args[0] == "--pubkey" {
        match pubkey_from_seed(&seed_hex) {
            Ok(pk) => {
                println!("{pk}");
                return;
            }
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
    }
    let path = Path::new(&args[0]);
    match sign_file(&seed_hex, path) {
        Ok(pk) => println!("{pk}"),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_core::release::verify_ed25519;

    #[test]
    fn signs_file_and_writes_dot_sig_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sheen-sign-example-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("sheen.exe");
        let payload = b"MZ-test-binary-payload";
        std::fs::write(&bin, payload).unwrap();

        let seed_hex = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
        let pk_hex = sign_file(seed_hex, &bin).unwrap();
        assert_eq!(pk_hex, "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        assert_eq!(pubkey_from_seed(seed_hex).unwrap(), pk_hex);

        let sig_path = dir.join("sheen.exe.sig");
        let sig_bytes = std::fs::read(&sig_path).unwrap();
        let sig: [u8; 64] = sig_bytes.try_into().unwrap();
        let pk = parse_ed25519_pubkey(&pk_hex).unwrap();
        assert!(verify_ed25519(&pk, payload, &sig));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
