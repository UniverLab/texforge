//! Integration tests for FR2 (the `texforge` compatibility binary) and FR3
//! (legacy `.texforge` / `texforge` project and user config compatibility, with
//! Letria names winning when both exist).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const LETRIA: &str = env!("CARGO_BIN_EXE_letria");
const TEXFORGE: &str = env!("CARGO_BIN_EXE_texforge");

const EXPECTED_WARNING: &str = "warning: TeXForge is now Letria; use `letria`.";

struct Sandbox {
    _root: tempfile::TempDir,
    home: PathBuf,
    work: PathBuf,
    empty_gitconfig: PathBuf,
}

fn sandbox() -> Sandbox {
    let root = tempfile::tempdir().expect("temporary root");
    let home = root.path().join("home");
    let work = root.path().join("work");
    fs::create_dir_all(&home).expect("home dir");
    fs::create_dir_all(&work).expect("work dir");
    let empty_gitconfig = root.path().join("empty.gitconfig");
    fs::write(&empty_gitconfig, "").expect("empty gitconfig");
    Sandbox {
        _root: root,
        home,
        work,
        empty_gitconfig,
    }
}

fn run_bin(bin: &str, sandbox: &Sandbox, cwd: &Path, args: &[&str]) -> Output {
    Command::new(bin)
        .args(args)
        .current_dir(cwd)
        .env("HOME", &sandbox.home)
        .env("XDG_CONFIG_HOME", &sandbox.home)
        .env("GIT_CONFIG_GLOBAL", &sandbox.empty_gitconfig)
        .env("GIT_CONFIG_SYSTEM", &sandbox.empty_gitconfig)
        .env("CI", "1")
        .output()
        .expect("spawn binary")
}

fn write_minimal_project(dir: &Path) {
    fs::write(
        dir.join("project.toml"),
        "[document]\ntitle = \"Compat Doc\"\nauthor = \"Ada\"\ntemplate = \"general\"\n\n[build]\nentry = \"main.tex\"\n",
    )
    .expect("write project.toml");
    fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\section{Intro}\nHello letriaword.\n\\end{document}\n",
    )
    .expect("write main.tex");
}

#[test]
fn texforge_binary_runs_letria_and_warns_on_stderr() {
    let sb = sandbox();
    write_minimal_project(&sb.work);

    let letria_ver = run_bin(LETRIA, &sb, &sb.work, &["--version"]);
    let texforge_ver = run_bin(TEXFORGE, &sb, &sb.work, &["--version"]);
    assert!(letria_ver.status.success());
    assert!(texforge_ver.status.success());
    assert_eq!(texforge_ver.stdout, letria_ver.stdout);
    assert_eq!(
        String::from_utf8_lossy(&texforge_ver.stdout).trim(),
        format!("letria {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        String::from_utf8_lossy(&texforge_ver.stderr).trim(),
        EXPECTED_WARNING
    );

    let letria_stats = run_bin(LETRIA, &sb, &sb.work, &["stats", "--json"]);
    let texforge_stats = run_bin(TEXFORGE, &sb, &sb.work, &["stats", "--json"]);
    assert!(letria_stats.status.success());
    assert!(texforge_stats.status.success());
    assert_eq!(texforge_stats.stdout, letria_stats.stdout);
    let stderr_lines: Vec<String> = String::from_utf8_lossy(&texforge_stats.stderr)
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(stderr_lines, vec![EXPECTED_WARNING]);
}

#[test]
fn legacy_user_and_project_config_work_without_letria_names_and_letria_wins() {
    let sb = sandbox();

    // Seed only legacy user config, legacy project config, and a legacy cached template.
    let legacy_user_cfg = sb.home.join("texforge");
    fs::create_dir_all(&legacy_user_cfg).expect("legacy user cfg dir");
    fs::write(
        legacy_user_cfg.join("config.toml"),
        "[user]\nname = \"Legacy User\"\nemail = \"legacy@example.com\"\n\n[defaults]\nlanguage = \"english\"\n",
    )
    .expect("write legacy user config");

    fs::create_dir_all(sb.work.join(".texforge")).expect("legacy project cfg dir");
    fs::write(
        sb.work.join(".texforge/config.toml"),
        "institution = \"Legacy Institute\"\n",
    )
    .expect("write legacy project config");

    let legacy_tpl = sb.home.join(".texforge/templates/legacy-tpl");
    fs::create_dir_all(&legacy_tpl).expect("legacy tpl dir");
    fs::write(
        legacy_tpl.join("template.toml"),
        "id = \"legacy-tpl\"\nversion = \"1.0.0\"\ndisplay_name = \"Legacy\"\ndescription = \"Legacy tpl\"\n\n[[placeholders]]\nname = \"author\"\ntype = \"string\"\ndescription = \"Author\"\ndefault = \"{{user.name}}\"\n\n[[placeholders]]\nname = \"institution\"\ntype = \"string\"\ndescription = \"Inst\"\nrequired = false\n",
    )
    .expect("write legacy template.toml");
    fs::write(
        legacy_tpl.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\n{{author}} @ {{institution}}\n\\end{document}\n",
    )
    .expect("write legacy main.tex");
    fs::write(legacy_tpl.join(".local_source"), "").expect("local source marker");

    // 1. `letria config list` reads the legacy user config.
    let cfg_out = run_bin(LETRIA, &sb, &sb.work, &["config", "list"]);
    assert!(cfg_out.status.success());
    let cfg_stdout = String::from_utf8_lossy(&cfg_out.stdout);
    assert!(cfg_stdout.contains("Legacy User"), "{cfg_stdout}");

    // 2. `letria template list --local` discovers the legacy cached template.
    let tpl_list = run_bin(LETRIA, &sb, &sb.work, &["template", "list", "--local"]);
    assert!(tpl_list.status.success());
    assert!(
        String::from_utf8_lossy(&tpl_list.stdout).contains("legacy-tpl"),
        "{}",
        String::from_utf8_lossy(&tpl_list.stdout)
    );

    // 3. `letria new` uses legacy user config + legacy project config + legacy template.
    let new_legacy = run_bin(
        LETRIA,
        &sb,
        &sb.work,
        &["new", "from-legacy", "-t", "legacy-tpl"],
    );
    assert!(
        new_legacy.status.success(),
        "new from legacy failed: {}",
        String::from_utf8_lossy(&new_legacy.stderr)
    );
    let legacy_main =
        fs::read_to_string(sb.work.join("from-legacy/main.tex")).expect("read generated main.tex");
    assert!(
        legacy_main.contains("Legacy User @ Legacy Institute"),
        "{legacy_main}"
    );

    // 4. Add Letria-named counterparts: Letria wins on all three layers.
    let letria_user_cfg = sb.home.join("letria");
    fs::create_dir_all(&letria_user_cfg).expect("letria user cfg dir");
    fs::write(
        letria_user_cfg.join("config.toml"),
        "[user]\nname = \"Letria User\"\n",
    )
    .expect("write letria user config");

    fs::create_dir_all(sb.work.join(".letria")).expect("letria project cfg dir");
    fs::write(
        sb.work.join(".letria/config.toml"),
        "institution = \"Letria Institute\"\n",
    )
    .expect("write letria project config");

    let new_letria = run_bin(
        LETRIA,
        &sb,
        &sb.work,
        &["new", "from-letria", "-t", "legacy-tpl"],
    );
    assert!(
        new_letria.status.success(),
        "new with letria override failed: {}",
        String::from_utf8_lossy(&new_letria.stderr)
    );
    let letria_main =
        fs::read_to_string(sb.work.join("from-letria/main.tex")).expect("read generated main.tex");
    assert!(
        letria_main.contains("Letria User @ Letria Institute"),
        "{letria_main}"
    );
}

fn run_bin_with_spell(bin: &str, sandbox: &Sandbox, cwd: &Path, args: &[&str]) -> Output {
    Command::new(bin)
        .args(args)
        .current_dir(cwd)
        .env("HOME", &sandbox.home)
        .env("XDG_CONFIG_HOME", &sandbox.home)
        .env("GIT_CONFIG_GLOBAL", &sandbox.empty_gitconfig)
        .env("GIT_CONFIG_SYSTEM", &sandbox.empty_gitconfig)
        .env_remove("CI")
        .env_remove("RUST_TEST_THREADS")
        .env_remove("NEXTEST_RUN_ID")
        .env_remove("NEXTEST_CURRENT_RUN_ID")
        .output()
        .expect("spawn binary")
}

#[test]
fn legacy_spell_files_and_dicts_work_and_new_writes_use_letria() {
    let sb = sandbox();
    write_minimal_project(&sb.work);
    fs::write(
        sb.work.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\section{Intro}\nHello letriaword and globallegacy.\n\\end{document}\n",
    )
    .expect("write main.tex with globallegacy");

    let legacy_dicts = sb.home.join(".texforge/dicts");
    fs::create_dir_all(&legacy_dicts).expect("legacy dicts");
    fs::write(legacy_dicts.join("english.txt"), "hello\nand\nintro\n").expect("english.txt");

    fs::write(sb.home.join(".texforge/spell-words"), "globallegacy\n")
        .expect("legacy global spell-words");

    fs::create_dir_all(sb.work.join(".texforge")).expect("legacy project dir");
    fs::write(sb.work.join(".texforge/spell-words"), "letriaword\n")
        .expect("legacy project spell-words");

    // Run with test-harness env vars cleared (HOME/XDG_CONFIG_HOME are isolated
    // and english.txt is pre-seeded) so spell-checking actually runs.
    let check = run_bin_with_spell(LETRIA, &sb, &sb.work, &["check", "--deny-warnings"]);
    assert!(
        check.status.success(),
        "check failed: {}\n{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
    let check_stderr = String::from_utf8_lossy(&check.stderr);
    assert!(
        check_stderr.contains("Spell-check: checking 'english' prose against ")
            && check_stderr.contains(".texforge/dicts/english.txt"),
        "expected spell-check to actually run against the legacy dict, stderr was:\n{check_stderr}"
    );

    // When `~/.letria/spell-words` exists without `globallegacy`, Letria wins and `globallegacy` is flagged.
    fs::create_dir_all(sb.home.join(".letria")).expect("letria home dir");
    fs::write(sb.home.join(".letria/spell-words"), "otherword\n")
        .expect("letria global spell-words");
    let check_letria_wins =
        run_bin_with_spell(LETRIA, &sb, &sb.work, &["check", "--deny-warnings"]);
    assert!(
        !check_letria_wins.status.success(),
        "expected Letria global spell-words to shadow legacy spell-words"
    );
    let wins_stdout = String::from_utf8_lossy(&check_letria_wins.stdout);
    assert!(
        wins_stdout.contains("globallegacy"),
        "expected unknown word 'globallegacy', got:\n{wins_stdout}"
    );

    // `letria config set` writes new config under Letria's path, seeding legacy fields.
    let set_out = run_bin(LETRIA, &sb, &sb.work, &["config", "institution", "New Uni"]);
    assert!(set_out.status.success());
    let written = fs::read_to_string(sb.home.join("letria/config.toml")).expect("letria config");
    assert!(written.contains("New Uni"), "{written}");

    // New project spell whitelist writes under `.letria/spell-words` when none exist.
    let fresh_proj = sb.work.join("fresh");
    fs::create_dir_all(&fresh_proj).expect("fresh proj");
    write_minimal_project(&fresh_proj);
    let spell_add = run_bin(
        LETRIA,
        &sb,
        &fresh_proj,
        &["spell", "add", "--local", "newword"],
    );
    assert!(spell_add.status.success());
    assert!(fresh_proj.join(".letria/spell-words").is_file());
    assert!(!fresh_proj.join(".texforge/spell-words").exists());
}
