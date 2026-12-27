# Release Signing & Key Provisioning

Sheen verifies auto-updates using two complementary mechanisms:

1. **Pure-Rust RFC 8032 Ed25519 signature (`sheen.exe.sig`):** Verified before replacing the running binary whenever `SHEEN_RELEASE_PUBKEY` is embedded at build time (`sheen_core::release::RELEASE_PUBKEY_HEX`).
2. **Windows Authenticode (`WinVerifyTrust`):** Verified on `sheen.new.exe` before swap. Valid Authenticode signatures pass; tampered digests or untrusted certificate chains are always rejected.

## Build-Time Behavior

- **Production CI builds (when `ED25519_SIGNING_KEY` secret is configured):**
  - The release workflow derives the 32-byte public key hex via `sign_release --pubkey` and exports `SHEEN_RELEASE_PUBKEY` during `cargo build --release -p sheen-shell`.
  - After building (and optional Authenticode signing), the workflow runs `cargo run --release --example sign_release -- target/release/sheen.exe` to produce `target/release/sheen.exe.sig` and uploads both `sheen.exe` and `sheen.exe.sig` to the GitHub Release.
  - Updates installed by this build **require** a valid `sheen.exe.sig` asset matching the embedded `SHEEN_RELEASE_PUBKEY`, plus SHA-256 and Authenticode checks.
- **Local / developer builds (when `SHEEN_RELEASE_PUBKEY` is unset):**
  - `RELEASE_PUBKEY_HEX` is `None`. The updater still verifies exact size, SHA-256 digest, and Authenticode integrity (allowing `TRUST_E_NOSIGNATURE` on unsigned dev builds while rejecting tampered/untrusted files).

## Generating an Ed25519 Signing Key

Generate a cryptographically random 32-byte (64 hex character) Ed25519 seed, e.g. with PowerShell or OpenSSL:

```powershell
# PowerShell (.NET RNG)
$bytes = New-Object byte[] 32
[System.Security.Cryptography.RandomNumberGenerator]::Fill($bytes)
($bytes | ForEach-Object { $_.ToString("x2") }) -join ""
```

```bash
# OpenSSL
openssl rand -hex 32
```

Store the resulting 64-hex-char private seed securely (never commit it to git).

## Provisioning GitHub Actions Secrets

In **Repository Settings -> Secrets and variables -> Actions**, configure:

1. `ED25519_SIGNING_KEY` *(recommended / required for enforced Ed25519 update verification)*:
   - The 64-hex-char Ed25519 private seed generated above.
2. `CERT_PFX_B64` *(optional, for Windows Authenticode / SmartScreen signing)*:
   - Base64-encoded PKCS#12 (`.pfx`) code-signing certificate:
     ```powershell
     [Convert]::ToBase64String([IO.File]::ReadAllBytes("codesign.pfx"))
     ```
3. `CERT_PFX_PASS` *(optional, required if `CERT_PFX_B64` is set)*:
   - Password for the `.pfx` certificate.

## Signing Locally

```powershell
$env:ED25519_SIGNING_KEY = "<64-hex-char-seed>"
$env:SHEEN_RELEASE_PUBKEY = (cargo run --release --example sign_release -- --pubkey).Trim()
cargo build --release --locked -p sheen-shell
cargo run --release --locked --example sign_release -- target/release/sheen.exe
```

This emits `target/release/sheen.exe.sig` (raw 64-byte RFC 8032 Ed25519 signature) and prints the derived 64-hex-char public key.
