# Code Signing Policy

**The releases are not signed yet.** SignPath Foundation, which signs open source for free, turned Sheen down in December 2026 because few people know it so far. This page says how releases are made today, and what will hold once there is a certificate.

## Project & License

Sheen is an open-source Windows 11 desktop shell written in Rust and licensed under the **GNU General Public License v3.0 (GPL-3.0)** (see [LICENSE](LICENSE); the supporting crates `sheen-motion`, `sheen-shapes`, and `sheen-compose` are dual-licensed MIT / Apache-2.0). All source code is publicly available in this repository (<https://github.com/Wan0play/sheen>), with no proprietary components and no third-party prebuilt binaries bundled.

## Roles

- **Committers & Reviewers:** Project maintainers (`@Wan0play`).
- **Approvers:** Project maintainer (`@Wan0play`), responsible for reviewing release commits and approving each signature.

## Build & Signing Process

- Only binaries compiled directly from source in this repository on **GitHub-hosted Actions runners** ([`.github/workflows/release.yml`](.github/workflows/release.yml)) are published, and only those will be signed.
- Every release build runs `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked` with `-Dwarnings`, and `cargo test --workspace --locked` before building `sheen.exe`.
- Before it is published, `sheen.exe` is scanned with Microsoft Defender ([`tools/defender.ps1`](tools/defender.ps1)). A release in which Defender names a threat is not published.
- GitHub records which commit and workflow built the file. `gh attestation verify sheen.exe -R Wan0play/sheen` checks it.
- Signed binaries will be verified with `Get-AuthenticodeSignature` before publication. Every release comes with `SHA256SUMS.txt` (and optional RFC 8032 Ed25519 signature `sheen.exe.sig`). See [docs/RELEASE_SIGNING.md](docs/RELEASE_SIGNING.md) for CI configuration details.

## Privacy Policy

- **Application runtime:** Sheen collects **no telemetry, analytics, or personal data**, and requires no account. Network requests are only made to GitHub for update checks (which can be disabled in *Settings → About*) and to optional external services the user explicitly configures (weather, calendar feeds, GitHub activity, or local AI plan limits).
- **Build pipeline:** It handles the source and the finished program only, never anything of the people who use Sheen.
