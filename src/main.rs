mod autostart;
mod config;
mod notify;
mod schedule;
mod settings_ui;
mod timer;
mod tray;

// Only depended on to enable client-side window decorations on Wayland.
use winit as _;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use jiff::ZonedDateTime;

use config::{Notice, Overrides};
use schedule::format_duration;
use timer::{Event, Timer};

/// Periodically reminds you via native desktop notifications to check for new incidents.
/// Exits automatically at the configured end time.
#[derive(Parser, Debug)]
#[command(version, args_conflicts_with_subcommands = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,

    /// Reminder interval, e.g. 15m, 1h30m, 90s (plain number = minutes, max 24h)
    #[arg(short, long, value_name = "DURATION")]
    interval: Option<String>,

    /// End of shift (24h HH:MM); the timer exits then. If already past, means tomorrow
    #[arg(short, long, value_name = "HH:MM")]
    end: Option<String>,

    /// Notification title
    #[arg(short, long)]
    title: Option<String>,

    /// Notification text
    #[arg(short, long)]
    message: Option<String>,

    /// Don't play a sound with notifications
    #[arg(long)]
    no_sound: bool,

    /// Let reminders auto-hide. By default they stay on screen until dismissed
    /// (critical urgency on GNOME, reminder toast on Windows; on macOS this
    /// depends on the app's alert style in System Settings)
    #[arg(long)]
    no_persistent: bool,

    /// Use this config file instead of the default location
    #[arg(short, long, value_name = "PATH", global = true)]
    config: Option<PathBuf>,

    /// Send one test notification and exit
    #[arg(long)]
    test: bool,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Run in the top bar / system tray with countdown and menu
    Tray,
    /// Open the settings window
    Settings,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<()> {
    let default_path = config::default_config_path();
    let path_text = default_path
        .as_ref()
        .map_or_else(|| "<unknown>".into(), |p| p.display().to_string());

    let matches = Cli::command()
        .after_help(format!(
            "Settings not given as flags are read from the config file:\n  {path_text}\n\n\
             Example config.toml:\n  interval = \"15m\"\n  end      = \"17:00\"\n  \
             title    = \"Incident check\"\n  message  = \"Look for new incidents in the queue.\"\n  \
             sound    = true\n  persistent = true\n\n--interval and --end are required, either as flags or in the config.\n\n\
Run `incident-timer tray` for the top bar app (countdown, start/stop, settings)."
        ))
        .get_matches();
    let cli = Cli::from_arg_matches(&matches)?;

    let (config_path, explicit) = match (&cli.config, default_path) {
        (Some(p), _) => (p.clone(), true),
        (None, Some(p)) => (p, false),
        (None, None) => (PathBuf::new(), false),
    };
    if !explicit && !config_path.as_os_str().is_empty() {
        match config::create_if_missing(&config_path) {
            Ok(true) => println!(
                "Created config file: {}\nEdit it to set your defaults (interval and end are required).\n",
                config_path.display()
            ),
            Ok(false) => {}
            Err(e) => eprintln!("warning: {e:#}"),
        }
    }

    match cli.command {
        Some(Cmd::Tray) => return tray::run(require_path(&config_path)?, explicit),
        Some(Cmd::Settings) => return settings_ui::run(require_path(&config_path)?),
        None => {}
    }

    let file = if config_path.as_os_str().is_empty() {
        config::FileConfig::default()
    } else {
        config::load(&config_path, explicit)?
    };

    let overrides = Overrides {
        interval: cli.interval,
        end: cli.end,
        title: cli.title,
        message: cli.message,
        no_sound: cli.no_sound,
        no_persistent: cli.no_persistent,
    };

    if cli.test {
        let notice = config::resolve_notice(&overrides, &file);
        notify::send(&notice)?;
        println!("Test notification sent.");
        return Ok(());
    }

    let settings = config::resolve(&overrides, &file, &config_path.display().to_string())?;
    run_timer(&settings);
    Ok(())
}

fn require_path(p: &std::path::Path) -> Result<PathBuf> {
    anyhow::ensure!(
        !p.as_os_str().is_empty(),
        "no config directory found; pass --config"
    );
    Ok(p.to_owned())
}

fn run_timer(s: &config::Settings) {
    let mut timer = Timer::start(ZonedDateTime::now(), s.interval, s.end);
    println!(
        "Reminding every {} until {}. Press Ctrl+C to stop.",
        format_duration(s.interval),
        timer.end_at().strftime("%a %H:%M")
    );

    let mut count = 0u32;
    loop {
        if timer.ends_next() {
            print_status(&format!(
                "Next: end of shift at {}",
                timer.end_at().strftime("%H:%M")
            ));
        } else {
            print_status(&format!(
                "Next reminder at {}",
                timer.next_event().strftime("%H:%M:%S")
            ));
        }
        sleep_until(timer.next_event());
        match timer.tick(&ZonedDateTime::now()) {
            Some(Event::Reminder) => {
                count += 1;
                println!(
                    "\r[{}] Reminder #{count}            ",
                    ZonedDateTime::now().strftime("%H:%M:%S")
                );
                deliver(&s.notice);
            }
            Some(Event::Finished) => break,
            None => {}
        }
    }

    println!(
        "\r[{}] Final reminder (end time reached), stopping.      ",
        ZonedDateTime::now().strftime("%H:%M:%S")
    );
    deliver(
        &s.notice
            .final_reminder(&timer.end_at().strftime("%H:%M").to_string()),
    );
}

fn deliver(notice: &Notice) {
    if let Err(e) = notify::send(notice) {
        // Fall back to the terminal bell so a broken notification daemon isn't silent.
        eprintln!("\x07warning: {e:#}");
    }
}

fn print_status(text: &str) {
    print!("\r{text}   ");
    let _ = std::io::stdout().flush();
}

/// Sleeps in short chunks against the wall clock, so suspend/resume and
/// clock changes are noticed within a few seconds.
fn sleep_until(target: &ZonedDateTime) {
    const MAX_CHUNK: Duration = Duration::from_secs(5);
    loop {
        let remaining = target.duration_since(&ZonedDateTime::now());
        let Ok(remaining) = Duration::try_from(remaining) else {
            return;
        };
        if remaining.is_zero() {
            return;
        }
        std::thread::sleep(remaining.min(MAX_CHUNK));
    }
}
