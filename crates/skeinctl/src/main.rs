// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skeinctl`: Skein command-line tool (07 §6.3). Subcommands arrive with S7.09.

use clap::Parser;

#[derive(Debug, Parser)]
#[command(name = "skeinctl", version = skein_common::VERSION, about = "Skein command-line tool")]
struct Cli {}

fn main() {
    let _cli = Cli::parse();
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn version_flag_prints_version() {
        let err = Cli::try_parse_from(["skeinctl", "--version"]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::DisplayVersion);
        assert!(err.to_string().contains(skein_common::VERSION));
    }
}
