---
title: CLI Reference
description: Every letria command and flag.
order: 10
---

# CLI Reference

```
letria <command> [options]
```

This page documents the 1.0 command surface exactly as the binary
implements it: every command and subcommand with its flags, defaults, one
example, and its exit codes. When this page and the binary disagree, the
binary wins. The frozen surface is guarded by `tests/cli_surface.rs` and
`tests/cli_surface.txt`: any change to a command, flag, `--json` shape, or
exit code is deliberate and updates this page in the same change.

## Exit codes

The canonical table. Every section below ends with "Exit codes: see the
table" because the codes are shared, not per-command.

| Code | Meaning |
|---|---|
| `0` | Success. The command did what it says. For `update --check`, up to date. |
| `1` | Lint finding or build failure. `check` found an error (or any finding with `--deny-warnings`); `fmt --check` found a file that needs formatting; `build` failed (missing entry, engine error, or an overfull box over `--max-overfull`); `update --check` found an available update; an update install-phase failure after a successful check. |
| `2` | Usage or network. A clap usage error (unknown command, bad flag value, missing argument); or `update` / `update --check` could not complete the release check (network, DNS, TLS, HTTP ≥ 400, unparsable response — the cause is the single line on stderr). |

When the reader of a command's output goes away while it is still printing —
`letria skill | head`, `letria outline | grep -q chapter`, a closed
terminal — the command stops quietly and exits `0`, with nothing on stderr.
This applies to every command that prints; a command that fails on its own
still prints `Error: ...` and exits `1`.

## Startup banner

`letria init`, the `letria config` wizard and `letria build --watch`
draw the letria banner above their prompt or header. The font follows the
terminal width at the moment it is printed: the large font when the terminal
is at least 60 columns wide — the width of its widest line — and a compact
four-line font otherwise. A banner line is never wrapped or cut.

Nothing is printed when stdout is not a TTY (redirected, piped or captured),
and the `--json` commands (`stats`, `outline`) never draw the banner.

## Project lifecycle

### letria new

Create a new project from a template.

```
letria new <name> [-t <template>] [--values <file>...]
```

| Flag | Value | Default |
|---|---|---|
| `--template`, `-t` | template name or path to a local template folder | `general` |
| `--values` | repeatable path to a `.toml`, `.yaml` or `.yml` file; later files win key by key | none |

A `-t` value is a path when it starts with `./`, `../`, `/`, `~/` or is
`.`/`..`, or when a directory of that exact name exists in the current
directory and contains a `template.toml`; otherwise it is a template name.
A trailing `/` is allowed. A local folder is used in place — nothing is
installed — and the recorded template is the folder manifest's `id`.

The `--values` file fills template placeholders; its keys are echoed into
the project as `values.toml`. A `title` key also sets `[document] title`
in the generated `project.toml`, so the PDF is named after it. Repeat the
flag to layer files (`--values lab.toml --values client.toml`): files merge
in order, a later file's value replacing an earlier one, and the echoed
`values.toml` lists the source files in its header.

Placeholder values resolve in this order: command-line values (including
everything merged in from `--values` files), project config
(`./.letria/config.toml`), user config (the real `config_file_path()`
value, never a hardcoded `~/.letria/config.toml`; `read_config_file_path()`), then the template
default — where `{{user.name}}` and `{{user.email}}` fall back to
`git config --get <key>` in the new project directory and finally to the
empty string, while `{{institution.name}}` falls back to the empty string
directly. After resolution, and before writing files, `new` prints one
line per manifest placeholder in manifest order for every value it did
not receive from a `--values` file, so a filled `author` or `institution`
can always be traced:

```
  ◇ author = "Alice" (from user config /home/ana/.config/letria/config.toml)
  ◇ institution = "MIT" (from project config ./.letria/config.toml)
  ◇ byline = "Alice" (from template default; {{user.name}} from user config /home/ana/.config/letria/config.toml)
  ◇ byline = "Git User" (from template default; {{user.name}} from git config user.name)
  ◇ byline = "" (from template default; {{user.name}} empty: no user config and no git identity)
```

Values from the command line report `(from command line)` and defaults
without identity tokens report `(from template default)`.
Values print in clear: placeholders are only `String`, `Boolean` or `Enum`,
so there is no secret type to redact. A placeholder that resolved to
nothing prints nothing, values that came from `--values` files print
nothing, and a template with no manifest placeholders prints nothing.

Example:

```
letria new mi-tesis -t apa-general --values cliente.yaml
letria new nda-2026 -t nda --values lab.toml --values client.toml
```

Exit codes: see the table.

### letria init

Interactive wizard — new project or migrate an existing one.

```
letria init
```

No flags.

Example:

```
cd mi-tesis-existente/ && letria init
```

Exit codes: see the table.

### letria build

Compile the project to PDF.

```
letria build [--watch] [--delay <s>] [--verbose] [--reproducible[=<epoch>]]
  [--preview] [--preview-page <n>] [--preview-out <path>]
  [--log <path>] [--max-overfull <pt>]
letria build --values <file>... [--out <path>] [<dir>]
```

| Flag | Value | Default |
|---|---|---|
| `--watch` | none (switch) | off |
| `--delay` | debounce seconds before rebuilding | `2` |
| `--verbose` | none (switch): print every engine warning instead of a per-file summary | off |
| `--reproducible` | optional epoch, seconds since the Unix epoch; bare flag pins a fixed default epoch | off |
| `--preview` | none (switch): write a PNG of one page after each rebuild (requires `--watch`) | off |
| `--preview-page` | page to rasterize, 1-based (requires `--preview`) | `1` |
| `--preview-out` | fixed path for the preview PNG (requires `--preview`) | `preview.png` |
| `--values` | repeatable path to a `.toml`, `.yaml` or `.yml` file filling the folder's template placeholders (requires a `template.toml`; conflicts with `--watch`); later files win key by key | none |
| `--out` | PDF output path (requires `--values`; relative paths resolve against the current directory) | `<folder-name>.pdf` in the current directory |
| `--log` | engine log path (relative paths resolve against the current directory) | `build/<entry-stem>.log` (`<pdf-stem>.log` next to the PDF for `--values`) |
| `--max-overfull` | fail (after writing the PDF) when any overfull box exceeds this width in points | none |

A folder with a `template.toml` builds to a filled PDF with `--values`;
pass an optional `<dir>` to build a template folder from anywhere (only
valid with `--values`; defaults to `.`). The PDF is written to the
current directory as `<folder-name>.pdf` (not inside `<dir>`), and
relative `--values` and `--out` paths resolve against the current
directory. Without `--values` the build is a plain project build, and a
folder with only a `template.toml` fails telling you `--values` is
needed. The `--values` flag is repeatable: files merge in order and a
later file's value wins key by key.

Example:

```
letria build --watch --delay 5 --preview
letria build --values client.toml --out ../nda-acme.pdf
letria build --values lab.toml --values client.toml --out ../nda-acme.pdf
letria build --values client.toml templates/nda
```

Exit codes: see the table.

### letria clean

Remove build artifacts.

```
letria clean
```

No flags.

Example:

```
letria clean
```

Exit codes: see the table.

## Quality

### letria check

Lint the project without compiling (includes spell-check).

```
letria check [--deny-warnings]
```

| Flag | Value | Default |
|---|---|---|
| `--deny-warnings` | none (switch): treat warnings as errors | off |

Example:

```
letria check --deny-warnings
```

Exit codes: see the table.

### letria fmt

Format `.tex` files in place.

```
letria fmt [--check]
```

| Flag | Value | Default |
|---|---|---|
| `--check` | none (switch): check formatting without modifying files (CI-friendly) | off |

Example:

```
letria fmt --check
```

Exit codes: see the table.

### letria bib

Bibliography verification commands.

```
letria bib <check>
```

### letria bib check

Verify every DOI and arXiv identifier in the project's `.bib` file against Crossref and arXiv.

```
letria bib check [--file <PATH>] [--offline] [--no-cache] [--deny-warnings] [--json]
```

| Flag | Value | Default |
|---|---|---|
| `--file` `<PATH>` | path to a `.bib` file | `[build] bibliography` from `project.toml` |
| `--offline` | none (switch): skip network requests and report entries without a DOI or arXiv id | off |
| `--no-cache` | none (switch): bypass the 24-hour lookup cache | off |
| `--deny-warnings` | none (switch): exit non-zero on warnings (such as year drift > 1) | off |
| `--json` | none (switch): output one JSON array and nothing else on stdout | off |

Example:

```
letria bib check --deny-warnings
```

Exit codes: `0` when all checked identifiers match (and no warnings when `--deny-warnings` is set); `1` when any identifier is missing, points to a different work, or triggers a denied warning.

## Templates

### letria template

Manage templates. Every action is a subcommand below.

```
letria template <list|add|remove|validate|refresh|source>
```

Example:

```
letria template list --local
```

Exit codes: see the table.

### letria template list

List installed templates, plus every configured remote source by default.
Each line shows its source in parentheses: `  - <name> (<source>)` (`official`
for the official registry; the built-in template keeps `general (built-in)`).
A source that cannot be fetched warns once as
`Warning: source '<name>': <reason>` and never hides the other sources.

```
letria template list [--local] [--json]
```

| Flag | Value | Default |
|---|---|---|
| `--local` | none (switch): only locally installed templates, skip the remote sources | off |
| `--json` | none (switch): print one JSON array (`name`, `source`, `installed`) and nothing else | off |

Example:

```
letria template list --local
```

Exit codes: see the table.

#### `letria template list --json` fields

Top-level array, one object per template (installed, plus available without
`--local`), sorted by `name`, then `source`:

| Field | Type | Meaning |
|---|---|---|
| `name` | string | template name within its source |
| `source` | string | source name (`official`, or `built-in` for the embedded template) |
| `installed` | boolean | true for installed templates, false for available ones |

### letria template add

Add a template from a registry source or from a local folder.

```
letria template add [--force] <source>
```

`<source>` is a template name, `source/name`, or a path to a template folder.
A bare name offered by more than one source fails listing every `source/name`
candidate — pick one explicitly. There is no carve-out for the official
source: two sources offering the same name always clash.

| Flag | Value | Default |
|---|---|---|
| `--force` | none (switch): replace an already installed template | off |

Example:

```
letria template add ./my-template --force
```

Exit codes: see the table.

### letria template remove

Remove an installed template.

```
letria template remove <name>
```

No flags. `<name>` is the installed template name, or `source/name` when
several installed sources offer it.

Example:

```
letria template remove apa-general
```

Exit codes: see the table.

### letria template validate

Verify template compatibility.

```
letria template validate <name>
```

No flags. `<name>` is the installed template name.

Example:

```
letria template validate general
```

Exit codes: see the table.

### letria template refresh

Refresh cached templates, bypassing the TTL — all of them, or one by name.

```
letria template refresh [name]
```

No flags. Omit `name` to refresh every cached template. `name` accepts the
`source/name` form, like `add` and `remove`.

Example:

```
letria template refresh general
```

Exit codes: see the table.

### letria template source

Manage extra template sources (registries). The official registry is always
present and default; sources added here are stored as `[[template_sources]]`
tables in the user config file.

```
letria template source <add|list|remove>
```

### letria template source add

Add a template source from a GitHub repository. The reachability check runs
unless `--no-check` is given; the config file is written only after it passes.

```
letria template source add [--ref <ref>] [--no-check] <name> <repo-or-url>
```

`<repo-or-url>` is `owner/name`, `https://github.com/owner/name` or
`https://github.com/owner/name.git` (all three become `owner/name`).
`<name>` must match `[a-z0-9][a-z0-9-]*`; `official` is reserved.

| Flag | Meaning | Default |
|------|---------|---------|
| `--ref` | git ref to use | `main` |
| `--no-check` | skip the reachability check (for offline use) | off |

Example:

```
letria template source add acme https://github.com/acme/letria-templates.git --ref v2
```

### letria template source list

List the official source first (marked as default, never removable), then the
configured ones: name, `owner/name` and ref.

```
letria template source list [--json]
```

| Flag | Meaning | Default |
|------|---------|---------|
| `--json` | print one JSON array (`name`, `repo`, `ref`, `official`) and nothing else | off |

Example:

```
letria template source list --json
```

### letria template source remove

Remove a template source from the config file. Installed templates are left
untouched.

```
letria template source remove <name>
```

No flags. Removing `official` or an unknown name is an error.

Example:

```
letria template source remove acme
```

Exit codes: see the table.

## Spell-check

### letria spell

Manage the personal spell-check whitelist (dictionary). Every action is a
subcommand below. Default scope is global (`~/.letria/spell-words`); both
scopes are unioned at check time.

```
letria spell <add|list|remove>
```

Example:

```
letria spell list --local
```

Exit codes: see the table.

### letria spell add

Add one or more words to the whitelist.

```
letria spell add [--local|--global] <words>...
```

| Flag | Value | Default |
|---|---|---|
| `--local` | none (switch): target the project whitelist | off (global) |
| `--global` | none (switch): target the global personal dictionary | off (the default scope is global) |

`--local` and `--global` conflict; passing both is a usage error (exit 2).

Example:

```
letria spell add LaTeX RGB --local
```

Exit codes: see the table.

### letria spell list

List the effective whitelist words for the scope.

```
letria spell list [--local|--global]
```

| Flag | Value | Default |
|---|---|---|
| `--local` | none (switch): list the project whitelist | off (global) |
| `--global` | none (switch): list the global personal dictionary | off (the default scope is global) |

Example:

```
letria spell list --global
```

Exit codes: see the table.

### letria spell remove

Remove one or more words from the whitelist.

```
letria spell remove [--local|--global] <words>...
```

| Flag | Value | Default |
|---|---|---|
| `--local` | none (switch): target the project whitelist | off (global) |
| `--global` | none (switch): target the global personal dictionary | off (the default scope is global) |

Example:

```
letria spell remove RGB
```

Exit codes: see the table.

## PDF inspection

### letria pdf

Inspect the compiled PDF. Every action is a subcommand below.

```
letria pdf <text|info|pages|check>
```

When a PDF font genuinely lacks a text mapping for some characters, extraction
still yields the document's text with `U+FFFD` in place of each unmapped
character and prints one warning with the count on stderr instead of failing
(no character is guessed through a default encoding). A figure that reuses a
font resource name of its page is not such a case: fonts are decoded each with
their own map. Other extractor errors or panics are reported naming the file
instead of aborting.
Example:

```
letria pdf info
```

Exit codes: see the table.

### letria pdf text

Print the PDF text as a reader or accessibility tool would see it. Text is decoded font by font, so fonts of included figures never decode with a page font of the same resource name.

```
letria pdf text [--raw]
```

| Flag | Value | Default |
|---|---|---|
| `--raw` | none (switch): keep ligature codepoints unnormalized | off |

Example:

```
letria pdf text --raw
```

Exit codes: see the table.

### letria pdf info

Report pages, fonts (embedded?), and metadata.

```
letria pdf info
```

No flags.

Example:

```
letria pdf info
```

Exit codes: see the table.

### letria pdf pages

Report which section opens each page (diff-friendly, one line per page).

The number is the one the PDF prints: unnumbered sections show an empty
section, appendices show letters, and headings deeper than `secnumdepth`
show empty.

```
letria pdf pages
```

No flags.

Example:

```
letria pdf pages
```

Exit codes: see the table.

### letria pdf check

Check significant source words appear in the PDF text.

Length arguments of spacing commands (`\vspace`, `\hspace`, `\vskip`,
`\hskip`, `\kern`, `\vglue`, `\hglue`, starred forms included) are not
prose, so they are never reported as missing words.

```
letria pdf check
```

No flags.

Example:

```
letria pdf check
```

Exit codes: see the table.

## Document analysis

### letria outline

Print the document's section tree.

```
letria outline [--json]
```

| Flag | Value | Default |
|---|---|---|
| `--json` | none (switch): output JSON instead of a human-readable tree | off |

Example:

```
letria outline --json
```

Starred sectioning commands (`\chapter*`, `\section*`, ...) are listed unnumbered: they keep their level and title but consume no number.

The number is the one the PDF prints: sections after `\appendix` take
letters (`A`, `A.1`), and headings deeper than `secnumdepth` (`3` for
`article`, `2` otherwise, overridable with
`\setcounter{secnumdepth}{N}`) show an empty number.

Exit codes: see the table.

#### `letria outline --json` fields

Top-level object:

| Field | Type | Meaning |
|---|---|---|
| `document` | string | document name (the project title) |
| `sections` | array | sections in `\input` traversal order |

Each entry of `sections`:

| Field | Type | Meaning |
|---|---|---|
| `level` | integer | section level (`0` = part, …, `4` = subsubsection) |
| `number` | string | dotted section number (`1`, `1.1`, `2.1.1`); empty for starred sections |
| `title` | string | resolved section title (LaTeX markup stripped to text; a title that is exactly one standard macro such as `\abstractname` resolves to its English text) |
| `file` | string | `.tex` file containing the section, relative to the project root |
| `line` | integer | 1-based line of the section command within `file` |

### letria stats

Count words per section (default) or per `.tex` file.

```
letria stats [--by <section|file>] [--json]
```

| Flag | Value | Default |
|---|---|---|
| `--by` | `section` or `file`: break down by section or by `.tex` file | `section` |
| `--json` | none (switch): output JSON instead of a human-readable breakdown | off |

In section mode a starred sectioning command (`\chapter*`, `\section*`, ...) has
an empty section number: its words are reported under its title, with no number
before it, and it consumes no number.

The number is the one the PDF prints: sections after `\appendix` take
letters (`A`, `A.1`), and headings deeper than `secnumdepth` (`3` for
`article`, `2` otherwise, overridable with
`\setcounter{secnumdepth}{N}`) show an empty number.

Example:

```
letria stats --by file --json
```

Exit codes: see the table.

#### `letria stats --json` fields

Top-level object:

| Field | Type | Meaning |
|---|---|---|
| `document` | string | document name (the project title) |
| `total_words` | integer | total counted words across all files |
| `file_count` | integer | number of `.tex` files scanned |
| `preamble_words` | integer | words between `\begin{document}` and the first section |
| `sections` | array | per-section (or per-file with `--by file`) breakdown |

Each entry of `sections`:

| Field | Type | Meaning |
|---|---|---|
| `path` | string | dotted section number, or the `.tex` file name with `--by file`; empty for a starred section |
| `level` | integer or absent | section level (`0` = part, …, `6` = subparagraph); absent with `--by file` |
| `words` | integer | word count for this section or file |

## Preview

### letria preview

Rasterize the compiled PDF to PNG pages.

```
letria preview [--page <n>] [--scale <s>] [--out <dir>]
```

| Flag | Value | Default |
|---|---|---|
| `--page` | page number to rasterize, 1-based | all pages |
| `--scale` | rasterization scale in pixels per PDF point | `1.0` |
| `--out` | directory to write PNGs to | `<project>/preview` |

Before rasterizing, stale `page-<n>.png` files are deleted from the output folder (all of them, or only those for page `<n>` with `--page <n>` under any padding); other files are left alone.

Example:

```
letria preview --page 1 --scale 2.0 --out ./previews
```

Exit codes: see the table.

## Diagnostics

### letria doctor

Diagnose the managed environment (Tectonic, cache, fonts, dictionaries, and
project state). Like a build, `doctor` updates an outdated managed Tectonic
to the supported version, and warns when the Tectonic in `PATH` is older
than the supported one.

```
letria doctor
```

No flags.

Example:

```
letria doctor
```

Exit codes: see the table.

## Agent skill

### letria skill

Print the agent skill embedded in this binary.

```
letria skill [--references|--list]
```

| Flag | Value | Default |
|---|---|---|
| `--references` | none (switch): also print the bundled reference files, each preceded by `=== references/<name> ===` | off |
| `--list` | none (switch): list the bundled reference file names, one per line | off |

`--references` and `--list` conflict; passing both is a usage error
(exit 2). The skill is embedded at build time from `skill/` in the
repository, so the text always matches the installed version. It names the
version that printed it, so a stale copy can be spotted.

The skill also instructs agents to suggest contributing back — drafting
(not opening) issues for letria or template defects, proposing reusable
documents as templates for `UniverLab/letria-templates`, and offering
the user's own templates repository — always leaving the decision to the
user.

Example:

```
letria skill --references
```

Exit codes: see the table.

## Maintenance

### letria update

Update letria to the latest stable release (always asks first; the prompt
defaults to NO).

```
letria update [--check] [--yes]
```

| Flag | Value | Default |
|---|---|---|
| `--check` | none (switch): only report whether an update is available, never download | off |
| `--yes` | none (switch): install the update without asking | off (asks first) |

`letria update` fetches the latest stable GitHub release (drafts and
prereleases excluded), downloads the asset for your platform, verifies the
minisign signature of the release's `SHA256SUMS.txt` (public key
`RWRDOZx1ameWKtWCHDVp3YmIsBiJszM2U4SJbCMkZ8/iSkW9Pi1yWzDD`) before trusting
its checksums, and replaces the running binary
— atomically, in place. A 1.x release with no sums file, no signature file,
or a bad signature is refused before anything is installed; 0.x releases
predate signing and stay lenient. It never updates silently. `--check` never
prompts, never downloads, and never touches local paths.

- A `cargo install` binary is refused: cargo owns that file, so run `cargo install --force letria` instead (exits `0`).
- `--check` exits `1` when an update is available, `0` when up to date, `2` when the check could not be completed.

Example:

```
letria update --check
```

Exit codes: see the table.

### letria uninstall

Remove everything letria manages under `~/.letria`.

```
letria uninstall [--yes] [--dry-run] [--include-spell-words]
```

| Flag | Value | Default |
|---|---|---|
| `--yes` | none (switch): skip the confirmation prompt | off |
| `--dry-run` | none (switch): print the plan without removing anything | off |
| `--include-spell-words` | none (switch): also remove the personal spell dictionary (your own writing) | off (preserved) |

The letria binary itself is never removed by this command.

Example:

```
letria uninstall --dry-run
```

Exit codes: see the table.

## Configuration

### letria config

Manage global configuration.

```
letria config [list|<key> [<value>]]
```

No flags. With no arguments, opens the interactive wizard (name, email,
institution, language). `list` shows all configured values; a lone key
shows its value; key plus value sets it. Valid keys: `name`, `email`,
`institution`, `language`.

Example:

```
letria config language spanish
```

Exit codes: see the table.

## Code listings

The `code` environment option `file=` is not a command: it reads a source
file into a listing at build time (for example
`\begin{code}[lang=python, file=scripts/demo.py]`). See
[listings](listings.md) for the full `code` environment reference.

## Global flags

| Flag | Description |
|---|---|
| `--help` | Show help for any command |
| `--version` | Show letria version |
