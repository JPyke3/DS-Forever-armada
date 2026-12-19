use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use iced::Task;

use super::Message;
use crate::dependencies::{
    AddonChange, Inventory, Options, PACKAGES, Package, PackageState, Release, Removal, Review,
    SPOKEN, SPOKEN_MODULES, fetch_release, install_managed,
};
use crate::launch::{EnhancementSlot, Game, OptionalAddon, Settings};
use crate::localization::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Catalog(usize),
    Module(usize),
    Imported(usize),
}

impl Item {
    fn package(self) -> Option<&'static Package> {
        match self {
            Self::Catalog(index) => PACKAGES.get(index).copied(),
            Self::Module(index) => SPOKEN_MODULES.get(index).copied(),
            Self::Imported(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Open(Item),
    PickZip,
    Install,
    SkipLaunchInstall,
    SetOption(usize, bool),
    RequestRemoval,
    InstallImport,
    CancelImport,
    Remove,
    KeepAddon,
    Back,
    CancelDownload,
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ticket {
    session: u64,
    revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Input {
    ticket: Ticket,
    pub(super) command: Command,
}

pub(super) struct Control {
    pub(super) input: Input,
    pub(super) label: String,
    pub(super) value: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) enum Event {
    Picked(Vec<PathBuf>),
    Reviewed(Result<Arc<Review>, String>),
    Finished(Result<AddonChange, String>),
    Notices(Result<Vec<(&'static Package, Release)>, String>),
}

pub(super) enum Phase {
    Browse,
    Detail(Item),
    Picking,
    Inspecting,
    Review(Arc<Review>),
    ConfirmRemoval(Item),
    Working {
        label: String,
        download: Option<Arc<AtomicBool>>,
        origin: Option<Item>,
    },
}

#[derive(Default)]
pub(super) struct LaunchAddons {
    pub(super) polestar: bool,
    pub(super) smart_graphics: bool,
}

impl LaunchAddons {
    fn choice(&mut self, addon: OptionalAddon) -> &mut bool {
        match addon {
            OptionalAddon::Polestar => &mut self.polestar,
            OptionalAddon::SmartGraphics => &mut self.smart_graphics,
        }
    }

    fn scheduled(&self, package: &Package) -> bool {
        match package.preference {
            Some(OptionalAddon::Polestar) => self.polestar,
            Some(OptionalAddon::SmartGraphics) => self.smart_graphics,
            None => false,
        }
    }
}

pub(super) struct Manager {
    session_lock: Result<std::fs::File, String>,
    pub(super) phase: Phase,
    pub(super) issue: Option<String>,
    pub(super) feedback: Option<String>,
    pub(super) enhancements: bool,
    ticket: Ticket,
    preferred: Option<Command>,
    managed: bool,
    inventory: Inventory,
    options: Options,
    options_path: PathBuf,
    launch_addons: LaunchAddons,
    notices: BTreeMap<&'static str, Release>,
}

impl Manager {
    pub(super) fn new(
        game: &Game,
        options_path: PathBuf,
        enhancements: bool,
        launch_addons: LaunchAddons,
        session: u64,
        session_lock: Result<std::fs::File, String>,
    ) -> Self {
        let (options, feedback) = match Options::read(&options_path) {
            Ok(options) => (options, None),
            Err(error) => (
                Options::default(),
                Some(format!("Could not read add-on options. {error}")),
            ),
        };
        let mut manager = Self {
            session_lock,
            phase: Phase::Browse,
            ticket: Ticket {
                session,
                revision: 0,
            },
            preferred: None,
            managed: game.product == "wowf",
            enhancements,
            inventory: Inventory::default(),
            issue: None,
            feedback,
            options,
            options_path,
            launch_addons,
            notices: BTreeMap::new(),
        };
        if let Err(error) = &manager.session_lock {
            manager.issue = Some(error.clone());
        } else {
            manager.refresh(game);
        }
        manager
    }

    pub(super) fn check_updates(&self) -> Task<Message> {
        if !self.managed || self.issue.is_some() {
            return Task::none();
        }
        let installed: Vec<_> = PACKAGES
            .into_iter()
            .chain(SPOKEN_MODULES)
            .filter(|package| package.follow.is_some() && complete(self.inventory.package(package)))
            .collect();
        if installed.is_empty() {
            return Task::none();
        }
        background(
            self.ticket,
            move || {
                Ok(installed
                    .into_iter()
                    .filter_map(|package| fetch_release(package).map(|release| (package, release)))
                    .collect())
            },
            Event::Notices,
        )
    }

    fn refresh(&mut self, game: &Game) {
        match Inventory::read(game) {
            Ok(inventory) => {
                self.inventory = inventory;
                self.issue = None;
            }
            Err(error) => {
                self.inventory = Inventory::default();
                self.issue = Some(format!("Could not read the game’s add-ons. {error}"));
            }
        }
    }

    fn change_phase(&mut self, phase: Phase, preferred: Option<Command>) {
        self.ticket.revision += 1;
        self.phase = phase;
        self.preferred = preferred;
    }

    pub(super) fn preferred(&self) -> Option<Input> {
        let controls = self.controls();
        controls
            .iter()
            .find(|control| Some(control.input.command) == self.preferred)
            .or_else(|| controls.first())
            .map(|control| control.input)
    }

    pub(super) fn current(&self, input: Input) -> bool {
        input.ticket == self.ticket
    }

    pub(super) fn busy(&self) -> bool {
        matches!(
            self.phase,
            Phase::Picking | Phase::Inspecting | Phase::Working { .. }
        )
    }

    fn offer(&self, command: Command, label: impl Into<String>) -> Control {
        Control {
            input: Input {
                ticket: self.ticket,
                command,
            },
            label: label.into(),
            value: None,
        }
    }

    pub(super) fn controls(&self) -> Vec<Control> {
        let control = |command, label: &str| self.offer(command, tr(label));
        match &self.phase {
            Phase::Browse => {
                let mut controls = Vec::new();
                if self.issue.is_none() {
                    if self.managed {
                        controls.extend(
                            (0..PACKAGES.len())
                                .map(|index| self.item_control(Item::Catalog(index))),
                        );
                    }
                    controls.push(control(Command::PickZip, "Import ZIPs…"));
                    controls.extend(
                        (0..self.inventory.imports.len())
                            .map(|index| self.item_control(Item::Imported(index))),
                    );
                }
                controls
            }
            Phase::Detail(item) => {
                let mut controls = Vec::new();
                if let Some(package) = item.package() {
                    let status = self.inventory.package(package);
                    if self.enhancements && !self.inventory.is_parked(package) {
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
                            controls.push(control(Command::Install, label));
                            if self.launch_addons.scheduled(package) {
                                controls.push(control(
                                    Command::SkipLaunchInstall,
                                    "Skip installation at launch",
                                ));
                            }
                        }
                        if matches!(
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
                        ) {
                            let label = if matches!(status, PackageState::External { .. }) {
                                "Remove Respec folders"
                            } else {
                                "Remove"
                            };
                            controls.push(control(Command::RequestRemoval, label));
                        }
                    }
                    for (index, option) in package.options.iter().enumerate() {
                        let enabled = self.options.get(package, option);
                        let mut toggle = control(Command::SetOption(index, !enabled), option.title);
                        toggle.value = Some(tr(if enabled { "On" } else { "Off" }).to_owned());
                        controls.push(toggle);
                    }
                    if std::ptr::eq(package, &SPOKEN)
                        && complete(status)
                        && !self.inventory.is_parked(package)
                    {
                        controls.extend(
                            (0..SPOKEN_MODULES.len())
                                .map(|index| self.item_control(Item::Module(index))),
                        );
                    }
                } else {
                    controls.push(control(Command::RequestRemoval, "Remove"));
                }
                controls
            }
            Phase::Review(review) => {
                let mut controls = vec![control(Command::CancelImport, "Cancel")];
                if review
                    .candidates
                    .iter()
                    .any(|candidate| candidate.blocked.is_none())
                {
                    controls.push(control(Command::InstallImport, "Install"));
                }
                controls
            }
            Phase::ConfirmRemoval(_) => vec![
                control(Command::KeepAddon, "Keep it"),
                control(Command::Remove, "Move to backup"),
            ],
            Phase::Working {
                download: Some(cancel),
                ..
            } if !cancel.load(Ordering::Relaxed) => {
                vec![control(Command::CancelDownload, "Cancel download")]
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn back_shortcut(&self) -> Option<(Input, &'static str)> {
        let (command, label) = match &self.phase {
            Phase::Browse => (Command::Exit, "Back"),
            Phase::Detail(_) => (Command::Back, "Back"),
            Phase::Review(_) => (Command::CancelImport, "Cancel"),
            Phase::ConfirmRemoval(_) => (Command::KeepAddon, "Keep it"),
            Phase::Working {
                download: Some(cancel),
                ..
            } if !cancel.load(Ordering::Relaxed) => (Command::CancelDownload, "Cancel download"),
            _ => return None,
        };
        Some((
            Input {
                ticket: self.ticket,
                command,
            },
            label,
        ))
    }

    fn item_control(&self, item: Item) -> Control {
        let name = self.item_name(item);
        let status = item.package().map_or_else(
            || {
                let Item::Imported(index) = item else {
                    unreachable!()
                };
                let version = &self.inventory.imports[index].manifest.version;
                if version.is_empty() {
                    tr("Imported").to_owned()
                } else {
                    version.clone()
                }
            },
            |package| {
                if self.inventory.is_parked(package) {
                    return tr("Parked").to_owned();
                }
                let state = self.inventory.package(package);
                if let Some(release) = self.notice(package) {
                    return format!("{} {}", tr("Update available"), release.version);
                }
                match state {
                    PackageState::Missing
                        if self.enhancements && self.launch_addons.scheduled(package) =>
                    {
                        tr("Installs at launch").to_owned()
                    }
                    PackageState::Missing => size(package.size),
                    PackageState::Owned | PackageState::External { complete: true, .. } => {
                        tr("Installed").to_owned()
                    }
                    _ => tr("Partial installation").to_owned(),
                }
            },
        );
        let mut control = self.offer(Command::Open(item), name);
        control.value = Some(status);
        control
    }

    pub(super) fn item_name(&self, item: Item) -> String {
        match item {
            Item::Imported(index) => {
                let addon = &self.inventory.imports[index];
                display_name(&addon.name, &addon.manifest.title)
            }
            _ => tr(item.package().expect("catalog item has a package").title).to_owned(),
        }
    }

    fn notice(&self, package: &Package) -> Option<&Release> {
        self.notices
            .get(package.folders[0])
            .filter(|_| complete(self.inventory.package(package)))
    }

    pub(super) fn details(&self, item: Item, slot: EnhancementSlot) -> Vec<String> {
        if let Some(package) = item.package() {
            let status = self.inventory.package(package);
            let installed = match status {
                PackageState::Owned => tr("Installed by Respec").to_owned(),
                PackageState::Missing => size(package.size),
                PackageState::Partial { .. } => tr("Partial installation").to_owned(),
                PackageState::External { .. } => {
                    tr("Existing copy. Manage it in WoW’s AddOns menu.").to_owned()
                }
            };
            let mut details = vec![format!("{}  ·  {}", package.version, installed)];
            if self.inventory.is_parked(package) {
                details[0] = format!("{}  ·  {}", package.version, tr("Parked"));
            }
            if !package.summary.is_empty() {
                details.push(tr(package.summary).to_owned());
            }
            if let Some(release) = self.notice(package) {
                details.push(release.notice(package));
            }
            if self.inventory.is_parked(package) {
                details.push(tr(match slot {
                    EnhancementSlot::Single => "Turn on Respec enhancements in Settings > Experimental and play once to restore parked add-ons.",
                    EnhancementSlot::Dual => "Enable Respec enhancements in Settings and play once to restore parked add-ons.",
                }).to_owned());
            } else if !self.enhancements {
                details.push(tr(slot.addon_hint()).to_owned());
            }
            return details;
        }
        let Item::Imported(index) = item else {
            unreachable!()
        };
        let manifest = &self.inventory.imports[index].manifest;
        let mut details = vec![tr("Imported through Respec").to_owned()];
        if !manifest.version.is_empty() {
            details[0].push_str(&format!("  ·  {}", manifest.version));
        }
        if !manifest.compatible {
            details.push(tr("Check game compatibility").to_owned());
        }
        details
    }

    pub(super) fn includes_audio_packs(&self, item: Item) -> bool {
        item.package()
            .is_some_and(|package| std::ptr::eq(package, &SPOKEN))
    }

    pub(super) fn activate(&mut self, command: Command, game: &Game) -> Task<Message> {
        if matches!(
            command,
            Command::Install
                | Command::SkipLaunchInstall
                | Command::InstallImport
                | Command::Remove
        ) && crate::launch::game_at(&game.root).ok().flatten().as_ref() != Some(game)
        {
            self.issue =
                Some(tr("The game installation changed. Choose the game folder again.").to_owned());
            self.change_phase(Phase::Browse, None);
            return Task::none();
        }
        match (&self.phase, command) {
            (_, Command::Open(item)) => {
                self.feedback = None;
                self.change_phase(Phase::Detail(item), None);
                Task::none()
            }
            (Phase::Browse, Command::PickZip) => {
                self.feedback = None;
                self.change_phase(Phase::Picking, None);
                let ticket = self.ticket;
                Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title(tr("Choose add-on ZIPs"))
                            .add_filter(tr("ZIP archives"), &["zip"])
                            .pick_files()
                            .await
                            .unwrap_or_default()
                            .into_iter()
                            .map(|file| file.path().to_owned())
                            .collect()
                    },
                    move |paths| Message::Addons(ticket, Event::Picked(paths)),
                )
            }
            (Phase::Detail(item), Command::Install) => {
                let item = *item;
                let package = item.package().expect("install requires a catalog package");
                let cancel = Arc::new(AtomicBool::new(false));
                self.work(
                    format!("Installing {}…", package.title),
                    Some(Arc::clone(&cancel)),
                    Some(item),
                );
                let game = game.clone();
                background(
                    self.ticket,
                    move || install_managed(&game, package, &cancel),
                    Event::Finished,
                )
            }
            (Phase::Detail(item), Command::SkipLaunchInstall) => {
                let item = *item;
                let addon = item
                    .package()
                    .and_then(|package| package.preference)
                    .expect("only optional launcher add-ons can be skipped");
                self.work(tr("Saving add-on preference…").to_owned(), None, Some(item));
                let game = game.clone();
                background(
                    self.ticket,
                    move || {
                        Settings::remember_addon(&game, addon, false)?;
                        Ok(AddonChange {
                            message: tr("Play will skip the installation.").to_owned(),
                            preference: Some((addon, false)),
                        })
                    },
                    Event::Finished,
                )
            }
            (Phase::Detail(item), Command::SetOption(index, enabled)) => {
                let item = *item;
                let package = item.package().expect("options require a catalog package");
                let option = &package.options[index];
                let previous = self.options.get(package, option);
                self.options.set(package, option, enabled);
                let next = match self.options.write(&self.options_path) {
                    Ok(()) => {
                        self.feedback = None;
                        !enabled
                    }
                    Err(error) => {
                        self.options.set(package, option, previous);
                        self.feedback = Some(format!("Could not save add-on options. {error}"));
                        enabled
                    }
                };
                self.change_phase(Phase::Detail(item), Some(Command::SetOption(index, next)));
                Task::none()
            }
            (Phase::Detail(item), Command::RequestRemoval) => {
                self.feedback = None;
                self.change_phase(Phase::ConfirmRemoval(*item), Some(Command::KeepAddon));
                Task::none()
            }
            (Phase::ConfirmRemoval(item), Command::Remove) => {
                let item = *item;
                let removal = match item {
                    Item::Imported(index) => {
                        Removal::Imported(self.inventory.imports[index].name.clone())
                    }
                    _ => Removal::Managed(item.package().expect("catalog item has a package")),
                };
                self.work(
                    format!("Removing {}…", self.item_name(item)),
                    None,
                    Some(item),
                );
                let game = game.clone();
                background(self.ticket, move || removal.remove(&game), Event::Finished)
            }
            (Phase::Review(review), Command::InstallImport) => {
                let review = Arc::clone(review);
                self.work(tr("Installing add-ons…").to_owned(), None, None);
                let game = game.clone();
                background(
                    self.ticket,
                    move || {
                        review.install(&game).map_err(|error| error.to_string())?;
                        Ok(AddonChange::new(tr("Add-ons installed.").to_owned()))
                    },
                    Event::Finished,
                )
            }
            (Phase::Detail(Item::Module(index)), Command::Back) => {
                self.change_phase(
                    Phase::Detail(spoken()),
                    Some(Command::Open(Item::Module(*index))),
                );
                Task::none()
            }
            (Phase::Detail(item), Command::Back) => {
                self.change_phase(Phase::Browse, Some(Command::Open(*item)));
                Task::none()
            }
            (Phase::Review(_), Command::CancelImport) => {
                self.change_phase(Phase::Browse, Some(Command::PickZip));
                Task::none()
            }
            (Phase::ConfirmRemoval(item), Command::KeepAddon) => {
                self.change_phase(Phase::Detail(*item), Some(Command::RequestRemoval));
                Task::none()
            }
            (_, Command::CancelDownload) => {
                self.cancel_download();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn work(&mut self, label: String, download: Option<Arc<AtomicBool>>, origin: Option<Item>) {
        self.feedback = None;
        self.change_phase(
            Phase::Working {
                label,
                download,
                origin,
            },
            None,
        );
    }

    pub(super) fn cancel_download(&mut self) {
        if let Phase::Working {
            label,
            download: Some(cancel),
            ..
        } = &mut self.phase
        {
            cancel.store(true, Ordering::Relaxed);
            *label = tr("Cancelling…").to_owned();
        }
    }

    pub(super) fn update(
        &mut self,
        ticket: Ticket,
        event: Event,
        game: &Game,
    ) -> (Task<Message>, Option<(OptionalAddon, bool)>) {
        if let Event::Notices(result) = event {
            if ticket.session == self.ticket.session
                && let Ok(releases) = result
            {
                self.notices = releases
                    .into_iter()
                    .map(|(package, release)| (package.folders[0], release))
                    .collect();
            }
            return (Task::none(), None);
        }
        if ticket != self.ticket {
            return (Task::none(), None);
        }
        match (&self.phase, event) {
            (Phase::Picking, Event::Picked(paths)) => {
                if paths.is_empty() {
                    self.change_phase(Phase::Browse, Some(Command::PickZip));
                    return (Task::none(), None);
                }
                self.change_phase(Phase::Inspecting, None);
                let game = game.clone();
                let task = background(
                    self.ticket,
                    move || {
                        Review::read(&game, paths)
                            .map(Arc::new)
                            .map_err(|error| error.to_string())
                    },
                    Event::Reviewed,
                );
                (task, None)
            }
            (Phase::Inspecting, Event::Reviewed(Ok(review))) => {
                self.change_phase(Phase::Review(review), Some(Command::CancelImport));
                (Task::none(), None)
            }
            (Phase::Inspecting, Event::Reviewed(Err(error))) => {
                self.feedback = Some(format!("Could not review add-ons. {error}"));
                self.change_phase(Phase::Browse, Some(Command::PickZip));
                (Task::none(), None)
            }
            (Phase::Working { origin, .. }, Event::Finished(result)) => {
                let origin = *origin;
                let preference = match result {
                    Ok(change) => {
                        self.feedback = Some(change.message);
                        change.preference
                    }
                    Err(error) => {
                        self.feedback =
                            Some(format!("Could not complete the add-on operation. {error}"));
                        None
                    }
                };
                if let Some((addon, enabled)) = preference {
                    *self.launch_addons.choice(addon) = enabled;
                }
                self.refresh(game);
                match (origin, &self.issue) {
                    (Some(item @ (Item::Catalog(_) | Item::Module(_))), None) => {
                        self.change_phase(Phase::Detail(item), None);
                    }
                    _ => self.change_phase(Phase::Browse, Some(Command::PickZip)),
                }
                (Task::none(), preference)
            }
            _ => (Task::none(), None),
        }
    }
}

fn background<T: Send + 'static>(
    ticket: Ticket,
    action: impl FnOnce() -> Result<T, String> + Send + 'static,
    finished: impl Fn(Result<T, String>) -> Event + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(action)
                .await
                .map_err(|error| error.to_string())?
        },
        move |result| Message::Addons(ticket, finished(result)),
    )
}

fn spoken() -> Item {
    Item::Catalog(
        PACKAGES
            .iter()
            .position(|package| std::ptr::eq(*package, &SPOKEN))
            .expect("catalog includes Spoken"),
    )
}

fn complete(state: PackageState) -> bool {
    matches!(
        state,
        PackageState::Owned | PackageState::External { complete: true, .. }
    )
}

pub(super) fn display_name(name: &str, title: &str) -> String {
    if name == title {
        name.to_owned()
    } else {
        format!("{title} ({name})")
    }
}

pub(super) fn size(bytes: u64) -> String {
    match bytes {
        1_000_000_000.. => format!("{:.1} GB", bytes as f64 / 1_000_000_000.0),
        1_000_000.. => format!("{:.0} MB", bytes as f64 / 1_000_000.0),
        _ => format!("{} KB", bytes.div_ceil(1_000).max(1)),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::path::Path;

    use super::*;
    use crate::launcher::{Category, Page};

    fn game(root: &Path) -> Game {
        let flavor = root.join("_forever_");
        fs::create_dir(&flavor).unwrap();
        fs::create_dir(root.join("Data")).unwrap();
        fs::write(root.join(".build.info"), "Product!STRING:0\nwowf\n").unwrap();
        fs::write(flavor.join("Wow-arm64.exe"), "").unwrap();
        crate::launch::game_at(root).unwrap().unwrap()
    }

    fn command(manager: &Manager, command: Command) -> Option<Input> {
        manager
            .controls()
            .into_iter()
            .find(|control| control.input.command == command)
            .map(|control| control.input)
    }

    #[test]
    fn imported_addon_titles_keep_their_punctuation_beside_the_version() {
        let temp = tempfile::tempdir().unwrap();
        let game = game(temp.path());
        let folder = game.flavor().join("Interface/AddOns/QuestNotes");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(".dsf-addon-owner"), "imported").unwrap();
        fs::write(
            folder.join("QuestNotes.toc"),
            "## Title: Quest Notes  ·  Forever\n## Version: 2.4\n",
        )
        .unwrap();
        let manager = Manager::new(
            &game,
            temp.path().join("options.json"),
            true,
            LaunchAddons::default(),
            1,
            Ok(tempfile::tempfile().unwrap()),
        );

        let addon = manager
            .controls()
            .into_iter()
            .find(|control| matches!(control.input.command, Command::Open(Item::Imported(_))))
            .unwrap();
        assert_eq!(addon.label, "Quest Notes  ·  Forever (QuestNotes)");
        assert_eq!(addon.value.as_deref(), Some("2.4"));
    }

    #[test]
    fn only_the_addon_browse_screen_allows_category_switching() {
        let temp = tempfile::tempdir().unwrap();
        let game = game(temp.path());
        let manager = Manager::new(
            &game,
            temp.path().join("options.json"),
            true,
            LaunchAddons::default(),
            1,
            Ok(tempfile::tempfile().unwrap()),
        );
        let mut page = Page::Addons(manager);
        assert_eq!(page.category(None), Some(Category::Addons));

        for phase in [
            Phase::Detail(Item::Catalog(0)),
            Phase::Picking,
            Phase::Inspecting,
            Phase::Working {
                label: String::new(),
                download: None,
                origin: None,
            },
        ] {
            let Page::Addons(manager) = &mut page else {
                unreachable!()
            };
            manager.phase = phase;
            assert_eq!(page.category(None), None);
        }
    }

    #[test]
    fn backing_out_of_removal_keeps_the_addon_and_restores_focus() {
        let temp = tempfile::tempdir().unwrap();
        let game = game(temp.path());
        let item = Item::Catalog(
            PACKAGES
                .iter()
                .position(|p| p.title == "Smart Graphics")
                .unwrap(),
        );
        let folder = game.flavor().join("Interface/AddOns/ForeverSmartGraphics");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(".dsf-addon-owner"), "foreversmartgraphics").unwrap();
        let mut manager = Manager::new(
            &game,
            temp.path().join("options.json"),
            true,
            LaunchAddons::default(),
            1,
            Ok(tempfile::tempfile().unwrap()),
        );

        let open = command(&manager, Command::Open(item)).unwrap();
        let _ = manager.activate(open.command, &game);
        assert!(!manager.current(open));
        assert!(command(&manager, Command::Back).is_none());
        let remove = command(&manager, Command::RequestRemoval).unwrap();
        let _ = manager.activate(remove.command, &game);
        assert!(command(&manager, Command::Remove).is_some());
        assert_eq!(manager.preferred().unwrap().command, Command::KeepAddon);

        let (keep, _) = manager.back_shortcut().unwrap();
        let _ = manager.activate(keep.command, &game);
        assert!(folder.is_dir());
        assert!(command(&manager, Command::Remove).is_none());
        assert_eq!(
            manager.preferred().unwrap().command,
            Command::RequestRemoval
        );
        let (back, _) = manager.back_shortcut().unwrap();
        assert!(!manager.current(keep));
        let _ = manager.activate(back.command, &game);
        assert_eq!(manager.preferred().unwrap().command, Command::Open(item));
        assert!(command(&manager, Command::Exit).is_none());
    }

    #[test]
    fn stale_picker_results_do_not_advance_a_new_import() {
        let temp = tempfile::tempdir().unwrap();
        let game = game(temp.path());
        let mut manager = Manager::new(
            &game,
            temp.path().join("options.json"),
            true,
            LaunchAddons::default(),
            2,
            Ok(tempfile::tempfile().unwrap()),
        );
        let _ = manager.activate(Command::PickZip, &game);
        let current = manager.ticket;
        let old = Ticket {
            session: 1,
            ..current
        };

        let _ = manager.update(old, Event::Picked(Vec::new()), &game);
        assert!(command(&manager, Command::PickZip).is_none());

        let _ = manager.update(current, Event::Picked(Vec::new()), &game);
        assert_eq!(manager.preferred().unwrap().command, Command::PickZip);
        let _ = manager.activate(Command::PickZip, &game);
        let _ = manager.update(current, Event::Picked(Vec::new()), &game);
        assert!(command(&manager, Command::PickZip).is_none());
    }

    #[test]
    fn reviews_with_only_blocked_folders_offer_cancel_without_install() {
        let temp = tempfile::tempdir().unwrap();
        let game = game(temp.path());
        let path = temp.path().join("addon.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file(
            "Polestar/Polestar.toc",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"## Title: Polestar\n").unwrap();
        zip.finish().unwrap();
        let mut manager = Manager::new(
            &game,
            temp.path().join("options.json"),
            false,
            LaunchAddons::default(),
            1,
            Ok(tempfile::tempfile().unwrap()),
        );
        let _ = manager.activate(Command::PickZip, &game);
        let _ = manager.update(manager.ticket, Event::Picked(vec![path.clone()]), &game);
        let review = Arc::new(Review::read(&game, vec![path]).unwrap());
        assert!(
            review
                .candidates
                .iter()
                .any(|candidate| candidate.blocked.is_some())
        );
        let _ = manager.update(manager.ticket, Event::Reviewed(Ok(review)), &game);

        assert_eq!(manager.controls().len(), 1);
        assert_eq!(manager.preferred().unwrap().command, Command::CancelImport);
        let (cancel, _) = manager.back_shortcut().unwrap();
        let _ = manager.activate(cancel.command, &game);
        assert_eq!(manager.preferred().unwrap().command, Command::PickZip);
        assert!(!game.flavor().join("Interface/AddOns/Polestar").exists());
    }

    #[test]
    fn a_missing_addon_scheduled_by_setup_can_be_skipped_in_the_manager() {
        let temp = tempfile::tempdir().unwrap();
        let game = game(temp.path());
        let mut manager = Manager::new(
            &game,
            temp.path().join("options.json"),
            true,
            LaunchAddons {
                polestar: true,
                smart_graphics: false,
            },
            1,
            Ok(tempfile::tempfile().unwrap()),
        );
        let open = manager.controls().into_iter()
            .find(|control| matches!(control.input.command, Command::Open(item) if item.package().is_some_and(|package| package.title == "Polestar")))
            .unwrap().input;
        let _ = manager.activate(open.command, &game);
        assert!(command(&manager, Command::Install).is_some());
        assert!(command(&manager, Command::SkipLaunchInstall).is_some());
        assert!(command(&manager, Command::RequestRemoval).is_none());
    }
}
