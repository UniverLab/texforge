//! LaTeX compilation engine — wraps Tectonic.

pub(crate) mod log;
pub(super) mod passes;
pub(crate) mod tectonic_version;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};

use crate::highlight::LineMap;
use crate::linter::Severity;

/// Fixed `SOURCE_DATE_EPOCH` value used when reproducible mode is enabled
/// without an explicit epoch. Deliberately not "now": a fixed value is what
/// makes the same source compile to the same PDF.
pub const DEFAULT_EPOCH: u64 = 1700000000;

/// Compile a LaTeX project to PDF using Tectonic.
/// `root` is the working directory; output PDF goes into `root/` itself.
///
/// When `epoch` is `Some`, the `SOURCE_DATE_EPOCH` environment variable is set
/// for the Tectonic invocation so that identical source plus an identical
/// Tectonic version yields an identical PDF. `None` leaves the build as-is.
///
/// On a successful build, warnings emitted by the engine are parsed and
/// printed to the console — summarized per file, or every occurrence with
/// `verbose` — without changing the success exit code. Both the returned
/// warnings and the errors of a failed run are attributed through
/// `line_map`, so locations inside rewritten listing blocks point at the
/// author's source file and line, not the build copy.
pub fn compile(
    root: &Path,
    entry: &str,
    verbose: bool,
    epoch: Option<u64>,
    line_map: &LineMap,
) -> Result<(Vec<CompileWarning>, String)> {
    let tectonic = find_tectonic()?;

    let output = passes::run_passes(&tectonic, root, entry, epoch)?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let raw = format!("{}{}", stdout, stderr);

    let mut warnings = parse_warnings(&raw);
    remap_warnings(&mut warnings, line_map);

    if output.status.success() {
        print_warnings(&warnings, verbose);
        return Ok((warnings, raw));
    }

    let mut errors = parse_errors(&raw);
    remap_errors(&mut errors, line_map);
    if errors.is_empty() {
        return Err(CompileFailure {
            message: format!("Compilation failed:\n{}", raw.trim()),
            raw,
        }
        .into());
    }

    let mut msg = String::from("Compilation failed:\n\n");
    for e in &errors {
        msg.push_str(&format!(
            "ERROR [{}:{}]\n  {}\n\n",
            e.file, e.line, e.message
        ));
    }
    Err(CompileFailure {
        message: msg.trim().to_string(),
        raw,
    }
    .into())
}

/// Rewrite one parsed `file:line` location through the build-copy line
/// map. Locations the map does not know (files the pass never touched,
/// lines past the map) stay exactly as the engine reported them, so an
/// empty map is a no-op.
fn remap_location(file: &mut String, line: &mut usize, line_map: &LineMap) {
    if let Some((mapped_file, mapped_line)) = line_map.get(file, *line) {
        *file = mapped_file.to_string();
        *line = mapped_line;
    }
}

/// Remap parsed warning locations through the build-copy line map.
/// Skipped for an empty map — a no-op either way, so untouched documents
/// pay nothing.
fn remap_warnings(warnings: &mut [CompileWarning], line_map: &LineMap) {
    if !line_map.is_empty() {
        for warning in warnings {
            remap_location(&mut warning.file, &mut warning.line, line_map);
        }
    }
}

/// Remap parsed error locations through the build-copy line map; see
/// [`remap_warnings`].
fn remap_errors(errors: &mut [CompileError], line_map: &LineMap) {
    if !line_map.is_empty() {
        for error in errors {
            remap_location(&mut error.file, &mut error.line, line_map);
        }
    }
}

/// Build the Tectonic invocation. Reproducible builds set `SOURCE_DATE_EPOCH`;
/// everything else in the invocation is identical either way.
fn tectonic_command(
    tectonic: &std::path::Path,
    root: &Path,
    entry: &str,
    epoch: Option<u64>,
) -> Command {
    let mut cmd = Command::new(tectonic);
    cmd.arg(root.join(entry))
        .arg("--outdir")
        .arg(root)
        .arg("--keep-logs")
        .current_dir(root);
    if let Some(epoch) = epoch {
        cmd.env("SOURCE_DATE_EPOCH", epoch.to_string());
    }
    cmd
}

struct CompileError {
    file: String,
    line: usize,
    message: String,
}

/// A failed engine run: the display message plus the engine's complete log,
/// so callers can persist the log even when compilation fails.
#[derive(Debug)]
pub(crate) struct CompileFailure {
    message: String,
    pub(crate) raw: String,
}

impl std::fmt::Display for CompileFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for CompileFailure {}

/// Parse tectonic/TeX error output into structured errors.
fn parse_errors(raw: &str) -> Vec<CompileError> {
    let mut errors = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();

        if let Some(rest) = trimmed.strip_prefix("error:") {
            parse_tectonic_error(rest, &mut errors);
            continue;
        }
        if let Some(msg) = trimmed.strip_prefix("! ") {
            errors.push(CompileError {
                file: String::new(),
                line: 0,
                message: msg.to_string(),
            });
        }
        if let Some(num_str) = trimmed.strip_prefix("l.") {
            let num_part: String = num_str.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = num_part.parse::<usize>() {
                if let Some(last) = errors.last_mut() {
                    last.line = n;
                }
            }
        }
    }

    errors
}

fn parse_tectonic_error(rest: &str, errors: &mut Vec<CompileError>) {
    let rest = rest.trim();
    if let Some((loc, msg)) = rest.split_once(": ") {
        if let Some((file, line_str)) = loc.rsplit_once(':') {
            if let Ok(line_num) = line_str.parse::<usize>() {
                errors.push(CompileError {
                    file: file.trim().to_string(),
                    line: line_num,
                    message: msg.trim().to_string(),
                });
                return;
            }
        }
    }
    errors.push(CompileError {
        file: String::new(),
        line: 0,
        message: rest.to_string(),
    });
}

/// A single TeX/Tectonic warning parsed from compiler output.
#[derive(Debug, PartialEq)]
pub(crate) struct CompileWarning {
    file: String,
    line: usize,
    severity: Severity,
    kind: &'static str,
    message: String,
    /// The `N` in `Overfull \hbox (Npt too wide)`; `None` for every other
    /// warning kind. Only hbox warnings carry a width by construction.
    width_pt: Option<f32>,
}

/// Recognized warning shapes: (substring fragment, canonical kind name).
/// Keep this list in one place so new shapes are a one-line extension.
const WARNING_PATTERNS: &[(&str, &str)] = &[
    ("Underfull \\hbox (badness", "underfull hbox"),
    ("Underfull \\vbox (badness", "underfull vbox"),
    ("Overfull \\hbox", "overfull hbox"),
    ("Overfull \\vbox", "overfull vbox"),
    ("LaTeX Warning:", "latex warning"),
];

/// Classify a single line into a warning kind, or `None` when it does not
/// match any known shape. Unrecognized lines are ignored silently.
fn warning_kind(line: &str) -> Option<&'static str> {
    for (fragment, kind) in WARNING_PATTERNS {
        if line.contains(fragment) {
            return Some(kind);
        }
    }
    if line.starts_with("Package ") && line.contains(" Warning:") {
        return Some("package warning");
    }
    None
}

/// The overfull width for a classified warning: only `overfull hbox`
/// warnings carry one, parsed from `Overfull \hbox (Npt too wide)`.
fn warning_width(kind: &str, message: &str) -> Option<f32> {
    if kind == "overfull hbox" {
        log::parse_width(message)
    } else {
        None
    }
}

/// Pull a line number out of TeX warning markers: `at lines 41--42` and
/// `on input line 42`. Returns 0 when none is reported.
fn extract_line(line: &str) -> usize {
    for marker in ["at lines ", "on input line "] {
        if let Some(idx) = line.find(marker) {
            let rest = &line[idx + marker.len()..];
            let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = num.parse() {
                return n;
            }
        }
    }
    0
}

/// Heuristic: is a `(path` token an engine file-open marker (as opposed to
/// other parenthesized chatter)? Files end in a known TeX extension.
fn is_source_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".tex", ".sty", ".cls", ".def", ".cfg", ".bib"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Split a Tectonic `warning: <file>:<line>: <message>` re-emit, mirroring
/// [`parse_tectonic_error`]. Returns `None` when the shape does not yield a
/// file and a line (e.g. `warning: warnings were issued by the TeX
/// engine…`) — callers then fall through to the raw-log file-stack logic.
fn parse_tectonic_warning_prefix(rest: &str) -> Option<(String, usize, String)> {
    let (loc, message) = rest.split_once(": ")?;
    let (file, line_str) = loc.rsplit_once(':')?;
    let line = line_str.parse::<usize>().ok()?;
    Some((file.trim().to_string(), line, message.trim().to_string()))
}

/// Parse TeX/Tectonic stdout/stderr into structured warnings.
///
/// Attribution: the engine prints file opens as `(path` and closes as `)`;
/// warnings seen while a file is open are credited to that file. Line numbers
/// come from `at lines N--M` / `on input line N` markers when the engine
/// reports them. Tectonic additionally re-emits warnings as
/// `warning: <file>:<line>: <message>` (the file may lack its `.tex`
/// extension for `\input` targets, and the line is the paragraph's end
/// line) — those carry their own attribution and are parsed first.
fn parse_warnings(raw: &str) -> Vec<CompileWarning> {
    let mut warnings = Vec::new();
    let mut file_stack: Vec<String> = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == ")" {
            file_stack.pop();
            continue;
        }
        if let Some(path) = trimmed.strip_prefix('(') {
            if is_source_path(path) {
                file_stack.push(path.to_string());
                continue;
            }
        }
        if let Some(rest) = trimmed.strip_prefix("warning: ") {
            if let Some((file, line, message)) = parse_tectonic_warning_prefix(rest) {
                if let Some(kind) = warning_kind(&message) {
                    let width_pt = warning_width(kind, &message);
                    warnings.push(CompileWarning {
                        file,
                        line,
                        severity: Severity::Warning,
                        kind,
                        message,
                        width_pt,
                    });
                    continue;
                }
            }
        }
        let Some(kind) = warning_kind(trimmed) else {
            continue;
        };
        let width_pt = warning_width(kind, trimmed);
        warnings.push(CompileWarning {
            file: file_stack.last().cloned().unwrap_or_default(),
            line: extract_line(trimmed),
            severity: Severity::Warning,
            kind,
            message: trimmed.to_string(),
            width_pt,
        });
    }

    warnings
}

/// Render warnings for the console: one line per file with counts by kind,
/// or every occurrence when `verbose` is set.
fn format_warnings(warnings: &[CompileWarning], verbose: bool) -> String {
    if warnings.is_empty() {
        return String::new();
    }
    let mut out = format!("WARNINGS ({})\n", warnings.len());
    if verbose {
        for w in warnings {
            let loc = if w.line == 0 {
                format!("[{}]", w.file)
            } else {
                format!("[{}:{}]", w.file, w.line)
            };
            out.push_str(&format!(
                "  {} {loc} {}: {}\n",
                w.severity, w.kind, w.message
            ));
        }
    } else {
        let mut by_file: BTreeMap<&str, BTreeMap<&str, (usize, BTreeSet<usize>)>> = BTreeMap::new();
        for w in warnings {
            let file = if w.file.is_empty() {
                "(unknown)"
            } else {
                w.file.as_str()
            };
            let entry = by_file.entry(file).or_default().entry(w.kind).or_default();
            entry.0 += 1;
            if w.line > 0 {
                entry.1.insert(w.line);
            }
        }
        for (file, kinds) in by_file {
            let counts: Vec<String> = kinds
                .into_iter()
                .map(|(kind, (count, lines))| {
                    if lines.is_empty() {
                        format!("{count} {kind}")
                    } else {
                        let list = lines
                            .iter()
                            .map(|line| line.to_string())
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("{count} {kind} (lines {list})")
                    }
                })
                .collect();
            out.push_str(&format!("  {file}: {}\n", counts.join(", ")));
        }
    }
    out
}

/// Print warnings to the console on a successful build.
fn print_warnings(warnings: &[CompileWarning], verbose: bool) {
    let formatted = format_warnings(warnings, verbose);
    if !formatted.is_empty() {
        println!("\n{}", formatted.trim_end());
    }
}

/// Refresh the managed Tectonic copy when it is older than the pinned
/// version. A missing home directory is `Absent`, never a new error —
/// `doctor` must not newly fail because of the refresh.
pub(crate) fn refresh_managed_tectonic() -> tectonic_version::Refresh {
    tectonic_managed_path()
        .map(|m| {
            tectonic_version::refresh_managed_if_outdated(&m, TECTONIC_VERSION, &install_tectonic)
        })
        .unwrap_or(tectonic_version::Refresh::Absent)
}

/// Find the tectonic binary in PATH or known locations, auto-installing if needed.
fn find_tectonic() -> Result<std::path::PathBuf> {
    refresh_managed_tectonic();
    if let Some(path) = locate_tectonic() {
        if let Some(version) = tectonic_version::query_tectonic_version(&path) {
            if tectonic_version::is_older(&version, TECTONIC_VERSION) {
                eprintln!(
                    "warning: Tectonic {} at {} is older than the {} that letria supports; BibTeX fixes are missing. Remove it from PATH or run 'letria doctor'.",
                    version,
                    path.display(),
                    TECTONIC_VERSION
                );
            }
        }
        return Ok(path);
    }
    eprintln!("Tectonic not found. Installing automatically...");
    let dest = tectonic_managed_path()?;
    install_tectonic(&dest)?;
    Ok(dest)
}

/// Locate tectonic in PATH or known install locations without installing.
pub(crate) fn locate_tectonic() -> Option<std::path::PathBuf> {
    // Check PATH using platform-appropriate which/where
    #[cfg(unix)]
    let which_cmd = "which";
    #[cfg(not(unix))]
    let which_cmd = "where";

    if let Ok(output) = Command::new(which_cmd).arg("tectonic").output() {
        if output.status.success() {
            let path = String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !path.is_empty() {
                return Some(path.into());
            }
        }
    }

    // Check known locations
    [
        tectonic_managed_path().ok(),
        legacy_tectonic_managed_path().ok(),
        dirs::home_dir().map(|h| h.join(".cargo/bin").join(TECTONIC_BIN)),
        Some("/usr/local/bin/tectonic".into()),
        Some("/opt/homebrew/bin/tectonic".into()),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.exists())
}

/// Tectonic binary filename — Windows requires the .exe extension to execute it.
#[cfg(windows)]
const TECTONIC_BIN: &str = "tectonic.exe";
#[cfg(not(windows))]
const TECTONIC_BIN: &str = "tectonic";

pub(crate) const TECTONIC_VERSION: &str = "0.17.0";

fn tectonic_download_url(target: &str) -> String {
    let filename = if target.contains("windows") {
        format!("tectonic-{TECTONIC_VERSION}-{target}.zip")
    } else {
        format!("tectonic-{TECTONIC_VERSION}-{target}.tar.gz")
    };
    format!(
        "https://github.com/tectonic-typesetting/tectonic/releases/download/tectonic%40{TECTONIC_VERSION}/{filename}"
    )
}

fn tectonic_managed_path() -> Result<std::path::PathBuf> {
    dirs::home_dir()
        .map(|h| h.join(".letria").join("bin").join(TECTONIC_BIN))
        .ok_or_else(|| anyhow::anyhow!("Could not determine home directory"))
}

fn legacy_tectonic_managed_path() -> Result<std::path::PathBuf> {
    dirs::home_dir()
        .map(|h| h.join(".texforge").join("bin").join(TECTONIC_BIN))
        .ok_or_else(|| anyhow::anyhow!("Could not determine home directory"))
}

/// Download and install tectonic to the given path.
fn install_tectonic(dest: &std::path::Path) -> Result<()> {
    let target = current_target()?;
    let is_zip = target.contains("windows");
    let url = tectonic_download_url(target);

    eprintln!("Downloading tectonic {}...", TECTONIC_VERSION);

    let response = reqwest::blocking::Client::new()
        .get(&url)
        .header("User-Agent", "letria")
        .send()
        .context("Failed to download tectonic")?;

    if !response.status().is_success() {
        anyhow::bail!(
            "Failed to download tectonic: HTTP {}\nURL: {}",
            response.status(),
            url
        );
    }

    let bytes = response.bytes()?;

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }

    if is_zip {
        install_from_zip(&bytes, dest)?;
    } else {
        install_from_targz(&bytes, dest)?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o755))?;
    }

    eprintln!("  ◇ Tectonic installed to {}", dest.display());
    Ok(())
}

fn install_from_targz(bytes: &[u8], dest: &std::path::Path) -> Result<()> {
    let decoder = flate2::read::GzDecoder::new(bytes);
    let mut archive = tar::Archive::new(decoder);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_string_lossy().to_string();
        if path.ends_with("tectonic") || path == "tectonic" {
            std::io::copy(&mut entry, &mut std::fs::File::create(dest)?)?;
            return Ok(());
        }
    }
    anyhow::bail!("tectonic binary not found in archive")
}

fn install_from_zip(bytes: &[u8], dest: &std::path::Path) -> Result<()> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor)?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let is_match = {
            let name = file.name()?;
            name.ends_with("tectonic.exe") || name == "tectonic.exe"
        };
        if is_match {
            std::io::copy(&mut file, &mut std::fs::File::create(dest)?)?;
            return Ok(());
        }
    }
    anyhow::bail!("tectonic.exe not found in archive")
}

fn current_target() -> Result<&'static str> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return Ok("x86_64-unknown-linux-musl");
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    return Ok("aarch64-unknown-linux-musl");
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    return Ok("x86_64-apple-darwin");
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    return Ok("aarch64-apple-darwin");
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    return Ok("x86_64-pc-windows-msvc");
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
    )))]
    anyhow::bail!("Unsupported platform for automatic tectonic installation")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ensure_rustls() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }

    #[test]
    fn command_sets_source_date_epoch_when_pinned() {
        let cmd = tectonic_command(
            Path::new("tectonic"),
            Path::new("/tmp/root"),
            "main.tex",
            Some(DEFAULT_EPOCH),
        );
        let epochs: Vec<_> = cmd
            .get_envs()
            .filter_map(|(key, value)| {
                if key == "SOURCE_DATE_EPOCH" {
                    value.map(|b| b.to_os_string())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            epochs,
            vec![std::ffi::OsString::from(DEFAULT_EPOCH.to_string())]
        );
    }

    #[test]
    fn command_omits_source_date_epoch_when_not_pinned() {
        let cmd = tectonic_command(
            Path::new("tectonic"),
            Path::new("/tmp/root"),
            "main.tex",
            None,
        );
        let has_epoch = cmd.get_envs().any(|(key, _)| key == "SOURCE_DATE_EPOCH");
        assert!(!has_epoch);
    }

    #[test]
    fn default_epoch_is_fixed_and_not_zero() {
        // Reproducibility needs a fixed value, not "now" — and not the
        // pre-1970-style sentinel that would be indistinguishable from unset.
        assert_eq!(DEFAULT_EPOCH, 1700000000);
    }

    #[test]
    fn parse_errors_tectonic_style() {
        let raw = "error: main.tex:42: undefined control sequence \\foo";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].file, "main.tex");
        assert_eq!(errors[0].line, 42);
        assert_eq!(errors[0].message, "undefined control sequence \\foo");
    }

    #[test]
    fn parse_errors_bang_style() {
        let raw = "! Undefined control sequence.\nl.10 \\badcmd";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "Undefined control sequence.");
        assert_eq!(errors[0].line, 10);
    }

    #[test]
    fn parse_errors_bang_no_line() {
        let raw = "! Missing $ inserted.";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "Missing $ inserted.");
        assert_eq!(errors[0].line, 0);
    }

    #[test]
    fn parse_errors_multiple() {
        let raw = "error: a.tex:1: first error\nerror: b.tex:5: second error";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].file, "a.tex");
        assert_eq!(errors[1].file, "b.tex");
        assert_eq!(errors[1].line, 5);
    }

    #[test]
    fn parse_errors_empty() {
        let errors = parse_errors("");
        assert!(errors.is_empty());
    }

    #[test]
    fn parse_errors_unrecognized_line() {
        let raw = "some random output\nnot an error";
        let errors = parse_errors(raw);
        assert!(errors.is_empty());
    }

    #[test]
    fn parse_tectonic_error_with_location() {
        let mut errors = Vec::new();
        parse_tectonic_error("main.tex:10: undefined control sequence", &mut errors);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].file, "main.tex");
        assert_eq!(errors[0].line, 10);
        assert_eq!(errors[0].message, "undefined control sequence");
    }

    #[test]
    fn parse_tectonic_error_without_colon_location() {
        let mut errors = Vec::new();
        parse_tectonic_error("some generic message", &mut errors);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].file, "");
        assert_eq!(errors[0].line, 0);
        assert_eq!(errors[0].message, "some generic message");
    }

    #[test]
    fn parse_tectonic_error_non_numeric_line() {
        let mut errors = Vec::new();
        parse_tectonic_error("file.tex:abc: bad", &mut errors);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].file, "");
        assert_eq!(errors[0].line, 0);
    }

    #[test]
    fn parse_errors_mixed_styles() {
        let raw = "error: a.tex:1: first\n! Second error.\nl.20 \\second";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].file, "a.tex");
        assert_eq!(errors[1].line, 20);
    }

    #[test]
    fn current_target_returns_known_value() {
        let target = current_target().unwrap();
        assert!(!target.is_empty());
        assert!(target.contains("linux") || target.contains("macos") || target.contains("windows"));
    }

    #[test]
    fn find_tectonic_returns_path() {
        ensure_rustls();
        // Hermetic: never trigger the network auto-install from the suite.
        // A mid-run toolchain download races the integration tests that
        // probe `locate_tectonic()` (skip vs run) and leaves parallel
        // `tectonic` builds fighting over a cold bundle cache — the flaky
        // baseline that fails cloud mutation runs with `Bad \patterns`.
        if locate_tectonic().is_none() {
            eprintln!("skipping: tectonic not available in environment");
            return;
        }
        let path = find_tectonic().expect("located tectonic must resolve");
        assert!(!path.as_os_str().is_empty());
    }

    #[test]
    fn tectonic_managed_path_returns_home_letria() {
        let result = tectonic_managed_path();
        assert!(result.is_ok());
        let path = result.unwrap();
        assert!(path.to_string_lossy().contains(".letria"));
        assert!(path.to_string_lossy().contains("bin"));
    }

    #[test]
    fn locate_tectonic_falls_back_to_legacy_and_letria_wins() {
        let _env = crate::test_sync::ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tmp = tempfile::tempdir().unwrap();
        let _guard = crate::test_sync::EnvGuard::capture(&["HOME", "PATH"]);
        let empty_path = tmp.path().join("empty-path");
        std::fs::create_dir_all(&empty_path).unwrap();
        std::env::set_var("HOME", tmp.path());
        std::env::set_var("PATH", &empty_path);

        let legacy_bin = tmp.path().join(".texforge").join("bin").join(TECTONIC_BIN);
        std::fs::create_dir_all(legacy_bin.parent().unwrap()).unwrap();
        std::fs::write(&legacy_bin, b"legacy").unwrap();
        assert_eq!(locate_tectonic(), Some(legacy_bin));

        let letria_bin = tmp.path().join(".letria").join("bin").join(TECTONIC_BIN);
        std::fs::create_dir_all(letria_bin.parent().unwrap()).unwrap();
        std::fs::write(&letria_bin, b"letria").unwrap();
        assert_eq!(locate_tectonic(), Some(letria_bin));
    }

    #[test]
    fn locate_tectonic_returns_option() {
        // Should not panic; may or may not find tectonic
        let _ = locate_tectonic();
    }

    #[test]
    fn parse_errors_tectonic_with_complex_message() {
        let raw = "error: main.tex:100: undefined control sequence \\foo\\bar";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].file, "main.tex");
        assert_eq!(errors[0].line, 100);
        assert!(errors[0].message.contains("\\foo\\bar"));
    }

    #[test]
    fn parse_errors_l_line_without_number() {
        let raw = "! Error.\nl.abc \\badcmd";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "Error.");
        // l.abc doesn't parse as a number, so line stays 0
        assert_eq!(errors[0].line, 0);
    }

    #[test]
    fn parse_tectonic_error_no_colon_in_rest() {
        // "error:" followed by text with no ": " separator
        let mut errors = Vec::new();
        parse_tectonic_error("just a message without colon", &mut errors);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "just a message without colon");
        assert_eq!(errors[0].file, "");
        assert_eq!(errors[0].line, 0);
    }

    #[test]
    fn parse_errors_whitespace_handling() {
        let raw = "  error: a.tex:5: msg  \n  ! Another.\n  l.10 x";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].file, "a.tex");
        assert_eq!(errors[1].line, 10);
    }

    #[test]
    fn parse_errors_empty_lines_between() {
        let raw = "\n\nerror: f.tex:1: e\n\n\n";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].file, "f.tex");
    }

    #[test]
    fn current_target_contains_valid_arch() {
        let target = current_target().unwrap();
        assert!(target.contains("x86_64") || target.contains("aarch64") || target.contains("arm"));
    }

    #[test]
    fn parse_errors_deeply_nested_path() {
        let raw = "error: /some/long/path/to/file.tex:42: bad thing";
        let errors = parse_errors(raw);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].file, "/some/long/path/to/file.tex");
        assert_eq!(errors[0].line, 42);
    }

    #[test]
    fn parse_warnings_underfull_hbox() {
        let raw = "(main.tex\nUnderfull \\hbox (badness 1856) in paragraph at lines 58--59\n)";
        let warnings = parse_warnings(raw);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].file, "main.tex");
        assert_eq!(warnings[0].line, 58);
        assert_eq!(warnings[0].severity, Severity::Warning);
        assert_eq!(warnings[0].kind, "underfull hbox");
        assert!(warnings[0].message.contains("badness 1856"));
        assert_eq!(warnings[0].width_pt, None);
    }

    #[test]
    fn parse_warnings_overfull_hbox() {
        let raw = "Overfull \\hbox (12.0pt too wide) in paragraph at lines 41--42";
        let warnings = parse_warnings(raw);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].kind, "overfull hbox");
        assert_eq!(warnings[0].line, 41);
        assert_eq!(warnings[0].file, "");
        assert_eq!(warnings[0].width_pt, Some(12.0));
    }

    #[test]
    fn parse_warnings_package_warning() {
        let raw =
            "Package hyperref Warning: Token not allowed in a PDF string (Unicode) on input line 12.";
        let warnings = parse_warnings(raw);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].kind, "package warning");
        assert_eq!(warnings[0].line, 12);
        assert!(warnings[0].message.contains("hyperref"));
    }

    #[test]
    fn parse_warnings_latex_warning() {
        let raw = "LaTeX Warning: Reference `fig1' on page 1 undefined on input line 22.";
        let warnings = parse_warnings(raw);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].kind, "latex warning");
        assert_eq!(warnings[0].line, 22);
    }

    #[test]
    fn parse_warnings_ignores_unrecognized_lines() {
        let raw = "some random output\n[]\\OT1/cmr/m/n/10 foo\nnot a warning";
        let warnings = parse_warnings(raw);
        assert!(warnings.is_empty());
    }

    #[test]
    fn parse_warnings_empty_input() {
        assert!(parse_warnings("").is_empty());
    }

    #[test]
    fn parse_warnings_file_tracking() {
        let raw = "(main.tex\n(chapter.tex\nUnderfull \\hbox (badness 1000) in paragraph at lines 1--2\n)\nUnderfull \\hbox (badness 2000) in paragraph at lines 3--4\n)";
        let warnings = parse_warnings(raw);
        assert_eq!(warnings.len(), 2);
        assert_eq!(warnings[0].file, "chapter.tex");
        assert_eq!(warnings[1].file, "main.tex");
    }

    #[test]
    fn parse_warnings_badness_variant_ignored_when_not_badness() {
        let raw = "Underfull \\hbox (2.0pt too wide) in paragraph at lines 5--6";
        let warnings = parse_warnings(raw);
        assert!(warnings.is_empty());
    }

    #[test]
    fn extract_line_from_markers() {
        assert_eq!(extract_line("in paragraph at lines 41--42"), 41);
        assert_eq!(extract_line("on input line 7."), 7);
        assert_eq!(extract_line("no marker here"), 0);
    }

    #[test]
    fn format_warnings_summary_groups_by_file() {
        let warnings = vec![
            CompileWarning {
                file: "main.tex".into(),
                line: 58,
                severity: Severity::Warning,
                kind: "underfull hbox",
                message: "Underfull \\hbox (badness 1856)".into(),
                width_pt: None,
            },
            CompileWarning {
                file: "main.tex".into(),
                line: 90,
                severity: Severity::Warning,
                kind: "underfull hbox",
                message: "Underfull \\hbox (badness 2000)".into(),
                width_pt: None,
            },
            CompileWarning {
                file: "skills.tex".into(),
                line: 12,
                severity: Severity::Warning,
                kind: "package warning",
                message: "Package hyperref Warning: ...".into(),
                width_pt: None,
            },
        ];
        let out = format_warnings(&warnings, false);
        assert!(out.starts_with("WARNINGS (3)\n"));
        assert!(out.contains("  main.tex: 2 underfull hbox"));
        assert!(out.contains("  skills.tex: 1 package warning"));
    }

    #[test]
    fn format_warnings_verbose_lists_every_occurrence() {
        let warnings = vec![CompileWarning {
            file: "main.tex".into(),
            line: 58,
            severity: Severity::Warning,
            kind: "underfull hbox",
            message: "Underfull \\hbox (badness 1856) in paragraph at lines 58--59".into(),
            width_pt: None,
        }];
        let out = format_warnings(&warnings, true);
        assert!(out.contains("WARNING [main.tex:58] underfull hbox:"));
        assert!(out.contains("badness 1856"));
    }

    #[test]
    fn format_warnings_empty_is_empty() {
        assert!(format_warnings(&[], false).is_empty());
        assert!(format_warnings(&[], true).is_empty());
    }

    /// A warning with no known line (`line: 0`, e.g. an engine-wide notice)
    /// shows no line list in the summary — `0` is not a source line.
    #[test]
    fn format_warnings_summary_hides_the_zero_line_sentinel() {
        let warnings = vec![CompileWarning {
            file: "main.tex".into(),
            line: 0,
            severity: Severity::Warning,
            kind: "engine warning",
            message: "something engine-wide happened".into(),
            width_pt: None,
        }];
        let out = format_warnings(&warnings, false);
        assert_eq!(out, "WARNINGS (1)\n  main.tex: 1 engine warning\n");
    }

    #[test]
    fn parse_warnings_tectonic_prefixed_overfull() {
        let raw =
            "warning: main.tex:8: Overfull \\hbox (12.0pt too wide) in paragraph at lines 7--8";
        let warnings = parse_warnings(raw);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].file, "main.tex");
        assert_eq!(warnings[0].line, 8);
        assert_eq!(warnings[0].kind, "overfull hbox");
        assert!(warnings[0].message.contains("Overfull"));
        assert_eq!(warnings[0].width_pt, Some(12.0));
    }

    #[test]
    fn parse_warnings_tectonic_prefix_without_location_falls_through() {
        // Tectonic's own summary line carries no file:line — it must not
        // become a phantom warning.
        let raw = "warning: warnings were issued by the TeX engine.";
        assert!(parse_warnings(raw).is_empty());
    }

    #[test]
    fn line_map_remaps_build_lines_and_extensionless_files() {
        let mut map = LineMap::default();
        map.file_mut("body.tex").extend([1, 1, 4]);
        // Tectonic prints `\input` targets without the extension.
        assert_eq!(map.get("body", 3), Some(("body.tex", 4)));
        assert_eq!(map.get("./body.tex", 1), Some(("body.tex", 1)));
        assert_eq!(map.get("main.tex", 1), None);
    }

    #[test]
    fn summary_reports_source_lines_and_verbose_prints_main_tex_line() {
        let warnings = vec![
            CompileWarning {
                file: "main.tex".into(),
                line: 12,
                severity: Severity::Warning,
                kind: "overfull hbox",
                message: "Overfull \\hbox (12.0pt too wide)".into(),
                width_pt: None,
            },
            CompileWarning {
                file: "main.tex".into(),
                line: 12,
                severity: Severity::Warning,
                kind: "overfull hbox",
                message: "Overfull \\hbox (12.0pt too wide)".into(),
                width_pt: None,
            },
            CompileWarning {
                file: "main.tex".into(),
                line: 19,
                severity: Severity::Warning,
                kind: "overfull hbox",
                message: "Overfull \\hbox (9.0pt too wide)".into(),
                width_pt: None,
            },
        ];
        let out = format_warnings(&warnings, false);
        assert!(
            out.contains("main.tex: 3 overfull hbox (lines 12, 19)"),
            "{out}"
        );
        let verbose = format_warnings(&warnings, true);
        assert!(verbose.contains("[main.tex:12]"), "{verbose}");
        assert!(verbose.contains("[main.tex:19]"), "{verbose}");
    }

    /// An overfull line inside a rewritten block is reported as
    /// `main.tex:<source line>`, not as the build copy's shifted line.
    /// Skips (never fails) without Tectonic.
    #[test]
    fn overfull_inside_a_block_is_reported_as_main_tex_line() {
        // Spawns tectonic: the child inherits the process env, so hold
        // ENV_LOCK or a concurrent HOME swap gives it a cold bundle cache.
        let _env = crate::test_sync::ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if locate_tectonic().is_none() {
            eprintln!("skipping: tectonic not available in environment");
            return;
        }
        let _tectonic = crate::test_support::tectonic_lock();
        let dir = tempfile::tempdir().unwrap();
        let long = "x".repeat(150);
        let main = format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\
             \\begin{{code}}\nshort\n{long}\n\\end{{code}}\n\\end{{document}}\n"
        );
        std::fs::write(dir.path().join("main.tex"), &main).unwrap();
        // Source line 5 holds the long code line.
        let map = crate::highlight::process(
            dir.path(),
            dir.path(),
            "main.tex",
            crate::highlight::Settings::default(),
        )
        .unwrap();
        let (warnings, _raw) = compile(dir.path(), "main.tex", false, None, &map).unwrap();
        let overfull: Vec<_> = warnings
            .iter()
            .filter(|w| w.kind == "overfull hbox")
            .collect();
        assert!(
            !overfull.is_empty(),
            "expected a TeX overfull, got {warnings:?}"
        );
        assert!(
            overfull.iter().all(|w| w.file == "main.tex"),
            "{overfull:?}"
        );
        assert!(
            overfull.iter().any(|w| w.line == 5),
            "the long line is source line 5: {overfull:?}"
        );
    }

    /// [`remap_location`] moves mapped locations and leaves everything
    /// else — untouched files, out-of-range lines — exactly as reported.
    #[test]
    fn remap_location_moves_known_files_and_leaves_the_rest() {
        let mut map = LineMap::default();
        map.file_mut("main.tex").extend([1, 2, 9]);

        let mut file = "main.tex".to_string();
        let mut line = 3;
        remap_location(&mut file, &mut line, &map);
        assert_eq!((file.as_str(), line), ("main.tex", 9));

        let mut file = "other.tex".to_string();
        let mut line = 3;
        remap_location(&mut file, &mut line, &map);
        assert_eq!((file.as_str(), line), ("other.tex", 3));

        let mut file = String::new();
        let mut line = 0;
        remap_location(&mut file, &mut line, &LineMap::default());
        assert_eq!((file.as_str(), line), ("", 0));
    }

    #[test]
    fn remap_warnings_moves_mapped_files_and_skips_empty_maps() {
        let mut map = LineMap::default();
        map.file_mut("main.tex").extend([1, 2, 9]);
        let mut warnings = vec![
            CompileWarning {
                file: "main.tex".into(),
                line: 3,
                severity: Severity::Warning,
                kind: "overfull hbox",
                message: "Overfull".into(),
                width_pt: None,
            },
            CompileWarning {
                file: "other.tex".into(),
                line: 3,
                severity: Severity::Warning,
                kind: "overfull hbox",
                message: "Overfull".into(),
                width_pt: None,
            },
        ];
        remap_warnings(&mut warnings, &map);
        assert_eq!(warnings[0].line, 9);
        assert_eq!(warnings[1].line, 3);

        let mut warnings = vec![CompileWarning {
            file: "main.tex".into(),
            line: 3,
            severity: Severity::Warning,
            kind: "overfull hbox",
            message: "Overfull".into(),
            width_pt: None,
        }];
        remap_warnings(&mut warnings, &LineMap::default());
        assert_eq!(warnings[0].line, 3);
    }

    #[test]
    fn remap_errors_moves_mapped_files_and_skips_empty_maps() {
        let mut map = LineMap::default();
        map.file_mut("main.tex").extend([1, 2, 9]);
        let mut errors = vec![
            CompileError {
                file: "main.tex".into(),
                line: 3,
                message: "boom".into(),
            },
            CompileError {
                file: "other.tex".into(),
                line: 3,
                message: "boom".into(),
            },
        ];
        remap_errors(&mut errors, &map);
        assert_eq!(errors[0].line, 9);
        assert_eq!(errors[1].line, 3);

        let mut errors = vec![CompileError {
            file: "main.tex".into(),
            line: 3,
            message: "boom".into(),
        }];
        remap_errors(&mut errors, &LineMap::default());
        assert_eq!(errors[0].line, 3);
    }

    /// An engine error after a rewritten block is reported at the source
    /// line, not the build copy's shifted line (the rewrite and the
    /// injected preamble both move it). Skips without Tectonic.
    #[test]
    fn error_after_a_block_is_reported_as_the_source_line() {
        // Spawns tectonic: the child inherits the process env, so hold
        // ENV_LOCK or a concurrent HOME swap gives it a cold bundle cache.
        let _env = crate::test_sync::ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if locate_tectonic().is_none() {
            eprintln!("skipping: tectonic not available in environment");
            return;
        }
        let _tectonic = crate::test_support::tectonic_lock();
        let dir = tempfile::tempdir().unwrap();
        let main = "\\documentclass{article}\n\\begin{document}\n\
                    \\begin{code}\nshort\n\\end{code}\nProse.\n\\undefinedcommand\n\\end{document}\n";
        std::fs::write(dir.path().join("main.tex"), main).unwrap();
        // Source line 7 holds the undefined command.
        let map = crate::highlight::process(
            dir.path(),
            dir.path(),
            "main.tex",
            crate::highlight::Settings::default(),
        )
        .unwrap();
        let err = compile(dir.path(), "main.tex", false, None, &map).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("ERROR [main.tex:7]"),
            "the error must point at source line 7: {msg}"
        );
        assert!(!msg.contains("ERROR [main.tex:21]"), "{msg}");
    }

    #[test]
    fn download_url_uses_pinned_version_for_all_targets() {
        for target in [
            "x86_64-unknown-linux-musl",
            "aarch64-unknown-linux-musl",
            "x86_64-apple-darwin",
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
        ] {
            let url = tectonic_download_url(target);
            assert!(url.contains(TECTONIC_VERSION), "{target}: {url}");
            assert!(
                url.contains(&format!("tectonic-{TECTONIC_VERSION}-{target}")),
                "{target}: {url}"
            );
            assert!(!url.contains("0.15.0"), "{target}: {url}");
        }
    }

    /// A Tectonic run failed for want of a network fetch when its message
    /// names the bundle/package or the failed download itself.
    fn fetch_failed(msg: &str) -> bool {
        [
            "failed to download",
            "failed to retrieve",
            "timed out",
            "Could not resolve",
            "Temporary failure",
            "Connection refused",
            "connection failed",
            "certificate",
        ]
        .iter()
        .any(|fragment| msg.contains(fragment))
    }

    /// The document of tectonic#1412 plus a label/ref and a one-entry
    /// bibliography, built through `compile`: one process per pass must
    /// measure the bold 12pt box right (`8.184pt`, not `37.044pt`),
    /// resolve the reference and the citation, and leave no `??` in the
    /// PDF text. Skips without Tectonic, and when `ebgaramond` cannot be
    /// fetched.
    #[test]
    fn per_pass_build_measures_glyph_boxes_and_resolves_references() {
        // Spawns tectonic: the child inherits the process env, so hold
        // ENV_LOCK or a concurrent HOME swap gives it a cold bundle cache.
        let _env = crate::test_sync::ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if locate_tectonic().is_none() {
            eprintln!("skipping: tectonic not available in environment");
            return;
        }
        let _tectonic = crate::test_support::tectonic_lock();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("main.tex"),
            "\\documentclass[a4paper,12pt]{report}\n\
             \\usepackage[T1]{fontenc}\n\
             \\usepackage[lining]{ebgaramond}\n\
             \\begin{document}\n\
             \\tableofcontents\n\
             \\setbox1\\hbox{{\\fontsize{54}{54}\\selectfont A}}\
             \\typeout{REG54-A ht=\\the\\ht1}\n\
             \\setbox1\\hbox{{\\fontsize{30}{34}\\selectfont\\bfseries A}}\
             \\typeout{BOLD30-A ht=\\the\\ht1}\n\
             \\chapter{Uno}\\label{ch:uno}\n\
             \\setbox0\\hbox{\\textbf{Arquitectura}}\
             \\typeout{BOLD12 ht=\\the\\ht0}\n\
             See chapter~\\ref{ch:uno} and \\cite{k}.\n\
             \\bibliographystyle{plain}\n\
             \\bibliography{refs}\n\
             \\end{document}\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("refs.bib"),
            "@book{k,\n  author = {A. Uthor},\n  title = {A Book},\n  publisher = {P},\n  year = {2000}\n}\n",
        )
        .unwrap();
        let (_warnings, raw) = match compile(
            dir.path(),
            "main.tex",
            false,
            None,
            &crate::highlight::LineMap::default(),
        ) {
            Ok(ok) => ok,
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("ebgaramond") || fetch_failed(&msg) {
                    eprintln!("skipping: the ebgaramond package cannot be fetched");
                    return;
                }
                panic!("compile failed: {msg}");
            }
        };
        let log = std::fs::read_to_string(dir.path().join("main.log")).unwrap();
        assert!(
            log.contains("BOLD12 ht=8.184pt"),
            "one process per pass must measure the bold box right: {log}"
        );
        assert!(
            !raw.contains("??"),
            "no pass may leave references unresolved: {raw}"
        );
        let pdf = dir.path().join("main.pdf");
        assert!(pdf.exists(), "the final pass must write the PDF");
        let text = crate::pdftext::extract_text(&pdf).unwrap();
        assert!(!text.contains("??"), "references must resolve: {text}");
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("chapter 1") && flat.contains("Uthor"),
            "the reference and the citation must resolve: {flat}"
        );
    }

    /// Every auxiliary-file extension that must never land beside the
    /// user's sources after a build through the real pipeline.
    fn stray_aux_files(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut stray = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stray.extend(stray_aux_files(&path));
            } else if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| matches!(ext, "aux" | "toc" | "bbl" | "xdv" | "log"))
            {
                stray.push(path);
            }
        }
        stray
    }

    /// A successful build of a temp project leaves no `.aux`, `.toc`,
    /// `.bbl`, `.xdv` or `.log` file in the project directory: they live
    /// in the temp build directory. The log goes to a temp path too, so
    /// even the kept engine log cannot pollute the project. Skips without
    /// Tectonic.
    #[test]
    fn successful_build_keeps_aux_files_out_of_the_project() {
        // Spawns tectonic: the child inherits the process env, so hold
        // ENV_LOCK or a concurrent HOME swap gives it a cold bundle cache.
        let _env = crate::test_sync::ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if locate_tectonic().is_none() {
            eprintln!("skipping: tectonic not available in environment");
            return;
        }
        let _tectonic = crate::test_support::tectonic_lock();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("main.tex"),
            "\\documentclass{article}\n\
             \\begin{document}\n\
             \\tableofcontents\n\
             \\section{Hello}\\label{sec:hello}\n\
             See section~\\ref{sec:hello}.\n\
             \\end{document}\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("project.toml"),
            "[document]\ntitle = \"Auxfree\"\nauthor = \"A\"\ntemplate = \"general\"\n\n\
             [build]\nentry = \"main.tex\"\n",
        )
        .unwrap();
        let project = crate::domain::project::Project {
            root: dir.path().to_path_buf(),
            config: crate::domain::project::ProjectConfig {
                document: crate::domain::project::DocumentConfig {
                    title: "Auxfree".to_string(),
                    author: "A".to_string(),
                    template: "general".to_string(),
                },
                build: crate::domain::project::BuildConfig {
                    entry: "main.tex".to_string(),
                    bibliography: None,
                    reproducible: None,
                },
                diagrams: None,
                highlight: None,
            },
        };
        let build_dir = tempfile::tempdir().unwrap();
        let log_dir = tempfile::tempdir().unwrap();
        let log_path = log_dir.path().join("engine.log");
        let (pdf_src, _warnings, _raw) = crate::commands::build::compile_project(
            &project,
            build_dir.path(),
            false,
            None,
            &log_path,
        )
        .unwrap();
        assert!(pdf_src.exists(), "the engine must still write its PDF");
        let stray = stray_aux_files(dir.path());
        assert!(stray.is_empty(), "nothing auxiliary may stay: {stray:?}");
    }

    /// With `LETRIA_SINGLE_PROCESS` set, `compile` builds through the
    /// old single call and never takes the fallback branch, so no
    /// fallback warning is produced. Skips without Tectonic.
    #[test]
    fn single_process_env_builds_through_the_old_call() {
        let _env = crate::test_sync::ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _guard = crate::test_sync::EnvGuard::capture(&[
            "LETRIA_SINGLE_PROCESS",
            "TEXFORGE_SINGLE_PROCESS",
        ]);
        std::env::set_var("LETRIA_SINGLE_PROCESS", "1");
        if locate_tectonic().is_none() {
            eprintln!("skipping: tectonic not available in environment");
            return;
        }
        let _tectonic = crate::test_support::tectonic_lock();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("main.tex"),
            "\\documentclass{article}\n\\begin{document}\nSingle process.\n\\end{document}\n",
        )
        .unwrap();
        let (_warnings, _raw) = compile(
            dir.path(),
            "main.tex",
            false,
            None,
            &crate::highlight::LineMap::default(),
        )
        .unwrap();
        assert!(dir.path().join("main.pdf").exists());
    }
}
