# Security policy

## Supported versions

Only the [latest release](https://github.com/levi-gavril/snowfall/releases/latest) is supported. Security fixes go into a new release rather than into older versions, so please update before reporting.

## Reporting a vulnerability

Please report security problems **privately** through GitHub's private vulnerability reporting:

1. Open the [Security tab](https://github.com/levi-gavril/snowfall/security) of this repository.
2. Choose **Report a vulnerability** ([direct link](https://github.com/levi-gavril/snowfall/security/advisories/new)).

Please do not open a public issue for a security problem. Helpful details: the Snowfall version, your operating system and architecture, the steps to reproduce, and what an attacker could achieve.

## What to expect

- An acknowledgement as soon as possible, normally within a week.
- An honest assessment of whether the report is a vulnerability, and updates while it is being fixed.
- A fixed release, with SHA-256 checksums and build attestations as usual, and a published advisory where appropriate.
- Credit in the advisory and release notes if you would like it.

## Security design

- **No network code at all.** Snowfall makes no network connections: no update checks, telemetry, crash reports, accounts or downloads.
- **No admin rights.** The portable exe runs as the signed-in user. The installer is per-user (it installs into `%LOCALAPPDATA%\Programs\Snowfall`) and never asks for elevation. There is no service, driver, DLL injection or patching of Explorer or the Dock.
- **Settings stay local.** Settings are stored in `%APPDATA%\Snowfall`, and logs and the wallpaper backup in `%LOCALAPPDATA%\Snowfall` on Windows; everything lives in `~/Library/Application Support/Snowfall` on macOS. Start at sign-in, off by default, uses the per-user `Run` key on Windows or a LaunchAgent on macOS.
- **Never reads keystrokes or screen contents.** Only Snowfall's own global shortcuts are registered with the system hotkey API; no keyboard hooks are installed. It never captures the screen and never reads window titles or contents.
- **Window positions only in memory.** Snowfall reads the position and size of visible windows (plus z-order, visibility and window class on Windows, or layer and owner process id on macOS) to put snow on them. This is used only in memory and is never written to disk or sent anywhere. The optional dock reads the executable path of running apps to show their icons.
- **Releases are built in the open.** Every release file is built by GitHub Actions from this repository's [release workflow](.github/workflows/release.yml), from a clean state without build caches. The release includes `SHA256SUMS.txt` and a build provenance attestation for every file, which you can check with:

  ```text
  gh attestation verify Snowfall.exe --repo levi-gavril/snowfall
  ```

- **Supply chain.** All GitHub Actions are pinned to full commit SHAs, workflows run with read-only tokens unless a job needs more, Rust dependencies are checked against the RustSec advisory database on every change, and Dependabot proposes updates.

The binaries are not code-signed and the macOS app is not notarized. The checksums and attestations above are how you can confirm that a download is genuine.
