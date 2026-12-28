# Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

## Project & License

Sheen is an open-source Windows 11 desktop shell written in Rust and licensed under the **GNU General Public License v3.0 (GPL-3.0)** (see [LICENSE](LICENSE); the supporting crates `sheen-motion`, `sheen-shapes`, and `sheen-compose` are dual-licensed MIT / Apache-2.0). All source code is publicly available in this repository (<https://github.com/Wan0play/sheen>), with no proprietary components and no third-party prebuilt binaries bundled.

## Roles

- **Committers & Reviewers:** Project maintainers (`@Wan0play`).
- **Approvers:** Project maintainer (`@Wan0play`), responsible for reviewing release commits and approving SignPath release signing requests.

## Build & Signing Process

- Only binaries compiled directly from source in this repository on **GitHub-hosted Actions runners** ([`.github/workflows/release.yml`](.github/workflows/release.yml)) are submitted for signing.
- Every release build runs `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked` with `-Dwarnings`, and `cargo test --workspace --locked` before building `sheen.exe`.
- Unsigned release artifacts are uploaded via `actions/upload-artifact` and submitted to SignPath via `signpath/github-action-submit-signing-request` so SignPath can cryptographically verify build provenance directly from GitHub Actions metadata.
- Signed binaries are verified with `Get-AuthenticodeSignature` before publication and released alongside `SHA256SUMS.txt` (and optional RFC 8032 Ed25519 signature `sheen.exe.sig`). See [docs/RELEASE_SIGNING.md](docs/RELEASE_SIGNING.md) for CI configuration details.

## Privacy Policy

- **Application runtime:** Sheen collects **no telemetry, analytics, or personal data**, and requires no account. Network requests are only made to GitHub for update checks (which can be disabled in *Settings → About*) and to optional external services the user explicitly configures (weather, calendar feeds, GitHub activity, or local AI plan limits).
- **Build & signing pipeline:** During CI release signing, GitHub Actions transmits standard build metadata (commit SHA, workflow provenance, and artifact hash) to SignPath.io. No end-user data is ever transmitted to SignPath. See the [SignPath Privacy Policy](https://signpath.io/privacy-policy).
