mod cli;
mod dialog;
mod settings;
mod ui;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "nod", version, about = "Sign commits only when you say yes, on this PC or on your phone")]
struct Args {
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Open the window (also what `nod` does with no command)
    Settings {
        /// home, devices, activity or settings
        #[arg(long)]
        page: Option<String>,
    },
    /// Show how Nod is set up
    Status,
    /// List the commits in your name that did not come through Nod
    ///
    /// Looks at everything on this branch that is not pushed yet, or at the commits you name.
    /// Ends with an error if it finds any, so it can guard a push.
    Check {
        /// For example main..my-branch, or HEAD for the whole history
        commits: Option<String>,
    },
    /// Point git at Nod
    Install,
    /// Put git's settings back as they were
    Uninstall,
    /// Print the public keys to add to GitHub
    Keys,
    /// Read or change a setting
    Config {
        #[command(subcommand)]
        action: ConfigCmd,
    },
    /// Test or unlink a phone
    Phone {
        #[command(subcommand)]
        action: PhoneCmd,
    },
    /// End the open batch, so that the next commit asks again
    EndBatch,
    /// Ask about one commit (used by nod-sign)
    #[command(hide = true)]
    Prompt,
}

#[derive(Subcommand)]
enum ConfigCmd {
    Get { name: String },
    Set { name: String, value: String },
}

#[derive(Subcommand)]
enum PhoneCmd {
    /// Send a test commit and wait for the phone to sign it
    Test { name: Option<String> },
    /// Stop a phone from approving commits
    Unlink { name: Option<String> },
}

fn main() {
    nod_windows::leave_out_current_folder();
    let result = match Args::parse().command {
        None => std::process::exit(settings::run(None)),
        Some(Cmd::Settings { page }) => std::process::exit(settings::run(page.as_deref())),
        Some(Cmd::Prompt) => std::process::exit(dialog::run()),
        Some(Cmd::Status) => cli::status(),
        Some(Cmd::Check { commits }) => cli::check(commits.as_deref()),
        Some(Cmd::Install) => cli::install(),
        Some(Cmd::Uninstall) => cli::uninstall(),
        Some(Cmd::Keys) => cli::keys(),
        Some(Cmd::Config { action: ConfigCmd::Get { name } }) => cli::config_get(&name),
        Some(Cmd::Config { action: ConfigCmd::Set { name, value } }) => cli::config_set(&name, &value),
        Some(Cmd::Phone { action: PhoneCmd::Test { name } }) => cli::phone_test(name.as_deref()),
        Some(Cmd::Phone { action: PhoneCmd::Unlink { name } }) => cli::phone_unlink(name.as_deref()),
        Some(Cmd::EndBatch) => cli::end_batch(),
    };
    if let Err(e) = result {
        eprintln!("nod: {e:#}");
        std::process::exit(1);
    }
}
