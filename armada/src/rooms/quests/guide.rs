use super::*;
use crate::world::{Goal, Guide, GuideTool, StepDetail, ToolKind as Tool};
use std::sync::Arc;

mod maps;
mod mark;
pub(crate) use mark::mark;
mod session;
mod view;
pub(super) use session::Session;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Group {
    Guides,
    Step,
    Map,
    Tools,
}

impl Group {
    const ALL: [Self; 4] = [Self::Guides, Self::Step, Self::Map, Self::Tools];

    fn label(self) -> &'static str {
        tr(match self {
            Self::Guides => "Guides",
            Self::Step => "Step",
            Self::Map => "Map",
            Self::Tools => "Tools",
        })
    }

    fn turn(self, next: bool) -> Self {
        let n = Self::ALL.len();
        Self::ALL[(self as usize + if next { 1 } else { n - 1 }) % n]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Mode {
    #[default]
    Current,
    Steps {
        step: i64,
        detail: bool,
    },
    Note(i64),
    Map {
        origin: Origin,
        layers: bool,
    },
    Actions(Group),
    More,
    Settings,
    Pins,
    Services,
    Guides,
    Browse {
        new_tab: bool,
    },
    Paths,
    Confirm(Command),
}

#[derive(Clone, Debug, Default)]
pub struct Cursor {
    mode: Mode,
    previous: Option<Arc<Self>>,
    positions: [usize; Group::ALL.len()],
    stamp: Option<i64>,
    selected: usize,
    expanded: bool,
    pub(super) opacity: Option<i16>,
    shown: Option<i64>,
}

impl Guide {
    fn current(&self) -> Option<i64> {
        self.shown
            .or(self.live)
            .filter(|i| (1..=self.steps).contains(i))
    }

    fn step_label(&self, step: i64) -> String {
        format!("{} {step} {} {}", tr("Step"), tr("of"), self.steps)
    }

    fn go_to(&self, step: i64) -> Option<Item> {
        if !(1..=self.steps.min(1295)).contains(&step)
            || self
                .status
                .as_ref()
                .and_then(|s| s.as_bytes().get(step as usize - 1))
                == Some(&b'n')
        {
            return None;
        }
        Some(Item::new(
            "arrow",
            format!("{} {step}", tr("Go to step")),
            Action::Command(Command::Step {
                stamp: self.stamp,
                step,
            }),
        ))
    }

    fn tool(&self, kind: Tool) -> Option<&GuideTool> {
        self.tools.iter().find(|tool| tool.kind == kind)
    }
}

impl GuideTool {
    pub(super) fn command(&self, value: i64) -> Command {
        Command::Tool {
            stamp: self.stamp,
            slot: self.slot,
            value,
        }
    }
}

impl Goal {
    fn done(&self) -> bool {
        self.ticked || self.status.as_deref() == Some("done")
    }
}

fn levels(low: Option<i64>, high: Option<i64>) -> String {
    match (low, high) {
        (Some(low), Some(high)) => format!("{} {low}–{high}", tr("Levels")),
        (Some(low), None) => format!("{} {low}+", tr("Level")),
        _ => String::new(),
    }
}

fn title(ps: &Polestar, g: &Guide, step: i64) -> String {
    ps.titles
        .get(&g.stamp)
        .and_then(|v| v.get(step.saturating_sub(1) as usize))
        .and_then(Clone::clone)
        .or_else(|| ps.details.get(&(g.stamp, step))?.title.clone())
        .or_else(|| {
            let summary = ps
                .step
                .as_ref()
                .filter(|_| g.current() == Some(step) && !g.complete && !g.none)?;
            summary
                .quest_title
                .clone()
                .or_else(|| summary.title.clone())
        })
        .unwrap_or_else(|| format!("{} {step}", tr("Step")))
}

#[derive(Default)]
enum End {
    #[default]
    None,
    Text(String),
    Toggle(bool),
    Opacity(i64),
}

struct Item {
    section: String,
    icon: &'static str,
    label: String,
    end: End,
    description: String,
    action: Action,
}

impl Item {
    fn new(icon: &'static str, label: impl Into<String>, action: Action) -> Self {
        Self {
            icon,
            label: label.into(),
            action,
            section: String::new(),
            description: String::new(),
            end: End::None,
        }
    }

    fn describe(mut self, text: impl Into<String>) -> Self {
        self.description = text.into();
        self
    }

    fn section(mut self, section: impl Into<String>) -> Self {
        self.section = section.into();
        self
    }

    fn hint(mut self, text: impl Into<String>) -> Self {
        self.end = End::Text(text.into());
        self
    }
}

impl Cursor {
    pub(super) fn opacity_command(&mut self, ps: &Polestar) -> Option<Command> {
        let v = self.opacity.take()?;
        let tool = ps.guide.as_ref()?.tool(Tool::Opacity)?;
        Some(tool.command(i64::from(v)))
    }

    fn at(&self, mode: Mode) -> Self {
        let previous =
            (!matches!(mode, Mode::Current | Mode::Map { .. })).then(|| Arc::new(self.clone()));
        Self {
            mode,
            previous,
            positions: Default::default(),
            selected: 0,
            expanded: false,
            ..self.clone()
        }
    }

    fn open(&self, mode: Mode) -> Action {
        Action::Guide(self.at(mode))
    }

    fn browse(&self, step: i64) -> Action {
        Action::Guide(Self {
            mode: Mode::Steps {
                step,
                detail: false,
            },
            previous: None,
            selected: 0,
            expanded: false,
            ..self.clone()
        })
    }

    pub(super) fn back(&self) -> Option<Self> {
        match self.mode {
            Mode::Current => None,
            Mode::Steps { detail: false, .. } => Some(self.at(Mode::Current)),
            _ => self.previous.as_deref().cloned(),
        }
    }

    pub(super) fn owns_bumpers(&self) -> bool {
        !matches!(self.mode, Mode::Current)
    }

    pub(super) fn panel(&self) -> impl PartialEq + use<> {
        (
            std::mem::discriminant(&self.mode),
            self.groups(),
            self.shown,
            matches!(
                self.mode,
                Mode::Steps { detail: true, .. } | Mode::Map { layers: true, .. }
            ),
        )
    }

    pub(super) fn groups(&self) -> Option<[&'static str; 3]> {
        let Mode::Actions(group) = self.mode else {
            return None;
        };
        Some([
            group.turn(false).label(),
            group.label(),
            group.turn(true).label(),
        ])
    }

    pub(super) fn commands(&self, ps: &Polestar) -> crate::companion::Commands {
        use crate::companion::Commands;
        let back = if self.back().is_some() {
            "Back"
        } else {
            "Home"
        };
        let Some(guide) = &ps.guide else {
            return Commands::new("", back, "", "");
        };
        let steps = if guide.steps > 0 { "All steps" } else { "" };
        match self.mode {
            Mode::Actions(_) => Commands::new("Open", back, steps, "Guide"),
            Mode::Current => Commands::new("Open", back, steps, "Actions"),
            Mode::Steps {
                step,
                detail: false,
            } => Commands::new(
                if self.shown == Some(step) {
                    "Guide"
                } else {
                    "Go to step"
                },
                back,
                "",
                "Actions",
            ),
            Mode::Steps { .. } => Commands::new("Open", back, steps, "Actions"),
            Mode::Confirm(_) => Commands::new("Select", back, "", ""),
            Mode::Note(_) => Commands::new("", back, steps, ""),
            _ => Commands::new("Open", back, steps, ""),
        }
    }

    fn group(&self, group: Group) -> Action {
        let Mode::Actions(old) = self.mode else {
            return self.open(Mode::Actions(group));
        };
        let mut positions = self.positions;
        positions[old as usize] = self.selected;
        Action::Guide(Self {
            mode: Mode::Actions(group),
            selected: positions[group as usize],
            positions,
            ..self.clone()
        })
    }

    fn step(&self) -> Option<i64> {
        match self.mode {
            Mode::Current => self.shown,
            Mode::Actions(_) => match self.previous.as_deref().map(|cursor| cursor.mode) {
                Some(Mode::Steps { step, .. }) => Some(step),
                _ => self.shown,
            },
            Mode::Steps { step, .. } | Mode::Note(step) => Some(step),
            _ => None,
        }
    }

    pub(super) fn sync(&mut self, ps: &Polestar) {
        let Some(g) = ps.guide.as_ref().filter(|g| g.have) else {
            *self = Self::default();
            return;
        };
        let current = g.current();
        if self.stamp != Some(g.stamp) {
            *self = Self {
                stamp: Some(g.stamp),
                ..Self::default()
            };
        }
        if self.shown != current {
            if matches!(
                self.mode,
                Mode::Current | Mode::Confirm(Command::Skip { .. })
            ) {
                *self = self.at(Mode::Current);
            }
            self.shown = current;
        }
        if matches!(
            self.mode,
            Mode::Paths | Mode::Confirm(Command::Choose { .. })
        ) && !g.route
        {
            *self = self.at(Mode::Current);
        }
        if self
            .step()
            .is_some_and(|step| !(1..=g.steps).contains(&step))
        {
            *self = self.at(Mode::Current);
        }
    }

    fn missing(&self, ps: &Polestar) -> Option<Command> {
        let g = ps.guide.as_ref()?;
        let stamp = g.stamp;
        if self.mode == Mode::Paths && g.route && ps.route.is_none() {
            return Some(Command::Paths { stamp });
        }
        let step = self.step()?;
        (!ps.details.contains_key(&(stamp, step)) && step < 1296)
            .then_some(Command::Detail { stamp, step })
    }

    pub(super) fn reveal(&self, ps: &Polestar) -> Task<Message> {
        let Some(g) = &ps.guide else {
            return Task::none();
        };
        if let Mode::Steps { step, detail } = self.mode {
            if !detail {
                return reveal(step as usize - 1, g.steps as usize);
            }
            let items = self.items(ps, g);
            return scrollable::snap_to(
                Id::new("quests-detail"),
                RelativeOffset {
                    x: 0.,
                    y: self.selected as f32 / items.len().saturating_sub(1).max(1) as f32,
                },
            );
        }
        let len = self.items(ps, g).len();
        reveal(self.selected.min(len.saturating_sub(1)), len)
    }

    fn navigate(&self, g: &Guide, next: bool) -> Action {
        let Some(i) = self.shown else {
            return Action::Idle;
        };
        let stamp = g.stamp;
        match next {
            true if i < g.steps => Action::Command(Command::Next { stamp }),
            false if i > 1 => Action::Command(Command::Previous { stamp }),
            _ => Action::Idle,
        }
    }

    pub(super) fn press(&self, ps: &Polestar, key: PadPress) -> Action {
        use PadButton::*;
        use PadPress::*;
        let Some(g) = &ps.guide else {
            return Action::Idle;
        };
        if let Mode::Actions(group) = self.mode
            && matches!(key, PageLeft | PageRight | Navigate(Left | Right))
        {
            return self.group(group.turn(matches!(key, PageRight | Navigate(Right))));
        }
        match key {
            FaceLeft | FaceTop if matches!(self.mode, Mode::Confirm(_)) => return Action::Idle,
            FaceLeft if g.steps > 0 => return self.browse(self.step().or(self.shown).unwrap_or(1)),
            FaceTop if matches!(self.mode, Mode::Actions(_)) => return self.open(Mode::Current),
            FaceTop if matches!(self.mode, Mode::Current | Mode::Steps { .. }) => {
                return self.group(Group::Step);
            }
            TriggerLeft | TriggerRight => {
                let next = key == TriggerRight;
                if let Mode::Steps { step, .. } = self.mode {
                    return self.browse((step + if next { 1 } else { -1 }).clamp(1, g.steps));
                }
                if self.mode == Mode::Current {
                    return self.navigate(g, next);
                }
            }
            _ => {}
        }
        let button = match key {
            Navigate(button) => button,
            PageLeft | PageRight
                if self.owns_bumpers() && !matches!(self.mode, Mode::Confirm(_)) =>
            {
                if key == PageLeft { Up } else { Down }
            }
            _ => return Action::Idle,
        };
        if matches!(self.mode, Mode::Note(_)) && matches!(button, Up | Down) {
            return Action::ScrollDetail(button == Down);
        }
        let jump = if matches!(key, PageLeft | PageRight) {
            5
        } else {
            1
        };
        if let Mode::Steps { step, detail } = self.mode {
            match button {
                Left if detail => return self.browse(step),
                Up | Down if !detail => {
                    return self.browse(
                        (step + if button == Up { -jump } else { jump }).clamp(1, g.steps),
                    );
                }
                Right if !detail => return self.open(Mode::Steps { step, detail: true }),
                Accept if !detail && Some(step) == self.shown => return self.open(Mode::Current),
                Accept if !detail => return g.go_to(step).map_or(Action::Idle, |item| item.action),
                _ => {}
            }
        }
        let items = self.items(ps, g);
        let index = self.selected.min(items.len().saturating_sub(1));
        let item = items.get(index);
        let delta = match button {
            Accept => return item.map_or(Action::Idle, |it| it.action.clone()),
            Up => -(jump as isize),
            Down => jump as isize,
            Left | Right if self.mode == Mode::Current => return self.navigate(g, button == Right),
            Left | Right if item.is_some_and(|it| matches!(it.end, End::Opacity(_))) => {
                let Some(tool) = g.tool(Tool::Opacity) else {
                    return Action::Idle;
                };
                let value = tool.value.unwrap_or(20) + if button == Left { -1 } else { 1 };
                return Action::Command(tool.command(value.clamp(6, 20)));
            }
            _ => return Action::Idle,
        };
        Action::Guide(Self {
            selected: moved(index, delta, items.len()),
            ..self.clone()
        })
    }

    fn items(&self, ps: &Polestar, g: &Guide) -> Vec<Item> {
        use Tool::*;
        let mut items = Vec::new();
        let stamp = g.stamp;
        let link = |icon, label, mode| Item::new(icon, tr(label), self.open(mode));
        let command = |icon, label, cmd| Item::new(icon, tr(label), Action::Command(cmd));
        let tool = |kind, icon, label| {
            let t = g.tool(kind)?;
            Some(command(icon, label, t.command(0)))
        };
        let paths = || link("route", "Choose your path", Mode::Paths);
        let guides = || link("book", "Choose guide", Mode::Guides);
        let next = || {
            let t = g.tool(Next)?;
            Some(
                Item::new(
                    "route",
                    t.title.as_ref()?.clone(),
                    self.open(Mode::Confirm(t.command(0))),
                )
                .section(tr("Next in this guide")),
            )
        };
        let handoff = |index: Option<i64>, label: &Option<String>| {
            let list = ps.list.as_ref()?;
            let guide = index?;
            let entry = list.guides.iter().find(|e| e.index == guide)?;
            Some(
                Item::new(
                    "route",
                    label.clone().unwrap_or_else(|| entry.title.clone()),
                    self.open(Mode::Confirm(Command::Load {
                        stamp: list.stamp,
                        guide,
                    })),
                )
                .hint(levels(entry.low, entry.high)),
            )
        };
        match self.mode {
            Mode::Current | Mode::Steps { .. } => {
                let Some(step) = self.step() else {
                    if g.waiting || g.route {
                        items.push(paths());
                    }
                    if g.complete && !g.waiting {
                        items.extend(next().or_else(|| handoff(g.next_index, &g.next_title)));
                    }
                    items.push(guides());
                    return items;
                };
                if self.mode == Mode::Current {
                    items.extend(tool(EndTrip, "back", "Back to the guide"));
                    if g.live.is_some_and(|live| live != step)
                        || ps.details.get(&(stamp, step)).is_some_and(|sd| sd.skipped)
                    {
                        let skipped = ps.details.get(&(stamp, step)).is_some_and(|sd| sd.skipped);
                        items.push(command(
                            "back",
                            if skipped {
                                "Unskip this step"
                            } else {
                                "Back to live step"
                            },
                            Command::Back { stamp },
                        ));
                    }
                    if g.waiting {
                        items.push(paths());
                    }
                    if g.outlevelled && !g.out_choice {
                        items.extend(handoff(g.out_index, &g.out_title));
                    }
                } else if self.shown != Some(step) {
                    items.extend(g.go_to(step));
                }
                if let Some(sd) = ps.details.get(&(stamp, step)) {
                    self.objectives(sd, &mut items);
                }
            }
            Mode::Actions(Group::Guides) => {
                items.push(
                    link("book", "Open tabs", Mode::Guides)
                        .hint(g.title.clone().unwrap_or_default())
                        .describe(tr("Switch guides, reopen a tab or browse all guides.")),
                );
                if g.route {
                    items.push(
                        paths().describe(tr("Review the available routes before choosing a path.")),
                    );
                }
                if let Some(t) = g.tool(Free) {
                    items.push(
                        command("route", "Free mode", t.command(0))
                            .hint(tr(if t.value == Some(1) { "On" } else { "Off" }))
                            .describe(tr("Toggle free exploration in the guide.")),
                    );
                }
                items.extend(
                    tool(Lookup, "search", "Lookup")
                        .map(|item| item.describe(tr("Open Polestar lookup in WoW."))),
                );
                items.push(
                    Item::new("list", tr("Quest log"), Action::OpenTab(Tab::Log))
                        .describe(tr("View quests, objectives and rewards.")),
                );
            }
            Mode::Actions(Group::Step) => {
                if let Some(t) = g.tool(Pause) {
                    let paused = t.value == Some(1);
                    let item = if paused {
                        command("play", "Resume guide", t.command(0))
                            .describe(tr("Resume automatic progress from the current step."))
                    } else {
                        command("pause", "Pause guide", t.command(0)).describe(tr(
                            "Keep the current step while automatic progress is paused.",
                        ))
                    };
                    items.push(item.hint(g.title.clone().unwrap_or_default()));
                }
                let detail = self.step().and_then(|step| ps.details.get(&(stamp, step)));
                if let Some(step) = self.step().filter(|step| *step < 1296) {
                    let hint = g.step_label(step);
                    if Some(step) != self.shown {
                        items.extend(
                            g.go_to(step)
                                .map(|item| item.hint(tr("Preview")).describe(title(ps, g, step))),
                        );
                    } else if detail.is_some_and(|sd| sd.skipped) {
                        items.push(
                            command("back", "Unskip this step", Command::Back { stamp })
                                .hint(hint)
                                .describe(title(ps, g, step)),
                        );
                    } else if g.skip {
                        items.push(
                            link(
                                "skip",
                                "Skip this step",
                                Mode::Confirm(Command::Skip { stamp, step }),
                            )
                            .hint(hint)
                            .describe(title(ps, g, step)),
                        );
                    }
                }
                if g.undo > 0 {
                    items.push(
                        command("back", "Undo last skip", Command::Undo { stamp })
                            .describe(tr("Restore the last step you skipped.")),
                    );
                }
                if let Some(live) = g
                    .live
                    .filter(|i| Some(*i) != self.shown && self.shown.is_some())
                {
                    items.push(
                        command("back", "Back to live step", Command::Back { stamp })
                            .hint(format!("{} {live}", tr("Step")))
                            .describe(title(ps, g, live)),
                    );
                }
                if let Some(sd) = detail
                    && let Some(note) = &sd.note
                {
                    items.push(
                        link("note", "Read guide note", Mode::Note(sd.index))
                            .hint(g.step_label(sd.index))
                            .describe(note.clone()),
                    );
                }
            }
            Mode::Actions(Group::Map) => {
                if g.current().is_some() && !g.none {
                    items.push(
                        Item::new(
                            "map",
                            tr("Full map"),
                            Action::GuideMap(MapAction::Open(Origin::Guide, false)),
                        )
                        .hint(tr("Pan · Zoom · Layers"))
                        .describe(tr("Inspect the current route and objectives.")),
                    );
                    items.push(
                        Item::new(
                            "layers",
                            tr("Map layers"),
                            Action::GuideMap(MapAction::Open(Origin::Guide, true)),
                        )
                        .describe(tr(
                            "Choose which markers appear on Home and both guide maps.",
                        )),
                    );
                }
                if g.tool(Service).is_some() || g.tool(EndTrip).is_some() {
                    items.push(
                        link("pin", "Nearby services", Mode::Services)
                            .describe(tr("Visit a service without losing your current step.")),
                    );
                }
                if g.tool(Pin).is_some() {
                    items.push(
                        link("pin", "Pin along the way", Mode::Pins)
                            .describe(tr("Show services along your route.")),
                    );
                }
                items.push(
                    Item::new(
                        "gear",
                        tr("Inline guide map"),
                        Action::GuideMap(MapAction::Inline),
                    )
                    .describe(tr("Show the map beside your objectives.")),
                );
            }
            Mode::Actions(Group::Tools) => {
                items.push(
                    link("sliders", "Quick settings", Mode::Settings)
                        .describe(tr("Adjust navigation, window and automation settings.")),
                );
                items.extend(
                    tool(Handins, "check", "Hand in finished quests")
                        .map(|item| item.describe(tr("Open the guide’s hand-in tool in WoW."))),
                );
                items.extend(
                    tool(Cleanup, "list", "Clean up quest log").map(|item| {
                        item.describe(tr("Review quests in WoW before removing them."))
                    }),
                );
                items.extend(
                    tool(Options, "gear", "All settings")
                        .map(|item| item.describe(tr("Open Polestar options in WoW."))),
                );
                items.push(link("more", "More actions", Mode::More).describe(tr(
                    "Review window controls, guide progress and other tools.",
                )));
            }
            Mode::Settings | Mode::More => {
                for t in &g.tools {
                    let label = match (self.mode, t.kind) {
                        (Mode::Settings, Arrow) => "Arrow",
                        (Mode::Settings, Lines) => "Route lines",
                        (Mode::Settings, Accept) => "Auto-accept",
                        (Mode::Settings, Turnin) => "Auto turn-in",
                        (Mode::Settings, Shown) => "Show guide on top screen",
                        (Mode::Settings, Locked) => "Lock window",
                        (Mode::Settings, Opacity) => "Window opacity",
                        (Mode::Settings, Vendor) => "Auto vendor",
                        (Mode::Settings, Repair) => "Auto repair",
                        (Mode::More, Compact) => "Compact mode",
                        (Mode::More, Transparent) => "Transparent",
                        _ => continue,
                    };
                    let value = t.value.unwrap_or_default();
                    let mut item = command(
                        "",
                        label,
                        t.command(if t.kind == Opacity {
                            if value >= 20 { 6 } else { value + 1 }
                        } else {
                            0
                        }),
                    );
                    item.end = if t.kind == Opacity {
                        End::Opacity(value)
                    } else {
                        End::Toggle(value == 1)
                    };
                    items.push(item);
                }
                if self.mode == Mode::More {
                    items.extend(tool(Size, "back", "Reset window size"));
                    items.extend(tool(Report, "note", "Report a problem"));
                    items.extend(tool(Arcade, "play", "Arcade"));
                    if !g.none {
                        items.push(link(
                            "reset",
                            "Reset guide progress",
                            Mode::Confirm(Command::Reset { stamp }),
                        ));
                    }
                } else {
                    items.extend(tool(Options, "gear", "All settings"));
                }
            }
            Mode::Pins | Mode::Services => {
                for t in &g.tools {
                    match (self.mode, t.kind) {
                        (Mode::Pins, Pin) => {
                            let mut row = Item::new(
                                "pin",
                                t.title.clone().unwrap_or_default(),
                                Action::Command(t.command(0)),
                            );
                            row.end = End::Toggle(t.value == Some(1));
                            items.push(row);
                        }
                        (Mode::Services, Service) => items.push(Item::new(
                            "pin",
                            t.title.clone().unwrap_or_default(),
                            Action::Command(t.command(0)),
                        )),
                        (Mode::Services, EndTrip) => {
                            items.push(command("back", "Back to the guide", t.command(0)))
                        }
                        _ => {}
                    }
                }
            }
            Mode::Guides | Mode::Browse { .. } => {
                if self.mode == Mode::Guides {
                    for (i, tab) in g.tabs.iter().enumerate() {
                        let index = i as i64 + 1;
                        let active = Some(index) == g.active_tab;
                        let action = if active {
                            self.open(Mode::Current)
                        } else {
                            Action::Command(Command::Continue {
                                stamp: tab.stamp,
                                tab: index,
                            })
                        };
                        let hint = if tab.complete {
                            tr("Guide complete").into()
                        } else {
                            tab.index
                                .map(|s| format!("{} {s}/{}", tr("Step"), tab.count))
                                .unwrap_or_default()
                        };
                        items.push(
                            Item::new(
                                if active { "arrow" } else { "book" },
                                tab.title.clone(),
                                action,
                            )
                            .section(tr("Open tabs"))
                            .hint(hint),
                        );
                    }
                    if g.route {
                        items.push(paths());
                    }
                    if !g.waiting {
                        items.extend(next().or_else(|| handoff(g.next_index, &g.next_title)));
                    }
                    if g.outlevelled && !g.out_choice {
                        items.extend(handoff(g.out_index, &g.out_title));
                    }
                    if g.new_tab {
                        items.push(link(
                            "plus",
                            "Open in new tab",
                            Mode::Browse { new_tab: true },
                        ));
                    }
                    items.extend(tool(Reopen, "back", "Reopen closed tab"));
                    items.push(link(
                        "search",
                        "Browse all",
                        Mode::Browse { new_tab: false },
                    ));
                }
                if let Some(list) = &ps.list {
                    let mut rows: Vec<_> = list.guides.iter().collect();
                    if self.mode == Mode::Guides {
                        rows.retain(|item| item.tab.is_none() && item.suggested.is_some());
                        rows.sort_by_key(|item| item.suggested);
                    }
                    for entry in rows {
                        let section = if self.mode == Mode::Guides {
                            tr("Suggested").to_owned()
                        } else {
                            list.folders
                                .get(entry.folder.saturating_sub(1) as usize)
                                .cloned()
                                .unwrap_or_default()
                        };
                        let stamp = list.stamp;
                        let guide = entry.index;
                        let cmd = if matches!(self.mode, Mode::Browse { new_tab: true }) {
                            Command::NewTab { stamp, guide }
                        } else {
                            Command::Load { stamp, guide }
                        };
                        let status = if entry.state == Some('d') {
                            tr("Done").to_owned()
                        } else {
                            levels(entry.low, entry.high)
                        };
                        items.push(
                            Item::new("book", entry.title.clone(), self.open(Mode::Confirm(cmd)))
                                .section(section)
                                .hint(status),
                        );
                    }
                }
            }
            Mode::Paths => {
                if let Some(path) = &ps.route {
                    for option in &path.options {
                        let cmd = Command::Choose {
                            stamp: path.stamp,
                            option: option.index,
                        };
                        items.push(
                            Item::new("route", option.title.clone(), self.open(Mode::Confirm(cmd)))
                                .hint(if option.recommended {
                                    tr("Recommended").into()
                                } else {
                                    levels(option.low, option.high)
                                }),
                        );
                    }
                }
            }
            Mode::Confirm(cmd) => {
                let caption = match cmd {
                    Command::Skip { .. } => "Skip this step",
                    Command::Reset { .. } => "Reset guide progress",
                    Command::NewTab { .. } => "Open in new tab",
                    Command::Choose { .. } => "Choose path",
                    Command::Tool { .. } => "Continue guide",
                    _ => "Load guide",
                };
                items.push(command("arrow", caption, cmd));
                items.push(Item::new(
                    "back",
                    tr("Cancel"),
                    Action::Guide(self.back().unwrap()),
                ));
            }
            Mode::Note(_) | Mode::Map { .. } => {}
        }
        items
    }

    fn objectives(&self, step: &StepDetail, items: &mut Vec<Item>) {
        let done = step.goals.iter().filter(|g| g.done()).count();
        if done > 0 && done < step.goals.len() {
            items.push(Item::new(
                "fold",
                format!("{done} {}", tr("done")),
                Action::Guide(Self {
                    expanded: !self.expanded,
                    ..self.clone()
                }),
            ));
        }
        for goal in &step.goals {
            if goal.done() && !self.expanded && done < step.goals.len() {
                continue;
            }
            let tracked =
                step.current == Some(goal.goal) && Some(step.index) == self.shown && !goal.done();
            let icon = if tracked {
                "tracked"
            } else if goal.done() {
                "done"
            } else {
                match goal.kind.as_deref() {
                    Some("kill" | "slay") => "swords",
                    Some("collect" | "get" | "item") => "package",
                    None if goal.text.as_deref().is_some_and(|s| s.starts_with("Kill ")) => {
                        "swords"
                    }
                    None if goal
                        .text
                        .as_deref()
                        .is_some_and(|s| s.starts_with("Collect ")) =>
                    {
                        "package"
                    }
                    _ => "goal",
                }
            };
            let action = if (goal.ticked || (goal.tickable && !goal.done()))
                && (1..36).contains(&goal.goal)
                && step.index < 1296
            {
                Action::Command(Command::Tick {
                    stamp: step.stamp,
                    step: step.index,
                    goal: goal.goal,
                })
            } else {
                Action::Idle
            };
            let label = goal
                .text
                .clone()
                .or_else(|| goal.item.clone())
                .unwrap_or_else(|| tr("Objective").into());
            let mut item = Item::new(icon, label, action);
            if let Some((n, total)) = goal.current.zip(goal.max) {
                item = item.hint(format!("{n} / {total}"));
            } else if goal.done() {
                item = item.hint(tr("Done"));
            }
            items.push(item);
        }
        if step.note.is_some() {
            items.push(Item::new(
                "note",
                tr("Read guide note"),
                self.open(Mode::Note(step.index)),
            ));
        }
    }
}
