//! `nicemailer core stop` and `nicemailer core start`: the core of the app,
//! run by launchd as the agent `eu.nicemailer.core` (`docs/app-bundle.md`,
//! "Stopping it"). The logic lives in `nm-client` (`launchd`), shared with
//! `nicemailer-tui --start-core` (`specifications/tui.md`, section 5.2); this
//! module only keeps the clap subcommand.

use std::path::Path;

use anyhow::Result;
use clap::Subcommand;

/// `nicemailer core …`.
#[derive(Subcommand)]
pub enum CoreAction {
    /// Stop the core of the app: it finishes its work and leaves. It starts
    /// again with `nicemailer core start`, when the app is opened or comes
    /// back to the front, and at the next session.
    Stop,
    /// Start the core of the app, and wait until it answers.
    Start,
}

/// Runs `nicemailer core …` on the mailbox the command was given.
pub fn run(data_dir: &Path, action: CoreAction) -> Result<()> {
    match action {
        CoreAction::Stop => nm_client::launchd::stop(data_dir),
        CoreAction::Start => nm_client::launchd::start(data_dir),
    }
}
