// A tray app: no console window on Windows (stdout/stderr go nowhere there).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod autostart;
mod config;
mod logfile;
mod notify;
mod schedule;
mod settings_ui;
mod state;
mod timer;
mod tray;

// Only depended on to enable client-side window decorations on Wayland.
use winit as _;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};

use autostart::Autostart;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};

/// Lives in the top bar / system tray and periodically reminds you via native
/// desktop notifications to check for new incidents, until the end of your shift.
#[derive(Parser, Debug)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,

    /// Use this config file instead of the default location
    #[arg(short, long, value_name = "PATH", global = true)]
    config: Option<PathBuf>,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Run in the top bar / system tray (the default without a command)
    #[command(hide = true)]
    Tray,
    /// Open the settings window
    Settings,
    /// Send one test notification (of the last used preset) and exit
    Test,
    /// Start the tray at login (passes --config on if given)
    Autostart {
        #[arg(value_enum, default_value_t = AutostartCmd::Status)]
        action: AutostartCmd,
    },
}

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
enum AutostartCmd {
    Enable,
    Disable,
    Status,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            report_error(&e);
            ExitCode::from(2)
        }
    }
}

/// Prints a fatal error. On Windows there's no console (stderr goes
/// nowhere), so it's also shown as a notification there.
fn report_error(e: &anyhow::Error) {
    logfile::error(format_args!("{e:#}"));
    if cfg!(windows) {
        let notice = config::Notice {
            title: "Incident Timer".to_owned(),
            message: format!("{e:#}"),
            sound: false,
            persistent: false,
        };
        let _ = notify::send(&notice);
    }
}

fn run() -> Result<()> {
    let default_path = config::default_config_path();
    let path_text = default_path
        .as_ref()
        .map_or_else(|| "<unknown>".into(), |p| p.display().to_string());

    let matches = Cli::command()
        .after_help(format!(
            "Without a command, runs in the top bar / system tray.\n\n\
             Settings are read from the config file (edit it via the tray's Settings… entry):\n  \
             {path_text}"
        ))
        .get_matches();
    let cli = Cli::from_arg_matches(&matches)?;

    let explicit = cli.config.is_some();
    // None only if there's no --config and the OS has no config directory.
    let config_path = cli.config.or(default_path);

    match cli.command {
        None | Some(Cmd::Tray) => {
            let path = require_path(config_path)?;
            tray::run(if explicit {
                tray::ConfigFile::explicit(path)
            } else {
                tray::ConfigFile::default_location(path)
            })
        }
        Some(Cmd::Settings) => settings_ui::run(require_path(config_path)?),
        Some(Cmd::Autostart { action }) => {
            let mut a = autostart::system();
            if !a.supported() {
                anyhow::bail!("start at login is not supported here");
            }
            match action {
                AutostartCmd::Enable => {
                    // Only an explicit --config is passed on to the entry.
                    a.enable(config_path.filter(|_| explicit).as_deref())?;
                }
                AutostartCmd::Disable => a.disable()?,
                AutostartCmd::Status => {}
            }
            match (a.is_enabled(), a.target()) {
                (true, Some(exe)) => println!("Start at login: enabled ({})", exe.display()),
                (true, None) => println!("Start at login: enabled"),
                (false, _) => println!("Start at login: disabled"),
            }
            Ok(())
        }
        Some(Cmd::Test) => {
            let file = match &config_path {
                Some(p) => config::load(p, explicit)?,
                None => config::FileConfig::default(),
            };
            // The last used preset's notification, else the shared one.
            let selected = state::default_path().and_then(|p| state::load(&p).preset);
            let notice = match config::resolve(&file, "") {
                Ok(settings) => settings.preset(selected.as_deref()).notice.clone(),
                Err(_) => config::resolve_notice(&file, None),
            };
            notify::request_permission();
            notify::send(&notice)?;
            println!("Test notification sent.");
            Ok(())
        }
    }
}

fn require_path(p: Option<PathBuf>) -> Result<PathBuf> {
    p.context("no config directory found; pass --config")
}
