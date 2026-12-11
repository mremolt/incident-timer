//! Small settings window (`incident-timer settings`). Runs as its own process
//! so it doesn't fight the tray's event loop; the tray picks up the saved
//! file automatically.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use eframe::egui;

use crate::autostart::{self, Autostart};
use crate::config::{self, DEFAULT_MESSAGE, DEFAULT_TITLE};
use crate::schedule::{parse_duration, parse_time_of_day};

struct Form {
    path: PathBuf,
    interval: String,
    end: String,
    title: String,
    message: String,
    sound: bool,
    persistent: bool,
    /// Start at login; `None` where it isn't supported. Applied on Save.
    autostart: Option<bool>,
    status: Option<Result<String, String>>,
}

impl Form {
    /// Opens even if the file is invalid (salvaging what it can), so a broken
    /// config can be repaired from the tray instead of leaving it stuck.
    fn load(path: PathBuf, autostart: &dyn Autostart) -> Result<Self> {
        config::create_if_missing(&path)?;
        let (f, status) = match config::load(&path, true) {
            Ok(f) => (f, None),
            Err(e) => {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let msg = format!("{e:#}\n\nCheck the values below and save to repair the file.");
                (config::salvage(&text), Some(Err(msg)))
            }
        };
        Ok(Form {
            interval: f.interval.unwrap_or_default(),
            end: f.end.unwrap_or_default(),
            title: f.title.unwrap_or_default(),
            message: f.message.unwrap_or_default(),
            sound: f.sound.unwrap_or(true),
            persistent: f.persistent.unwrap_or(true),
            autostart: autostart.supported().then(|| autostart.is_enabled()),
            path,
            status,
        })
    }

    fn interval_error(&self) -> Option<String> {
        parse_duration(&self.interval).err().map(|e| e.to_string())
    }

    fn end_error(&self) -> Option<String> {
        parse_time_of_day(&self.end).err().map(|e| e.to_string())
    }

    fn save(&self, autostart: &mut dyn Autostart) -> Result<()> {
        let s = |v: &str| Some(toml::Value::String(v.trim().to_owned()));
        let opt = |v: &str| (!v.trim().is_empty()).then(|| s(v)).flatten();
        config::write_keys(
            &self.path,
            &[
                ("interval", s(&self.interval)),
                ("end", s(&self.end)),
                ("title", opt(&self.title)),
                ("message", opt(&self.message)),
                ("sound", Some(toml::Value::Boolean(self.sound))),
                ("persistent", Some(toml::Value::Boolean(self.persistent))),
            ],
        )?;
        match self.autostart {
            Some(true) if !autostart.is_enabled() => autostart.enable(self.config_arg()),
            Some(false) if autostart.is_enabled() => autostart.disable(),
            _ => Ok(()),
        }
    }

    /// Like the tray: the entry passes `--config` only for a non-default file.
    fn config_arg(&self) -> Option<&Path> {
        (config::default_config_path().as_deref() != Some(self.path.as_path()))
            .then_some(self.path.as_path())
    }

    fn ui(&mut self, ui: &mut egui::Ui, autostart: &mut dyn Autostart) {
        let interval_err = self.interval_error();
        let end_err = self.end_error();

        egui::CentralPanel::default().show(ui, |ui| {
            egui::Grid::new("settings")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Interval");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.interval)
                            .hint_text("15m, 1h30m, 90s")
                            .desired_width(340.0),
                    );
                    ui.end_row();

                    ui.label("End time");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.end)
                            .hint_text("17:00")
                            .desired_width(340.0),
                    );
                    ui.end_row();

                    ui.label("Title");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.title)
                            .hint_text(DEFAULT_TITLE)
                            .desired_width(340.0),
                    );
                    ui.end_row();

                    ui.label("Message");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.message)
                            .hint_text(DEFAULT_MESSAGE)
                            .desired_width(340.0),
                    );
                    ui.end_row();

                    ui.label("");
                    ui.checkbox(&mut self.sound, "Play sound");
                    ui.end_row();

                    ui.label("");
                    ui.checkbox(
                        &mut self.persistent,
                        "Keep reminders on screen until dismissed",
                    );
                    ui.end_row();

                    if let Some(on) = self.autostart.as_mut() {
                        ui.label("");
                        ui.checkbox(on, "Start at login");
                        ui.end_row();
                    }
                });

            ui.add_space(6.0);
            let error_color = ui.visuals().error_fg_color;
            for err in [&interval_err, &end_err].into_iter().flatten() {
                ui.colored_label(error_color, err);
            }
            match &self.status {
                Some(Ok(msg)) => {
                    ui.label(msg);
                }
                Some(Err(msg)) => {
                    ui.colored_label(error_color, msg);
                }
                None => {}
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let valid = interval_err.is_none() && end_err.is_none();
                if ui.add_enabled(valid, egui::Button::new("Save")).clicked() {
                    self.status = Some(match self.save(autostart) {
                        Ok(()) => {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            Ok("Saved.".into())
                        }
                        Err(e) => Err(format!("{e:#}")),
                    });
                }
                if ui.button("Cancel").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });

            ui.add_space(8.0);
            ui.small(format!("Config file: {}", self.path.display()));
        });
    }
}

pub fn run(path: PathBuf) -> Result<()> {
    let mut autostart = autostart::system();
    let mut form = Form::load(path, &autostart)?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Incident Timer Settings")
            .with_app_id("incident-timer")
            .with_inner_size([480.0, 330.0])
            .with_resizable(false)
            .with_maximize_button(false),
        ..Default::default()
    };
    eframe::run_ui_native("Incident Timer Settings", options, move |ui, _frame| {
        form.ui(ui, &mut autostart);
    })
    .map_err(|e| anyhow!("cannot open settings window: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeAutostart {
        enabled: bool,
        enables: Vec<Option<PathBuf>>,
    }
    impl Autostart for FakeAutostart {
        fn supported(&self) -> bool {
            true
        }
        fn is_enabled(&self) -> bool {
            self.enabled
        }
        fn target(&self) -> Option<PathBuf> {
            None
        }
        fn enable(&mut self, config: Option<&Path>) -> Result<()> {
            self.enables.push(config.map(Path::to_owned));
            self.enabled = true;
            Ok(())
        }
        fn disable(&mut self) -> Result<()> {
            self.enabled = false;
            Ok(())
        }
    }

    #[test]
    fn saves_start_at_login_with_the_config() {
        let dir = std::env::temp_dir().join(format!(
            "incident-timer-test-{}-settings",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");
        let mut autostart = FakeAutostart::default();
        let mut form = Form::load(path.clone(), &autostart).unwrap();
        assert_eq!(form.autostart, Some(false));
        form.interval = "15m".into();
        form.end = "17:00".into();
        form.autostart = Some(true);
        form.save(&mut autostart).unwrap();
        assert!(autostart.enabled);
        // Not the default location: the entry must name this file.
        assert_eq!(autostart.enables, vec![Some(path.clone())]);
        form.autostart = Some(false);
        form.save(&mut autostart).unwrap();
        assert!(!autostart.enabled);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("interval = \"15m\""), "{saved}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
