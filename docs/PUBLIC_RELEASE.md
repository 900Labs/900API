# Public Releases

900API follows semantic versioning. See the [latest published release](https://github.com/900Labs/900API/releases/latest) for the current version.

## Before Creating a Tag

1. Confirm the worktree contains only intended release changes.
2. Run `./scripts/verify-local.sh` and the [response search benchmark](QUALITY_GATE.md#response-search) on an idle machine.
3. Run `npm audit --audit-level=high`.
4. Run `cargo audit` and review every warning.
5. Build and open a native bundle, then run a fresh install and upgrade smoke test in an isolated profile.
6. Run `npm run check:release-version -- v0.4.2` for npm, Rust, both lockfiles and Tauri. Check the visible app fallbacks, update the README candidate notice and changelog release date, then rerun checks on the final commit.
7. Review README, support, security, contribution, issue, and pull request text as it appears on GitHub.
8. Confirm repository About text and topics match `docs/GITHUB_METADATA.md`.
9. Confirm CI passes on the release commit.
10. Review commit authors, committer identities, commit messages, branches, tags, and remotes separately from the file privacy scan.

Do not create the tag if any required check fails.

## Install and Upgrade Smoke Test

1. Verify the previous release package against its published `SHA256SUMS.txt` and install it in a disposable system or user profile.
2. Launch it and save a test collection, request, and environment. Exit the app before replacing it with the candidate.
3. Install and launch the candidate using the same profile. Confirm the candidate version and check that the saved collection, request, and environment still open with their values intact.
4. Launch a fresh installation with an empty profile and verify the app can create and persist a test request. Record the platform, package format, versions, and results.

### Windows x64 Offline Setup

On a connected machine, take the candidate `900API_<version>_x64-offline-setup.exe` and verify it against the release checksum. Transfer the verified installer to a disposable Windows x64 machine or VM without the WebView2 Runtime. Disconnect that machine from the network before starting setup. Install 900API, then use **Try offline** in REST, send the sample, save it in a collection, and restart and send it again. Record the Windows version, installer checksum, and results.

The Windows build verifies the Microsoft Corporation Authenticode signature on the x64 standalone installer before bundling. It records the SHA-256 digest in the job summary, checks the embedded installer against that digest and validates its signature again. Evergreen can change between builds. A change during packaging stops that build. The standard and offline setup files must differ.

Before publication a separate read-only job checks the assembled manifest and installs that exact offline setup on a disposable Windows Server 2022 runner with WebView2 removed. The job blocks outbound traffic except CI management and the DNS service. It exercises the local request, save and restart through Windows UI Automation, checks SQLite and restores connectivity. This is a controlled offline simulation. An unplugged machine is still useful for independent testing.

The offline setup embeds the WebView2 Evergreen Standalone Installer. The smaller setup EXE and MSI use the standard WebView2 installation mode, which can download WebView2 when needed.

## Tag Workflow

Tags matching `v*` trigger `.github/workflows/release.yml`. The workflow can also be started manually for an existing tag. The quality job checks out only the explicit `refs/tags/<tag>` namespace, verifies the version metadata, resolves the tag to one immutable commit SHA, and exports that SHA. Later jobs check out that SHA. The workflow rechecks the tag against the same SHA before using the package set and before promoting a draft.

A missing, malformed, moved, or version-mismatched tag stops the workflow. The workflow uses Rust 1.97.0 and the official `tauri-apps/tauri-action@v1` matrix pattern to build:

- macOS arm64
- macOS x86_64
- Ubuntu 22.04 x86_64
- Windows x86_64

Build jobs have read-only repository permissions and upload workflow artifacts. Once all platform jobs succeed, a read-only assembly job checks for exactly one nonempty package matching each canonical 900API filename:

- `900API_<version>_aarch64.dmg`
- `900API_<version>_x64.dmg`
- `900API_<version>_amd64.AppImage`
- `900API_<version>_amd64.deb`
- `900API-<version>-<rpm release>.x86_64.rpm`
- `900API_<version>_x64_<locale>.msi`
- `900API_<version>_x64-setup.exe`
- `900API_<version>_x64-offline-setup.exe` for releases built with the offline installer configuration

The Linux build obtains the GTK and GStreamer linuxdeploy scripts from fixed upstream revisions through the GitHub API. It checks SHA-256 before making either script executable. Review both pins when updating Tauri.

The assembled packages may also contain nonempty current-version `aarch64.app.tar.gz` and `x64.app.tar.gz` archives with the `900API_` prefix. Assembly rejects unexpected files, symlinks, non-regular assets and preexisting manifests, then generates `SHA256SUMS.txt`. After assembly and again on draft download, validation requires one checksum per expected package, including any approved app archives, and verifies the bytes. A separate job with release write access uploads the full set to a draft, downloads it for package and checksum verification, then makes the verified draft public. If a run fails while uploading or verifying, the draft remains available for a retry.

The automatic installation check covers the Windows x64 offline setup. Other package installations and upgrades remain separate release checks.

Create the annotated tag only from the reviewed release commit:

```bash
git tag -a v0.4.2 -m "900API 0.4.2"
git push origin v0.4.2
```

The control tower owns these commands and all GitHub settings changes.

To rerun an existing tag, open the Release workflow in GitHub Actions, choose **Run workflow**, and enter the existing tag such as `v0.3.0`. The workflow rebuilds and validates the package set defined by that tag. For an already-public release, it preserves the published assets. For an unpublished draft, it can replace the draft assets and retry verification and publication.

## Verify a Download

Download the artifact and `SHA256SUMS.txt` from the same release. On macOS or Linux:

```bash
shasum -a 256 <artifact>
```

On Windows PowerShell:

```powershell
Get-FileHash <artifact> -Algorithm SHA256
```

Compare the result with the matching checksum entry.

## Signing Status

The initial automated release artifacts are unsigned unless repository signing secrets are added before the tag is pushed.

- macOS builds use an ad-hoc signing identity so Apple Silicon bundles retain valid bundle structure after download. Ad-hoc signing is not Developer ID signing and is not notarization.
- Windows builds are not Authenticode-signed without a code-signing certificate.
- Linux packages are not distribution-repository signed.

Document these limits in the release notes. Do not describe unsigned artifacts as trusted or notarized. Code signing and notarization are a later release improvement.

## Repository Publication

Before changing visibility to public, verify that the release commit and tag contain no private paths, credentials, personal emails, private working notes, or local build artifacts. Set the GitHub About description, website, and topics from `docs/GITHUB_METADATA.md`. Enable issues and discussions only if maintainers are ready to respond under `SUPPORT.md`.

The privacy script scans file content that is tracked or eligible for commit. It does not inspect Git object metadata or history. The control tower must separately review commit authors, committer identities, commit messages, branches, tags, and remotes. This release preparation does not rewrite history; any metadata remediation belongs to the publication owner.
