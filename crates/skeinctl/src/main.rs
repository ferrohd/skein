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
mod tests;
