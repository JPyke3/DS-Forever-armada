use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use iced::widget::{Column, column, row, scrollable, text};
use iced::{Element, Fill, Task};

use super::{
    Card, Message, Picture, SCROLL, card_row, choices, control, focus, named_control, note,
    section, tile,
};
use crate::dependencies::{
    Inventory, Options, PACKAGES, Package, PackageOption, PackageState, Release, Removal, Review,
    SPOKEN, SPOKEN_MODULES, fetch_release, game_for_log, install_managed,
};
use crate::launch::{Game, Settings};
use crate::localization::tr;
use crate::skin::{self, ButtonArt};

#[derive(Clone, Debug)]
pub(in crate::companion) enum Event {
    Pick,
    Picked(Vec<PathBuf>),
    Reviewed(Result<Arc<Review>, String>),
    InstallImport,
    Install(&'static Package),
    ConfirmRemove(Removal, String),
    Remove,
    SetOption(&'static Package, &'static PackageOption, bool),
    Notices(Result<Vec<(&'static Package, Release)>, String>),
    Cancel,
    Finished(Result<String, String>),
}

impl From<Event> for Message {
    fn from(event: Event) -> Self {
        Self::Settings(super::Event::Addons(event))
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Picking,
    Inspecting,
    Review(Arc<Review>),
    ConfirmRemoval(Removal, String),
    Working {
        label: String,
        cancel: Option<Arc<AtomicBool>>,
    },
}

pub(super) struct State {
    phase: Phase,
    inventory: Inventory,
    game: Option<Game>,
    issue: Option<String>,
    feedback: String,
    options: Options,
    options_path: PathBuf,
    notices: BTreeMap<&'static str, Release>,
}

impl State {
    pub(super) fn new() -> Self {
        let options_path = Settings::config_dir().join("addon-options.json");
        let options = Options::read(&options_path).unwrap_or_default();
        Self {
            phase: Phase::Idle,
            inventory: Inventory::default(),
            game: None,
            issue: None,
            feedback: String::new(),
            options,
            options_path,
            notices: BTreeMap::new(),
        }
    }

    pub(super) fn check_updates(&self) -> Task<Message> {
        if !self
            .game
            .as_ref()
            .is_some_and(|game| game.product == "wowf")
        {
            return Task::none();
        }
        let installed: Vec<&'static Package> = PACKAGES
            .into_iter()
            .chain(SPOKEN_MODULES)
            .filter(|package| {
                package.follow.is_some()
                    && matches!(
                        self.inventory.package(package),
                        PackageState::Owned | PackageState::External { complete: true, .. }
                    )
            })
            .collect();
        if installed.is_empty() {
            return Task::none();
        }
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    installed
                        .into_iter()
                        .filter_map(|package| {
                            fetch_release(package).map(|release| (package, release))
                        })
                        .collect::<Vec<_>>()
                })
                .await
                .map_err(|error| error.to_string())
            },
            |result| Event::Notices(result).into(),
        )
    }

    fn option_row(
        &self,
        package: &'static Package,
        option: &'static PackageOption,
    ) -> Element<'static, Message> {
        let enabled = self.options.get(package, option);
        let on: Message = Event::SetOption(package, option, true).into();
        let off: Message = Event::SetOption(package, option, false).into();
        row![
            text(tr(option.title)).size(15).width(Fill),
            choices([("On", enabled, on), ("Off", !enabled, off)]),
        ]
        .align_y(iced::Alignment::Center)
        .spacing(8)
        .into()
    }

    pub(super) fn refresh(&mut self, log: &Path) {
        if !matches!(self.phase, Phase::Idle) {
            return;
        }
        match game_for_log(log).and_then(|game| {
            let inventory = Inventory::read(&game).map_err(|error| error.to_string())?;
            Ok((game, inventory))
        }) {
            Ok((game, inventory)) => {
                self.game = Some(game);
                self.inventory = inventory;
                self.issue = None;
            }
            Err(error) => {
                self.game = None;
                self.inventory = Inventory::default();
                self.issue = Some(error);
            }
        }
    }

    pub(super) fn cancel_prompt(&mut self) -> bool {
        if matches!(self.phase, Phase::Review(_) | Phase::ConfirmRemoval(..)) {
            self.phase = Phase::Idle;
            true
        } else {
            false
        }
    }

    pub(super) fn update(&mut self, event: Event, log: &Path) -> Task<Message> {
        match event {
            Event::Pick if matches!(self.phase, Phase::Idle) && self.game.is_some() => {
                self.feedback.clear();
                self.phase = Phase::Picking;
                Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title("Choose add-on ZIPs")
                            .add_filter("ZIP archives", &["zip"])
                            .pick_files()
                            .await
                            .unwrap_or_default()
                            .into_iter()
                            .map(|file| file.path().to_owned())
                            .collect()
                    },
                    |paths| Event::Picked(paths).into(),
                )
            }
            Event::Picked(paths) if matches!(self.phase, Phase::Picking) => {
                if paths.is_empty() {
                    self.phase = Phase::Idle;
                    return focus::set("addon-import");
                }
                self.phase = Phase::Inspecting;
                for_game(
                    log,
                    move |game| {
                        Review::read(&game, paths)
                            .map(Arc::new)
                            .map_err(|error| error.to_string())
                    },
                    Event::Reviewed,
                )
            }
            Event::Reviewed(result) if matches!(self.phase, Phase::Inspecting) => {
                match result {
                    Ok(review) => {
                        self.phase = Phase::Review(review);
                        return prompt();
                    }
                    Err(error) => self.finish(Err(error), log),
                }
                focus::set("addon-import")
            }
            Event::InstallImport => {
                let Phase::Review(review) = &self.phase else {
                    return Task::none();
                };
                if !review
                    .candidates
                    .iter()
                    .any(|candidate| candidate.blocked.is_none())
                {
                    return Task::none();
                }
                let review = Arc::clone(review);
                self.working("Installing add-ons…".into(), None);
                for_game(
                    log,
                    move |game| {
                        review.install(&game).map_err(|error| error.to_string())?;
                        Ok("Add-ons installed. Restart WoW to load them.".into())
                    },
                    Event::Finished,
                )
            }
            Event::Install(package) if matches!(self.phase, Phase::Idle) => {
                let cancel = Arc::new(AtomicBool::new(false));
                self.working(
                    format!("Installing {}…", package.title),
                    Some(Arc::clone(&cancel)),
                );
                for_game(
                    log,
                    move |game| install_managed(&game, package, &cancel),
                    Event::Finished,
                )
            }
            Event::ConfirmRemove(removal, name) if matches!(self.phase, Phase::Idle) => {
                self.feedback.clear();
                self.phase = Phase::ConfirmRemoval(removal, name);
                prompt()
            }
            Event::Remove => {
                let Phase::ConfirmRemoval(removal, name) = &self.phase else {
                    return Task::none();
                };
                let removal = removal.clone();
                self.working(format!("Removing {name}…"), None);
                for_game(log, move |game| removal.remove(&game), Event::Finished)
            }
            Event::Cancel => {
                if self.cancel_prompt() {
                    focus::set("addon-import")
                } else if let Phase::Working {
                    label,
                    cancel: Some(cancel),
                } = &mut self.phase
                {
                    cancel.store(true, Ordering::Relaxed);
                    *label = "Cancelling…".into();
                    Task::none()
                } else {
                    Task::none()
                }
            }
            Event::Finished(result) if matches!(self.phase, Phase::Working { .. }) => {
                self.finish(result, log);
                focus::set("addon-import")
            }
            Event::SetOption(package, option, enabled) => {
                self.options.set(package, option, enabled);
                if let Err(error) = self.options.write(&self.options_path) {
                    self.feedback = format!("Could not save add-on options. {error}");
                }
                Task::none()
            }
            Event::Notices(result) => {
                self.notices.clear();
                if let Ok(found) = result {
                    for (package, release) in found {
                        self.notices.insert(package.folders[0], release);
                    }
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn working(&mut self, label: String, cancel: Option<Arc<AtomicBool>>) {
        self.feedback.clear();
        self.phase = Phase::Working { label, cancel };
    }

    fn finish(&mut self, result: Result<String, String>, log: &Path) {
        self.phase = Phase::Idle;
        self.feedback = result
            .unwrap_or_else(|error| format!("Could not complete the add-on operation. {error}"));
        self.refresh(log);
    }

    pub(super) fn view(&self, art: &ButtonArt, open: Option<Picture>) -> Column<'_, Message> {
        match &self.phase {
            Phase::Idle => self.inventory_view(art, open),
            Phase::Picking => column![note("Choose one or more add-on ZIPs.")],
            Phase::Inspecting => column![note("Reading add-on ZIPs…")],
            Phase::Review(review) => review_view(art, review),
            Phase::ConfirmRemoval(removal, name) => {
                let detail = if matches!(removal, Removal::Managed(package) if std::ptr::eq(*package, &SPOKEN))
                {
                    "Armada-installed Spoken audio packs will also move to the backup."
                } else {
                    "Character and account SavedVariables stay in place."
                };
                column![tile(
                    "Remove add-on",
                    column![
                        note(format!(
                            "Move {name} to a backup in the game’s AddOns folder?"
                        )),
                        note(detail),
                        row![
                            cancel_prompt(art, "Keep it"),
                            control(art, "Move to backup", Event::Remove.into())
                        ]
                        .spacing(8),
                    ]
                )]
            }
            Phase::Working { label, cancel } => column![note(label)].push_maybe(
                cancel
                    .as_ref()
                    .filter(|flag| !flag.load(Ordering::Relaxed))
                    .map(|_| control(art, "Cancel download", Event::Cancel.into())),
            ),
        }
    }

    fn inventory_view(&self, art: &ButtonArt, open: Option<Picture>) -> Column<'_, Message> {
        if let Some(issue) = &self.issue {
            return column![tile("Add-ons", column![note(issue)])];
        }
        let import = art
            .button(
                text(tr("Import add-ons")).size(19).center().width(Fill),
                [8, 12],
                |theme, status| skin::button_style(theme, skin::Button::Red, status),
            )
            .width(Fill);
        let mut list = column![focus::button_with_id(
            import,
            Event::Pick.into(),
            Some("addon-import")
        )]
        .push_maybe((!self.feedback.is_empty()).then(|| note(&self.feedback)));
        if self
            .game
            .as_ref()
            .is_some_and(|game| game.product == "wowf")
        {
            for (package, release) in PACKAGES.into_iter().filter_map(|package| {
                self.notices
                    .get(package.folders[0])
                    .map(|release| (package, release))
            }) {
                list = list.push(note(release.notice(package)));
            }
            let pictures = [
                Picture::Polestar,
                Picture::Spoken,
                Picture::Manners,
                Picture::Sparkles,
                Picture::AddonGraphics,
                Picture::LevelSmith,
                Picture::QuestTrail,
            ];
            let cards: Vec<Card> = PACKAGES
                .into_iter()
                .zip(pictures)
                .map(|(package, picture)| {
                    let installed = self.inventory.package(package);
                    let mut content =
                        column![note(package.summary), package_row(art, package, installed)]
                            .spacing(8);
                    if std::ptr::eq(package, &SPOKEN)
                        && matches!(
                            installed,
                            PackageState::Owned | PackageState::External { complete: true, .. }
                        )
                    {
                        for module in SPOKEN_MODULES {
                            content = content.push(package_row(
                                art,
                                module,
                                self.inventory.package(module),
                            ));
                        }
                    }
                    for option in package.options {
                        content = content.push(self.option_row(package, option));
                    }
                    let notice = self.notices.get(package.folders[0]);
                    let value = if notice.is_some() {
                        tr("Update available").to_owned()
                    } else {
                        match installed {
                            PackageState::Missing => size(package.size),
                            PackageState::Owned | PackageState::External { complete: true, .. } => {
                                tr("Installed").to_owned()
                            }
                            _ => tr("Partial installation").to_owned(),
                        }
                    };
                    Card::new(picture, package.title, value, content)
                })
                .collect();
            let mut cards = cards.into_iter();
            loop {
                let row: Vec<Card> = (&mut cards).take(5).collect();
                if row.is_empty() {
                    break;
                }
                list = list.push(card_row(open, 5, row));
            }
        }
        let mut imports = column![].spacing(8);
        if self.inventory.imports.is_empty() {
            imports = imports.push(note("No add-ons imported through Armada."));
        }
        for addon in &self.inventory.imports {
            let mut detail = display_name(&addon.name, &addon.manifest.title);
            if !addon.manifest.version.is_empty() {
                detail.push_str(&format!(" · {}", addon.manifest.version));
            }
            imports = imports.push(
                row![
                    text(detail).size(15).width(iced::Fill),
                    control(
                        art,
                        "Remove",
                        Event::ConfirmRemove(
                            Removal::Imported(addon.name.clone()),
                            addon.name.clone()
                        )
                        .into()
                    ),
                ]
                .spacing(8),
            );
        }
        list.push(tile("Imported", imports))
    }
}

fn for_game<T: Send + 'static>(
    log: &Path,
    action: impl FnOnce(Game) -> Result<T, String> + Send + 'static,
    finished: impl Fn(Result<T, String>) -> Event + Send + 'static,
) -> Task<Message> {
    let log = log.to_owned();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || action(game_for_log(&log)?))
                .await
                .map_err(|error| error.to_string())?
        },
        move |result| finished(result).into(),
    )
}

fn prompt() -> Task<Message> {
    Task::batch([
        scrollable::snap_to(
            scrollable::Id::new(SCROLL),
            scrollable::RelativeOffset::START,
        ),
        focus::set("addon-cancel"),
    ])
}

fn cancel_prompt(art: &ButtonArt, label: &'static str) -> Element<'static, Message> {
    named_control(art, label, Event::Cancel.into(), Some("addon-cancel"))
}

fn package_row(
    art: &ButtonArt,
    package: &'static Package,
    status: PackageState,
) -> Element<'static, Message> {
    let description = match status {
        PackageState::Missing => format!("Download {}", size(package.size)),
        PackageState::Owned => "Installed by Armada".into(),
        PackageState::Partial { .. } => "Partial installation".into(),
        PackageState::External { .. } => "Existing copy. Manage it in WoW’s AddOns menu.".into(),
    };
    let remove = matches!(
        status,
        PackageState::Owned
            | PackageState::Partial {
                removable: true,
                ..
            }
            | PackageState::External {
                removable: true,
                ..
            }
    );
    let mut actions = row![].spacing(6);
    if matches!(
        status,
        PackageState::Missing
            | PackageState::Partial {
                repairable: true,
                ..
            }
    ) {
        let label = if status == PackageState::Missing {
            "Install"
        } else {
            "Repair"
        };
        actions = actions.push(control(art, label, Event::Install(package).into()));
    }
    if remove {
        let label = if matches!(status, PackageState::External { .. }) {
            "Remove Armada folders"
        } else {
            "Remove"
        };
        actions = actions.push(control(
            art,
            label,
            Event::ConfirmRemove(Removal::Managed(package), package.title.to_owned()).into(),
        ));
    }
    row![
        column![
            text(format!("{} · {}", package.title, package.version)).size(15),
            note(description)
        ]
        .width(iced::Fill),
        actions,
    ]
    .align_y(iced::Alignment::Center)
    .spacing(8)
    .into()
}

fn review_view<'a>(art: &ButtonArt, review: &'a Review) -> Column<'a, Message> {
    let mut actions = row![cancel_prompt(art, "Cancel")].spacing(8);
    if review
        .candidates
        .iter()
        .any(|folder| folder.blocked.is_none())
    {
        actions = actions.push(control(art, "Install", Event::InstallImport.into()));
    }
    let mut list = column![
        section("Review add-ons"),
        note("WoW runs the code in add-ons. Install ZIPs from sources you trust."),
        actions,
    ];
    for folder in &review.candidates {
        let name = display_name(&folder.name, &folder.manifest.title);
        let mut details = Vec::new();
        if !folder.manifest.version.is_empty() {
            details.push(folder.manifest.version.clone());
        }
        details.push(size(folder.size));
        if !folder.manifest.compatible {
            details.push("Check game compatibility".into());
        }
        if let Some(reason) = folder.blocked {
            details.push(reason.into());
        }
        list = list.push(column![text(name).size(17), note(details.join(" · "))].spacing(4));
    }
    for error in &review.errors {
        list = list.push(note(error));
    }
    list
}

fn display_name(name: &str, title: &str) -> String {
    if name == title {
        name.to_owned()
    } else {
        format!("{title} ({name})")
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        1_000_000_000.. => format!("{:.1} GB", bytes as f64 / 1_000_000_000.0),
        1_000_000.. => format!("{:.0} MB", bytes as f64 / 1_000_000.0),
        _ => format!("{} KB", bytes.div_ceil(1_000).max(1)),
    }
}
