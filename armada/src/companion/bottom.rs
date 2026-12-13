use std::path::Path;

use iced::widget::{Column, Row, column, container, row, scrollable, text};
use iced::{Element, Fill, Task};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_casefold::UnicodeCaseFold;

use super::dashboard::Mode as DashboardMode;
use super::{Companion, Message, Navigation, Page, focus, settings};
use crate::input_controls::PadPress;
use crate::localization::tr;
use crate::platform::PadButton;
use crate::rooms::chat;
use crate::skin;
use crate::terrain::MinimapZoom;

mod docks;
use docks::Direction;
pub(super) use docks::{Part, Widget};

mod store;
use store::{Edit, Store, decode_field};

/// which of the Bottom screen's saved records a reset clears: the flags and steppers, the layouts, or both
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Defaults {
    Settings,
    Layouts,
    Everything,
}

impl Defaults {
    pub(super) fn settings(self) -> bool {
        matches!(self, Self::Settings | Self::Everything)
    }

    pub(super) fn layouts(self) -> bool {
        matches!(self, Self::Layouts | Self::Everything)
    }
}

macro_rules! choices {
    ($name:ident { $($variant:ident => $label:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
        pub(super) enum $name {
            $(#[serde(rename = $label)] $variant),+
        }

        impl $name {
            const OPTIONS: [(&str, Self); [$(Self::$variant),+].len()] = [$(
                ($label, Self::$variant)
            ),+];
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(super) enum Rest {
    #[serde(rename = "Thin row")]
    Thin,
    Diamonds,
}

impl Rest {
    pub(super) const OPTIONS: [(&str, Self); 2] =
        [("Diamonds", Self::Diamonds), ("Rows", Self::Thin)];
}

choices!(Combat { Grow => "Grow", SameSize => "Same size", Top => "Top screen" });
choices!(Quest {
    AboveMap => "Above map", Map => "On map", FootMap => "Map foot",
    Chat => "Above chat", FootChat => "Chat foot",
    OverParty => "Over party", UnderParty => "Under party", Off => "Off",
});
choices!(CardSize { Small => "S", Medium => "M", Large => "L" });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(super) enum CardLook {
    Name,
    Line,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(super) enum PartyDock {
    AboveChat,
    BelowChat,
    AboveMap,
    BelowMap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(super) enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Pane {
    Chat,
    Map,
}

choices!(PartyGrow { Off => "Off", Fights => "In fights", Party => "Party mode on" });
choices!(PartySize { Grow => "Grow", SameSize => "Same size" });
choices!(Belt { Off => "Off", Chat => "Chat", Map => "Map", Across => "Across", Split => "Split" });
choices!(Edge { Above => "Above", Below => "Below" });

macro_rules! record {
    ($name:ident { $($field:ident : $ty:ty = $default:expr),+ $(,)? } $(, flatten $flat:ident : $inner:ty)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default)]
        pub(super) struct $name {
            $(pub(super) $field: $ty,)+
            $(#[serde(flatten)] pub(super) $flat: $inner,)?
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: $default,)+ $($flat: <$inner>::default(),)? }
            }
        }

        impl $name {
            fn decode(base: Self, record: Option<&Value>) -> Self {
                Self {
                    $($field: decode_field(record, stringify!($field)).unwrap_or(base.$field),)+
                    $($flat: <$inner>::decode(base.$flat, record),)?
                }
            }
        }
    };
}

record!(Layout {
    rest: Rest = Rest::Diamonds,
    combat: Combat = Combat::Grow,
    cast_top: bool = false,
    combat_docks: Option<Docks> = None,
    party_docks: Option<Docks> = None,
    xp_bar: bool = true,
    party_grow: PartyGrow = PartyGrow::Fights,
    party_size: PartySize = PartySize::Grow,
    belt: Belt = Belt::Off,
    belt_edge: Edge = Edge::Below,
    belt_combat: bool = false,
}, flatten rest_docks: Docks);

record!(Docks {
    bag_dock: Option<Pane> = None,
    quest: Quest = Quest::Map,
    card_size: CardSize = CardSize::Medium,
    card_look: CardLook = CardLook::Full,
    chat_side: Side = Side::Left,
    party_dock: PartyDock = PartyDock::AboveChat,
});

record!(Preferences {
    swing_timer: bool = true,
    app_wings: bool = true,
    hearthstone: bool = true,
    teleport: bool = true,
    gold: bool = true,
    bags: bool = true,
    ammo: bool = true,
    pet: bool = true,
    outdoors: MinimapZoom = MinimapZoom::OVERVIEW,
    indoors: MinimapZoom = MinimapZoom::INDOORS,
});

impl Preferences {
    pub(super) fn minimap_zoom(self, indoors: bool) -> MinimapZoom {
        if indoors { self.indoors } else { self.outdoors }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scene {
    Rest,
    Combat,
    Party,
}

impl Scene {
    pub(super) fn party(self) -> bool {
        self == Self::Party
    }
}

impl Layout {
    fn classic(self) -> Self {
        Self {
            combat: self.combat,
            cast_top: self.cast_top,
            belt: if self.belt == Belt::Split {
                Belt::Chat
            } else {
                self.belt
            },
            belt_combat: self.belt_combat,
            ..Self::default()
        }
    }

    pub(super) fn controller_grows(self, fight: bool, party_mode: bool) -> bool {
        fight && !party_mode && self.combat != Combat::SameSize
    }

    pub(super) fn party_height(self, fight: bool, party_mode: bool) -> f32 {
        let resting = if party_mode && self.party_grow == PartyGrow::Party {
            88.0
        } else {
            64.0
        };
        if !fight {
            resting
        } else if !party_mode {
            56.0
        } else if self.party_grow != PartyGrow::Off && self.party_size == PartySize::Grow {
            88.0
        } else {
            resting
        }
    }
}

macro_rules! changes {
    ($name:ident for $record:ty { $($variant:ident($ty:ty) => $field:ident),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy)]
        pub(super) enum $name { $($variant($ty)),+ }

        impl $name {
            fn apply(self, record: &mut $record) {
                match self { $(Self::$variant(value) => record.$field = value),+ }
            }
        }
    };
}

changes!(LayoutChange for Layout {
    Rest(Rest) => rest,
    Combat(Combat) => combat,
    CastTop(bool) => cast_top,
    Xp(bool) => xp_bar,
    PartyGrow(PartyGrow) => party_grow,
    PartySize(PartySize) => party_size,
    Belt(Belt) => belt,
    Edge(Edge) => belt_edge,
    BeltCombat(bool) => belt_combat,
});

changes!(Setting for Preferences {
    Swing(bool) => swing_timer,
    AppWings(bool) => app_wings,
    Hearthstone(bool) => hearthstone,
    Teleport(bool) => teleport,
    Gold(bool) => gold,
    Bags(bool) => bags,
    Ammo(bool) => ammo,
    Pet(bool) => pet,
    Outdoors(MinimapZoom) => outdoors,
    Indoors(MinimapZoom) => indoors,
});

impl Setting {
    fn key(self) -> &'static str {
        match self {
            Self::Swing(_) => "swing_timer",
            Self::AppWings(_) => "app_wings",
            Self::Hearthstone(_) => "hearthstone",
            Self::Teleport(_) => "teleport",
            Self::Gold(_) => "gold",
            Self::Bags(_) => "bags",
            Self::Ammo(_) => "ammo",
            Self::Pet(_) => "pet",
            Self::Outdoors(_) => "outdoors",
            Self::Indoors(_) => "indoors",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum HomeAction {
    Classic,
    Share,
}

impl HomeAction {
    fn prompt(self) -> &'static str {
        match self {
            Self::Classic => "Reset this character’s Home to Classic?",
            Self::Share => "Replace every character’s Home layout with this one?",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum DockEdit {
    Bags(Option<Pane>),
    Place(Quest),
    Size(CardSize),
}

impl DockEdit {
    fn apply(self, layout: &mut Layout, scene: Scene) {
        let mut docks = layout.docks(scene);
        match self {
            Self::Bags(pane) => docks.bag_dock = pane,
            Self::Place(dock) => docks.quest = dock,
            Self::Size(size) => docks.card_size = size,
        }
        layout.set_docks(scene, docks);
    }
}

#[derive(Debug, Clone)]
pub(super) enum Event {
    Setting(Setting),
    Layout(LayoutChange),
    EditHome,
    Hold(Option<Widget>),
    Lift(Widget),
    Drop,
    Move(Direction),
    TapQuest,
    CycleSize,
    Dock(Scene, DockEdit),
    Preview(Scene),
    Save,
    Cancel,
    Confirm(HomeAction),
    Apply,
    Dismiss,
}

impl From<Event> for Message {
    fn from(event: Event) -> Self {
        Self::Bottom(event)
    }
}

struct Editor {
    initial: Layout,
    draft: Layout,
    scene: Scene,
    lifted: Option<(Widget, Layout)>,
}

impl Editor {
    fn lift(&mut self, widget: Widget) {
        self.lifted = Some((widget, self.draft));
    }

    fn widget(&self) -> Option<Widget> {
        self.lifted.map(|(widget, _)| widget)
    }
}

pub(super) struct State {
    store: Store,
    character: Option<String>,
    editor: Option<Editor>,
    confirmation: Option<HomeAction>,
    feedback: String,
}

impl State {
    pub(super) fn new(companion_settings: &Path) -> Self {
        let (store, feedback) = Store::new(companion_settings);
        Self {
            store,
            character: None,
            editor: None,
            confirmation: None,
            feedback,
        }
    }

    pub(super) fn layout(&self) -> Layout {
        self.store.layout(self.character.as_deref())
    }

    pub(super) fn has_character(&self) -> bool {
        self.character.is_some()
    }

    pub(super) fn preferences(&self) -> Preferences {
        self.store.preferences()
    }

    pub(super) fn first_cast_hint(&mut self) -> bool {
        !self.store.cast_hinted() && self.apply(Edit::CastHint)
    }

    pub(super) fn step_minimap_zoom(&mut self, indoors: bool, step: isize) {
        if let Some(zoom) = self.preferences().minimap_zoom(indoors).step(step) {
            let setting = if indoors {
                Setting::Indoors(zoom)
            } else {
                Setting::Outdoors(zoom)
            };
            self.apply(Edit::Setting(setting));
        }
    }

    pub(super) fn save_chat(&mut self, prefs: &chat::Preferences) {
        if let Some(character) = self.character.clone() {
            self.apply(Edit::Chat(&character, prefs));
        }
    }

    pub(super) fn character_changed(&mut self, fields: &Value, chat: &mut chat::State) -> bool {
        let current = character(fields);
        if self.character == current {
            return false;
        }
        chat.character(
            current
                .as_deref()
                .map(|key| self.store.chat(key))
                .unwrap_or_default(),
        );
        self.character = current;
        self.confirmation = None;
        self.close_editor();
        true
    }

    pub(super) fn dismiss_confirmation(&mut self) -> bool {
        self.confirmation.take().is_some()
    }

    pub(super) fn close_editor(&mut self) {
        self.editor = None;
    }

    pub(super) fn reset(&mut self, scope: Defaults) -> std::io::Result<()> {
        self.store.update(Edit::Defaults(scope))?;
        self.feedback.clear();
        Ok(())
    }

    fn apply(&mut self, edit: Edit<'_>) -> bool {
        match self.store.update(edit) {
            Ok(()) => {
                self.feedback.clear();
                true
            }
            Err(error) => {
                self.feedback = format!("Could not save Bottom screen settings. {error}");
                false
            }
        }
    }
}

fn character(fields: &Value) -> Option<String> {
    [&fields["player"], &fields["character"]["who"]]
        .into_iter()
        .find_map(|who| {
            let name = who["name"].as_str()?.trim();
            let realm = who["realm"].as_str()?.trim();
            (!name.is_empty() && !realm.is_empty())
                .then(|| format!("{name}-{realm}").case_fold().collect())
        })
}

impl Companion {
    pub(super) fn update_bottom(&mut self, event: Event) -> Task<Message> {
        let bottom = &mut self.settings.bottom;
        match event {
            Event::Setting(setting) if self.page == Page::Settings => {
                bottom.apply(Edit::Setting(setting));
            }
            Event::Layout(change) if self.page == Page::Settings => {
                let character = bottom.character.clone();
                bottom.apply(Edit::Layout(character.as_deref(), change));
            }
            Event::Layout(change) if let Some(editor) = &mut bottom.editor => {
                change.apply(&mut editor.draft);
                editor.lifted = None;
            }
            Event::CycleSize
                if let Some(editor) = &mut bottom.editor
                    && editor.widget() == Some(Widget::Quest) =>
            {
                let size = match editor.draft.docks(editor.scene).card_size {
                    CardSize::Small => CardSize::Medium,
                    CardSize::Medium => CardSize::Large,
                    CardSize::Large => CardSize::Small,
                };
                DockEdit::Size(size).apply(&mut editor.draft, editor.scene);
            }
            Event::TapQuest
                if (self.page == Page::Home || self.display == super::Display::Single)
                    && self.log.world.in_world =>
            {
                if self.display != super::Display::Single {
                    return self.visit(super::navigation::Destination::Quests(
                        crate::rooms::quests::Tab::Log,
                    ));
                }
                let scene = self.dashboard.scene();
                let character = bottom.character.clone();
                if bottom.layout().docks(scene).card_size != CardSize::Large {
                    bottom.apply(Edit::Tap(character.as_deref(), scene));
                }
            }
            Event::Dock(_, DockEdit::Place(dock))
                if dock.needs_party() && !self.dashboard.has_party() => {}
            Event::Dock(scene, change) if let Some(editor) = &mut bottom.editor => {
                change.apply(&mut editor.draft, scene);
                if matches!(
                    (change, editor.widget()),
                    (DockEdit::Place(Quest::Off), Some(Widget::Quest))
                        | (DockEdit::Bags(None), Some(Widget::Bags))
                ) {
                    editor.lifted = None;
                }
            }
            Event::Dock(scene, change) if self.page == Page::Settings => {
                let character = bottom.character.clone();
                bottom.apply(Edit::Dock(character.as_deref(), scene, change));
            }
            Event::EditHome | Event::Hold(_) if self.log.world.in_world => {
                let (origin, scene, lifted) = match (self.page, event) {
                    (Page::Home, Event::Hold(widget)) if self.dashboard.can_hold(widget) => (
                        super::EditorOrigin::Dashboard,
                        self.dashboard.scene(),
                        widget,
                    ),
                    (Page::HomeMenu, Event::EditHome) => {
                        (super::EditorOrigin::Dashboard, Scene::Rest, None)
                    }
                    (Page::Settings, Event::EditHome) => {
                        (super::EditorOrigin::Settings, Scene::Rest, None)
                    }
                    _ => return Task::none(),
                };
                let initial = bottom.layout();
                bottom.editor = Some(Editor {
                    initial,
                    draft: initial,
                    scene,
                    lifted: lifted.map(|widget| (widget, initial)),
                });
                return self.show(Page::EditHome(origin));
            }
            Event::Lift(widget) if let Some(editor) = &mut bottom.editor => {
                editor.lift(widget);
            }
            Event::Drop if let Some(editor) = &mut bottom.editor => {
                editor.lifted = None;
                return focus::set("edit-home-save");
            }
            Event::Move(direction)
                if let Some(editor) = &mut bottom.editor
                    && let Some(widget) = editor.widget() =>
            {
                editor.draft.move_widget(
                    editor.scene,
                    widget,
                    direction,
                    self.dashboard.has_party(),
                );
            }
            Event::Preview(scene) if let Some(editor) = &mut bottom.editor => {
                editor.scene = scene;
                editor.lifted = None;
            }
            Event::Save
                if let Page::EditHome(origin) = self.page
                    && let Some(editor) = &bottom.editor =>
            {
                let character = bottom.character.clone();
                if editor.initial == editor.draft
                    || bottom.apply(Edit::Draft(
                        character.as_deref(),
                        editor.initial,
                        editor.draft,
                    ))
                {
                    return self.show(origin.return_page());
                }
            }
            Event::Cancel if let Page::EditHome(origin) = self.page => {
                return self.show(origin.return_page());
            }
            Event::Confirm(action) => {
                bottom.confirmation = Some(action);
                return focus::set("home-reset-cancel");
            }
            Event::Apply
                if let Some(action) = bottom.confirmation.take()
                    && let Some(character) = bottom.character.clone() =>
            {
                bottom.apply(match action {
                    HomeAction::Classic => Edit::Classic(&character),
                    HomeAction::Share => Edit::Share(&character),
                });
                return focus::set("home-reset");
            }
            Event::Dismiss => {
                bottom.dismiss_confirmation();
                return focus::set("home-reset");
            }
            _ => {}
        }
        Task::none()
    }

    pub(super) fn edit_pad(&mut self, press: PadPress) -> Option<Task<Message>> {
        let editor = self.settings.bottom.editor.as_mut()?;
        let (_, before) = editor.lifted?;
        let event = match press {
            PadPress::Navigate(PadButton::Back) => {
                editor.draft = before;
                Event::Drop
            }
            PadPress::Navigate(PadButton::Accept) => Event::Drop,
            PadPress::Navigate(button) => Event::Move(Direction::try_from(button).ok()?),
            PadPress::FaceTop => Event::CycleSize,
            _ => return None,
        };
        Some(self.update_bottom(event))
    }

    pub(super) fn bottom_settings(&self) -> Column<'_, Message> {
        let bottom = &self.settings.bottom;
        let art = &self.button_art;
        let prefs = bottom.preferences();
        let layout = bottom.layout();
        let global = |value| Event::Setting(value).into();
        let local = |value| Event::Layout(value).into();
        let reset = if let Some(action) = bottom.confirmation {
            column![
                settings::note(action.prompt()),
                row![
                    settings::named_control(
                        art,
                        "Cancel",
                        Event::Dismiss.into(),
                        Some("home-reset-cancel")
                    ),
                    settings::control(art, "Apply", Event::Apply.into()),
                ]
                .spacing(6),
            ]
        } else {
            column![
                action_button(
                    art,
                    "Reset Home to Classic",
                    bottom
                        .character
                        .as_ref()
                        .map(|_| Event::Confirm(HomeAction::Classic)),
                    Some("home-reset")
                ),
                action_button(
                    art,
                    "Use this Home for all characters",
                    bottom
                        .character
                        .as_ref()
                        .map(|_| Event::Confirm(HomeAction::Share)),
                    None
                ),
            ]
            .spacing(6)
        };
        let clock = column![
            toggle("Hearthstone", prefs.hearthstone, |value| global(
                Setting::Hearthstone(value)
            )),
            toggle("Class teleport", prefs.teleport, |value| global(
                Setting::Teleport(value)
            )),
            toggle("Gold", prefs.gold, |value| global(Setting::Gold(value))),
            toggle("Free bag slots", prefs.bags, |value| global(Setting::Bags(
                value
            ))),
            toggle("Ammo", prefs.ammo, |value| global(Setting::Ammo(value))),
            toggle("Pet happiness", prefs.pet, |value| global(Setting::Pet(
                value
            ))),
        ];
        use settings::{Card, Picture, card_row, section};
        let open = self.settings.open_card;
        let docks = layout.docks(Scene::Rest);
        let enabled = |value| if value { "On" } else { "Off" };
        let edit_home = if self.log.world.in_world {
            Card::link(
                Picture::Home,
                "Edit Home",
                "Open",
                Event::EditHome.into(),
                "edit-home",
            )
        } else {
            Card::new(
                Picture::Home,
                "Edit Home",
                "Unavailable",
                column![settings::note(
                    "Enter the world to preview your Home layout."
                ),],
            )
        };
        column![
            section("Home"),
            card_row(
                open,
                5,
                [
                    edit_home,
                    Card::new(
                        Picture::Swing,
                        "Swing timer",
                        enabled(prefs.swing_timer),
                        column![toggle("Swing timer", prefs.swing_timer, |value| global(
                            Setting::Swing(value)
                        ))]
                    ),
                    Card::new(Picture::Clock, "Clock band", "", clock),
                    Card::new(
                        Picture::Xp,
                        "XP bar",
                        if layout.xp_bar { "Show" } else { "Hide" },
                        column![choice(
                            "XP bar",
                            layout.xp_bar,
                            [("Show", true), ("Hide", false)],
                            |value| { local(LayoutChange::Xp(value)) }
                        )]
                    ),
                ]
            ),
            card_row(
                open,
                5,
                [
                    Card::new(
                        Picture::Quest(docks),
                        "Focused quest",
                        docks.quest.label(),
                        quest_controls(docks, Scene::Rest, self.dashboard.has_party(), art),
                    )
                    .wide(),
                    Card::new(
                        Picture::Bags,
                        "Bags widget",
                        match docks.bag_dock {
                            None => "Off",
                            Some(Pane::Chat) => "Chat foot",
                            Some(Pane::Map) => "Map foot",
                        },
                        bag_controls(docks, Scene::Rest),
                    ),
                    Card::new(
                        Picture::ResetHome,
                        "Reset Home",
                        "",
                        reset.push_maybe(bottom.character.is_none().then(|| settings::note(
                            "Available when the character and realm are known."
                        )))
                    )
                ]
            ),
            section("Map"),
            card_row(
                open,
                5,
                [Card::new(
                    Picture::Map,
                    "Minimap zoom",
                    format!("{} yd", prefs.outdoors.yards()),
                    column![
                        stepper(
                            art,
                            "Minimap zoom outdoors",
                            prefs.outdoors,
                            Setting::Outdoors
                        ),
                        stepper(art, "Minimap zoom indoors", prefs.indoors, Setting::Indoors),
                    ]
                )]
            ),
        ]
        .push_maybe((!bottom.feedback.is_empty()).then(|| settings::note(&bottom.feedback)))
    }

    fn move_controls(&self, editor: &Editor) -> Element<'static, Message> {
        let Some(widget) = editor.widget() else {
            return settings::note(tr("Select a widget in the preview to move it.")).into();
        };
        let action = |label, direction| {
            settings::control(&self.button_art, label, Event::Move(direction).into())
        };
        let arrows = row![
            action("Left", Direction::Left),
            action("Right", Direction::Right)
        ]
        .spacing(6);
        let arrows = if matches!(widget, Widget::Chat | Widget::Map | Widget::Bags) {
            arrows
        } else {
            arrows
                .push(action("Up", Direction::Up))
                .push(action("Down", Direction::Down))
        };
        column![
            row![
                skin::heading(tr(widget.label()), 21).width(Fill),
                settings::control(&self.button_art, "Drop", Event::Drop.into()),
            ]
            .align_y(iced::Alignment::Center),
            arrows,
        ]
        .spacing(4)
        .into()
    }

    pub(super) fn edit_home_view(&self, scale: f32) -> Element<'_, Message> {
        let Some(editor) = &self.settings.bottom.editor else {
            return self.settings_view();
        };
        let draft = editor.draft;
        let local = |value| Event::Layout(value).into();
        let docks = draft.docks(editor.scene);
        let mut layouts = column![
            bag_controls(docks, editor.scene),
            quest_controls(
                docks,
                editor.scene,
                self.dashboard.has_party(),
                &self.button_art
            ),
            choice("Idle wings", draft.rest, Rest::OPTIONS, |value| local(
                LayoutChange::Rest(value)
            )),
            choice("Combat layout", draft.combat, Combat::OPTIONS, |value| {
                local(LayoutChange::Combat(value))
            }),
            choice(
                "Party growth",
                draft.party_grow,
                PartyGrow::OPTIONS,
                |value| local(LayoutChange::PartyGrow(value))
            ),
        ]
        .spacing(7);
        if draft.combat == Combat::Top {
            layouts = layouts.push(choice(
                "Cast bar in fights",
                draft.cast_top,
                [("Bottom screen", false), ("Top screen", true)],
                |value| local(LayoutChange::CastTop(value)),
            ));
        }
        layouts = layouts.push(if draft.party_grow == PartyGrow::Off {
            column![settings::note("Party size in fights · Same size")]
        } else {
            choice(
                "Party size in fights",
                draft.party_size,
                PartySize::OPTIONS,
                |value| local(LayoutChange::PartySize(value)),
            )
        });
        layouts = layouts
            .push(choice(
                "Cast belt placement",
                draft.belt,
                Belt::OPTIONS,
                |value| local(LayoutChange::Belt(value)),
            ))
            .push_maybe(
                matches!(draft.belt, Belt::Chat | Belt::Map | Belt::Across).then(|| {
                    choice("Cast belt edge", draft.belt_edge, Edge::OPTIONS, |value| {
                        local(LayoutChange::Edge(value))
                    })
                }),
            )
            .push_maybe((draft.belt != Belt::Off).then(|| {
                toggle("Show cast belt in combat", draft.belt_combat, |value| {
                    local(LayoutChange::BeltCombat(value))
                })
            }))
            .push(choice(
                "XP bar",
                draft.xp_bar,
                [("Show", true), ("Hide", false)],
                |value| local(LayoutChange::Xp(value)),
            ));
        let preview_height = 1080.0 - Navigation::BAR;
        let preview_scale = scale
            .min((self.viewport.width - 320.0) / 1240.0)
            .min((self.viewport.height - 166.0) / preview_height)
            .max(0.01);
        let prefs = self.settings.bottom.preferences();
        let preview = column![self.dashboard.view(
            &self.dashboard_map,
            &self.rooms.chat,
            preview_scale,
            self.controller.display(),
            draft,
            prefs,
            &self.log.world.fields,
            None,
            None,
            DashboardMode::Preview {
                scene: editor.scene,
                lifted: editor.widget()
            }
        ),]
        .push_maybe(draft.xp_bar.then(|| {
            self.dashboard
                .dock_track(Navigation::TRACK * preview_scale, false)
        }))
        .width(Fill)
        .height(preview_height * preview_scale);
        let controls = container(self.move_controls(editor))
            .width(Fill)
            .padding(12)
            .style(skin::panel);
        let context = if self.settings.bottom.character.is_some() {
            "Current character’s layout"
        } else {
            "Default Home layout"
        };
        container(
            column![
                row![
                    skin::heading(tr("Edit Home"), 26).width(Fill),
                    settings::named_control(
                        &self.button_art,
                        "Cancel",
                        Event::Cancel.into(),
                        Some("edit-home-cancel")
                    ),
                    settings::named_control(
                        &self.button_art,
                        "Save",
                        Event::Save.into(),
                        Some("edit-home-save")
                    ),
                ]
                .spacing(8),
                row![
                    container(
                        column![
                            settings::note(tr(context)),
                            choice(
                                "Preview",
                                editor.scene,
                                [
                                    ("Rest", Scene::Rest),
                                    ("In combat", Scene::Combat),
                                    ("Party fight", Scene::Party)
                                ],
                                |value| Event::Preview(value).into()
                            ),
                            scrollable(layouts.padding(iced::Padding::default().right(14)))
                                .height(Fill),
                        ]
                        .spacing(8)
                    )
                    .width(296)
                    .padding(8)
                    .style(skin::panel),
                    column![preview, controls].spacing(12).width(Fill),
                ]
                .spacing(8)
                .height(Fill),
            ]
            .spacing(8)
            .push_maybe(
                (!self.settings.bottom.feedback.is_empty())
                    .then(|| settings::note(&self.settings.bottom.feedback)),
            ),
        )
        .padding(8)
        .width(Fill)
        .height(Fill)
        .into()
    }
}

fn bag_controls(docks: Docks, scene: Scene) -> Column<'static, Message> {
    choice(
        "Bags widget",
        docks.bag_dock,
        [
            ("Off", None),
            ("Chat foot", Some(Pane::Chat)),
            ("Map foot", Some(Pane::Map)),
        ],
        |pane| Event::Dock(scene, DockEdit::Bags(pane)).into(),
    )
}

fn quest_controls(
    docks: Docks,
    scene: Scene,
    party: bool,
    art: &skin::ButtonArt,
) -> Column<'static, Message> {
    let choices: Vec<_> = Quest::OPTIONS
        .into_iter()
        .map(|(_, q)| q)
        .filter(|q| party || !q.needs_party() || *q == docks.quest)
        .collect();
    let index = choices.iter().position(|&q| q == docks.quest).unwrap();
    let step = |label, index: usize| {
        settings::control(
            art,
            label,
            Event::Dock(scene, DockEdit::Place(choices[index % choices.len()])).into(),
        )
    };
    column![
        text(tr("Focused quest")).size(15),
        row![
            step("−", index + choices.len() - 1),
            text(tr(docks.quest.label())).width(Fill).center(),
            step("+", index + 1),
        ]
        .align_y(iced::Alignment::Center)
        .spacing(6),
        choice("Card size", docks.card_size, CardSize::OPTIONS, |size| {
            Event::Dock(scene, DockEdit::Size(size)).into()
        }),
    ]
    .spacing(4)
}

fn action_button(
    art: &skin::ButtonArt,
    label: &'static str,
    event: Option<Event>,
    id: Option<&'static str>,
) -> Element<'static, Message> {
    match event {
        Some(event) => settings::named_control(art, label, event.into(), id),
        None => art
            .button(text(label).size(15), [6, 9], |theme, status| {
                skin::button_style(theme, skin::Button::Bronze, status)
            })
            .into(),
    }
}

fn choice<T: Copy + Eq, const N: usize>(
    label: &'static str,
    selected: T,
    options: [(&'static str, T); N],
    message: impl Fn(T) -> Message,
) -> Column<'static, Message> {
    column![
        text(tr(label)).size(15),
        settings::choices(options.map(|(label, value)| (label, selected == value, message(value)))),
    ]
    .spacing(4)
}

fn toggle(
    label: &'static str,
    enabled: bool,
    message: impl Fn(bool) -> Message,
) -> Column<'static, Message> {
    choice(label, enabled, [("On", true), ("Off", false)], message)
}

fn stepper(
    art: &skin::ButtonArt,
    label: &'static str,
    zoom: MinimapZoom,
    setting: fn(MinimapZoom) -> Setting,
) -> Column<'static, Message> {
    let step = |offset| zoom.step(offset).map(|zoom| Event::Setting(setting(zoom)));
    let buttons = Row::new()
        .push(action_button(art, "−", step(-1), None))
        .push(text(format!("{} yd", zoom.yards())).width(Fill).center())
        .push(action_button(art, "+", step(1), None))
        .align_y(iced::Alignment::Center)
        .spacing(8);
    column![text(label).size(15), buttons].spacing(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tapping_the_home_objective_opens_quests_without_changing_legacy_layouts() {
        use crate::companion::{Display, REFERENCE_LAYOUT_SIZE, navigation::Destination};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bottom-screen.json");
        let profile = r#"{"default_home":{"bag_dock":"Map","chat_side":"Left","quest":"On map","rest":"Thin row","combat_docks":{"quest":"Above chat"},"party_docks":{"quest":"Under party"}}}"#;
        std::fs::write(&file, profile).unwrap();
        let mut settings = settings::State::new();
        settings.bottom = State::new(&dir.path().join("companion-settings.json"));
        let (mut app, _) = Companion::new(
            dir.path().into(),
            Display::Windowed,
            Display::Windowed,
            dir.path().into(),
            false,
            None,
            REFERENCE_LAYOUT_SIZE,
            settings,
        );
        app.log.world.in_world = true;
        app.log.world.fields = serde_json::json!({
            "quests": {"focus":23,"list":[{"id":23,"title":"Delivery","watch":1}]}
        });
        app.dashboard.update(
            &app.log.world.fields,
            &app.log.world.docs,
            std::time::Instant::now(),
        );
        let _ = app.update(Event::TapQuest.into());
        assert_eq!(
            app.destination(),
            Destination::Quests(crate::rooms::quests::Tab::Log)
        );
        assert_eq!(std::fs::read_to_string(file).unwrap(), profile);
    }

    #[test]
    fn idle_wing_choices_keep_the_saved_layout_names() {
        for (rest, stored) in [(Rest::Thin, "Thin row"), (Rest::Diamonds, "Diamonds")] {
            assert_eq!(serde_json::to_value(rest).unwrap(), stored);
            assert_eq!(
                Layout::decode(Layout::default(), Some(&serde_json::json!({"rest":stored}))).rest,
                rest
            );
        }
    }

    #[test]
    fn party_growth_tracks_group_mode_and_combat_size_without_losing_the_size() {
        let mut layout = Layout::default();
        assert_eq!(layout.party_height(false, true), 64.0);
        assert_eq!(layout.party_height(true, false), 56.0);
        assert_eq!(layout.party_height(true, true), 88.0);
        LayoutChange::PartyGrow(PartyGrow::Off).apply(&mut layout);
        assert_eq!(layout.party_height(true, true), 64.0);
        LayoutChange::PartyGrow(PartyGrow::Fights).apply(&mut layout);
        assert_eq!(layout.party_size, PartySize::Grow);
        assert_eq!(layout.party_height(true, true), 88.0);
        LayoutChange::PartySize(PartySize::SameSize).apply(&mut layout);
        assert_eq!(layout.party_height(true, true), 64.0);
        LayoutChange::PartyGrow(PartyGrow::Party).apply(&mut layout);
        assert_eq!(layout.party_height(false, true), 88.0);
        assert_eq!(layout.party_height(true, true), 88.0);
    }
}
