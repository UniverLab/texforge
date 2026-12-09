---
title: Installation
description: Install letria with the quick installer, cargo, or from source.
order: 2
---

# Installation

## Quick install (recommended)

**Linux / macOS:**

```bash
curl -fsSL https://raw.githubusercontent.com/UniverLab/letria/main/scripts/install.sh | sh
```

**Windows (PowerShell):**

```powershell
irm https://raw.githubusercontent.com/UniverLab/letria/main/scripts/install.ps1 | iex
```

This downloads a precompiled binary — no Rust toolchain required. Tectonic
(the LaTeX engine) is installed automatically on first build.

The installer accepts environment variables:

```bash
# Pin a specific version
VERSION=0.1.0 curl -fsSL https://raw.githubusercontent.com/UniverLab/letria/main/scripts/install.sh | sh

# Install to a custom directory
INSTALL_DIR=/usr/local/bin curl -fsSL https://raw.githubusercontent.com/UniverLab/letria/main/scripts/install.sh | sh
```

```powershell
# Pin a specific version (PowerShell)
$env:VERSION="0.1.0"; irm https://raw.githubusercontent.com/UniverLab/letria/main/scripts/install.ps1 | iex
```

## Via cargo

```bash
cargo install letria
```

Available on [crates.io](https://crates.io/crates/letria).

## Updating letria

The explicit command is the primary path:

```bash
letria update            # shows the newer version and asks (default answer: NO)
letria update --check    # exit 1 if an update is available, 0 if up to date, 2 if the check could not be completed
letria update --yes      # install without asking
```

`letria update` downloads the release asset for your platform, verifies the
minisign signature of the release's `SHA256SUMS.txt` before trusting its
checksums, and replaces the binary that is
running (typically `~/.local/bin/letria` for installer installs) atomically
and in place. It never updates silently: you are always asked first, and
declining leaves everything untouched. If the network or the GitHub API is
unavailable, the command exits `2` with the cause on stderr — a failed check
never reads as "you are up to date" and never reads as an update being
available.

From version 1.0.0 every release signs `SHA256SUMS.txt` with minisign
(`SHA256SUMS.txt.minisig`, public key
`RWRDOZx1ameWKtWCHDVp3YmIsBiJszM2U4SJbCMkZ8/iSkW9Pi1yWzDD`). A 1.x release
with no sums file, no signature file, or a bad signature is refused before
anything is installed; 0.x releases predate signing and stay lenient.

Both quick installers (`scripts/install.sh` on Linux/macOS and
`scripts/install.ps1` on Windows) perform the same signature check and need the
`minisign` tool on `PATH` for 1.x releases — install it with
`apt install minisign`, `brew install minisign` or `scoop install minisign`
(Windows), or set `SKIP_SIGNATURE=1` to skip the signature check (the SHA256
comparison still runs against the downloaded sums).

`letria init` still shows a passive notice (at most once a day) when a
newer release exists; that notice never downloads unless you answer yes.

**If you installed via `cargo install`:**

Self-update is deliberately disabled — cargo owns that installation path and
tracks its own versions. `letria update` refuses and tells you to run:

```bash
cargo install --force letria
```

**Why it matters:** Mixing install methods leaves two binaries on your system. The one on your PATH may not be the one that updated, leading to confusing version mismatches. Choose one method and stick with it.

## Upgrading from TeXForge

TeXForge is now Letria. The `texforge` command still works: it runs the
same commands and prints one warning line on stderr reminding you to
switch to `letria`. To switch, install or update to 1.0.1 and call
`letria` instead of `texforge` in scripts and workflows.

## From source

```bash
git clone https://github.com/UniverLab/letria.git
cd letria
cargo build --release
# Binary at target/release/letria
```

## GitHub Releases

Precompiled binaries for Linux x86_64, macOS x86_64/ARM64 and Windows
x86_64 are published on the
[Releases](https://github.com/UniverLab/letria/releases) page.

## Platform support

| Platform | Architecture | Status |
|---|---|---|
| Linux | x86_64 | ✅ |
| macOS | x86_64 | ✅ |
| macOS | ARM64 (Apple Silicon) | ✅ |
| Windows | x86_64 | ✅ |

## Uninstall

To remove everything letria manages (Tectonic engine, template cache, dictionary cache, configuration):

```bash
letria uninstall
```

This shows what it would remove and asks for confirmation. The personal spell dictionary (`~/.letria/spell-words`) is preserved by default — it contains your own writing. To remove it as well:

```bash
letria uninstall --include-spell-words
```

The letria binary itself is not removed by this command. To remove it:

- **If installed via the quick installer or a direct download:** `rm -f ~/.local/bin/letria` (or the path shown by `letria uninstall`).
- **If installed via cargo:** `cargo uninstall letria`.
