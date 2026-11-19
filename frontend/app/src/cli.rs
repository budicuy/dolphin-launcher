//! Command-line argument parsing for `hyperx-launcher`.

const HELP_TEXT: &str = "\
HyperX Gaming Launcher (Linux)

USAGE:
    hyperx-launcher [OPTIONS]

OPTIONS:
    -h, --help              Print this help message and exit";

/// Top-level CLI parse result distinguishing normal launch from `--help`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliCommand {
    Run,
    Help,
}

/// Returns human-readable CLI usage instructions.
pub fn usage_text() -> &'static str {
    HELP_TEXT
}

/// Parses an iterator of argv strings into either [`CliCommand::Run`] or [`CliCommand::Help`].
pub fn parse_cli_command<I: IntoIterator<Item = String>>(args: I) -> Result<CliCommand, String> {
    let mut iter = args.into_iter();
    let _program_name = iter.next();

    if let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliCommand::Help),
            _ if arg.starts_with('-') => return Err(format!("Unknown flag '{arg}'")),
            _ => return Err(format!("Unexpected positional argument '{arg}'")),
        }
    }

    Ok(CliCommand::Run)
}
