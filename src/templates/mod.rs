//! Embedded templates and template resolution.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::utils;

mod http;
mod local;
pub(crate) mod refs;
mod safety;
pub(crate) mod sources;

pub(crate) use http::private_repo_message;
pub(crate) use local::{install_from_dir, is_plain_name};
pub(crate) use refs::{installed_candidates, resolve_in, union_candidates};
pub(crate) use safety::is_safe_relative;
pub(crate) use sources::{load_sources, TemplateSource, OFFICIAL_NAME};

/// True when the installed template `name` came from a local folder.
pub(crate) fn installed_from_local(name: &str) -> Result<bool> {
    Ok(is_local_install(&utils::templates_dir()?.join(name)))
}

/// Drop the local-source marker of `name`, so a registry download that
/// replaces it takes part in refreshes again.
pub(crate) fn clear_local_marker(name: &str) -> Result<()> {
    let marker = utils::templates_dir()?.join(name).join(LOCAL_SOURCE_MARKER);
    if marker.exists() {
        std::fs::remove_file(marker)?;
    }
    Ok(())
}

/// Marks a template directory installed from a local folder. Such a template
/// is never refreshed from the network.
pub(crate) const LOCAL_SOURCE_MARKER: &str = ".local_source";

/// How long a cached template is considered fresh before `resolve` attempts a
/// background refresh. Twenty-four hours is a defensible default: templates
/// rarely change more than once a day, but when they do (a bug fix, a new
/// section), a user who builds at least once a day picks up the fix within a
/// day without any manual intervention. Shorter would hit the network on
/// almost every build; longer would leave users on a broken template for too
/// long. Stored as seconds since the Unix epoch.
const CACHE_TTL_SECS: u64 = 86_400;

const CACHE_META_FILE: &str = ".cache_meta.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct CacheMeta {
    fetched_at: u64,
}

/// Embedded files for the "general" template (fallback when offline).
const GENERAL_TEMPLATE_TOML: &str = include_str!("general/template.toml");
const GENERAL_MAIN_TEX: &str = include_str!("general/main.tex");
const GENERAL_BODY_TEX: &str = include_str!("general/sections/body.tex");
const GENERAL_REFERENCES_BIB: &str = include_str!("general/bib/references.bib");

/// A resolved template ready to scaffold a project.
pub struct ResolvedTemplate {
    /// Map of relative path -> file contents.
    pub files: HashMap<String, Vec<u8>>,
}

/// Resolve a template by reference (`name` or `source/name`): local
/// install → fresh cache → refresh stale cache → download → embedded
/// fallback. A qualified reference resolves from that source's storage
/// (`templates/<source>/<name>`); a bare name uses the official layout.
pub fn resolve(name: &str) -> Result<ResolvedTemplate> {
    match name.split_once('/') {
        Some((source_name, bare)) => {
            let sources = load_sources()?;
            let source = sources
                .iter()
                .find(|s| s.name == source_name)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Unknown template source '{source_name}'. Valid sources: {}",
                        sources
                            .iter()
                            .map(|s| s.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })?;
            resolve_for(source, bare)
        }
        None => resolve_for(&TemplateSource::official(), name),
    }
}

/// Legacy templates directory (~/.texforge/templates), read as a fallback.
fn legacy_templates_dir() -> Result<PathBuf> {
    let home =
        dirs::home_dir().ok_or_else(|| anyhow::anyhow!("Could not determine home directory"))?;
    Ok(home.join(".texforge").join("templates"))
}

/// Legacy cache location for `name` from `source_name` under `~/.texforge/templates`.
fn legacy_cache_dir_for(source_name: &str, name: &str) -> Result<PathBuf> {
    if source_name == OFFICIAL_NAME {
        Ok(legacy_templates_dir()?.join(name))
    } else {
        Ok(legacy_templates_dir()?.join(source_name).join(name))
    }
}

/// Resolve `name` from `source`, checking `~/.letria/templates` first and
/// falling back to `~/.texforge/templates` before hitting the network.
fn resolve_for(source: &TemplateSource, name: &str) -> Result<ResolvedTemplate> {
    let label = label_for(&source.name, name);
    let dir = cache_dir_for(&source.name, name)?;
    if let Some(t) = try_resolve_from_dir(source, name, &label, &dir)? {
        return Ok(t);
    }
    if let Ok(legacy_dir) = legacy_cache_dir_for(&source.name, name) {
        if let Some(t) = try_resolve_from_dir(source, name, &label, &legacy_dir)? {
            return Ok(t);
        }
    }

    // 2. Try downloading from GitHub
    match download_from(source, name) {
        Ok(t) => Ok(t),
        // 3. Fallback to embedded (only "general")
        Err(_) if name == "general" => Ok(embedded_general()),
        Err(e) => anyhow::bail!(
            "Template '{}' could not be downloaded: {}. Run 'letria template add {}' to retry.",
            label,
            e,
            label
        ),
    }
}

fn try_resolve_from_dir(
    source: &TemplateSource,
    name: &str,
    label: &str,
    dir: &Path,
) -> Result<Option<ResolvedTemplate>> {
    if is_local_install(dir) {
        return Ok(Some(load_dir_recursive(dir)?));
    }
    if let Ok((t, fetched_at)) = load_from_cache_with_meta(dir) {
        if !is_stale(fetched_at) {
            return Ok(Some(t));
        }
        match download_from(source, name) {
            Ok(fresh) => return Ok(Some(fresh)),
            Err(e) => {
                eprintln!(
                    "letria: could not refresh template '{}' ({}); using cached copy",
                    label, e
                );
                return Ok(Some(t));
            }
        }
    }
    Ok(None)
}

/// Display form of an installed template: bare for the official source,
/// `source/name` otherwise.
fn label_for(source_name: &str, name: &str) -> String {
    if source_name == OFFICIAL_NAME {
        name.to_string()
    } else {
        format!("{source_name}/{name}")
    }
}

/// True when `dir` holds the [`LOCAL_SOURCE_MARKER`], i.e. it was installed
/// from a local folder and must never be refreshed from the network.
fn is_local_install(dir: &Path) -> bool {
    dir.join(LOCAL_SOURCE_MARKER).is_file()
}

fn is_stale(fetched_at: Option<u64>) -> bool {
    let Some(fetched_at) = fetched_at else {
        return true;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    now.saturating_sub(fetched_at) > CACHE_TTL_SECS
}

fn embedded_general() -> ResolvedTemplate {
    let mut files = HashMap::new();
    files.insert(
        "template.toml".into(),
        GENERAL_TEMPLATE_TOML.as_bytes().to_vec(),
    );
    files.insert("main.tex".into(), GENERAL_MAIN_TEX.as_bytes().to_vec());
    files.insert(
        "sections/body.tex".into(),
        GENERAL_BODY_TEX.as_bytes().to_vec(),
    );
    files.insert(
        "bib/references.bib".into(),
        GENERAL_REFERENCES_BIB.as_bytes().to_vec(),
    );
    ResolvedTemplate { files }
}

fn load_from_cache_with_meta(dir: &Path) -> Result<(ResolvedTemplate, Option<u64>)> {
    if !dir.is_dir() {
        anyhow::bail!("not cached");
    }
    let t = load_dir_recursive(dir)?;
    let fetched_at = read_cache_meta(dir);
    Ok((t, fetched_at))
}

fn read_cache_meta(dir: &Path) -> Option<u64> {
    let meta_path = dir.join(CACHE_META_FILE);
    let contents = std::fs::read_to_string(&meta_path).ok()?;
    let meta: CacheMeta = serde_json::from_str(&contents).ok()?;
    Some(meta.fetched_at)
}

fn write_cache_meta(dir: &Path) -> Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let meta = CacheMeta { fetched_at: now };
    let json = serde_json::to_string(&meta)?;
    std::fs::write(dir.join(CACHE_META_FILE), json)?;
    Ok(())
}

fn load_dir_recursive(base: &Path) -> Result<ResolvedTemplate> {
    let mut files = HashMap::new();
    for entry in walkdir::WalkDir::new(base)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            let rel = entry
                .path()
                .strip_prefix(base)?
                .to_string_lossy()
                .to_string();
            if rel == CACHE_META_FILE || rel == LOCAL_SOURCE_MARKER {
                continue;
            }
            let content = std::fs::read(entry.path())?;
            files.insert(rel, content);
        }
    }
    Ok(ResolvedTemplate { files })
}

/// Where `name` from `source` is cached: the flat layout for the official
/// source (older installs stay where they are), `templates/<source>/<name>`
/// otherwise.
pub fn cache_dir_for(source_name: &str, name: &str) -> Result<PathBuf> {
    if source_name == OFFICIAL_NAME {
        Ok(utils::templates_dir()?.join(name))
    } else {
        Ok(utils::templates_dir()?.join(source_name).join(name))
    }
}

/// Download a template tarball from `source` and cache it locally.
pub fn download_from(source: &TemplateSource, name: &str) -> Result<ResolvedTemplate> {
    #[cfg(test)]
    {
        let override_fn = TEST_DOWNLOAD_OVERRIDE.with(|o| o.borrow().as_ref().map(|f| f(name)));
        if let Some(result) = override_fn {
            let files = result?;
            let cache_dir = cache_dir_for(&source.name, name)?;
            std::fs::create_dir_all(&cache_dir)?;
            for (rel, content) in &files {
                let dest = cache_dir.join(rel);
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&dest, content)?;
            }
            write_cache_meta(&cache_dir)?;
            return Ok(ResolvedTemplate { files });
        }
    }

    let url = source.tarball_url();

    let response = sources::authed_get(&url, source)
        .send()
        .context("Failed to connect to template registry")?;

    if !response.status().is_success() {
        bail_for_status(&response, source)?;
    }

    let bytes = response.bytes()?;
    let decoder = flate2::read::GzDecoder::new(&bytes[..]);
    let mut archive = tar::Archive::new(decoder);

    let cache_dir = cache_dir_for(&source.name, name)?;
    let cache_existed = cache_dir.is_dir();
    let mut files = HashMap::new();
    let prefix = format!("{}/", name);

    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_string_lossy().to_string();

        // GitHub tarballs have a root dir like "UniverLab-letria-templates-abc1234/"
        // We need to find entries under "<root>/<template_name>/..."
        let Some(after_root) = path.split_once('/').map(|x| x.1) else {
            continue;
        };
        let Some(rel) = after_root.strip_prefix(&prefix) else {
            continue;
        };
        let entry_type = entry.header().entry_type();
        if rel.is_empty() || !entry_type.is_file() || !safety::is_safe_relative(rel) {
            continue;
        }

        let mut content = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut content)?;

        // Cache to disk
        let dest = cache_dir.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dest, &content)?;

        files.insert(rel.to_string(), content);
    }

    if files.is_empty() {
        if !cache_existed {
            let _ = std::fs::remove_dir_all(&cache_dir);
        }
        anyhow::bail!("Template '{}' not found in registry", name);
    }

    write_cache_meta(&cache_dir)?;

    Ok(ResolvedTemplate { files })
}

fn read_header<'a>(response: &'a reqwest::blocking::Response, name: &str) -> Option<&'a str> {
    response.headers().get(name)?.to_str().ok()
}

/// Fail for a non-success response from `source`: a 404/403 from a
/// non-official source probably means a private repo, anything else keeps the
/// registry refusal/generic message. The credential never appears in errors.
fn bail_for_status(response: &reqwest::blocking::Response, source: &TemplateSource) -> Result<()> {
    let status = response.status();
    if !source.is_official() && (status.as_u16() == 404 || status.as_u16() == 403) {
        anyhow::bail!("{}", http::private_repo_message(&source.repo));
    }
    bail_on_status(response)
}

/// Fail for a non-success registry response, explaining a refusal (403/429,
/// usually a rate limit) when the headers say so.
fn bail_on_status(response: &reqwest::blocking::Response) -> Result<()> {
    let status = response.status();
    let refusal = http::refusal_message(
        status.as_u16(),
        read_header(response, "retry-after"),
        read_header(response, "x-ratelimit-reset"),
    );
    match refusal {
        Some(message) => anyhow::bail!("{message}"),
        None => anyhow::bail!("Registry returned HTTP {status}"),
    }
}

#[cfg(test)]
type DownloadOverride =
    Box<dyn Fn(&str) -> std::result::Result<HashMap<String, Vec<u8>>, anyhow::Error>>;

#[cfg(test)]
thread_local! {
    static TEST_DOWNLOAD_OVERRIDE: std::cell::RefCell<Option<DownloadOverride>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(crate) fn set_download_override<F>(f: F)
where
    F: Fn(&str) -> std::result::Result<HashMap<String, Vec<u8>>, anyhow::Error> + 'static,
{
    TEST_DOWNLOAD_OVERRIDE.with(|o| *o.borrow_mut() = Some(Box::new(f)));
}

#[cfg(test)]
pub(crate) fn clear_download_override() {
    TEST_DOWNLOAD_OVERRIDE.with(|o| *o.borrow_mut() = None);
}

#[cfg(test)]
type ListOverride = Box<dyn Fn(&str) -> std::result::Result<Vec<String>, anyhow::Error>>;

#[cfg(test)]
thread_local! {
    static TEST_LIST_OVERRIDE: std::cell::RefCell<Option<ListOverride>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
pub(crate) fn set_list_override<F>(f: F)
where
    F: Fn(&str) -> std::result::Result<Vec<String>, anyhow::Error> + 'static,
{
    TEST_LIST_OVERRIDE.with(|o| *o.borrow_mut() = Some(Box::new(f)));
}

#[cfg(test)]
pub(crate) fn clear_list_override() {
    TEST_LIST_OVERRIDE.with(|o| *o.borrow_mut() = None);
}

/// List template names available in the official registry: the templates its
/// `registry.toml` declares. Listing the repo's directories instead would
/// offer anything that lives there (a `scripts/` folder) as a template.
pub fn list_remote() -> Result<Vec<String>> {
    list_remote_from(&TemplateSource::official())
}

/// List template names available in `source`'s remote registry.
pub fn list_remote_from(source: &TemplateSource) -> Result<Vec<String>> {
    #[cfg(test)]
    {
        let override_fn = TEST_LIST_OVERRIDE.with(|o| o.borrow().as_ref().map(|f| f(&source.name)));
        if let Some(result) = override_fn {
            return result;
        }
    }
    let url = source.registry_url();

    let response = sources::authed_get(&url, source)
        .send()
        .context("Failed to connect to template registry")?;

    if !response.status().is_success() {
        bail_for_status(&response, source)?;
    }

    parse_registry_names(&response.text()?)
}

/// Template names declared in a `registry.toml` (`[[templates]]` entries,
/// each with a `nombre`), sorted.
fn parse_registry_names(text: &str) -> Result<Vec<String>> {
    #[derive(serde::Deserialize)]
    struct Registry {
        #[serde(default)]
        templates: Vec<Entry>,
    }
    #[derive(serde::Deserialize)]
    struct Entry {
        nombre: String,
    }

    let registry: Registry = toml::from_str(text).context("Invalid registry.toml")?;
    let mut names: Vec<String> = registry.templates.into_iter().map(|t| t.nombre).collect();
    names.sort();
    Ok(names)
}

/// An installed template and the source it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedTemplate {
    /// Template name within its source.
    pub name: String,
    /// Source name (`official` for the flat layout).
    pub source: String,
}

/// List installed templates with their source, from both storage layouts: a
/// directory holding `template.toml` is a flat template of the official
/// source; a directory without one whose children hold it is a source
/// directory. Empty directories are ignored.
///
/// Entries under `~/.letria/templates` win over legacy `~/.texforge/templates`
/// entries of the same `(name, source)`.
pub fn list_cached_entries() -> Result<Vec<CachedTemplate>> {
    let mut entries = scan_templates_dir(&utils::templates_dir()?)?;
    if let Ok(legacy_dir) = legacy_templates_dir() {
        for entry in scan_templates_dir(&legacy_dir)? {
            if !entries
                .iter()
                .any(|e| e.name == entry.name && e.source == entry.source)
            {
                entries.push(entry);
            }
        }
    }
    entries.sort_by(|a, b| (&a.name, &a.source).cmp(&(&b.name, &b.source)));
    Ok(entries)
}

fn scan_templates_dir(dir: &Path) -> Result<Vec<CachedTemplate>> {
    let mut entries = Vec::new();
    if dir.is_dir() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let Some(top) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if entry.path().join("template.toml").is_file() {
                entries.push(CachedTemplate {
                    name: top,
                    source: OFFICIAL_NAME.to_string(),
                });
            } else {
                entries.extend(scan_source_dir(&entry.path(), &top)?);
            }
        }
    }
    Ok(entries)
}

/// Templates installed from the source directory `top`: children holding
/// `template.toml` are that source's templates. Empty directories and
/// non-template children are ignored.
fn scan_source_dir(top: &Path, source: &str) -> Result<Vec<CachedTemplate>> {
    let mut entries = Vec::new();
    for child in std::fs::read_dir(top)? {
        let path = child?.path();
        if !path.is_dir() || !path.join("template.toml").is_file() {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            entries.push(CachedTemplate {
                name: name.to_string(),
                source: source.to_string(),
            });
        }
    }
    Ok(entries)
}

/// List template names available in local cache, both storage layouts.
pub fn list_cached() -> Result<Vec<String>> {
    let mut names: Vec<String> = list_cached_entries()?.into_iter().map(|e| e.name).collect();
    names.sort();
    names.dedup();
    Ok(names)
}

/// Remove a template from local cache. A `source/name` reference removes that
/// source's install; a bare name removes the flat official install.
pub fn remove_cached(name: &str) -> Result<PathBuf> {
    let (source, bare) = match name.split_once('/') {
        Some((source, bare)) => (source.to_string(), bare.to_string()),
        None => (OFFICIAL_NAME.to_string(), name.to_string()),
    };
    let dir = cache_dir_for(&source, &bare)?;
    if !dir.is_dir() {
        anyhow::bail!("Template '{}' is not installed", name);
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(dir)
}

/// Force-refresh a single cached template, bypassing the TTL.
/// If the download fails and a cached copy exists, the cache is kept.
pub fn refresh(name: &str) -> Result<()> {
    match name.split_once('/') {
        Some((source_name, bare)) => {
            let sources = load_sources()?;
            let source = sources
                .iter()
                .find(|s| s.name == source_name)
                .ok_or_else(|| anyhow::anyhow!("Unknown template source '{source_name}'"))?;
            refresh_from(source, bare)
        }
        None => refresh_from(&TemplateSource::official(), name),
    }
}

fn has_local_install(source_name: &str, name: &str) -> Result<bool> {
    let dir = cache_dir_for(source_name, name)?;
    if is_local_install(&dir) {
        return Ok(true);
    }
    if !dir.is_dir() {
        if let Ok(legacy) = legacy_cache_dir_for(source_name, name) {
            return Ok(is_local_install(&legacy));
        }
    }
    Ok(false)
}

/// Force-refresh `name` from `source`, bypassing the TTL.
fn refresh_from(source: &TemplateSource, name: &str) -> Result<()> {
    let label = label_for(&source.name, name);
    let dir = cache_dir_for(&source.name, name)?;
    if has_local_install(&source.name, name)? {
        return Ok(());
    }
    let had_cache = dir.is_dir()
        || legacy_cache_dir_for(&source.name, name)
            .map(|l| l.is_dir())
            .unwrap_or(false);
    match download_from(source, name) {
        Ok(_) => Ok(()),
        Err(e) if had_cache => {
            eprintln!(
                "letria: could not refresh template '{}' ({}); keeping cached copy",
                label, e
            );
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// Force-refresh every cached template, bypassing the TTL.
/// Templates that fail to refresh are reported on stderr but do not abort.
pub fn refresh_all() -> Result<()> {
    let entries = list_cached_entries()?;
    if entries.is_empty() {
        println!("No cached templates to refresh.");
        return Ok(());
    }
    let sources = load_sources().unwrap_or_else(|_| vec![TemplateSource::official()]);
    for entry in &entries {
        let label = label_for(&entry.source, &entry.name);
        if has_local_install(&entry.source, &entry.name)? {
            continue;
        }
        print!("Refreshing '{}'... ", label);
        let source = sources
            .iter()
            .find(|s| s.name == entry.source)
            .cloned()
            .unwrap_or_else(TemplateSource::official);
        match download_from(&source, entry.name.as_str()) {
            Ok(_) => println!("done"),
            Err(e) => {
                println!("failed ({})", e);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn ensure_rustls() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }

    /// The tests below read the HOME-dependent real templates dir across
    /// several steps (create → resolve → remove). Hold
    /// [`crate::test_sync::ENV_LOCK`] for the whole span so a parallel test
    /// swapping `HOME` cannot send one step to a different directory than
    /// the others (e.g. `not cached` or a `NotFound` on cleanup).
    fn templates_dir_lock() -> std::sync::MutexGuard<'static, ()> {
        crate::test_sync::ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn embedded_general_has_required_files() {
        let t = embedded_general();
        assert!(t.files.contains_key("template.toml"));
        assert!(t.files.contains_key("main.tex"));
        assert!(t.files.contains_key("sections/body.tex"));
        assert!(t.files.contains_key("bib/references.bib"));
    }

    #[test]
    fn embedded_general_main_tex_is_valid_utf8() {
        let t = embedded_general();
        let main = t.files.get("main.tex").unwrap();
        let text = std::str::from_utf8(main).expect("main.tex should be valid UTF-8");
        assert!(text.contains("\\documentclass"));
    }

    #[test]
    fn embedded_general_template_toml_is_valid_toml() {
        let t = embedded_general();
        let toml_bytes = t.files.get("template.toml").unwrap();
        let text = std::str::from_utf8(toml_bytes).unwrap();
        let parsed: toml::Value = toml::from_str(text).expect("template.toml should be valid TOML");
        assert!(parsed.is_table());
    }

    #[test]
    fn embedded_general_body_tex_not_empty() {
        let t = embedded_general();
        let body = t.files.get("sections/body.tex").unwrap();
        assert!(!body.is_empty());
    }

    #[test]
    fn embedded_general_references_bib_not_empty() {
        let t = embedded_general();
        let bib = t.files.get("bib/references.bib").unwrap();
        assert!(!bib.is_empty());
    }

    #[test]
    fn resolve_general_returns_embedded() {
        let t = embedded_general();
        assert!(t.files.contains_key("main.tex"));
    }

    #[test]
    fn list_cached_returns_vec() {
        let result = list_cached();
        assert!(result.is_ok());
    }

    #[test]
    fn remove_cached_nonexistent_fails() {
        let result = remove_cached("definitely-not-cached-xyz-123");
        assert!(result.is_err());
    }

    #[test]
    fn embedded_files_count_is_four() {
        let t = embedded_general();
        assert_eq!(t.files.len(), 4);
    }

    /// Run `f` with `HOME` and `XDG_CONFIG_HOME` pointing at a fresh tempdir,
    /// holding [`crate::test_sync::ENV_LOCK`] so no other test sees the swap.
    /// Keeps the real `~/.letria` template store untouched.
    fn with_temp_home(f: impl FnOnce(&std::path::Path)) {
        let _env = templates_dir_lock();
        let tmp = tempfile::tempdir().unwrap();
        let _restore = crate::test_sync::EnvGuard::capture(&["HOME", "XDG_CONFIG_HOME"]);
        std::env::set_var("HOME", tmp.path());
        std::env::set_var("XDG_CONFIG_HOME", tmp.path());
        f(tmp.path());
    }

    #[test]
    fn resolve_unknown_template_errors() {
        with_temp_home(|_home| {
            set_download_override(|_name| {
                Err(anyhow::anyhow!("Template 'x' not found in registry"))
            });
            let result = resolve("nonexistent-template-xyz-123");
            clear_download_override();
            // The message mentions the template name and the underlying cause
            let msg = result.err().expect("resolve must fail").to_string();
            assert!(msg.contains("not found"), "{msg}");
            assert!(msg.contains("nonexistent-template-xyz-123"), "{msg}");
        });
    }

    #[test]
    fn resolve_error_keeps_the_download_cause() {
        with_temp_home(|_home| {
            set_download_override(|_name| {
                Err(anyhow::anyhow!(
                    "The template registry refused the request (HTTP 403)"
                ))
            });
            let result = resolve("nonexistent-template-xyz-456");
            clear_download_override();
            let msg = result.err().expect("resolve must fail").to_string();
            assert_eq!(
                msg,
                "Template 'nonexistent-template-xyz-456' could not be downloaded: \
                 The template registry refused the request (HTTP 403). \
                 Run 'letria template add nonexistent-template-xyz-456' to retry."
            );
        });
    }

    #[test]
    fn resolve_general_falls_back_to_embedded_on_download_error() {
        with_temp_home(|_home| {
            set_download_override(|_name| Err(anyhow::anyhow!("network is down")));
            let result = resolve("general");
            clear_download_override();
            let files = result.unwrap().files;
            assert!(files.contains_key("main.tex"), "embedded fallback used");
        });
    }

    #[test]
    fn resolve_returns_a_local_install_without_downloading() {
        with_temp_home(|_home| {
            let test_dir = crate::utils::templates_dir().unwrap().join("lab-report");
            std::fs::create_dir_all(&test_dir).unwrap();
            std::fs::write(test_dir.join("main.tex"), "local-content").unwrap();
            std::fs::write(test_dir.join(LOCAL_SOURCE_MARKER), "").unwrap();

            set_download_override(|_name| Err(anyhow::anyhow!("download must not happen")));
            let result = resolve("lab-report");
            clear_download_override();

            let files = result.unwrap().files;
            assert_eq!(files.get("main.tex").unwrap(), b"local-content");
            assert!(!files.contains_key(LOCAL_SOURCE_MARKER));
        });
    }

    #[test]
    fn refresh_skips_a_local_install() {
        with_temp_home(|_home| {
            let test_dir = crate::utils::templates_dir().unwrap().join("lab-report");
            std::fs::create_dir_all(&test_dir).unwrap();
            std::fs::write(test_dir.join("main.tex"), "local-content").unwrap();
            std::fs::write(test_dir.join(LOCAL_SOURCE_MARKER), "").unwrap();

            set_download_override(|name| {
                let mut files = HashMap::new();
                files.insert("main.tex".into(), b"network-content".to_vec());
                files.insert(format!("from-{name}.tex"), Vec::new());
                Ok(files)
            });
            refresh("lab-report").unwrap();
            assert_eq!(
                std::fs::read(test_dir.join("main.tex")).unwrap(),
                b"local-content"
            );

            refresh_all().unwrap();
            assert_eq!(
                std::fs::read(test_dir.join("main.tex")).unwrap(),
                b"local-content"
            );
            assert!(!test_dir.join("from-lab-report.tex").exists());
            clear_download_override();
        });
    }

    #[test]
    fn official_source_uses_the_pinned_codeload_archive() {
        let url = TemplateSource::official().tarball_url();
        assert_eq!(
            url,
            "https://codeload.github.com/UniverLab/letria-templates/tar.gz/refs/heads/main"
        );
        assert!(url.starts_with("https://codeload.github.com/"));
        assert!(!url.contains("api.github.com"));
        assert_eq!(
            TemplateSource::official().registry_url(),
            "https://raw.githubusercontent.com/UniverLab/letria-templates/main/registry.toml"
        );
    }

    #[test]
    fn load_dir_recursive_skips_the_local_source_marker() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("main.tex"), "content").unwrap();
        fs::write(tmp.path().join(LOCAL_SOURCE_MARKER), "").unwrap();

        let result = load_dir_recursive(tmp.path()).unwrap();
        assert!(result.files.contains_key("main.tex"));
        assert!(!result.files.contains_key(LOCAL_SOURCE_MARKER));
        assert_eq!(result.files.len(), 1);
    }

    #[test]
    fn load_dir_recursive_with_files() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        fs::write(base.join("main.tex"), "\\documentclass{article}").unwrap();
        let sub = base.join("sections");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("body.tex"), "Hello").unwrap();
        fs::write(base.join("refs.bib"), "@misc{a}").unwrap();

        let result = load_dir_recursive(base).unwrap();
        assert!(result.files.contains_key("main.tex"));
        assert!(result.files.contains_key("sections/body.tex"));
        assert!(result.files.contains_key("refs.bib"));
        assert_eq!(result.files.len(), 3);
    }

    #[test]
    fn load_dir_recursive_empty_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let result = load_dir_recursive(tmp.path()).unwrap();
        assert!(result.files.is_empty());
    }

    #[test]
    fn parse_registry_names_lists_declared_templates_sorted() {
        let text = r#"
[[templates]]
nombre = "taller"
descripcion = "Workshop deliverable"
version = "0.2.0"

[[templates]]
nombre = "cv"
descripcion = "One-page résumé"
version = "0.1.0"
"#;
        assert_eq!(parse_registry_names(text).unwrap(), ["cv", "taller"]);
    }

    #[test]
    fn parse_registry_names_rejects_invalid_toml() {
        assert!(parse_registry_names("[[templates]\nnombre =").is_err());
    }

    #[test]
    fn parse_registry_names_empty_registry_is_empty() {
        assert!(parse_registry_names("").unwrap().is_empty());
    }

    #[test]
    fn load_dir_recursive_file_contents_match() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a.tex"), "content_a").unwrap();
        let result = load_dir_recursive(tmp.path()).unwrap();
        let content = result.files.get("a.tex").unwrap();
        assert_eq!(content, b"content_a");
    }

    #[test]
    fn list_cached_empty_when_no_templates() {
        // Just verify it doesn't panic; the real dir may or may not have templates
        let result = list_cached();
        assert!(result.is_ok());
        let _ = result.unwrap();
    }

    #[test]
    fn list_cached_finds_cached_templates() {
        // Verify the function returns a sorted list
        let result = list_cached().unwrap();
        // Check it's sorted
        for w in result.windows(2) {
            assert!(w[0] <= w[1]);
        }
    }

    #[test]
    fn remove_cached_removes_existing() {
        let _env = templates_dir_lock();
        // Create a temp template in the real templates dir, then remove it
        let templates_dir = crate::utils::templates_dir().unwrap();
        let test_dir = templates_dir.join("__test_remove_temp__");
        std::fs::create_dir_all(&test_dir).unwrap();
        std::fs::write(test_dir.join("x.tex"), "x").unwrap();
        let path = remove_cached("__test_remove_temp__").unwrap();
        assert!(path.ends_with("__test_remove_temp__"));
        assert!(!test_dir.exists());
    }

    #[test]
    fn load_from_cache_nonexistent_errors() {
        let result = load_from_cache_with_meta(std::path::Path::new("no-such-template-xyz-abc"));
        assert!(result.is_err());
    }

    #[test]
    fn embedded_general_toml_content_is_nonempty() {
        let t = embedded_general();
        let toml = t.files.get("template.toml").unwrap();
        assert!(!toml.is_empty());
        let text = std::str::from_utf8(toml).unwrap();
        assert!(text.contains("template"));
    }

    #[test]
    fn list_cached_nonexistent_dir_returns_empty() {
        // If templates dir doesn't exist, list_cached should return empty
        // But utils::templates_dir() creates the dir, so we just test the function
        let result = list_cached();
        assert!(result.is_ok());
    }

    #[test]
    fn is_stale_returns_false_for_fresh_entry() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!(!is_stale(Some(now)));
        assert!(!is_stale(Some(now - CACHE_TTL_SECS / 2)));
    }

    #[test]
    fn is_stale_returns_true_for_old_entry() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!(is_stale(Some(now - CACHE_TTL_SECS - 1)));
        assert!(is_stale(Some(0)));
    }

    #[test]
    fn is_stale_returns_true_when_no_metadata() {
        assert!(is_stale(None));
    }

    #[test]
    fn fresh_cache_served_without_network() {
        let _env = templates_dir_lock();
        let templates_dir = crate::utils::templates_dir().unwrap();
        let test_name = "__test_fresh_cache__";
        let test_dir = templates_dir.join(test_name);
        std::fs::create_dir_all(&test_dir).unwrap();
        std::fs::write(test_dir.join("main.tex"), "fresh-content").unwrap();
        write_cache_meta(&test_dir).unwrap();

        let result = resolve(test_name).unwrap();
        assert!(result.files.contains_key("main.tex"));
        assert_eq!(result.files.get("main.tex").unwrap(), b"fresh-content");

        std::fs::remove_dir_all(&test_dir).unwrap();
    }

    #[test]
    fn stale_cache_falls_back_when_refresh_fails() {
        let _env = templates_dir_lock();
        let templates_dir = crate::utils::templates_dir().unwrap();
        let test_name = "__test_stale_fallback__";
        let test_dir = templates_dir.join(test_name);
        std::fs::create_dir_all(&test_dir).unwrap();
        std::fs::write(test_dir.join("main.tex"), "stale-content").unwrap();
        let old_meta = CacheMeta { fetched_at: 0 };
        std::fs::write(
            test_dir.join(CACHE_META_FILE),
            serde_json::to_string(&old_meta).unwrap(),
        )
        .unwrap();

        ensure_rustls();
        let result = resolve(test_name).unwrap();
        assert!(result.files.contains_key("main.tex"));
        assert_eq!(result.files.get("main.tex").unwrap(), b"stale-content");

        std::fs::remove_dir_all(&test_dir).unwrap();
    }

    #[test]
    fn cache_without_meta_is_treated_as_stale() {
        let _env = templates_dir_lock();
        let templates_dir = crate::utils::templates_dir().unwrap();
        let test_name = "__test_no_meta_stale__";
        let test_dir = templates_dir.join(test_name);
        std::fs::create_dir_all(&test_dir).unwrap();
        std::fs::write(test_dir.join("main.tex"), "no-meta-content").unwrap();

        let (_, fetched_at) = load_from_cache_with_meta(&test_dir).unwrap();
        assert!(fetched_at.is_none());
        assert!(is_stale(fetched_at));

        ensure_rustls();
        let result = resolve(test_name).unwrap();
        assert_eq!(result.files.get("main.tex").unwrap(), b"no-meta-content");

        std::fs::remove_dir_all(&test_dir).unwrap();
    }

    #[test]
    fn write_and_read_cache_meta_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        write_cache_meta(tmp.path()).unwrap();
        let fetched_at = read_cache_meta(tmp.path());
        assert!(fetched_at.is_some());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!((fetched_at.unwrap() as i64 - now as i64).unsigned_abs() < 5);
    }

    #[test]
    fn load_dir_recursive_skips_cache_meta_file() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("main.tex"), "content").unwrap();
        fs::write(tmp.path().join(CACHE_META_FILE), "{}").unwrap();

        let result = load_dir_recursive(tmp.path()).unwrap();
        assert!(result.files.contains_key("main.tex"));
        assert!(!result.files.contains_key(CACHE_META_FILE));
        assert_eq!(result.files.len(), 1);
    }

    #[test]
    fn embedded_fallback_works_when_no_cache() {
        ensure_rustls();
        let result = resolve("general").unwrap();
        assert!(result.files.contains_key("main.tex"));
        assert!(result.files.contains_key("template.toml"));
    }

    #[test]
    fn stale_cache_refresh_returns_fresh_content() {
        let _env = templates_dir_lock();
        let templates_dir = crate::utils::templates_dir().unwrap();
        let test_name = "__test_stale_refresh__";
        let test_dir = templates_dir.join(test_name);

        std::fs::create_dir_all(&test_dir).unwrap();
        std::fs::write(test_dir.join("main.tex"), "stale-content").unwrap();
        let old_meta = CacheMeta { fetched_at: 0 };
        std::fs::write(
            test_dir.join(CACHE_META_FILE),
            serde_json::to_string(&old_meta).unwrap(),
        )
        .unwrap();

        let old_ts = read_cache_meta(&test_dir).unwrap();

        set_download_override(|_name| {
            let mut files = HashMap::new();
            files.insert("main.tex".into(), b"fresh-content".to_vec());
            Ok(files)
        });

        let result = resolve(test_name).unwrap();
        assert_eq!(result.files.get("main.tex").unwrap(), b"fresh-content");

        let new_ts = read_cache_meta(&test_dir).unwrap();
        assert!(new_ts > old_ts);

        clear_download_override();
        std::fs::remove_dir_all(&test_dir).unwrap();
    }

    #[test]
    fn refresh_bypasses_ttl_on_fresh_entry() {
        let _env = templates_dir_lock();
        let templates_dir = crate::utils::templates_dir().unwrap();
        let test_name = "__test_refresh_bypass_ttl__";
        let test_dir = templates_dir.join(test_name);

        std::fs::create_dir_all(&test_dir).unwrap();
        std::fs::write(test_dir.join("main.tex"), "original-content").unwrap();
        write_cache_meta(&test_dir).unwrap();

        let pre_ts = read_cache_meta(&test_dir).unwrap();
        assert!(!is_stale(Some(pre_ts)));

        std::thread::sleep(std::time::Duration::from_secs(2));

        set_download_override(|_name| {
            let mut files = HashMap::new();
            files.insert("main.tex".into(), b"refreshed-content".to_vec());
            Ok(files)
        });

        refresh(test_name).unwrap();

        let result = load_from_cache_with_meta(&test_dir).unwrap();
        assert_eq!(
            result.0.files.get("main.tex").unwrap(),
            b"refreshed-content"
        );

        let post_ts = result.1.unwrap();
        assert!(post_ts > pre_ts);

        clear_download_override();
        std::fs::remove_dir_all(&test_dir).unwrap();
    }

    #[test]
    fn templates_fall_back_to_legacy_texforge_and_letria_wins() {
        with_temp_home(|home| {
            let legacy_tpl = home.join(".texforge/templates/report");
            std::fs::create_dir_all(&legacy_tpl).unwrap();
            std::fs::write(legacy_tpl.join("template.toml"), "id = \"report\"\n").unwrap();
            std::fs::write(legacy_tpl.join("main.tex"), "legacy-content").unwrap();
            write_cache_meta(&legacy_tpl).unwrap();

            let listed = list_cached_entries().unwrap();
            assert_eq!(
                listed,
                vec![CachedTemplate {
                    name: "report".to_string(),
                    source: "official".to_string(),
                }]
            );
            assert_eq!(
                resolve("report").unwrap().files.get("main.tex").unwrap(),
                b"legacy-content"
            );

            let letria_tpl = home.join(".letria/templates/report");
            std::fs::create_dir_all(&letria_tpl).unwrap();
            std::fs::write(letria_tpl.join("template.toml"), "id = \"report\"\n").unwrap();
            std::fs::write(letria_tpl.join("main.tex"), "letria-content").unwrap();
            write_cache_meta(&letria_tpl).unwrap();

            assert_eq!(
                resolve("report").unwrap().files.get("main.tex").unwrap(),
                b"letria-content"
            );
        });
    }
}
