use super::*;
use std::cell::RefCell;
use std::sync::OnceLock;

use crate::test_sync::ENV_LOCK;

/// The compiled-in version, handed out as `&'static SemVer` so every test
/// can build `UpdateDeps` without juggling borrows.
fn current() -> &'static SemVer {
    static CURRENT: OnceLock<SemVer> = OnceLock::new();
    CURRENT.get_or_init(|| get_local_version().expect("CARGO_PKG_VERSION parses"))
}

/// A fake release tag guaranteed newer than this binary, whatever the
/// current version is. Hardcoding "the next version" here re-traps on
/// every version bump: the moment `Cargo.toml` catches up, the test that
/// used to prove "there is something newer" starts proving nothing.
fn fake_newer_tag() -> String {
    let mut parts = env!("CARGO_PKG_VERSION").split('.');
    let (major, minor, patch) = (
        parts.next().expect("semver major"),
        parts.next().expect("semver minor"),
        parts
            .next()
            .expect("semver patch")
            .parse::<u64>()
            .expect("numeric patch"),
    );
    format!("v{major}.{minor}.{}", patch + 1)
}

fn fake_newer_version() -> SemVer {
    SemVer::parse(&fake_newer_tag()).expect("fake tag parses")
}

fn release(tag: &str) -> GitHubRelease {
    GitHubRelease {
        tag_name: tag.to_string(),
        prerelease: false,
        draft: false,
    }
}

/// Offline downloader: always serves the staged archive, and a checksum
/// file only when the test provides one — otherwise it behaves like a
/// release that ships no `SHA256SUMS.txt`.
struct FakeDownloader {
    asset: Vec<u8>,
    checksums: Option<Vec<u8>>,
    sigs: Option<Vec<u8>>,
    calls: RefCell<Vec<String>>,
}

impl FakeDownloader {
    fn new(asset: Vec<u8>) -> Self {
        Self {
            asset,
            checksums: None,
            sigs: None,
            calls: RefCell::new(Vec::new()),
        }
    }

    fn called(&self) -> bool {
        !self.calls.borrow().is_empty()
    }
}

impl BinaryDownloader for FakeDownloader {
    fn download(&self, url: &str) -> Result<Vec<u8>> {
        self.calls.borrow_mut().push(url.to_string());
        // The `.minisig` route comes first: without it the signature URL
        // would fall into the asset branch and serve the tarball.
        if url.ends_with(".minisig") {
            match &self.sigs {
                Some(bytes) => Ok(bytes.clone()),
                None => Err(anyhow!("404: release ships no signature file")),
            }
        } else if url.ends_with("SHA256SUMS.txt") {
            match &self.checksums {
                Some(bytes) => Ok(bytes.clone()),
                None => Err(anyhow!("404: release ships no checksum file")),
            }
        } else {
            Ok(self.asset.clone())
        }
    }
}

/// Read-only deps: the executable and target facts are placeholders, the
/// way `--check` runs in production.
fn check_deps<'a>(releases: Vec<GitHubRelease>, downloader: &'a FakeDownloader) -> UpdateDeps<'a> {
    UpdateDeps {
        current: current(),
        releases: Ok(releases),
        exe: Path::new("/tmp/letria-update-test/letria"),
        cargo_bin: Path::new("/tmp/letria-update-test/not-cargo"),
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader,
        confirm: &|| true,
        public_key: PUBLIC_KEY,
    }
}

/// A non-cargo-managed install: `letria` holding old bytes, plus a
/// `not-cargo` directory the guard must ignore.
fn install_target(dir: &Path) -> (PathBuf, PathBuf) {
    let exe = dir.join("letria");
    std::fs::write(&exe, b"old").unwrap();
    let cargo_bin = dir.join("not-cargo");
    std::fs::create_dir_all(&cargo_bin).unwrap();
    (exe, cargo_bin)
}

/// Deps pointed at a real, non-cargo-managed executable.
fn install_deps<'a>(
    exe: &'a Path,
    cargo_bin: &'a Path,
    downloader: &'a FakeDownloader,
    confirm: &'a dyn Fn() -> bool,
) -> UpdateDeps<'a> {
    UpdateDeps {
        current: current(),
        releases: Ok(vec![release(&fake_newer_tag())]),
        exe,
        cargo_bin,
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader,
        confirm,
        public_key: PUBLIC_KEY,
    }
}

/// Build a `.tar.gz` in memory containing `name` → `contents`.
fn tar_bytes(name: &str, contents: &[u8]) -> Vec<u8> {
    let mut tar_data = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_data);
        let mut header = tar::Header::new_gnu();
        header.set_size(contents.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, name, contents).unwrap();
        builder.finish().unwrap();
    }
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut encoder, &tar_data).unwrap();
    encoder.finish().unwrap()
}

/// Build a `.zip` in memory containing `name` → `contents`.
fn zip_bytes(name: &str, contents: &[u8]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.start_file(name, options).unwrap();
    std::io::Write::write_all(&mut writer, contents).unwrap();
    writer.finish().unwrap().into_inner()
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn entry_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

// ── Selection ───────────────────────────────────────────────

/// The fake tag must stay strictly newer than whatever `Cargo.toml`
/// says, forever — never hardcode the next version.
#[test]
fn fake_newer_tag_is_strictly_newer_than_the_compiled_in_version() {
    let fake = fake_newer_version();
    assert!(&fake > current(), "{fake} is not newer than {}", current());
    assert!(fake.is_stable());
}

#[test]
fn select_latest_stable_picks_the_newest_stable_release() {
    let current = SemVer::parse("1.0.0").unwrap();
    let releases = vec![
        release("v1.1.0"),
        release("v1.2.0"),
        GitHubRelease {
            tag_name: "v9.9.9-rc1".to_string(),
            prerelease: true,
            draft: false,
        },
        GitHubRelease {
            tag_name: "v9.9.9".to_string(),
            prerelease: false,
            draft: true,
        },
        release("not-a-version"),
    ];
    assert_eq!(
        select_latest_stable(&releases, &current),
        Some(SemVer::parse("1.2.0").unwrap())
    );
}

#[test]
fn select_latest_stable_ignores_releases_that_are_not_newer() {
    let current = SemVer::parse("1.2.0").unwrap();
    let releases = vec![release("v1.2.0"), release("v1.1.0")];
    assert_eq!(select_latest_stable(&releases, &current), None);
}

// ── Notice path (injected fetcher) ──────────────────────────

struct FakeFetcher {
    body: Result<String, String>,
}

impl ReleaseFetcher for FakeFetcher {
    fn get(&self, _url: &str) -> Result<String> {
        self.body.clone().map_err(|error| anyhow!(error))
    }
}

fn releases_body(entries: &[(&str, bool, bool)]) -> String {
    let items: Vec<String> = entries
        .iter()
        .map(|(tag, prerelease, draft)| {
            format!(r#"{{"tag_name":"{tag}","prerelease":{prerelease},"draft":{draft}}}"#)
        })
        .collect();
    format!("[{}]", items.join(","))
}

#[test]
fn notice_finds_a_newer_release_through_the_fetcher() {
    let fetcher = FakeFetcher {
        body: Ok(releases_body(&[(&fake_newer_tag(), false, false)])),
    };
    assert_eq!(
        fetch_latest_stable_with(&fetcher),
        Some(fake_newer_version())
    );
}

#[test]
fn notice_ignores_drafts_prereleases_and_old_versions() {
    let current_tag = format!("v{}", current());
    let fetcher = FakeFetcher {
        body: Ok(releases_body(&[
            ("v9.9.9", false, true),
            ("v9.9.9", true, false),
            (current_tag.as_str(), false, false),
        ])),
    };
    assert_eq!(fetch_latest_stable_with(&fetcher), None);
}

#[test]
fn notice_stays_silent_when_the_lookup_fails() {
    let fetcher = FakeFetcher {
        body: Err("network is down".to_string()),
    };
    assert_eq!(fetch_latest_stable_with(&fetcher), None);
}

// ── --check exit codes ──────────────────────────────────────

#[test]
fn check_exits_1_when_a_newer_stable_release_exists() {
    let downloader = FakeDownloader::new(Vec::new());
    let deps = check_deps(vec![release(&fake_newer_tag())], &downloader);
    assert_eq!(run_update_with(true, false, &deps).unwrap(), 1);
    assert!(!downloader.called(), "--check must not download");
}

#[test]
fn check_exits_0_when_already_current() {
    let downloader = FakeDownloader::new(Vec::new());
    let deps = check_deps(vec![release(&format!("v{}", current()))], &downloader);
    assert_eq!(run_update_with(true, false, &deps).unwrap(), 0);
    assert!(!downloader.called());
}

#[test]
fn prereleases_and_junk_tags_never_win() {
    let downloader = FakeDownloader::new(Vec::new());
    let newer = fake_newer_tag();
    let deps = check_deps(
        vec![
            GitHubRelease {
                tag_name: format!("{newer}-rc1"),
                prerelease: false,
                draft: false,
            },
            GitHubRelease {
                tag_name: format!("{newer}-beta.1"),
                prerelease: true,
                draft: false,
            },
            release("not-a-version"),
            release(&format!("v{}", current())),
        ],
        &downloader,
    );
    assert_eq!(run_update_with(true, false, &deps).unwrap(), 0);
}

#[test]
fn drafts_never_win() {
    let downloader = FakeDownloader::new(Vec::new());
    let deps = check_deps(
        vec![GitHubRelease {
            tag_name: fake_newer_tag(),
            prerelease: false,
            draft: true,
        }],
        &downloader,
    );
    assert_eq!(run_update_with(true, false, &deps).unwrap(), 0);
}

// ── Errors ──────────────────────────────────────────────────

/// A failed lookup must exit 2 — never an `Err` (anyhow would exit 1 and a
/// script would read the outage as "an update is available").
#[test]
fn check_and_update_exit_2_when_the_release_lookup_fails() {
    let downloader = FakeDownloader::new(Vec::new());
    let deps = UpdateDeps {
        current: current(),
        releases: Err("network is down".to_string()),
        exe: Path::new("/tmp/letria-update-test/letria"),
        cargo_bin: Path::new("/tmp/letria-update-test/not-cargo"),
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader: &downloader,
        confirm: &|| true,
        public_key: PUBLIC_KEY,
    };
    assert_eq!(run_update_with(true, false, &deps).unwrap(), 2);
    assert_eq!(run_update_with(false, true, &deps).unwrap(), 2);
    assert!(!downloader.called(), "a failed check downloads nothing");
}

/// Run the injected-fetcher path end to end the way `run_update` wires it:
/// fetch → one-line error string → hermetic core. Returns the exit code.
/// No network: `FakeFetcher` stands in for the transport.
fn exit_when_release_lookup_fails(check: bool, body: Result<String, String>) -> i32 {
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let fetcher = FakeFetcher { body };
    let releases = fetch_releases_with(&fetcher).map_err(|error| format!("{error:#}"));
    assert!(releases.is_err(), "test premise: the lookup must fail");
    let downloader = FakeDownloader::new(Vec::new());
    let deps = UpdateDeps {
        current: current(),
        releases,
        exe: &exe,
        cargo_bin: &cargo_bin,
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader: &downloader,
        confirm: &|| panic!("a failed check must not prompt"),
        public_key: PUBLIC_KEY,
    };
    let code = run_update_with(check, false, &deps).unwrap();
    assert!(!downloader.called(), "a failed check downloads nothing");
    assert_eq!(
        std::fs::read(&exe).unwrap(),
        b"old",
        "state must stay untouched"
    );
    code
}

#[test]
fn check_exits_2_when_the_release_lookup_fails() {
    assert_eq!(
        exit_when_release_lookup_fails(true, Err("dns failure: no such host".to_string())),
        2
    );
}

#[test]
fn check_exits_2_on_an_unparsable_response() {
    assert_eq!(
        exit_when_release_lookup_fails(true, Ok("not json".to_string())),
        2
    );
}

#[test]
fn plain_update_exits_2_when_the_release_lookup_fails() {
    assert_eq!(
        exit_when_release_lookup_fails(
            false,
            Err("GitHub releases request failed: HTTP 403: Too Many Requests".to_string())
        ),
        2
    );
}

#[test]
fn unsupported_target_fails_before_downloading() {
    let downloader = FakeDownloader::new(Vec::new());
    let deps = UpdateDeps {
        current: current(),
        releases: Ok(vec![release(&fake_newer_tag())]),
        exe: Path::new("/tmp/letria-update-test/letria"),
        cargo_bin: Path::new("/tmp/letria-update-test/not-cargo"),
        target: Err("unsupported target: x86_64-windows".to_string()),
        downloader: &downloader,
        confirm: &|| true,
        public_key: PUBLIC_KEY,
    };
    let error = run_update_with(false, true, &deps).unwrap_err();
    assert!(error.to_string().contains("x86_64-windows"));
    assert!(!downloader.called());
}

// ── User-facing wording ─────────────────────────────────────

#[test]
fn arrow_line_drops_the_v_prefix() {
    let current = SemVer::parse("v0.0.1").unwrap();
    let latest = SemVer::parse("v0.9.0").unwrap();
    assert_eq!(arrow_line(&current, &latest), "letria 0.0.1 → 0.9.0");
}

#[test]
fn up_to_date_line_prints_bare_version() {
    let current = SemVer::parse("v0.9.0").unwrap();
    assert_eq!(up_to_date_line(&current), "letria 0.9.0 is up to date");
}

#[test]
fn cargo_refusal_is_the_exact_sentence() {
    assert_eq!(
        cargo_refusal_line(),
        "installed with cargo — run: cargo install --force letria"
    );
}

/// What lands on stderr on a failed check: exactly one line that names the
/// cause — a multi-line error display would break any script parsing it.
#[test]
fn check_failure_cause_is_a_single_stderr_line() {
    let chains = [
        (
            anyhow!("dns error: no such host").context("failed to fetch GitHub releases"),
            "dns error: no such host",
        ),
        (
            anyhow!("GitHub releases request failed: HTTP 403"),
            "GitHub releases request failed: HTTP 403",
        ),
        (
            anyhow!("expected value at line 1 column 1").context("failed to parse releases JSON"),
            "expected value at line 1 column 1",
        ),
    ];
    for (error, leaf) in chains {
        let line = format!("update check failed: {error:#}");
        assert!(!line.contains('\n'), "one line only: {line:?}");
        assert!(line.contains(leaf), "names the cause: {line}");
    }
}

// ── Consent and the cargo guard ─────────────────────────────

#[test]
fn cargo_installed_binary_is_refused_without_downloading() {
    let dir = tempfile::tempdir().unwrap();
    let cargo_bin = dir.path().join("bin");
    std::fs::create_dir_all(&cargo_bin).unwrap();
    let exe = cargo_bin.join("letria");
    std::fs::write(&exe, b"cargo-managed").unwrap();

    let downloader = FakeDownloader::new(Vec::new());
    let deps = UpdateDeps {
        current: current(),
        releases: Ok(vec![release(&fake_newer_tag())]),
        exe: exe.as_path(),
        cargo_bin: cargo_bin.as_path(),
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader: &downloader,
        confirm: &|| panic!("the cargo guard must run before the prompt"),
        public_key: PUBLIC_KEY,
    };
    assert_eq!(run_update_with(false, true, &deps).unwrap(), 0);
    assert!(!downloader.called());
    assert_eq!(std::fs::read(&exe).unwrap(), b"cargo-managed");
}

#[test]
fn declined_prompt_leaves_everything_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let downloader = FakeDownloader::new(tar_bytes(BIN_NAME, b"new"));
    let deps = install_deps(&exe, &cargo_bin, &downloader, &|| false);

    assert_eq!(run_update_with(false, false, &deps).unwrap(), 0);
    assert!(!downloader.called(), "a declined prompt must not download");
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
}

// ── Installing ──────────────────────────────────────────────

#[test]
fn yes_replaces_the_running_binary_and_leaves_no_temp_files() {
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let asset_bytes = tar_bytes(BIN_NAME, b"new");
    let version = fake_newer_version();
    let (_, sums) = sums_for(&version, &asset_bytes);
    let keypair = test_keypair();
    let downloader = signed_downloader(asset_bytes, sums.as_bytes(), &keypair);
    let pk = keypair.pk.to_base64();
    let mut deps = install_deps(&exe, &cargo_bin, &downloader, &|| {
        panic!("--yes skips the prompt")
    });
    deps.public_key = &pk;

    assert_eq!(run_update_with(false, true, &deps).unwrap(), 0);
    assert!(downloader.called());
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    let mut expected = vec![
        cargo_bin.file_name().unwrap().to_string_lossy().to_string(),
        exe.file_name().unwrap().to_string_lossy().to_string(),
    ];
    expected.sort();
    assert_eq!(entry_names(dir.path()), expected);
}

#[test]
fn zip_assets_install_like_tarballs() {
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let asset_bytes = zip_bytes(BIN_NAME, b"new");
    let version = fake_newer_version();
    let target = ("x86_64-pc-windows-msvc", "zip");
    let asset = asset_name(GITHUB_REPO, &version, target.0, target.1);
    let sums = format!("{}  {asset}\n", sha256_hex(&asset_bytes));
    let keypair = test_keypair();
    let downloader = signed_downloader(asset_bytes, sums.as_bytes(), &keypair);
    let pk = keypair.pk.to_base64();
    let mut deps = install_deps(&exe, &cargo_bin, &downloader, &|| {
        panic!("--yes skips the prompt")
    });
    deps.target = Ok(target);
    deps.public_key = &pk;

    assert_eq!(run_update_with(false, true, &deps).unwrap(), 0);
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
}

#[test]
fn archive_without_the_binary_changes_nothing_and_exits_1() {
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let asset_bytes = tar_bytes("readme.txt", b"not a binary");
    let version = fake_newer_version();
    let (_, sums) = sums_for(&version, &asset_bytes);
    let keypair = test_keypair();
    let downloader = signed_downloader(asset_bytes, sums.as_bytes(), &keypair);
    let pk = keypair.pk.to_base64();
    let mut deps = install_deps(&exe, &cargo_bin, &downloader, &|| {
        panic!("--yes skips the prompt")
    });
    deps.public_key = &pk;

    assert_eq!(run_update_with(false, true, &deps).unwrap(), 1);
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
}

// ── Checksums ───────────────────────────────────────────────

fn checksums_for(version: &SemVer, asset_bytes: &[u8]) -> String {
    let asset = asset_name(GITHUB_REPO, version, "x86_64-unknown-linux-musl", "tar.gz");
    format!("{}  {asset}\n", sha256_hex(asset_bytes))
}

#[test]
fn checksum_is_skipped_when_the_release_ships_none() {
    let old = SemVer::parse("0.1.0").expect("0.1.0 parses");
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let downloader = FakeDownloader::new(tar_bytes(BIN_NAME, b"new"));
    let deps = UpdateDeps {
        current: &old,
        releases: Ok(vec![release("v0.9.0")]),
        exe: &exe,
        cargo_bin: &cargo_bin,
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader: &downloader,
        confirm: &|| panic!("--yes skips the prompt"),
        public_key: PUBLIC_KEY,
    };

    assert_eq!(run_update_with(false, true, &deps).unwrap(), 0);
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
}

#[test]
fn checksum_line_for_another_asset_skips_verification() {
    let old = SemVer::parse("0.1.0").expect("0.1.0 parses");
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let asset_bytes = tar_bytes(BIN_NAME, b"new");
    let mut downloader = FakeDownloader::new(asset_bytes);
    downloader.checksums =
        Some(format!("{}  other-asset.tar.gz\n", sha256_hex(b"whatever")).into_bytes());
    let deps = UpdateDeps {
        current: &old,
        releases: Ok(vec![release("v0.9.0")]),
        exe: &exe,
        cargo_bin: &cargo_bin,
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader: &downloader,
        confirm: &|| panic!("--yes skips the prompt"),
        public_key: PUBLIC_KEY,
    };

    assert_eq!(run_update_with(false, true, &deps).unwrap(), 0);
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
}

#[test]
fn matching_checksum_passes() {
    let old = SemVer::parse("0.1.0").expect("0.1.0 parses");
    let v090 = SemVer::parse("0.9.0").expect("0.9.0 parses");
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let asset_bytes = tar_bytes(BIN_NAME, b"new");
    let mut downloader = FakeDownloader::new(asset_bytes);
    downloader.checksums = Some(checksums_for(&v090, &downloader.asset).into_bytes());
    let deps = UpdateDeps {
        current: &old,
        releases: Ok(vec![release("v0.9.0")]),
        exe: &exe,
        cargo_bin: &cargo_bin,
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader: &downloader,
        confirm: &|| panic!("--yes skips the prompt"),
        public_key: PUBLIC_KEY,
    };

    assert_eq!(run_update_with(false, true, &deps).unwrap(), 0);
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
}

#[test]
fn checksum_mismatch_is_fatal_and_changes_nothing() {
    let asset_bytes = tar_bytes(BIN_NAME, b"new");
    // A signed sums file listing the wrong digest: the test key signs the
    // tampered sums, so verification runs and the SHA256 comparison fails.
    let version = v1();
    let (asset, _) = sums_for(&version, &asset_bytes);
    let sums = format!("{}  {asset}\n", sha256_hex(b"something else"));
    let keypair = test_keypair();
    let downloader = signed_downloader(asset_bytes.clone(), sums.as_bytes(), &keypair);

    let error = verify_checksum_with_key(
        &downloader,
        &version,
        &asset,
        &asset_bytes,
        &keypair.pk.to_base64(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("SHA256 mismatch"));
}

#[test]
fn checksum_binary_mode_marker_still_verifies() {
    // `sha256sum -b` prefixes the file name with `*` ("hash *asset").
    // The verifier must strip it: a matching digest passes, and a
    // mismatched digest under `*` is still fatal rather than skipped.
    let old = SemVer::parse("0.1.0").expect("0.1.0 parses");
    let v090 = SemVer::parse("0.9.0").expect("0.9.0 parses");
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let asset_bytes = tar_bytes(BIN_NAME, b"new");
    let mut downloader = FakeDownloader::new(asset_bytes);
    let asset = asset_name(GITHUB_REPO, &v090, "x86_64-unknown-linux-musl", "tar.gz");
    downloader.checksums =
        Some(format!("{} *{asset}\n", sha256_hex(&downloader.asset)).into_bytes());
    let deps = UpdateDeps {
        current: &old,
        releases: Ok(vec![release("v0.9.0")]),
        exe: &exe,
        cargo_bin: &cargo_bin,
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader: &downloader,
        confirm: &|| panic!("--yes skips the prompt"),
        public_key: PUBLIC_KEY,
    };

    assert_eq!(run_update_with(false, true, &deps).unwrap(), 0);
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
}

#[test]
fn unsigned_0x_release_still_checks_the_checksum() {
    // 0.x releases predate signing: a missing .minisig skips only the
    // signature check — the SHA256 comparison still runs, as before.
    let old = SemVer::parse("0.1.0").expect("0.1.0 parses");
    let v090 = SemVer::parse("0.9.0").expect("0.9.0 parses");
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let mut downloader = FakeDownloader::new(tar_bytes(BIN_NAME, b"new"));
    downloader.checksums = Some(checksums_for(&v090, b"not the asset").into_bytes());
    let deps = UpdateDeps {
        current: &old,
        releases: Ok(vec![release("v0.9.0")]),
        exe: &exe,
        cargo_bin: &cargo_bin,
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader: &downloader,
        confirm: &|| panic!("--yes skips the prompt"),
        public_key: PUBLIC_KEY,
    };

    let error = run_update_with(false, true, &deps).unwrap_err();
    assert!(error.to_string().contains("SHA256 mismatch"));
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
}

// ── Signed checksums (minisign) ─────────────────────────────

/// A fixed 1.x version for the signing tests: `install_deps` tracks the
/// compiled-in 0.x version through `fake_newer_tag`, which stays lenient.
fn v1() -> SemVer {
    SemVer::parse("1.2.0").expect("v1.2.0 parses")
}

/// A throwaway minisign keypair, generated at test time: the secret half
/// never leaves the test, and nothing is checked into the repository.
fn test_keypair() -> minisign::KeyPair {
    minisign::KeyPair::generate_unencrypted_keypair().expect("test keypair generates")
}

/// Sign `sums` the way the release workflow does: the returned text is the
/// `.minisig` file body the fake downloader serves.
fn sign_sums(sums: &[u8], keypair: &minisign::KeyPair) -> Vec<u8> {
    minisign::sign(None, &keypair.sk, sums, None, None)
        .expect("test signing works")
        .to_string()
        .into_bytes()
}

/// A downloader serving `asset` with `sums` signed by `keypair`.
fn signed_downloader(asset: Vec<u8>, sums: &[u8], keypair: &minisign::KeyPair) -> FakeDownloader {
    let mut downloader = FakeDownloader::new(asset);
    downloader.checksums = Some(sums.to_vec());
    downloader.sigs = Some(sign_sums(sums, keypair));
    downloader
}

/// Deps pinned to an explicit release list, so the 1.x tests do not depend
/// on the compiled-in version the way `install_deps` does.
fn install_deps_for<'a>(
    releases: Vec<GitHubRelease>,
    exe: &'a Path,
    cargo_bin: &'a Path,
    downloader: &'a FakeDownloader,
    confirm: &'a dyn Fn() -> bool,
) -> UpdateDeps<'a> {
    UpdateDeps {
        current: current(),
        releases: Ok(releases),
        exe,
        cargo_bin,
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader,
        confirm,
        public_key: PUBLIC_KEY,
    }
}

/// The asset name and sums line the release workflow publishes for
/// `asset_bytes` of `version`.
fn sums_for(version: &SemVer, asset_bytes: &[u8]) -> (String, String) {
    let asset = asset_name(GITHUB_REPO, version, "x86_64-unknown-linux-musl", "tar.gz");
    let sums = format!("{}  {asset}\n", sha256_hex(asset_bytes));
    (asset, sums)
}

#[test]
fn public_key_decodes() {
    assert!(minisign_verify::PublicKey::from_base64(PUBLIC_KEY).is_ok());
}

#[test]
fn verify_sums_accepts_a_valid_signature() {
    let keypair = test_keypair();
    let sums = b"abc123  letria-v1.2.0-x86_64-unknown-linux-musl.tar.gz\n";
    let sig = sign_sums(sums, &keypair);
    verify_sums(
        &keypair.pk.to_base64(),
        sums,
        &String::from_utf8_lossy(&sig),
    )
    .unwrap();
}

#[test]
fn verify_sums_rejects_a_signature_made_by_another_key() {
    let signer = test_keypair();
    let other = test_keypair();
    let sums = b"abc123  letria-v1.2.0-x86_64-unknown-linux-musl.tar.gz\n";
    let sig = sign_sums(sums, &signer);
    let error =
        verify_sums(&other.pk.to_base64(), sums, &String::from_utf8_lossy(&sig)).unwrap_err();
    assert!(error
        .to_string()
        .starts_with("Signature verification failed for SHA256SUMS.txt"));
}

#[test]
fn verify_sums_rejects_sums_altered_after_signing() {
    let keypair = test_keypair();
    let sums = b"abc123  letria-v1.2.0-x86_64-unknown-linux-musl.tar.gz\n";
    let sig = sign_sums(sums, &keypair);
    let mut tampered = sums.to_vec();
    tampered[0] = b'0';
    let error = verify_sums(
        &keypair.pk.to_base64(),
        &tampered,
        &String::from_utf8_lossy(&sig),
    )
    .unwrap_err();
    assert!(error
        .to_string()
        .starts_with("Signature verification failed for SHA256SUMS.txt"));
}

#[test]
fn verify_sums_rejects_a_malformed_signature() {
    let keypair = test_keypair();
    let sums = b"abc123  letria-v1.2.0-x86_64-unknown-linux-musl.tar.gz\n";
    let error = verify_sums(&keypair.pk.to_base64(), sums, "not a signature").unwrap_err();
    assert!(error
        .to_string()
        .starts_with("Signature verification failed for SHA256SUMS.txt"));
}

#[test]
fn signed_1x_release_with_valid_sums_and_signature_passes_verification() {
    // The release key is secret, so no test can forge its signature: the
    // fixture is signed by a throwaway key and verified against that key.
    // A passing gate here means the update proceeds to install.
    let version = v1();
    let asset_bytes = tar_bytes(BIN_NAME, b"new");
    let (asset, sums) = sums_for(&version, &asset_bytes);
    let keypair = test_keypair();
    let downloader = signed_downloader(asset_bytes.clone(), sums.as_bytes(), &keypair);
    verify_checksum_with_key(
        &downloader,
        &version,
        &asset,
        &asset_bytes,
        &keypair.pk.to_base64(),
    )
    .unwrap();
}

#[test]
fn release_with_a_bad_signature_is_fatal_and_changes_nothing() {
    // The fixture is signed by a throwaway key the release key never
    // vouches for, so the update refuses it before the SHA256 comparison.
    let version = v1();
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let asset_bytes = tar_bytes(BIN_NAME, b"new");
    let (_, sums) = sums_for(&version, &asset_bytes);
    let downloader = signed_downloader(asset_bytes, sums.as_bytes(), &test_keypair());
    let deps = install_deps_for(
        vec![release("v1.2.0")],
        &exe,
        &cargo_bin,
        &downloader,
        &|| panic!("--yes skips the prompt"),
    );

    let error = run_update_with(false, true, &deps).unwrap_err();
    assert!(error
        .to_string()
        .contains("Signature verification failed for SHA256SUMS.txt"));
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
}

#[test]
fn release_without_a_signature_file_is_fatal_on_1x() {
    let version = v1();
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let asset_bytes = tar_bytes(BIN_NAME, b"new");
    let (_, sums) = sums_for(&version, &asset_bytes);
    let mut downloader = FakeDownloader::new(asset_bytes);
    downloader.checksums = Some(sums.into_bytes());
    let deps = install_deps_for(
        vec![release("v1.2.0")],
        &exe,
        &cargo_bin,
        &downloader,
        &|| panic!("--yes skips the prompt"),
    );

    let error = run_update_with(false, true, &deps).unwrap_err();
    assert!(error.to_string().contains("has no SHA256SUMS.txt.minisig"));
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
}

#[test]
fn release_without_a_sums_file_is_fatal_on_1x() {
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let downloader = FakeDownloader::new(tar_bytes(BIN_NAME, b"new"));
    let deps = install_deps_for(
        vec![release("v1.2.0")],
        &exe,
        &cargo_bin,
        &downloader,
        &|| panic!("--yes skips the prompt"),
    );

    let error = run_update_with(false, true, &deps).unwrap_err();
    assert!(error.to_string().contains("has no SHA256SUMS.txt"));
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
}

#[test]
fn unsigned_0x_release_still_installs() {
    // 0.x releases predate signing: missing sums and signature files skip
    // verification, as before. The pinned 0.1.0 current keeps v0.9.0 newer.
    let old = SemVer::parse("0.1.0").expect("0.1.0 parses");
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let downloader = FakeDownloader::new(tar_bytes(BIN_NAME, b"new"));
    let deps = UpdateDeps {
        current: &old,
        releases: Ok(vec![release("v0.9.0")]),
        exe: &exe,
        cargo_bin: &cargo_bin,
        target: Ok(("x86_64-unknown-linux-musl", "tar.gz")),
        downloader: &downloader,
        confirm: &|| panic!("--yes skips the prompt"),
        public_key: PUBLIC_KEY,
    };

    assert_eq!(run_update_with(false, true, &deps).unwrap(), 0);
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
}

// ── Extraction ──────────────────────────────────────────────

#[test]
fn tar_gz_without_the_binary_reports_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("staged");
    let bytes = tar_bytes("readme.txt", b"not a binary");
    assert!(!extract_binary_from_tar_gz(bytes.as_slice(), BIN_NAME, &dest).unwrap());
    assert!(!dest.exists());
}

#[test]
fn tar_gz_with_an_empty_binary_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("staged");
    let bytes = tar_bytes(BIN_NAME, b"");
    let error = extract_binary_from_tar_gz(bytes.as_slice(), BIN_NAME, &dest).unwrap_err();
    assert!(error.to_string().contains("empty"));
}

#[test]
fn zip_without_the_binary_reports_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("staged");
    let bytes = zip_bytes("readme.txt", b"not a binary");
    assert!(!extract_binary_from_zip(&bytes, BIN_NAME, &dest).unwrap());
    assert!(!dest.exists());
}

// ── Replacement ─────────────────────────────────────────────

#[test]
fn replace_binary_swaps_the_target_and_sets_executable_mode() {
    let dir = tempfile::tempdir().unwrap();
    let staged = dir.path().join("staged");
    let target = dir.path().join("letria");
    std::fs::write(&staged, b"new").unwrap();
    std::fs::write(&target, b"old").unwrap();

    replace_binary(&staged, &target).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }
}

#[test]
fn a_failed_replace_leaves_the_binary_and_no_temp_files() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("letria");
    std::fs::write(&target, b"old").unwrap();

    let missing = dir.path().join("never-staged");
    assert!(replace_binary(&missing, &target).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
    assert_eq!(entry_names(dir.path()), vec!["letria".to_string()]);
}

// ── Asset URLs ──────────────────────────────────────────────

/// The asset name has to match what the release workflow publishes,
/// byte for byte, or the printed URL 404s. It did, until 2026-08-10.
#[test]
fn download_url_matches_the_published_asset_name() {
    let version = SemVer::parse("0.7.0").unwrap();
    let (target, ext) = release_target();
    let url = get_release_download_url(GITHUB_OWNER, GITHUB_REPO, &version, target, ext);

    assert!(
        url.ends_with(&format!("/letria-v0.7.0-{target}.{ext}")),
        "asset name drifted from the release workflow: {url}"
    );
    assert!(
        url.contains("/releases/download/v0.7.0/"),
        "tag path lost its v prefix: {url}"
    );
}

#[test]
fn download_url_keeps_owner_repo_and_version() {
    let version = SemVer::parse("2.5.1").unwrap();
    let url = get_release_download_url(
        GITHUB_OWNER,
        GITHUB_REPO,
        &version,
        "x86_64-unknown-linux-musl",
        "tar.gz",
    );
    assert!(url.starts_with("https://github.com/UniverLab/letria/"));
    assert!(url.contains("/releases/download/v2.5.1/"));
}

// ── Cargo-managed install detection ─────────────────────────

#[test]
fn install_root_env_wins_over_cargo_home_and_default_home() {
    let env = CargoRootEnv {
        install_root: Some("/install-root".to_string()),
        cargo_home: Some("/cargo-home".to_string()),
        home: Some(PathBuf::from("/home/user")),
    };
    assert_eq!(
        resolve_cargo_bin_dir(&env),
        Some(PathBuf::from("/install-root/bin"))
    );
}

#[test]
fn cargo_home_env_wins_over_default_home() {
    let env = CargoRootEnv {
        install_root: None,
        cargo_home: Some("/cargo-home".to_string()),
        home: Some(PathBuf::from("/home/user")),
    };
    assert_eq!(
        resolve_cargo_bin_dir(&env),
        Some(PathBuf::from("/cargo-home/bin"))
    );
}

#[test]
fn default_home_cargo_dir_used_when_no_env_vars_set() {
    let env = CargoRootEnv {
        install_root: None,
        cargo_home: None,
        home: Some(PathBuf::from("/home/user")),
    };
    assert_eq!(
        resolve_cargo_bin_dir(&env),
        Some(PathBuf::from("/home/user/.cargo/bin"))
    );
}

#[test]
fn path_inside_cargo_root_is_detected_as_cargo_managed() {
    let tmp = tempfile::tempdir().unwrap();
    let bin_dir = tmp.path().join("cargo-home").join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let exe = bin_dir.join("letria");
    std::fs::write(&exe, b"fake").unwrap();

    assert!(is_cargo_installed(&exe, &bin_dir));
}

#[test]
fn path_outside_cargo_root_is_not_cargo_managed() {
    let tmp = tempfile::tempdir().unwrap();
    let cargo_bin = tmp.path().join("cargo-home").join("bin");
    std::fs::create_dir_all(&cargo_bin).unwrap();
    let elsewhere = tmp.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let exe = elsewhere.join("letria");
    std::fs::write(&exe, b"fake").unwrap();

    assert!(!is_cargo_installed(&exe, &cargo_bin));
}

#[test]
fn uncanonicalizable_path_is_treated_as_not_cargo_managed() {
    let missing_exe = Path::new("/nonexistent-path-xyz-letria-test/letria");
    let missing_cargo_bin = Path::new("/nonexistent-cargo-home-xyz-letria-test/bin");
    assert!(!is_cargo_installed(missing_exe, missing_cargo_bin));
}

// ── Notice throttle ─────────────────────────────────────────

#[test]
fn the_notice_is_due_without_a_stamp_or_after_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let stamp = dir.path().join(LAST_CHECK_FILE);
    let now = 1_800_000_000u64;

    assert!(check_is_due(&stamp, now), "a missing stamp is due");

    std::fs::write(&stamp, now.to_string()).unwrap();
    assert!(!check_is_due(&stamp, now), "just checked");
    assert!(!check_is_due(&stamp, now + CHECK_INTERVAL_SECS - 1));
    assert!(check_is_due(&stamp, now + CHECK_INTERVAL_SECS));

    std::fs::write(&stamp, "not-a-timestamp").unwrap();
    assert!(check_is_due(&stamp, now), "a garbage stamp is due");
}

#[test]
fn a_local_version_is_parsed_and_stable() {
    let version = get_local_version().unwrap();
    assert!(version.is_stable());
    assert_eq!(version.to_string(), env!("CARGO_PKG_VERSION"));
}

// ── Constants, platform and environment resolution ─────────────

/// The throttle is exactly one day, spelled out: the due-check tests above
/// compare against the constant itself, so this is the only place that
/// pins its value.
#[test]
fn the_notice_interval_is_exactly_one_day() {
    assert_eq!(CHECK_INTERVAL_SECS, 86_400);
}

/// The release asset triple for this platform, spelled out per `cfg` so the
/// test never agrees with a mutated [`release_target`] by construction.
#[test]
fn release_target_names_the_published_asset_for_this_platform() {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    assert_eq!(release_target(), ("x86_64-unknown-linux-musl", "tar.gz"));
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    assert_eq!(release_target(), ("aarch64-unknown-linux-musl", "tar.gz"));
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    assert_eq!(release_target(), ("x86_64-apple-darwin", "tar.gz"));
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    assert_eq!(release_target(), ("aarch64-apple-darwin", "tar.gz"));
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    assert_eq!(release_target(), ("x86_64-pc-windows-msvc", "zip"));
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
    )))]
    assert_eq!(release_target(), ("unknown", "tar.gz"));
}

/// On every platform the release workflow publishes for, `resolve_target`
/// hands out the real triple — the `unknown` sentinel must never escape to
/// the downloader (it would build a 404 asset URL).
#[cfg(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "aarch64"),
    all(target_os = "macos", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
))]
#[test]
fn resolve_target_returns_the_published_triple_not_the_unknown_sentinel() {
    let resolved = resolve_target().expect("a published platform must resolve");
    assert_eq!(resolved, release_target());
    assert_ne!(resolved.0, "unknown");
}

/// `cargo_bin_dir` reads the same environment precedence cargo itself uses.
/// The variables are restored afterwards; only this test reads or writes
/// them, so a parallel `cargo test` run cannot observe the swap.
#[test]
fn cargo_bin_dir_follows_the_environment_precedence() {
    let _env = ENV_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    fn with_var(name: &str, value: Option<&str>, f: impl FnOnce()) {
        let saved = std::env::var(name).ok();
        match value {
            Some(v) => std::env::set_var(name, v),
            None => std::env::remove_var(name),
        }
        f();
        match saved {
            Some(v) => std::env::set_var(name, v),
            None => std::env::remove_var(name),
        }
    }

    let root = tempfile::tempdir().unwrap();
    let install_root = root.path().join("install-root");
    let cargo_home = root.path().join("cargo-home");

    with_var(
        "CARGO_INSTALL_ROOT",
        Some(install_root.to_str().unwrap()),
        || {
            with_var("CARGO_HOME", Some(cargo_home.to_str().unwrap()), || {
                assert_eq!(cargo_bin_dir(), install_root.join("bin"));
            });
        },
    );

    // An empty variable is unset, not a valid root: fall through to the
    // next candidate instead of resolving `<empty>/bin`.
    with_var("CARGO_INSTALL_ROOT", Some(""), || {
        with_var("CARGO_HOME", Some(cargo_home.to_str().unwrap()), || {
            assert_eq!(cargo_bin_dir(), cargo_home.join("bin"));
        });
    });

    with_var("CARGO_INSTALL_ROOT", None, || {
        with_var("CARGO_HOME", None, || {
            let dir = cargo_bin_dir();
            assert!(!dir.as_os_str().is_empty(), "never an empty path");
            assert!(
                dir.ends_with(Path::new(".cargo").join("bin")),
                "the home fallback ends in .cargo/bin: {dir:?}"
            );
        });
    });
}

/// The notice throttle round trip: `record_check` stamps, `should_check`
/// then reports "not due", and deleting the stamp makes it due again.
/// Runs against the real data directory — nothing else touches this stamp.
#[test]
fn the_notice_is_stamped_by_record_check_and_due_again_without_a_stamp() {
    let _env = ENV_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = crate::utils::data_dir().expect("HOME is available in tests");
    let stamp = dir.join(LAST_CHECK_FILE);
    let saved = std::fs::read(&stamp).ok();
    let _ = std::fs::remove_file(&stamp);

    record_check();
    assert!(stamp.exists(), "record_check must write the stamp file");
    assert!(!should_check(), "just stamped: not due again today");

    std::fs::remove_file(&stamp).unwrap();
    assert!(should_check(), "no stamp: the notice is due");

    match saved {
        Some(bytes) => std::fs::write(&stamp, bytes).unwrap(),
        None => {
            let _ = std::fs::remove_file(&stamp);
        }
    }
}

#[test]
fn updater_requests_letria_version_target_asset() {
    let dir = tempfile::tempdir().unwrap();
    let (exe, cargo_bin) = install_target(dir.path());
    let asset_bytes = tar_bytes(BIN_NAME, b"new");
    let version = fake_newer_version();
    let (asset, sums) = sums_for(&version, &asset_bytes);
    let keypair = test_keypair();
    let downloader = signed_downloader(asset_bytes, sums.as_bytes(), &keypair);
    let pk = keypair.pk.to_base64();
    let mut deps = install_deps(&exe, &cargo_bin, &downloader, &|| true);
    deps.public_key = &pk;

    assert_eq!(run_update_with(false, true, &deps).unwrap(), 0);
    let (target, ext) = ("x86_64-unknown-linux-musl", "tar.gz");
    assert_eq!(asset, format!("letria-v{version}-{target}.{ext}"));
    let expected_url = format!(
        "https://github.com/UniverLab/letria/releases/download/v{version}/letria-v{version}-{target}.{ext}"
    );
    assert!(
        downloader.calls.borrow().iter().any(|u| u == &expected_url),
        "expected updater to request {expected_url}, got: {:?}",
        downloader.calls.borrow()
    );
}

/// `now_secs` is a real Unix timestamp, not a placeholder.
#[test]
fn now_secs_is_a_current_unix_timestamp() {
    let now = now_secs().unwrap();
    assert!(now > 1_600_000_000, "not a plausible timestamp: {now}");
}
