mod store;

use eframe::egui;
use std::time::{Duration, Instant};
use store::{Contents, Entry, Session, Vault};
use zeroize::Zeroizing;

struct App {
    vault: Vault,
    creating: bool,
    master: Zeroizing<String>,
    confirm: Zeroizing<String>,
    session: Option<Session>,
    editing: Entry,
    selected: Option<String>,
    confirm_delete: bool,
    message: &'static str,
    last_activity: Instant,
}

impl App {
    fn new(vault: Vault, creating: bool) -> Self {
        Self {
            vault,
            creating,
            master: Default::default(),
            confirm: Default::default(),
            session: None,
            editing: blank(),
            selected: None,
            confirm_delete: false,
            message: "",
            last_activity: Instant::now(),
        }
    }

    fn lock(&mut self) {
        self.master = Default::default();
        self.confirm = Default::default();
        self.editing = blank();
        self.session = None;
        self.selected = None;
        self.confirm_delete = false;
        self.message = "Vault locked.";
    }

    fn unlock(&mut self) {
        let result = if self.creating {
            if self.master.chars().count() < 16 || self.master.as_str() != self.confirm.as_str() {
                self.message = "Use matching passphrases of at least 16 characters.";
                return;
            }
            self.vault.create(&self.master)
        } else {
            self.vault.read(&self.master)
        };
        self.master = Default::default();
        self.confirm = Default::default();
        match result {
            Ok(session) => {
                self.creating = false;
                self.session = Some(session);
                self.last_activity = Instant::now();
                self.message = "";
            }
            Err(error) => {
                self.message = error;
            }
        }
    }

    fn save(&mut self) {
        let service = self.editing.service.trim();
        if service.is_empty()
            || self.editing.username.is_empty()
            || self.editing.password.is_empty()
        {
            self.message = "Enter a service, username and password.";
            return;
        }
        let entries = &self.session.as_ref().unwrap().contents.entries;
        if entries.iter().any(|entry| entry.service == service)
            && self.selected.as_deref() != Some(service)
        {
            self.message = "Select the existing entry before replacing it.";
            return;
        }
        let mut next = Contents::default();
        next.entries = entries
            .iter()
            .filter(|entry| Some(entry.service.as_str()) != self.selected.as_deref())
            .cloned()
            .collect();
        let mut edited = self.editing.clone();
        edited.service = service.to_owned();
        next.entries.push(edited);
        match self.vault.save(self.session.as_mut().unwrap(), next) {
            Ok(()) => {
                self.editing = blank();
                self.selected = None;
                self.confirm_delete = false;
                self.message = "Saved.";
            }
            Err(error) => self.message = error,
        }
    }

    fn delete_selected(&mut self) {
        let Some(service) = self.selected.as_deref() else {
            return;
        };
        let mut next = Contents::default();
        next.entries = self
            .session
            .as_ref()
            .unwrap()
            .contents
            .entries
            .iter()
            .filter(|entry| entry.service != service)
            .cloned()
            .collect();
        self.confirm_delete = false;
        match self.vault.save(self.session.as_mut().unwrap(), next) {
            Ok(()) => {
                self.editing = blank();
                self.selected = None;
                self.message = "Entry deleted.";
            }
            Err(error) => self.message = error,
        }
    }
}

fn blank() -> Entry {
    Entry {
        service: String::new(),
        username: String::new(),
        password: String::new(),
    }
}

fn masked_input(ui: &mut egui::Ui, text: &mut String) {
    let mut edit = egui::TextEdit::singleline(text).password(true).show(ui);
    edit.state.clear_undoer();
    edit.state.store(ui.ctx(), edit.response.id);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                !matches!(
                    event,
                    egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
                )
            });
        });
        if self.session.is_some() {
            let (focused, active) = ctx.input(|input| {
                (
                    input.viewport().focused != Some(false),
                    input.pointer.any_pressed()
                        || input.events.iter().any(|event| {
                            matches!(
                                event,
                                egui::Event::Key { pressed: true, .. }
                                    | egui::Event::Text(_)
                                    | egui::Event::Paste(_)
                            )
                        }),
                )
            });
            if !focused || self.last_activity.elapsed() >= Duration::from_secs(90) {
                self.lock();
            } else if active {
                self.last_activity = Instant::now();
            }
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("iPhone Harness Vault");
            if !self.message.is_empty() {
                ui.label(self.message);
            }
            if self.session.is_none() {
                ui.label("Master passphrase");
                masked_input(ui, &mut self.master);
                if self.creating {
                    ui.label("Confirm passphrase");
                    masked_input(ui, &mut self.confirm);
                }
                if ui
                    .button(if self.creating {
                        "Create vault"
                    } else {
                        "Unlock"
                    })
                    .clicked()
                {
                    self.unlock();
                }
                return;
            }
            if ui.button("Lock now").clicked() {
                self.lock();
                return;
            }
            ui.separator();
            let chosen = egui::ScrollArea::vertical()
                .max_height(120.0)
                .show(ui, |ui| {
                    self.session
                        .as_ref()
                        .unwrap()
                        .contents
                        .entries
                        .iter()
                        .find(|entry| ui.button(&entry.service).clicked())
                        .cloned()
                })
                .inner;
            if let Some(entry) = chosen {
                self.selected = Some(entry.service.clone());
                self.editing = entry;
                self.confirm_delete = false;
            }
            if ui.button("New entry").clicked() {
                self.editing = blank();
                self.selected = None;
                self.confirm_delete = false;
            }
            ui.label("Service alias");
            ui.text_edit_singleline(&mut self.editing.service);
            ui.label("Username");
            masked_input(ui, &mut self.editing.username);
            ui.label("Password");
            masked_input(ui, &mut self.editing.password);
            if ui.button("Save").clicked() {
                self.save();
            }
            if ui
                .button("Hold to show username")
                .is_pointer_button_down_on()
            {
                ui.add(egui::Label::new(self.editing.username.as_str()).selectable(false));
            }
            if ui
                .button("Hold to show password")
                .is_pointer_button_down_on()
            {
                ui.add(egui::Label::new(self.editing.password.as_str()).selectable(false));
            }
            if let Some(alias) = &self.selected {
                if self.confirm_delete {
                    ui.label(format!("Permanently delete {alias}?"));
                    if ui.button("Confirm deletion").clicked() {
                        self.delete_selected();
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_delete = false;
                    }
                } else if ui.button("Delete saved entry…").clicked() {
                    self.confirm_delete = true;
                }
            }
        });
    }
}

fn main() -> eframe::Result {
    if std::env::args_os().len() != 1 {
        eprintln!("Open the vault without command-line arguments.");
        std::process::exit(2);
    }
    let core_limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    let state = if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &core_limit) } == 0 {
        store::default_folder()
            .and_then(Vault::connect)
            .and_then(|vault| vault.exists().map(|exists| App::new(vault, !exists)))
    } else {
        Err("The vault could not disable core dumps.")
    };
    eframe::run_native(
        "iPhone Harness Vault",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([480.0, 500.0]),
            ..Default::default()
        },
        Box::new(move |window| {
            window
                .egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::ContentProtected(true));
            Ok(Box::new(VaultWindow(state)))
        }),
    )
}

struct VaultWindow(Result<App, &'static str>);

impl eframe::App for VaultWindow {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        match &mut self.0 {
            Ok(app) => app.update(ctx, frame),
            Err(message) => {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label(*message);
                });
            }
        }
    }
}
