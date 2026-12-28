# Release Signing & Key Provisioning

Sheen verifies auto-updates using two complementary mechanisms:

1. **Windows Authenticode (`WinVerifyTrust`):** Verified on `sheen.new.exe` before swap, and checked by Windows Defender / SmartScreen when users download `sheen.exe` from GitHub. Valid Authenticode signatures pass; tampered digests or untrusted certificate chains are always rejected.
2. **Pure-Rust RFC 8032 Ed25519 signature (`sheen.exe.sig`):** Verified before replacing the running binary whenever `SHEEN_RELEASE_PUBKEY` is embedded at build time (`sheen_core::release::RELEASE_PUBKEY_HEX`).

Every release also publishes `SHA256SUMS.txt` alongside `sheen.exe`.

---

## Windows Authenticode Signing (Eliminates SmartScreen & Defender False Positives)

[`.github/workflows/release.yml`](../.github/workflows/release.yml) automatically detects whichever Authenticode backend you configure (checked in priority order: **Microsoft Artifact Signing** → **SignPath** → **PFX certificate**), signs `dist/sheen.exe`, and verifies `Get-AuthenticodeSignature` returns `Valid` before publishing.

Configure these under **GitHub Repository → Settings → Secrets and variables → Actions**.

### Option A: SignPath Foundation (Free for GPL Open-Source Projects)

SignPath Foundation provides free, publicly trusted Authenticode signing for open-source repositories built on GitHub-hosted runners.

1. Apply for an open-source organization at <https://signpath.org/> (GPL-3.0 on GitHub qualifies) and install the official **SignPath GitHub App** on `Wan0play/sheen`.
2. Create a project and a release signing policy in SignPath (configured to sign `.exe` files from the uploaded artifact).
3. Add the following in GitHub **Settings → Secrets and variables → Actions**:
   - **Secret:** `SIGNPATH_API_TOKEN` — API token for your SignPath CI user
   - **Variables** *(or Secrets)*:
     - `SIGNPATH_ORGANIZATION_ID` — your SignPath Organization ID (GUID)
     - `SIGNPATH_PROJECT_SLUG` — project slug (e.g. `sheen`)
     - `SIGNPATH_SIGNING_POLICY_SLUG` — signing policy slug (e.g. `release-signing`)

### Option B: Microsoft Artifact Signing (formerly Azure Trusted Signing)

Microsoft's cloud code-signing service issues short-lived publicly trusted certificates with rapid SmartScreen reputation.

1. In the Azure Portal, create an **Artifact Signing** account, complete identity validation, and create a **Public Trust** certificate profile.
2. Create a Microsoft Entra ID **App Registration**, assign it the **Artifact Signing Certificate Profile Signer** role on your certificate profile, and add a **Federated Credential** for GitHub Actions (`repo:Wan0play/sheen:ref:refs/heads/main`) for secret-less OIDC login.
3. Add the following in GitHub **Settings → Secrets and variables → Actions**:
   - **Secrets:**
     - `AZURE_CLIENT_ID` — App Registration Application (client) ID
     - `AZURE_TENANT_ID` — Directory (tenant) ID
     - `AZURE_SUBSCRIPTION_ID` — Azure Subscription ID (required for OIDC login)
     - *(Optional fallback instead of OIDC)* `AZURE_CLIENT_SECRET` — client secret
   - **Variables** *(or Secrets)*:
     - `AZURE_SIGNING_ENDPOINT` — regional endpoint URL (e.g. `https://eus.codesigning.azure.net/`)
     - `AZURE_SIGNING_ACCOUNT` — your Artifact Signing account name
     - `AZURE_SIGNING_CERT_PROFILE` — your certificate profile name

### Option C: Direct `.pfx` Code-Signing Certificate (OV / EV / Certum Open Source)

Add these **Secrets** in GitHub **Settings → Secrets and variables → Actions**:

- `CERT_PFX_B64` — Base64-encoded PKCS#12 (`.pfx`) certificate:
  ```powershell
  [Convert]::ToBase64String([IO.File]::ReadAllBytes("codesign.pfx"))
  ```
- `CERT_PFX_PASS` — password for the `.pfx` certificate

---

## Ed25519 Auto-Update Signing (`sheen.exe.sig`)

### Build-Time Behavior

- **Production CI builds (when `ED25519_SIGNING_KEY` secret is configured):**
  - The release workflow derives the 32-byte public key hex via `sign_release --pubkey` and exports `SHEEN_RELEASE_PUBKEY` during `cargo build --release -p sheen-shell`.
  - After building and Authenticode signing, the workflow signs the final `dist/sheen.exe` to produce `dist/sheen.exe.sig` and uploads both to the GitHub Release.
  - Updates installed by this build **require** a valid `sheen.exe.sig` asset matching the embedded `SHEEN_RELEASE_PUBKEY`, plus SHA-256 and Authenticode checks.
- **Local / developer builds (when `SHEEN_RELEASE_PUBKEY` is unset):**
  - `RELEASE_PUBKEY_HEX` is `None`. The updater still verifies exact size, pure-Rust SHA-256 digest, and Authenticode integrity (allowing unsigned PE releases while rejecting tampered or untrusted signed binaries).

### Generating an Ed25519 Signing Key

Generate a cryptographically random 32-byte (64 hex character) Ed25519 seed:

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

Store the resulting 64-hex-char private seed as the GitHub Actions secret `ED25519_SIGNING_KEY` (never commit it to git).

### Signing Locally

```powershell
$env:ED25519_SIGNING_KEY = "<64-hex-char-seed>"
$env:SHEEN_RELEASE_PUBKEY = (cargo run --release --example sign_release -- --pubkey).Trim()
cargo build --release --locked -p sheen-shell
cargo run --release --locked --example sign_release -- target/release/sheen.exe
```

---

## Clearing Unsigned False Positives with Microsoft Defender

Before Authenticode signing is configured, newly compiled unsigned Windows shell binaries can occasionally trigger Microsoft Defender cloud ML false positives:

1. Check **Windows Security → Protection history** to note the exact detection name.
2. Submit the release binary at Microsoft Security Intelligence: <https://www.microsoft.com/en-us/wdsi/filesubmission>
3. Choose **Software developer** → select *"Incorrectly detected as malware/malicious"* and attach `sheen.exe` (or link the GitHub Release URL). Microsoft typically clears confirmed false positives within a few hours.
