<p align="center">
  <img src="https://raw.githubusercontent.com/UniverLab/.github/main/assets/banner-letria.svg" alt="Letria"/>
</p>

<p align="center">
  <a href="https://github.com/UniverLab/letria/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/UniverLab/letria/ci.yml?branch=main&style=for-the-badge&label=CI" alt="CI"/></a>
  <a href="https://crates.io/crates/letria"><img src="https://img.shields.io/crates/v/letria?style=for-the-badge&logo=rust&logoColor=white" alt="Crates.io"/></a>
  <img src="https://img.shields.io/badge/Status-Active-27AE60?style=for-the-badge" alt="Status"/>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-2E8B57?style=for-the-badge" alt="License"/></a>
  <a href="https://doi.org/10.5281/zenodo.24957964"><img src="https://img.shields.io/badge/DOI-10.5281%2Fzenodo.24957964-1682D4?style=for-the-badge" alt="DOI"/></a>
</p>

Letria is a unified LaTeX workspace — one tool for writing, rendering diagrams (Mermaid, Graphviz), and building PDFs. Set it up once and stay focused on your document.

Letria was called TeXForge until 1.0.1.

**[univerlab.org/letria](https://univerlab.org/letria)** — the project page: what it does and why it exists. Command-level documentation lives in [`docs/`](docs/), starting with the [CLI reference](docs/cli-reference.md). From 1.0 the command surface follows semantic versioning.

---

## Features

- **🚀 One-command setup** — Install once, everything is included (LaTeX engine, templates, diagram renderers).
- **📊 Diagrams as first-class** — Write Mermaid or Graphviz blocks in your `.tex` files; they render and embed during build.
- **🪄 Guided workflows** — Start a new project or migrate an existing one with a guided init.
- **🔎 Template registry** — Install, manage, and validate templates — with built-in fallback for offline work.
- **🔨 Build and live edit** — Compile once or use watch mode; rebuild automatically as you edit.
- **🧭 Smart linting** — Catch missing files, broken references, bibliography keys, and unclosed environments before build.
- **✨ Format on demand** — Normalize `.tex` files with an opinionated formatter (including `--check` mode).
- **🔄 Placeholders and config** — Reuse project details from configuration without retyping.

---

### Demo with OpenCode 

![Demo OpenCode](demo/dist/demo.gif)

---

## Installation

### Quick install (recommended)

**Linux / macOS:**

```bash
curl -fsSL https://raw.githubusercontent.com/UniverLab/letria/main/scripts/install.sh | sh
```

**Windows (PowerShell):**

```powershell
irm https://raw.githubusercontent.com/UniverLab/letria/main/scripts/install.ps1 | iex
```

This downloads and installs `letria`. No Rust toolchain required. Tectonic (the LaTeX engine) is installed automatically on first build. For 1.x releases both installers verify the minisign signature of `SHA256SUMS.txt` and need `minisign` on `PATH` (`apt install minisign` / `brew install minisign` / `scoop install minisign`) or `SKIP_SIGNATURE=1` to skip that check.

You can customize the install:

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

### Via cargo

```bash
cargo install letria
```

Tectonic (the LaTeX engine) is installed automatically on first build. No extra steps needed.

Available on [crates.io](https://crates.io/crates/letria).

### From source

```bash
git clone https://github.com/UniverLab/letria.git
cd letria
cargo build --release
# Binary at target/release/letria
```

### GitHub Releases

Check the [Releases](https://github.com/UniverLab/letria/releases) page for precompiled binaries (Linux x86_64, macOS x86_64/ARM64, Windows x86_64).

### Uninstall

```bash
rm -f ~/.local/bin/letria  # letria binary
rm -rf ~/.letria/           # tectonic engine + cached templates
```

## Skill

If you want Copilot to understand letria and help with common LaTeX tasks, install the [letria Skill](https://skills.sh/jheisonmb/skills/letria):

```bash
npx skills add https://github.com/jheisonmb/skills --skill letria
```

## Quick Start

```bash
# Interactive wizard — new project or migrate existing
letria init

# Or directly:
letria new mi-tesis
letria build
```

## Documentation

Full documentation lives in [`docs/`](docs/): installation, quick start,
building, diagrams, templates, configuration and the complete CLI reference.

## Workflow

```mermaid
sequenceDiagram
    actor User
    participant CLI as letria
    participant Tectonic

    User->>CLI: letria new my-doc
    CLI-->>User: project scaffolded

    alt Existing LaTeX project
        User->>CLI: letria init
        CLI-->>User: project.toml generated
    end

    User->>CLI: letria check
    CLI-->>User: errors with file:line + suggestion

    User->>CLI: letria fmt
    CLI-->>User: .tex files formatted in place

    User->>CLI: letria build
    Note over CLI: render embedded diagrams to PNG
    CLI->>Tectonic: compile entry .tex
    Note over CLI,Tectonic: auto-installs tectonic on first run
    Tectonic-->>User: my-doc.pdf
```

## `letria init`

Interactive wizard. Auto-detects the context:

- If a `.tex` file with `\documentclass` is found in the current directory — migrates the existing project (asks for title and author, generates `project.toml`)
- Otherwise — guides creation of a new project (asks for name and template)

```bash
# Existing LaTeX project
cd mi-tesis-existente/
letria init

# Empty directory
mkdir mi-nuevo-doc && cd mi-nuevo-doc
letria init
```

---



| Command | Description |
|---|---|
| `letria new <name>` | Create new project from template |
| `letria new <name> -t <template>` | Create with specific template (name or local folder) |
| `letria new <name> --values <file>...` | Fill template placeholders from repeatable `.toml`/`.yaml`/`.yml` files (later files win) |
| `letria init` | Interactive wizard — new project or migrate existing |
| `letria build` | Compile to PDF |
| `letria build --watch` | Watch for changes and rebuild automatically |
| `letria build --values <file>... [--out <path>] [<dir>]` | Build a template folder to a filled PDF (repeatable `--values`, later files win; optional `[<dir>]` template folder, PDF goes to the current directory) |
| `letria clean` | Remove build artifacts |
| `letria fmt` | Format .tex files |
| `letria fmt --check` | Check formatting without modifying |
| `letria check` | Lint without compiling (includes spell-check) |
| `letria bib check` | Verify DOIs and arXiv IDs in the `.bib` against Crossref and arXiv |
| `letria spell add <word>` | Add word to personal dictionary (default: global) |
| `letria spell list` | List personal dictionary words |
| `letria spell remove <word>` | Remove word from personal dictionary |
| `letria pdf text` | Extract text as seen by readers / accessibility tools |
| `letria pdf info` | Report pages, fonts, embedding status, metadata |
| `letria pdf pages` | List which section opens each page (diff-friendly) |
| `letria pdf check` | Verify significant source words appear in PDF |
| `letria outline` | Show document's section tree |
| `letria stats` | Count words by section (or by file with `--by file`) |
| `letria preview` | Rasterize PDF to PNG pages |
| `letria doctor` | Diagnose Tectonic, cache, fonts, dictionaries, project |
| `letria skill` | Print the agent skill embedded in the binary |
| `letria skill --references` | Also print the bundled reference files |
| `letria skill --list` | List the bundled reference file names, one per line |
| `letria update` | Update to the latest release (always asks first; default answer is NO) |
| `letria update --check` | Check for a newer release: exit 1 if available, 0 if up to date, 2 if the check could not be completed |
| `letria update --yes` | Install the update without asking |
| `letria config` | Interactive wizard to set user details (name, email, institution, language) |
| `letria config list` | Show all configured values |
| `letria config <key>` | Show value for key (name, email, institution, language) |
| `letria config <key> <value>` | Set value for key |
| `letria template list` | List installed + available in registry |
| `letria template list --local` | List only locally installed templates |
| `letria template list --json` | List as one JSON array (`name`, `source`, `installed`) per template |
| `letria template add <name>` | Download template from registry |
| `letria template add <folder>` | Install a template from a local folder (`--force` replaces an existing one) |
| `letria template remove <name>` | Remove installed template |
| `letria template validate <name>` | Verify template compatibility |

---

## Configuration

Global user details stored in `~/.letria/config.toml`. These are used as replaceable placeholders in templates.

**Interactive setup:**

```bash
letria config
```

This launches a wizard asking for:
- **Name**: Your full name
- **Email**: Your email address  
- **Institution**: Your institution/organization
- **Language**: Document language (default: `english`)

**Command-line interface:**

```bash
# View all settings
letria config list

# Get a specific value
letria config name

# Set a value
letria config name "Jheison Martinez"
letria config email "jheison@example.com"
letria config institution "University of Tech"
letria config language "spanish"
```

---

## Templates

Templates are managed through the [letria-templates](https://github.com/UniverLab/letria-templates) registry. The `general` template is embedded in the binary and works offline. Run `letria template list` to see all available templates. A template you are developing can be installed from a folder with `letria template add <folder>` (`--force` replaces an existing one); local templates are never refreshed from the network.

---

## Diagrams

`letria build` intercepts embedded diagram environments before compilation. Originals are never modified — diagrams are rendered in temporary build copies.

### Mermaid

```latex
% Default: width=\linewidth, pos=H, no caption
\begin{mermaid}
flowchart LR
  A[Input] --> B[Process] --> C[Output]
\end{mermaid}

% With options
\begin{mermaid}[width=0.6\linewidth, caption=System flow, pos=t]
flowchart TD
  X --> Y --> Z
\end{mermaid}
```

### Graphviz / DOT

```latex
\begin{graphviz}[caption=Pipeline]
digraph G {
  rankdir=LR
  A -> B -> C
  B -> D
}
\end{graphviz}
```

Both rendered to PNG via pure Rust — no browser, no Node.js, no `dot` binary required.

| Option | Default | Description |
|---|---|---|
| `width` | `\linewidth` | Image width |
| `pos` | `H` | Figure placement (`H`, `t`, `b`, `h`, `p`) |
| `caption` | _(none)_ | Figure caption |

---

## Watch Mode

`letria build --watch` watches for `.tex` file changes and rebuilds automatically:

```bash
letria build --watch            # rebuild after 2s of inactivity (default)
letria build --watch --delay 5  # custom delay in seconds
```

The terminal shows a live session timer, build count, and the result of the last build. Press `Ctrl+C` to stop.

---

## Linter

`letria check` runs static analysis without compiling:

- `\input{file}` — verifies file exists
- `\includegraphics{img}` — verifies image exists
- `\cite{key}` — verifies key exists in `.bib`
- `\ref{label}` / `\label{label}` — verifies cross-reference consistency
- `\begin{env}` / `\end{env}` — detects unclosed environments

```
ERROR [main.tex:47]
  \includegraphics{missing.png} — file not found

ERROR [main.tex:12]
  \cite{smith2020} — key not found in .bib

ERROR [main.tex:23]
  \begin{figure} never closed
  suggestion: Add \end{figure}
```

---

## Formatter

`letria fmt` applies opinionated formatting inspired by `rustfmt`:

- Consistent indentation (2 spaces) inside environments
- Collapsed multiple blank lines
- Aligned `\begin{}`/`\end{}` blocks
- Commented-out `\begin`/`\end` (after an unescaped `%`) never change indentation

One canonical output regardless of input style. Git diffs stay clean.

```bash
letria fmt           # format in place
letria fmt --check   # check without modifying (CI-friendly)
```

---

## Spell-Check

`letria check` now includes automatic spell-checking. The language is detected from the document itself:

- `\usepackage[spanish]{babel}` — Spanish (Hunspell dictionary)
- `\usepackage[polyglossia]{...}` — Language extracted from polyglossia
- No language declaration — falls back to configured default (`letria config language`)

Dictionaries download automatically on first use into `~/.letria/dicts/`. When a language is unsupported, checking is skipped with a message naming that language (never checks against the wrong dictionary).

### Personal Dictionary

Maintain a personal word list to skip custom terms, proper names, and project-specific jargon:

```bash
# Add words to the global dictionary (applies to all projects)
letria spell add "MyCompany" "LaTeX" "RGB"

# Add to the current project only
letria spell add "ProjectCodename" --local

# List current dictionary
letria spell list

# Remove a word
letria spell remove "MyCompany"
```

Scopes are unioned at check time — both global and project-local words are respected.

---

## PDF Inspection

`letria pdf` extracts and inspects the compiled PDF without re-rendering:

### Text Extraction

```bash
# Print all text as a reader or accessibility tool would see it
letria pdf text

# Keep ligature codepoints (ﬁ, ﬂ, etc.) as separate characters
letria pdf text --raw
```

### Metadata and Fonts

```bash
# Report page count, fonts, whether fonts are embedded, and metadata
letria pdf info
```

### Page Map

```bash
# List which section opens each page (one line per page)
# Output designed for version control diffs
letria pdf pages
```

### Fidelity Check

```bash
# Verify that significant source words survived into the PDF text
# (catches missing fonts, encoding issues, rendering bugs)
letria pdf check
```

---

## Outline

Print the section tree with LaTeX markup resolved to readable text:

```bash
letria outline

# JSON output for scripting
letria outline --json
```

---

## Statistics

Word count by section or by file:

```bash
# Count words per section (default)
letria stats

# Count words per .tex file
letria stats --by file

# JSON output
letria stats --json
```

---

## Preview

Rasterize the compiled PDF to PNG pages. Before rasterizing, stale `page-<n>.png`
files are removed from the output folder (all of them, or only those for
`--page <n>`); other files are left alone.

```bash
# Rasterize all pages (writes to ./preview/ by default)
letria preview

# Single page
letria preview --page 1

# Custom output directory
letria preview --out ./previews

# Scale up for higher resolution (default: 1.0 px per PDF point)
letria preview --scale 2.0
```

---

## Doctor

Diagnose the managed environment (Tectonic, cache, fonts, dictionaries, and project state):

```bash
letria doctor
```

Reports:
- Whether Tectonic is installed and functional
- Disk usage of the Tectonic cache and downloaded templates
- Available fonts and dictionaries
- Whether the current directory is a recognized letria project

Like a build, `doctor` first updates an outdated managed Tectonic to the
supported version, and flags a Tectonic in `PATH` that is older than it.

---

## Runtime Directory

```
~/.letria/
  bin/
    tectonic            # LaTeX engine (auto-installed on first build)
  templates/
    general/            # Cached templates
    apa-general/
    ...
```

---

## Platform Support

| Platform | Architecture | Status |
|---|---|---|
| Linux | x86_64 | yes |
| macOS | x86_64 | yes |
| macOS | ARM64 (Apple Silicon) | yes |
| Windows | x86_64 | yes |

---

## Tech Stack

| Concern | Crate |
|---|---|
| CLI parsing | `clap` (derive) |
| Error handling | `anyhow` |
| Serialization | `serde` + `toml` |
| HTTP client | `reqwest` (blocking) |
| Archive extraction | `flate2` + `tar` |
| File traversal | `walkdir` |
| LaTeX engine | `tectonic` (external binary) |
| Mermaid renderer | `mermaid-rs-renderer` |
| Graphviz renderer | `layout-rs` |
| SVG → PNG | `resvg` |

---

## License

MIT

---

An experiment of [UniverLab](https://github.com/UniverLab) — an open computational laboratory.
Made with ❤️ by [JheisonMB](https://github.com/JheisonMB)
