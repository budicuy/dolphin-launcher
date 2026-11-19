//! Command-line argument parsing and initial install focus resolution.

use hyperx_domain::{InstallCard, InstallId};

const HELP_TEXT: &str = "\
HyperX Gaming Launcher (Linux)

USAGE:
    hyperx-launcher [OPTIONS]

OPTIONS:
    --install <ID>          Focus an installation card on startup
    --fresh                 Reset launcher XDG/UMU runtime state before startup
    --no-watch              Disable dev file-watcher mode (no-op for direct binary)
    -h, --help              Print this help message and exit";

/// Parsed startup arguments for `hyperx-launcher`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliArgs {
    pub install_id: Option<String>,
    pub fresh: bool,
    pub no_watch: bool,
}

/// Top-level CLI parse result distinguishing normal launch from `--help`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Run(CliArgs),
    Help,
}

/// Returns human-readable CLI usage instructions.
pub fn usage_text() -> &'static str {
    HELP_TEXT
}

/// Parses an iterator of argv strings into either [`CliCommand::Run`] or [`CliCommand::Help`].
pub fn parse_cli_command<I: IntoIterator<Item = String>>(args: I) -> Result<CliCommand, String> {
    let mut parsed = CliArgs::default();
    let mut iter = args.into_iter();
    let _program_name = iter.next();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliCommand::Help),
            "--fresh" => parsed.fresh = true,
            "--no-watch" => parsed.no_watch = true,
            "--install" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "Missing value for --install".to_string())?;
                parsed.install_id = Some(validate_install_id(&value)?);
            }
            _ => {
                if let Some(value) = arg.strip_prefix("--install=") {
                    parsed.install_id = Some(validate_install_id(value)?);
                } else if arg.starts_with('-') {
                    return Err(format!("Unknown flag '{arg}'"));
                } else {
                    return Err(format!("Unexpected positional argument '{arg}'"));
                }
            }
        }
    }

    Ok(CliCommand::Run(parsed))
}

/// Parses an iterator of argv strings into [`CliArgs`], rejecting invalid flags or help invocations.
pub fn parse_cli_args<I: IntoIterator<Item = String>>(args: I) -> Result<CliArgs, String> {
    match parse_cli_command(args)? {
        CliCommand::Run(cli) => Ok(cli),
        CliCommand::Help => Err(usage_text().to_string()),
    }
}

fn validate_install_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Install ID for --install cannot be empty".to_string());
    }
    if trimmed.starts_with('-') {
        return Err(format!(
            "Invalid install ID '{raw}': value for --install cannot start with '-'"
        ));
    }
    Ok(raw.to_string())
}

/// Resolves an optional `--install <ID>` target against the bootstrapped library cards.
pub fn resolve_initial_install_focus(
    args: &CliArgs,
    installs: &[InstallCard],
) -> Result<Option<InstallId>, String> {
    let Some(target_id) = args.install_id.as_deref() else {
        return Ok(None);
    };

    if let Some(card) = installs.iter().find(|card| card.id == target_id) {
        Ok(Some(card.id.clone()))
    } else {
        Err(format!("Unknown install ID '{target_id}'"))
    }
}
