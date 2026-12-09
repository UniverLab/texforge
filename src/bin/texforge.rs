//! Compatibility binary alias: runs `letria` after printing a deprecation notice.

fn main() -> anyhow::Result<()> {
    letria::install_closed_pipe_hook();
    eprintln!("warning: TeXForge is now Letria; use `letria`.");
    letria::run()
}
