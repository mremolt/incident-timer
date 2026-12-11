//! Small settings window (`incident-timer settings`). Runs as its own process
//! so it doesn't fight the tray's event loop; the tray picks up the saved
//! file automatically.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use eframe::egui;

use crate::autostart::{self, Autostart};
use crate::config::{
    self, DEFAULT_MESSAGE, DEFAULT_TITLE, FileConfig, LEGACY_PRESET, PresetEdit, SharedEdit,
};
use crate::schedule::{parse_duration, parse_time_of_day};
use crate::state::{self, State};

/// One row of the preset table.
#[derive(Debug, Clone)]
struct PresetRow {
    edit: PresetEdit,
    /// The name it was loaded with, to follow a rename in the state file.
    loaded_name: Option<String>,
    /// The override fields are shown.
    expanded: bool,
}

impl PresetRow {
    fn new(edit: PresetEdit) -> Self {
        let loaded_name = (!edit.name.is_empty()).then(|| edit.name.clone());
        let expanded = has_overrides(&edit);
        PresetRow {
            edit,
            loaded_name,
            expanded,
        }
    }
}

fn has_overrides(p: &PresetEdit) -> bool {
    p.title.is_some() || p.message.is_some() || p.sound.is_some() || p.persistent.is_some()
}

#[derive(Debug, Clone, Copy)]
enum RowAction {
    Up(usize),
    Down(usize),
    Delete(usize),
}

struct Form {
    path: PathBuf,
    /// Last used preset; follows a rename.
    state_path: Option<PathBuf>,
    presets: Vec<PresetRow>,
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
    fn load(path: PathBuf, state_path: Option<PathBuf>, autostart: &dyn Autostart) -> Result<Self> {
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
            presets: preset_rows(&f),
            title: f.title.unwrap_or_default(),
            message: f.message.unwrap_or_default(),
            sound: f.sound.unwrap_or(true),
            persistent: f.persistent.unwrap_or(true),
            autostart: autostart.supported().then(|| autostart.is_enabled()),
            path,
            state_path,
            status,
        })
    }

    /// Problems that block saving, one line each.
    fn errors(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let mut seen = HashSet::new();
        for (i, row) in self.presets.iter().enumerate() {
            let p = &row.edit;
            let name = p.name.trim();
            let label = if name.is_empty() {
                errors.push(format!("Preset {} needs a name.", i + 1));
                format!("Preset {}", i + 1)
            } else {
                if !seen.insert(name) {
                    errors.push(format!("The name \"{name}\" is used twice."));
                }
                name.to_owned()
            };
            if let Err(e) = parse_duration(&p.interval) {
                errors.push(format!("{label}: {e}"));
            }
            if let Err(e) = parse_time_of_day(&p.end) {
                errors.push(format!("{label}: {e}"));
            }
        }
        errors
    }

    fn save(&self, autostart: &mut dyn Autostart) -> Result<()> {
        let opt = |v: &str| (!v.trim().is_empty()).then(|| v.trim().to_owned());
        let shared = SharedEdit {
            title: opt(&self.title),
            message: opt(&self.message),
            sound: self.sound,
            persistent: self.persistent,
        };
        let presets: Vec<PresetEdit> = self
            .presets
            .iter()
            .map(|row| PresetEdit {
                title: row.edit.title.as_deref().and_then(opt),
                message: row.edit.message.as_deref().and_then(opt),
                ..row.edit.clone()
            })
            .collect();

        // The tray re-reads the state file when the config changes, so a
        // renamed selection must be in place before the config is written.
        let old_state = self.state_path.as_deref().map(state::load);
        let renamed = old_state.as_ref().and_then(|s| self.renamed(s));
        if let (Some(path), Some(new)) = (&self.state_path, &renamed) {
            state::save(path, new)?;
        }
        if let Err(e) = config::write(&self.path, &shared, &presets) {
            if let (Some(path), Some(old), Some(_)) = (&self.state_path, &old_state, &renamed) {
                let _ = state::save(path, old);
            }
            return Err(e);
        }

        match self.autostart {
            Some(true) if !autostart.is_enabled() => autostart.enable(self.config_arg()),
            Some(false) if autostart.is_enabled() => autostart.disable(),
            _ => Ok(()),
        }
    }

    /// The state with the last used preset renamed, if it was.
    fn renamed(&self, state: &State) -> Option<State> {
        let current = state.preset.as_deref()?;
        let row = self
            .presets
            .iter()
            .find(|r| r.loaded_name.as_deref() == Some(current))?;
        let new = row.edit.name.trim();
        (new != current).then(|| State {
            preset: Some(new.to_owned()),
        })
    }

    /// Like the tray: the entry passes `--config` only for a non-default file.
    fn config_arg(&self) -> Option<&Path> {
        (config::default_config_path().as_deref() != Some(self.path.as_path()))
            .then_some(self.path.as_path())
    }

    fn add_preset(&mut self) {
        let last = self.presets.last().map(|r| r.edit.clone());
        let mut n = self.presets.len() + 1;
        let taken = |name: &str| self.presets.iter().any(|r| r.edit.name.trim() == name);
        while taken(&format!("Preset {n}")) {
            n += 1;
        }
        self.presets.push(PresetRow::new(PresetEdit {
            name: format!("Preset {n}"),
            interval: last
                .as_ref()
                .map_or_else(|| "15m".into(), |p| p.interval.clone()),
            end: last.map_or_else(|| "18:00".into(), |p| p.end),
            ..PresetEdit::default()
        }));
    }

    fn apply(&mut self, action: RowAction) {
        match action {
            RowAction::Up(i) if i > 0 => self.presets.swap(i, i - 1),
            RowAction::Down(i) if i + 1 < self.presets.len() => self.presets.swap(i, i + 1),
            RowAction::Delete(i) if self.presets.len() > 1 => {
                self.presets.remove(i);
            }
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, autostart: &mut dyn Autostart) {
        let errors = self.errors();

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Presets");
                ui.small("Picked in the tray menu (with two or more). Order = menu order.");
                ui.add_space(4.0);
                self.presets_ui(ui);
                if ui.button("+ Add preset").clicked() {
                    self.add_preset();
                }

                ui.add_space(8.0);
                ui.separator();
                ui.heading("Notifications");
                ui.small("Shared by all presets; \"Customize\" on a preset overrides them.");
                ui.add_space(4.0);
                self.shared_ui(ui);

                ui.add_space(6.0);
                let error_color = ui.visuals().error_fg_color;
                for err in &errors {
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
                    let save = egui::Button::new("Save");
                    if ui.add_enabled(errors.is_empty(), save).clicked() {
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
        });
    }

    fn presets_ui(&mut self, ui: &mut egui::Ui) {
        let count = self.presets.len();
        let shared_title = non_empty_or(&self.title, DEFAULT_TITLE).to_owned();
        let shared_message = non_empty_or(&self.message, DEFAULT_MESSAGE).to_owned();
        let (shared_sound, shared_persistent) = (self.sound, self.persistent);
        let mut action = None;

        // Plain-text buttons: egui's default fonts have no symbol glyphs.
        egui::Grid::new("presets")
            .num_columns(4)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label("Name");
                ui.label("Interval");
                ui.label("End");
                ui.end_row();
                for (i, row) in self.presets.iter_mut().enumerate() {
                    let p = &mut row.edit;
                    // A grid cell ignores `desired_width`: size the fields.
                    let height = ui.spacing().interact_size.y;
                    ui.add_sized(
                        [150.0, height],
                        egui::TextEdit::singleline(&mut p.name).id_salt(("name", i)),
                    );
                    ui.add_sized(
                        [70.0, height],
                        egui::TextEdit::singleline(&mut p.interval)
                            .id_salt(("interval", i))
                            .hint_text("15m"),
                    );
                    ui.add_sized(
                        [60.0, height],
                        egui::TextEdit::singleline(&mut p.end)
                            .id_salt(("end", i))
                            .hint_text("17:00"),
                    );
                    ui.horizontal(|ui| {
                        ui.push_id(i, |ui| {
                            let label = if has_overrides(&row.edit) {
                                "Customized"
                            } else {
                                "Customize"
                            };
                            ui.toggle_value(&mut row.expanded, label)
                                .on_hover_text("Own notification settings for this preset");
                            if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                                action = Some(RowAction::Up(i));
                            }
                            if ui
                                .add_enabled(i + 1 < count, egui::Button::new("Down"))
                                .clicked()
                            {
                                action = Some(RowAction::Down(i));
                            }
                            if ui
                                .add_enabled(count > 1, egui::Button::new("Delete"))
                                .clicked()
                            {
                                action = Some(RowAction::Delete(i));
                            }
                        });
                    });
                    ui.end_row();
                }
            });

        for (i, row) in self.presets.iter_mut().enumerate() {
            if !row.expanded {
                continue;
            }
            ui.add_space(6.0);
            let name = row.edit.name.trim();
            let name = if name.is_empty() { "(no name)" } else { name };
            ui.label(egui::RichText::new(format!("{name}: own notification settings")).strong());
            ui.push_id(("overrides", i), |ui| {
                ui.indent("overrides", |ui| {
                    overrides_ui(
                        ui,
                        &mut row.edit,
                        (&shared_title, &shared_message),
                        (shared_sound, shared_persistent),
                    );
                });
            });
        }
        if let Some(action) = action {
            self.apply(action);
        }
    }

    fn shared_ui(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("shared")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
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
    }
}

/// A preset's own notification settings; empty / "Shared" uses the shared
/// value (shown as the hint).
fn overrides_ui(
    ui: &mut egui::Ui,
    p: &mut PresetEdit,
    (title, message): (&str, &str),
    (sound, persistent): (bool, bool),
) {
    egui::Grid::new("overrides")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Title");
            text_override(ui, &mut p.title, title);
            ui.end_row();
            ui.label("Message");
            text_override(ui, &mut p.message, message);
            ui.end_row();
            ui.label("Sound");
            flag_override(ui, "sound", &mut p.sound, sound);
            ui.end_row();
            ui.label("Keep on screen");
            flag_override(ui, "persistent", &mut p.persistent, persistent);
            ui.end_row();
        });
}

fn text_override(ui: &mut egui::Ui, value: &mut Option<String>, shared: &str) {
    let mut text = value.clone().unwrap_or_default();
    ui.add(
        egui::TextEdit::singleline(&mut text)
            .hint_text(shared)
            .desired_width(300.0),
    );
    *value = (!text.is_empty()).then_some(text);
}

fn flag_override(ui: &mut egui::Ui, id: &str, value: &mut Option<bool>, shared: bool) {
    let label = |v: Option<bool>| match v {
        None if shared => "Shared (on)",
        None => "Shared (off)",
        Some(true) => "On",
        Some(false) => "Off",
    };
    egui::ComboBox::from_id_salt(id)
        .selected_text(label(*value))
        .show_ui(ui, |ui| {
            for v in [None, Some(true), Some(false)] {
                ui.selectable_value(value, v, label(v));
            }
        });
}

fn non_empty_or<'a>(s: &'a str, default: &'a str) -> &'a str {
    if s.trim().is_empty() { default } else { s }
}

/// The table rows for a loaded file. An old single-timer file shows as one
/// preset (written in the new format on Save); an empty one gets a default.
fn preset_rows(f: &FileConfig) -> Vec<PresetRow> {
    let rows: Vec<PresetRow> = if f.presets.is_empty() {
        f.effective_presets()
            .into_iter()
            .map(|p| PresetEdit {
                origin: None,
                name: p.name.unwrap_or_else(|| LEGACY_PRESET.to_owned()),
                interval: p.interval.unwrap_or_default(),
                end: p.end.unwrap_or_default(),
                ..PresetEdit::default()
            })
            .map(PresetRow::new)
            .collect()
    } else {
        f.presets
            .iter()
            .enumerate()
            .map(|(i, p)| PresetEdit {
                origin: Some(i),
                name: p.name.clone().unwrap_or_default(),
                interval: p.interval.clone().unwrap_or_default(),
                end: p.end.clone().unwrap_or_default(),
                title: p.title.clone(),
                message: p.message.clone(),
                sound: p.sound,
                persistent: p.persistent,
            })
            .map(PresetRow::new)
            .collect()
    };
    if rows.is_empty() {
        let mut row = PresetRow::new(PresetEdit {
            name: LEGACY_PRESET.to_owned(),
            interval: "15m".into(),
            end: "18:00".into(),
            ..PresetEdit::default()
        });
        row.loaded_name = None;
        return vec![row];
    }
    rows
}

pub fn run(path: PathBuf) -> Result<()> {
    let mut autostart = autostart::system();
    let mut form = Form::load(path, state::default_path(), &autostart)?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Incident Timer Settings")
            .with_app_id("incident-timer")
            .with_inner_size([600.0, 640.0])
            .with_min_inner_size([520.0, 360.0])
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

    /// A fresh directory per test (tests run in parallel in one process).
    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "incident-timer-test-{}-settings-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(form: &Form) -> Vec<&str> {
        form.presets.iter().map(|r| r.edit.name.as_str()).collect()
    }

    #[test]
    fn saves_start_at_login_with_the_config() {
        let dir = test_dir("autostart");
        let path = dir.join("config.toml");
        let mut autostart = FakeAutostart::default();
        let mut form = Form::load(path.clone(), None, &autostart).unwrap();
        assert_eq!(form.autostart, Some(false));
        assert_eq!(names(&form), ["Default"]);
        form.presets[0].edit.interval = "20m".into();
        form.autostart = Some(true);
        form.save(&mut autostart).unwrap();
        assert!(autostart.enabled);
        // Not the default location: the entry must name this file.
        assert_eq!(autostart.enables, vec![Some(path.clone())]);
        form.autostart = Some(false);
        form.save(&mut autostart).unwrap();
        assert!(!autostart.enabled);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("interval = \"20m\""), "{saved}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn adds_reorders_and_deletes_presets() {
        let dir = test_dir("presets");
        let path = dir.join("config.toml");
        let mut autostart = FakeAutostart::default();
        let mut form = Form::load(path.clone(), None, &autostart).unwrap();
        form.add_preset();
        form.add_preset();
        assert_eq!(names(&form), ["Default", "Preset 2", "Preset 3"]);
        assert_eq!(form.presets[2].edit.interval, "15m");
        form.apply(RowAction::Up(2));
        form.apply(RowAction::Delete(0));
        form.apply(RowAction::Up(0)); // no-op at the top
        assert_eq!(names(&form), ["Preset 3", "Preset 2"]);
        form.presets[0].edit.sound = Some(false);
        form.save(&mut autostart).unwrap();

        let form = Form::load(path, None, &autostart).unwrap();
        assert_eq!(names(&form), ["Preset 3", "Preset 2"]);
        assert_eq!(form.presets[0].edit.sound, Some(false));
        assert!(form.presets[0].expanded && !form.presets[1].expanded);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn invalid_presets_block_saving() {
        let dir = test_dir("invalid");
        let mut form =
            Form::load(dir.join("config.toml"), None, &FakeAutostart::default()).unwrap();
        assert_eq!(form.errors(), Vec::<String>::new());
        form.add_preset();
        form.presets[1].edit.name = "Default ".into();
        form.presets[0].edit.end = "25:00".into();
        let errors = form.errors();
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].starts_with("Default: invalid end time"));
        assert!(errors[1].contains("used twice"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn renaming_the_last_used_preset_updates_the_state() {
        let dir = test_dir("rename");
        let path = dir.join("config.toml");
        let state_path = dir.join("state.toml");
        let mut autostart = FakeAutostart::default();
        let mut form = Form::load(path.clone(), Some(state_path.clone()), &autostart).unwrap();
        form.add_preset();
        form.save(&mut autostart).unwrap();
        let picked = State {
            preset: Some("Preset 2".into()),
        };
        state::save(&state_path, &picked).unwrap();

        let mut form = Form::load(path.clone(), Some(state_path.clone()), &autostart).unwrap();
        form.presets[1].edit.name = "Night".into();
        form.save(&mut autostart).unwrap();
        assert_eq!(state::load(&state_path).preset.as_deref(), Some("Night"));

        // Renaming another preset leaves it alone.
        let mut form = Form::load(path, Some(state_path.clone()), &autostart).unwrap();
        form.presets[0].edit.name = "Day".into();
        form.save(&mut autostart).unwrap();
        assert_eq!(state::load(&state_path).preset.as_deref(), Some("Night"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_old_file_shows_as_preset_default_and_is_converted() {
        let dir = test_dir("legacy");
        let path = dir.join("config.toml");
        std::fs::write(&path, "interval = \"5m\"\nend = \"06:00\"\ntitle = \"T\"\n").unwrap();
        let mut autostart = FakeAutostart::default();
        let form = Form::load(path.clone(), None, &autostart).unwrap();
        assert_eq!(names(&form), ["Default"]);
        assert_eq!(form.presets[0].edit.interval, "5m");
        assert_eq!(form.title, "T");
        form.save(&mut autostart).unwrap();
        let f = config::load(&path, true).unwrap();
        assert!(!f.is_legacy());
        assert_eq!(f.presets[0].name.as_deref(), Some("Default"));
        assert_eq!(f.presets[0].end.as_deref(), Some("06:00"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_repaired() {
        let dir = test_dir("broken");
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "sound = false\n[[preset]]\nname = \"A\"\ninterval = \"5m\"\nend = 17:00\n",
        )
        .unwrap();
        let mut autostart = FakeAutostart::default();
        let mut form = Form::load(path.clone(), None, &autostart).unwrap();
        assert!(matches!(form.status, Some(Err(_))));
        assert_eq!(names(&form), ["A"]);
        assert!(!form.sound);
        form.presets[0].edit.end = "17:00".into();
        form.save(&mut autostart).unwrap();
        let f = config::load(&path, true).unwrap();
        assert_eq!(f.presets[0].end.as_deref(), Some("17:00"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
