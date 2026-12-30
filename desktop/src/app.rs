// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{
    client::{Client, Operation, Result, Role},
    settings::Draft,
    style::*,
    tags::Tags,
    views::{self, History},
};
use eframe::egui::*;
use serde_json::Value;
use std::{
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

mod navigation;

#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Page {
    #[default]
    Setup,
    Overview,
    Tags,
    Sources,
    Storage,
    Backup,
    History,
    Settings,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Setup => "Local profile",
            Self::Overview => "Overview",
            Self::Tags => "Tags",
            Self::Sources => "Data sources",
            Self::Storage => "Storage & retention",
            Self::History => "Sample inspection",
            Self::Backup => "Backups",
            Self::Settings => "Settings",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Setup => Icon::Key,
            Self::Overview => Icon::Home,
            Self::Tags => Icon::Tags,
            Self::Sources => Icon::Source,
            Self::Storage => Icon::Disk,
            Self::History => Icon::Recent,
            Self::Backup => Icon::Backup,
            Self::Settings => Icon::Gear,
        }
    }
    fn role(self) -> Option<Role> {
        match self {
            Self::Setup | Self::Settings => None,
            Self::Overview | Self::Storage => Some(Role::Operator),
            Self::Tags | Self::Sources => Some(Role::TagAdmin),
            Self::History => Some(Role::Reader),
            Self::Backup => Some(Role::Backup),
        }
    }
    fn home(role: Role) -> Self {
        match role {
            Role::Operator => Self::Overview,
            Role::TagAdmin => Self::Tags,
            Role::Reader => Self::History,
            Role::Backup => Self::Backup,
        }
    }
}

type Identities = Arc<Vec<Client>>;
type Reply = Result<(Identities, Value)>;

#[derive(Default)]
pub struct Console {
    profile: String,
    clients: Option<Identities>,
    pending: Option<mpsc::Receiver<Reply>>,
    page: Page,
    back: Vec<Page>,
    forward: Vec<Page>,
    collapsed: bool,
    message: String,
    error: String,
    data: Value,
    status: Value,
    refreshed: Option<Instant>,
    draft: Option<Draft>,
    history: History,
    tags: Tags,
    backup: String,
    filter: String,
    #[cfg(feature = "screenshots")]
    capture: Option<crate::capture::Capture>,
}

fn search(term: &str) -> Operation {
    Operation::Tags(serde_json::json!({"operation":"search","contains":term,"max_rows":256}))
}

fn initial(client: &Client) -> Result<Value> {
    match client.role {
        Role::TagAdmin => client.request(search("")).or_else(|e| {
            if e == "HTTP 422 · capacity" {
                client.probe()
            } else {
                Err(e)
            }
        }),
        _ => client.probe(),
    }
}

impl Console {
    pub fn new(profile: Option<String>) -> Self {
        let mut app = Self {
            profile: profile.unwrap_or_default(),
            ..Self::default()
        };
        if !app.profile.is_empty() {
            app.connect();
        }
        app
    }

    fn has(&self, role: Role) -> bool {
        self.clients
            .as_ref()
            .is_some_and(|all| all.iter().any(|c| c.role == role))
    }
    fn allowed(&self, page: Page) -> bool {
        match page.role() {
            Some(role) => self.has(role),
            None => page == Page::Settings && self.clients.is_some(),
        }
    }
    fn home(&self) -> Page {
        self.clients
            .as_ref()
            .map_or(Page::Setup, |clients| Page::home(clients[0].role))
    }
    fn change_profile(&mut self, ctx: &Context) {
        if self.pending.is_none() {
            // TextEdit undo histories must not cross a profile boundary.
            ctx.data_mut(|d| d.clear());
            *self = Self::default();
        }
    }

    fn work(&mut self, f: impl FnOnce() -> Reply + Send + 'static) {
        if self.pending.is_some() {
            return;
        }
        self.error.clear();
        self.message.clear();
        let (send, recv) = mpsc::sync_channel(1);
        match std::thread::Builder::new()
            .name("local-admin".into())
            .spawn(move || {
                let _ = send.send(f());
            }) {
            Ok(_) => self.pending = Some(recv),
            Err(_) => self.error = "Unable to start a request.".into(),
        }
    }
    fn connect(&mut self) {
        let profile = self.profile.clone();
        self.work(move || {
            let clients = Arc::new(Client::open(Path::new(&profile))?);
            let data = initial(&clients[0])?;
            Ok((clients, data))
        });
    }

    fn current_role(&self) -> Option<Role> {
        if self.page == Page::Settings && self.has(Role::Operator) {
            return Some(Role::Operator);
        }
        self.page
            .role()
            .or_else(|| self.clients.as_ref().map(|all| all[0].role))
    }

    fn submit(&mut self, op: Operation) {
        if self.pending.is_some() {
            return;
        }
        if let Some(clients) = self.clients.clone() {
            let role = self.current_role().unwrap_or(clients[0].role);
            self.data = Value::Null;
            self.work(move || {
                let client = clients
                    .iter()
                    .find(|c| c.role == role)
                    .ok_or("Missing role.")?;
                let data = client.request(op)?;
                Ok((clients, data))
            });
        }
    }

    fn poll(&mut self) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let result = match pending.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Request interrupted. Verify the outcome before retrying.".into())
            }
            Ok(result) => result,
        };
        self.pending = None;
        match result {
            Err(e) => {
                self.data = Value::Null;
                if self.page.role() == Some(Role::Operator) || self.page == Page::Settings {
                    self.status = Value::Null;
                    self.draft = None;
                }
                self.refreshed = None;
                self.error = if e == "HTTP 422 · capacity"
                    && matches!(self.page, Page::Tags | Page::Sources)
                {
                    "More than 256 matches. Narrow the name search to load a complete result."
                        .into()
                } else {
                    e
                };
                if matches!(self.page, Page::Backup | Page::Tags) {
                    self.message =
                        "Verify the outcome on the service before repeating a change.".into();
                }
            }
            Ok((clients, value)) => {
                self.refreshed = Some(Instant::now());
                if self.clients.is_none() {
                    self.page = Page::home(clients[0].role);
                }
                self.clients = Some(clients);
                if value["storage"].is_object() {
                    if self.draft.is_none()
                        || self.status["configuration"] != value["configuration"]
                    {
                        self.draft = None;
                        match Draft::from_status(&value["configuration"]) {
                            Ok(d) => self.draft = Some(d),
                            Err(e) => self.error = e,
                        }
                    }
                    self.status = value.clone();
                }
                if value["revision"].is_string() {
                    self.tags.reset();
                    self.message = format!(
                        "Tag revision {} saved.",
                        value["revision"].as_str().unwrap_or_default()
                    );
                } else if matches!(self.page, Page::Tags | Page::Sources) && value["tags"].is_null()
                {
                    self.message = "Narrow the name search to load up to 256 matches.".into();
                }
                self.data = value;
            }
        }
    }

    fn refresh(&mut self) {
        match self.page {
            Page::Overview | Page::Storage => self.submit(Operation::Status),
            Page::Tags | Page::Sources => self.submit(search(&self.filter)),
            Page::Setup => self.connect(),
            Page::Settings if self.has(Role::Operator) => self.submit(Operation::Status),
            Page::Backup | Page::History | Page::Settings => self.submit(Operation::Health),
        }
    }

    fn visit(&mut self, next: Page) {
        if self.pending.is_some() || !self.allowed(next) || next == self.page {
            return;
        }
        if self.back.len() >= 32 {
            self.back.remove(0);
        }
        self.back.push(self.page);
        self.forward.clear();
        self.open(next);
    }
    fn open(&mut self, next: Page) {
        let keep_filter = self.page == Page::Sources && next == Page::Tags;
        self.page = next;
        if !keep_filter {
            self.filter.clear();
        }
        self.error.clear();
        self.message.clear();
        self.tags.reset();
        self.data = Value::Null;
        self.refresh();
    }

    fn welcome(&mut self, ui: &mut Ui) {
        ui.heading("Set up local access");
        ui.label("Use a trusted client profile for this computer. The service runs independently.");
        ui.colored_label(DIM, if cfg!(windows) {
            r"Open automatically next time by placing admin.json and its PEM files in %LOCALAPPDATA%\RustyHistorian."
        }else{
            "For automatic access use $XDG_CONFIG_HOME/rustyhistorian or ~/.config/rustyhistorian."
        });
        ui.add_space(6.);
        panel(ui, |ui| {
            ui.strong("Profile file");
            let r = ui.add(
                TextEdit::singleline(&mut self.profile)
                    .desired_width(ui.available_width() - 10.)
                    .hint_text("Path to admin.json"),
            );
            if highlight(ui, "Open profile")
                || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
            {
                self.connect();
            }
        });
        ui.collapsing("Profile format", |ui| {
            ui.monospace(include_str!("../admin.example.json").trim());
        });
    }

    fn content(&mut self, ui: &mut Ui) {
        if !self.error.is_empty() {
            ui.colored_label(ERROR, &self.error);
        }
        if !self.message.is_empty() {
            ui.colored_label(DIM, &self.message);
        }
        if self.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Contacting local service…");
            });
            return;
        }
        let role = self
            .page
            .role()
            .or_else(|| self.clients.as_ref().map(|all| all[0].role));
        match self.page {
            Page::Setup => self.welcome(ui),
            Page::Overview => views::overview(ui, &self.status),
            Page::Storage => views::storage(
                ui,
                &self.status,
                &mut self.draft,
                Path::new(&self.profile),
                &mut self.message,
            ),
            Page::Sources => {
                if let Some(source) = self.tags.sources(ui, &self.data) {
                    self.visit(Page::Tags);
                    self.tags.source = Some(source);
                }
            }
            Page::Tags => {
                if let Some(op) = self.tags.show(ui, &self.data) {
                    self.submit(op);
                }
            }
            Page::History => {
                if let Some(op) = self.history.show(ui, &self.data) {
                    self.submit(op);
                }
            }
            Page::Settings => {
                if let Some(all) = &self.clients
                    && views::settings(ui, all, &self.status, role)
                {
                    self.change_profile(ui.ctx());
                }
            }
            Page::Backup => {
                if let Some(op) = views::backup(ui, &mut self.backup, &self.data) {
                    self.submit(op);
                }
            }
        }
    }
    #[cfg(feature = "screenshots")]
    pub fn capture(file: &str, view: &str) -> Result<Self> {
        let target = match view {
            "overview" => Page::Overview,
            "tags" | "properties" => Page::Tags,
            "setup" => Page::Setup,
            "sources" => Page::Sources,
            "storage" => Page::Storage,
            "backup" => Page::Backup,
            "settings" => Page::Settings,
            "history" => Page::History,
            _ => return Err("Unknown screen".into()),
        };
        let mut app = Self::new((target != Page::Setup).then(|| file.into()));
        let mut capture = crate::capture::Capture::new(target)?;
        capture.edit = view == "properties";
        app.capture = Some(capture);
        Ok(app)
    }
}

impl eframe::App for Console {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        [0., 0., 0., 0.]
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.poll();
        #[cfg(feature = "screenshots")]
        if let Some(mut capture) = self.capture.take() {
            if self.pending.is_none() {
                assert!(self.error.is_empty(), "{}", self.error);
                assert!(capture.target == Page::Setup || self.allowed(capture.target));
                if self.page != capture.target {
                    self.visit(capture.target);
                } else if self.page == Page::History && self.data["original"].is_null() {
                    let op = self.history.synthetic();
                    self.submit(op);
                } else {
                    if capture.edit {
                        self.tags.preview_editor(&self.data);
                        capture.edit = false;
                    }
                    capture.frame(ui.ctx());
                }
            }
            ui.ctx().request_repaint();
            self.capture = Some(capture);
        }
        self.layout(ui);
        ui.ctx().request_repaint_after(if self.pending.is_some() {
            Duration::from_millis(80)
        } else {
            Duration::from_secs(1)
        });
    }
}

#[test]
fn failed_refresh_forgets_service_settings() {
    let (send, recv) = mpsc::sync_channel(1);
    send.send(Err("offline".to_owned())).unwrap();
    let mut app = Console {
        pending: Some(recv),
        status: serde_json::json!({"configuration":{"query_timeout_ms": 1000}}),
        page: Page::Settings,
        refreshed: Some(Instant::now()),
        ..Console::default()
    };
    app.poll();
    assert!(app.status.is_null() && app.refreshed.is_none());
}

#[test]
fn profile_change_forgets_prior_measurements_and_drafts() {
    let mut app = Console {
        profile: "local.json".into(),
        page: Page::History,
        data: serde_json::json!({"original":[1]}),
        status: serde_json::json!({"storage":{}}),
        draft: Some(Draft::default()),
        backup: "weekly".into(),
        filter: "private".into(),
        back: vec![Page::Storage],
        ..Console::default()
    };
    let ctx = Context::default();
    let buffer = Id::unique("editor buffer");
    ctx.data_mut(|d| d.insert_temp(buffer, "private".to_owned()));
    app.change_profile(&ctx);
    assert!(ctx.data(|d| d.get_temp::<String>(buffer)).is_none());
    assert!(app.profile.is_empty());
    assert_eq!(app.page, Page::Setup);
    assert!(
        app.data.is_null() && app.status.is_null() && app.draft.is_none() && app.backup.is_empty()
    );
    assert!(app.filter.is_empty() && app.back.is_empty() && app.clients.is_none());
}
