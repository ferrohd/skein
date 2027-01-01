// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! std's command in a file that does not import genl's: its `new` as a function value is no typed
//! number.

use std::process::Command;

/// What makes a command of a program's path.
pub fn spawner() -> fn(&str) -> Command {
    Command::new
}
