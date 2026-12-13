use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::keyboard::key::Named;
use iced::widget::{Column, column, text};
use iced::{Color, Task};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{Companion, Message, settings};
use crate::launch::Settings;
use crate::localization::tr_format;
use crate::skin::ButtonArt;

mod glyph;
pub(crate) use glyph::ButtonGlyph;
pub(crate) mod skills;
pub(super) mod wheel;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Location {
    #[default]
    Auto,
    Nintendo,
    Xbox,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Glyphs {
    #[default]
    Auto,
    Nintendo,
    Xbox,
    PlayStation,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum HoldTime {
    Short,
    #[default]
    Normal,
    Long,
}

impl HoldTime {
    fn duration(self) -> Duration {
        Duration::from_millis(match self {
            Self::Short => 200,
            Self::Normal => 400,
            Self::Long => 600,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Open {
    #[default]
    Tap,
    Hold,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Pick {
    #[default]
    Accept,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Pause,
    Item,
    Spell,
    Left,
    Right,
}

impl Kind {
    pub(super) fn from_key(key: Named) -> Option<Self> {
        match key {
            Named::F6 => Some(Self::Pause),
            Named::F7 => Some(Self::Item),
            Named::F8 => Some(Self::Spell),
            Named::F9 => Some(Self::Left),
            Named::F10 => Some(Self::Right),
            _ => None,
        }
    }

    pub(super) fn is_class(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Pause => "Pause menu",
            Self::Item => "Item wheel",
            Self::Spell => "Spell wheel",
            Self::Left => "Left class radial",
            Self::Right => "Right class radial",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Change {
    Location(Location),
    Glyphs(Glyphs),
    Hold(HoldTime),
    CooldownNumbers(bool),
    Open(Kind, Option<Open>),
    Pick(Kind, Option<Pick>),
    Defaults,
}

#[derive(Clone, Copy)]
pub(super) struct Rules {
    pub(super) open: Open,
    pub(super) pick: Pick,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Preferences {
    #[serde(deserialize_with = "legacy_choice")]
    location: Option<Location>,
    #[serde(deserialize_with = "legacy_choice")]
    glyphs: Option<Glyphs>,
    #[serde(deserialize_with = "legacy_choice")]
    hold: Option<HoldTime>,
    #[serde(deserialize_with = "legacy_choice")]
    cooldown_numbers: Option<bool>,
    #[serde(deserialize_with = "legacy_choice")]
    pause_open: Option<Open>,
    #[serde(deserialize_with = "legacy_choice")]
    pause_pick: Option<Pick>,
    #[serde(deserialize_with = "legacy_choice")]
    item_open: Option<Open>,
    #[serde(deserialize_with = "legacy_choice")]
    item_pick: Option<Pick>,
    #[serde(deserialize_with = "legacy_choice")]
    spell_open: Option<Open>,
    #[serde(deserialize_with = "legacy_choice")]
    spell_pick: Option<Pick>,
    #[serde(deserialize_with = "legacy_choice")]
    left_open: Option<Open>,
    #[serde(deserialize_with = "legacy_choice")]
    left_pick: Option<Pick>,
    #[serde(deserialize_with = "legacy_choice")]
    right_open: Option<Open>,
    #[serde(deserialize_with = "legacy_choice")]
    right_pick: Option<Pick>,
}

fn legacy_choice<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    Ok(serde_json::from_value(Value::deserialize(deserializer)?).ok())
}

impl Preferences {
    fn path() -> PathBuf {
        Settings::config_dir().join("controller.json")
    }

    fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    fn update(path: &Path, change: Change) -> io::Result<Self> {
        let directory = path.parent().expect("controller path has a directory");
        fs::create_dir_all(directory)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut prefs = Self::read(path)?;
        match change {
            Change::Location(choice) => {
                prefs.location = (choice != Location::Auto).then_some(choice)
            }
            Change::Glyphs(choice) => prefs.glyphs = (choice != Glyphs::Auto).then_some(choice),
            Change::Hold(choice) => prefs.hold = (choice != HoldTime::Normal).then_some(choice),
            Change::CooldownNumbers(on) => prefs.cooldown_numbers = on.then_some(true),
            Change::Open(kind, choice) => match kind {
                Kind::Pause => prefs.pause_open = choice,
                Kind::Item => prefs.item_open = choice,
                Kind::Spell => prefs.spell_open = choice,
                Kind::Left => prefs.left_open = choice,
                Kind::Right => prefs.right_open = choice,
            },
            Change::Pick(kind, choice) => match kind {
                Kind::Pause => prefs.pause_pick = choice,
                Kind::Item => prefs.item_pick = choice,
                Kind::Spell => prefs.spell_pick = choice,
                Kind::Left => prefs.left_pick = choice,
                Kind::Right => prefs.right_pick = choice,
            },
            Change::Defaults => prefs = Self::default(),
        }
        // GTK reads the same sparse, flat file. Missing and inherited choices stay absent.
        let mut doc = serde_json::to_value(&prefs)?;
        doc.as_object_mut()
            .expect("controller preferences are an object")
            .retain(|_, value| !value.is_null());
        if doc.as_object().is_some_and(|settings| settings.is_empty()) {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        } else {
            let mut file = tempfile::NamedTempFile::new_in(directory)?;
            serde_json::to_writer_pretty(&mut file, &doc)?;
            file.write_all(b"\n")?;
            file.as_file().sync_all()?;
            file.persist(path)?;
        }
        Ok(prefs)
    }

    fn rules(&self, kind: Kind) -> Rules {
        let (open, pick) = match kind {
            Kind::Pause => (self.pause_open, self.pause_pick),
            Kind::Item => (self.item_open, self.item_pick),
            Kind::Spell => (
                self.spell_open.or(self.item_open),
                self.spell_pick.or(self.item_pick),
            ),
            Kind::Left => (self.left_open, self.left_pick),
            Kind::Right => (self.right_open, self.right_pick),
        };
        let (default_open, default_pick) = match kind {
            Kind::Pause => (Open::Tap, Pick::Release),
            Kind::Item | Kind::Spell => (Open::Tap, Pick::Accept),
            Kind::Left | Kind::Right => (Open::Hold, Pick::Release),
        };
        Rules {
            open: open.unwrap_or(default_open),
            pick: pick.unwrap_or(default_pick),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Display {
    nintendo: bool,
    steam_swapped: bool,
    pub(crate) glyphs: Glyphs,
    pub(crate) hold: Duration,
    pub(crate) cooldown_numbers: bool,
}

fn face_index(index: usize, swap: bool) -> usize {
    if swap && (4..8).contains(&index) {
        index ^ 1
    } else {
        index
    }
}

impl Display {
    pub(crate) fn for_launcher() -> Self {
        State::new().launcher_display()
    }

    pub(crate) fn at_position(self, index: usize) -> usize {
        face_index(index, self.steam_swapped)
    }

    pub(crate) fn artwork_at(self, index: usize) -> usize {
        face_index(index, self.nintendo)
    }

    pub(crate) fn badge_at(self, index: usize) -> Option<Badge> {
        Face::for_slot(self.artwork_at(index)).map(|face| self.glyphs.badge(face))
    }

    pub(crate) fn position_of(self, slot: usize) -> usize {
        self.at_position(slot)
    }

    pub(crate) fn command_badge(self, face: Face) -> Badge {
        let position = self.position_of(4 + face as usize);
        self.badge_at(position).expect("face position has a badge")
    }

    pub(crate) fn command_label(self, face: Face, caption: &str) -> String {
        tr_format(caption, &[("button", &self.command_badge(face).symbol)])
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Face {
    X,
    Y,
    B,
    A,
}

impl Face {
    fn for_slot(slot: usize) -> Option<Self> {
        slot.checked_sub(4)
            .and_then(|index| [Self::X, Self::Y, Self::B, Self::A].get(index).copied())
    }

    pub(crate) fn for_key(key: &str) -> Option<Self> {
        match key {
            "PAD1" => Some(Self::A),
            "PAD2" => Some(Self::B),
            "PAD3" => Some(Self::X),
            "PAD4" => Some(Self::Y),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Badge {
    pub(crate) symbol: &'static str,
    pub(crate) name: &'static str,
    pub(crate) art: &'static str,
    pub(crate) ink: Color,
}

impl Glyphs {
    /// Add-on padGlyphs code from upstream 28a7b41c. Automatic stays unset so the add-on follows layout.
    pub(crate) fn addon_code(self) -> Option<u32> {
        match self {
            Self::Auto => None,
            Self::Nintendo => Some(0),
            Self::Xbox => Some(1),
            Self::PlayStation => Some(2),
        }
    }

    pub(crate) fn badge(self, face: Face) -> Badge {
        let (letter, shape, name) = match face {
            Face::X => ("X", "□", "Square"),
            Face::Y => ("Y", "△", "Triangle"),
            Face::B => ("B", "○", "Circle"),
            Face::A => ("A", "×", "Cross"),
        };
        let index = face as usize;
        match self {
            Self::Auto | Self::Nintendo => Badge {
                symbol: letter,
                name: letter,
                art: ["pad_rev_x", "pad_rev_y", "pad_rev_b", "pad_rev_a"][index],
                ink: Color::from_rgb8(232, 220, 192),
            },
            Self::Xbox => Badge {
                symbol: letter,
                name: letter,
                art: ["pad_ltr_x", "pad_ltr_y", "pad_ltr_b", "pad_ltr_a"][index],
                ink: [
                    Color::from_rgb8(147, 201, 255),
                    Color::from_rgb8(255, 226, 138),
                    Color::from_rgb8(255, 146, 144),
                    Color::from_rgb8(156, 223, 130),
                ][index],
            },
            Self::PlayStation => Badge {
                symbol: shape,
                name,
                art: [
                    "pad_shp_square",
                    "pad_shp_triangle",
                    "pad_shp_circle",
                    "pad_shp_cross",
                ][index],
                ink: [
                    Color::from_rgb8(239, 171, 232),
                    Color::from_rgb8(164, 223, 203),
                    Color::from_rgb8(255, 158, 165),
                    Color::from_rgb8(165, 186, 255),
                ][index],
            },
        }
    }

    pub(crate) fn shoulders(self) -> ([&'static str; 2], [&'static str; 2]) {
        match self {
            Self::Auto | Self::Nintendo => (["L", "R"], ["ZL", "ZR"]),
            Self::Xbox => (["LB", "RB"], ["LT", "RT"]),
            Self::PlayStation => (["L1", "R1"], ["L2", "R2"]),
        }
    }
}

pub(super) struct State {
    path: PathBuf,
    prefs: Preferences,
    steam_swap: Option<bool>,
    thor: bool,
}

impl State {
    pub(super) fn new() -> Self {
        let path = Preferences::path();
        let prefs = Preferences::read(&path).unwrap_or_default();
        Self {
            path,
            prefs,
            steam_swap: crate::platform::steam_face_swap(),
            thor: fs::read("/sys/firmware/devicetree/base/compatible")
                .is_ok_and(|ids| ids.split(|&b| b == 0).any(|id| id == b"ayn,thor")),
        }
    }

    pub(super) fn display(&self) -> Display {
        self.display_with_default(true)
    }

    fn launcher_display(&self) -> Display {
        // Launcher navigation already uses positional buttons from native input.
        Display {
            steam_swapped: false,
            ..self.display_with_default(false)
        }
    }

    fn display_with_default(&self, nintendo_default: bool) -> Display {
        Display {
            nintendo: match self.prefs.location.unwrap_or_default() {
                Location::Auto => self.thor || self.steam_swap.unwrap_or(nintendo_default),
                Location::Nintendo => true,
                Location::Xbox => false,
            },
            steam_swapped: self.steam_swap == Some(true),
            glyphs: self.prefs.glyphs.unwrap_or_default(),
            hold: self.prefs.hold.unwrap_or_default().duration(),
            cooldown_numbers: self.prefs.cooldown_numbers.unwrap_or_default(),
        }
    }

    pub(super) fn rules(&self, kind: Kind) -> Rules {
        self.prefs.rules(kind)
    }

    pub(super) fn view(
        &self,
        art: &ButtonArt,
        open: Option<settings::Picture>,
    ) -> Column<'static, Message> {
        use settings::{Card, Picture, card_row, control, note, section};

        let prefs = &self.prefs;
        let location = prefs.location.unwrap_or_default();
        let glyphs = prefs.glyphs.unwrap_or_default();
        let hold = prefs.hold.unwrap_or_default();
        let numbers = prefs.cooldown_numbers.unwrap_or_default();
        let accept = self.display().command_badge(Face::A).symbol;
        let locations = [
            ("Automatic", Location::Auto),
            ("Nintendo", Location::Nintendo),
            ("Xbox", Location::Xbox),
        ];
        let glyph_sets = [
            ("Automatic", Glyphs::Auto),
            ("Nintendo", Glyphs::Nintendo),
            ("Xbox", Glyphs::Xbox),
            ("PlayStation", Glyphs::PlayStation),
        ];
        let hold_times = [
            ("Short", HoldTime::Short),
            ("Normal", HoldTime::Normal),
            ("Long", HoldTime::Long),
        ];
        column![
            section("Buttons"),
            card_row(
                open,
                5,
                [
                    Card::new(
                        Picture::Buttons,
                        "ABXY location",
                        selected(location, locations),
                        column![
                            choices(location, locations, Change::Location),
                            note("These options apply to the companion preview.")
                        ]
                    ),
                    Card::new(
                        Picture::Glyphs,
                        "Button glyphs",
                        selected(glyphs, glyph_sets),
                        column![
                            choices(glyphs, glyph_sets, Change::Glyphs),
                            note("These options apply to the companion preview.")
                        ]
                    ),
                    Card::new(
                        Picture::SmartY,
                        "Smart Y",
                        "Unavailable",
                        column![note(
                            "Smart Y requires the game’s priority list and controller router."
                        )]
                    )
                    .wide(),
                    Card::new(
                        Picture::Hold,
                        "Hold time",
                        selected(hold, hold_times),
                        column![
                            choices(hold, hold_times, Change::Hold),
                            note("These options apply to the companion preview.")
                        ]
                    ),
                    Card::new(
                        Picture::Clock,
                        "Cooldown numbers",
                        if numbers { "On" } else { "Off" },
                        column![
                            choices(
                                numbers,
                                [("Off", false), ("On", true)],
                                Change::CooldownNumbers
                            ),
                            note("Show time left on controller and tap-to-cast buttons.")
                        ]
                    ),
                ]
            ),
            section("Wheels"),
            card_row(
                open,
                5,
                [
                    wheel_card(Kind::Pause, "Pause menu · F6", prefs, accept),
                    wheel_card(Kind::Item, "Item wheel · F7", prefs, accept),
                    wheel_card(Kind::Spell, "Spell wheel · F8", prefs, accept),
                    wheel_card(Kind::Left, "Left class radial · F9", prefs, accept),
                    wheel_card(Kind::Right, "Right class radial · F10", prefs, accept),
                ]
            ),
            note("Item, spell, and class radial picks show details from WoW."),
            control(
                art,
                "Restore controller defaults",
                Message::Settings(settings::Event::Controller(Change::Defaults))
            ),
        ]
    }
}

impl Companion {
    pub(super) fn update_controller(&mut self, change: Change) -> Task<Message> {
        match Preferences::update(&self.controller.path, change) {
            Ok(prefs) => {
                self.controller.prefs = prefs;
                self.pause
                    .set_display(&self.assets, self.controller.display());
                self.settings.feedback.clear();
            }
            Err(error) => {
                self.settings.feedback = format!("Could not save controller settings. {error}");
            }
        }
        Task::none()
    }
}

fn choices<T: Copy + PartialEq, const N: usize>(
    active: T,
    choices: [(&'static str, T); N],
    change: impl Fn(T) -> Change,
) -> iced::widget::Row<'static, Message> {
    settings::choices(choices.map(|(label, value)| {
        (
            label,
            active == value,
            Message::Settings(settings::Event::Controller(change(value))),
        )
    }))
}

fn selected<T: PartialEq, const N: usize>(
    value: T,
    options: [(&'static str, T); N],
) -> &'static str {
    options
        .into_iter()
        .find(|(_, option)| *option == value)
        .map_or("", |(label, _)| label)
}

fn wheel_card(
    kind: Kind,
    title: &'static str,
    prefs: &Preferences,
    accept: &'static str,
) -> settings::Card<'static> {
    let rules = prefs.rules(kind);
    let open_options = [("Tap", Some(Open::Tap)), ("Hold", Some(Open::Hold))];
    let pick_options = [
        (accept, Some(Pick::Accept)),
        ("Release", Some(Pick::Release)),
    ];
    let change_open = |choice| Change::Open(kind, choice);
    let change_pick = |choice| Change::Pick(kind, choice);
    let (open, pick) = if kind == Kind::Spell {
        (
            choices(
                prefs.spell_open,
                [("Follow item", None), open_options[0], open_options[1]],
                change_open,
            ),
            choices(
                prefs.spell_pick,
                [("Follow item", None), pick_options[0], pick_options[1]],
                change_pick,
            ),
        )
    } else {
        (
            choices(Some(rules.open), open_options, change_open),
            choices(Some(rules.pick), pick_options, change_pick),
        )
    };
    let open_label = selected(Some(rules.open), open_options);
    let pick_label = selected(Some(rules.pick), pick_options);
    settings::Card::new(
        settings::Picture::Wheel(kind),
        title,
        format!(
            "{} · {}",
            crate::localization::tr(open_label),
            crate::localization::tr(pick_label)
        ),
        column![text("Open").size(15), open, text("Pick").size(15), pick,].push_maybe(
            (kind == Kind::Pause).then(|| {
                settings::note("Start over game windows requires the game controller router.")
            }),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::companion::{Display as CompanionDisplay, Page, REFERENCE_LAYOUT_SIZE, TALENTS};
    use crate::input_controls::{PadEvent, PadPress, Sector};
    use crate::platform::PadButton;
    use iced::keyboard::Modifiers;

    fn in_world_companion(profile: &Path) -> Companion {
        let (mut app, _) = Companion::new(
            profile.join("_retail_"),
            CompanionDisplay::GamingMode,
            CompanionDisplay::GamingMode,
            profile.join("assets"),
            false,
            None,
            REFERENCE_LAYOUT_SIZE,
            settings::State::new(None),
        );
        let path = profile.join("controller.json");
        app.controller.prefs = Preferences::read(&path).unwrap();
        app.controller.path = path;
        app.log.world.in_world = true;
        app
    }

    fn relayed_pause_companion(profile: &Path) -> Companion {
        let mut app = in_world_companion(profile);
        let _ = app.handle_pad(PadEvent::Acquired);
        let _ = app.handle_pad(PadEvent::OpenerUp);
        assert_eq!(app.page, Page::HomeMenu);
        app
    }

    #[test]
    fn nintendo_letters_keep_jump_south_and_back_east() {
        let mut state = State {
            path: PathBuf::new(),
            prefs: Preferences::default(),
            steam_swap: Some(false),
            thor: true,
        };
        let letters =
            |display: Display| [4, 5, 6, 7].map(|index| display.badge_at(index).unwrap().symbol);
        let display = state.display();
        assert_eq!(
            display.position_of(7),
            7,
            "Jump belongs on the south button"
        );
        assert_eq!(display.position_of(6), 6, "Back belongs on the east button");
        assert_eq!(letters(display), ["Y", "X", "A", "B"]);
        state.prefs.location = Some(Location::Xbox);
        assert_eq!(letters(state.display()), ["X", "Y", "B", "A"]);
        state.prefs.location = None;
        state.thor = false;
        assert_eq!(letters(state.display()), ["X", "Y", "B", "A"]);
        state.prefs.location = Some(Location::Nintendo);
        assert_eq!(state.display().at_position(7), 7);
        assert_eq!(letters(state.display()), ["Y", "X", "A", "B"]);
        state.steam_swap = Some(true);
        assert_eq!(state.display().at_position(7), 6);
        assert_eq!(letters(state.display()), ["Y", "X", "A", "B"]);
    }

    #[test]
    fn start_ring_back_prompt_matches_the_physical_spell_wing() {
        let profile = tempfile::tempdir().unwrap();
        fs::write(
            profile.path().join("controller.json"),
            r#"{"glyphs":"nintendo"}"#,
        )
        .unwrap();
        let mut app = in_world_companion(profile.path());
        app.controller.thor = true;

        for (steam_swap, position, glyphs, symbol) in [
            (Some(false), 6, Glyphs::Nintendo, "A"),
            (Some(true), 7, Glyphs::Nintendo, "B"),
            (Some(false), 6, Glyphs::PlayStation, "×"),
        ] {
            app.controller.steam_swap = steam_swap;
            let _ = app.update_controller(Change::Glyphs(glyphs));
            let wing = app.controller.display().badge_at(position).unwrap();
            assert_eq!(wing.symbol, symbol);
            assert_eq!(app.pause.back_badge().0.symbol, wing.symbol);
        }
    }

    #[test]
    fn face_prompts_apply_steam_swap_only_to_game_commands() {
        let mut state = State {
            path: PathBuf::new(),
            prefs: Preferences::default(),
            steam_swap: None,
            thor: false,
        };
        let symbols = |display: Display| {
            [Face::A, Face::B, Face::X, Face::Y].map(|face| display.command_badge(face).symbol)
        };
        assert_eq!(symbols(state.launcher_display()), ["A", "B", "X", "Y"]);

        state.thor = true;
        state.prefs.glyphs = Some(Glyphs::Nintendo);
        state.steam_swap = Some(false);
        assert_eq!(symbols(state.display()), ["B", "A", "Y", "X"]);
        state.steam_swap = Some(true);
        assert_eq!(symbols(state.display()), ["A", "B", "X", "Y"]);
        assert_eq!(symbols(state.launcher_display()), ["B", "A", "Y", "X"]);

        state.prefs.location = Some(Location::Xbox);
        state.steam_swap = Some(false);
        state.prefs.glyphs = Some(Glyphs::Xbox);
        assert_eq!(symbols(state.display()), ["A", "B", "X", "Y"]);
        state.prefs.glyphs = Some(Glyphs::PlayStation);
        assert_eq!(symbols(state.display()), ["×", "○", "□", "△"]);
        state.steam_swap = Some(true);
        assert_eq!(symbols(state.display()), ["○", "×", "△", "□"]);
    }

    #[test]
    fn spell_chords_use_the_same_position_and_glyph_as_the_wings() {
        let display = Display {
            nintendo: false,
            steam_swapped: true,
            glyphs: Glyphs::PlayStation,
            hold: Duration::ZERO,
            cooldown_numbers: false,
        };
        let binding = |slot| display.button_at(display.position_of(slot));
        for i in 0..4 {
            assert!(matches!(binding(i), Some(ButtonGlyph::Direction(d)) if d == i));
        }
        for (slot, symbol) in [(4, "△"), (5, "□"), (6, "×"), (7, "○")] {
            assert!(matches!(binding(slot), Some(ButtonGlyph::Face(b)) if b.symbol == symbol));
        }
        assert!(matches!(binding(8), Some(ButtonGlyph::Key("L3"))));
        assert!(matches!(binding(9), Some(ButtonGlyph::Key("R3"))));
        assert!(binding(10).is_none());
    }

    #[test]
    fn spellbook_confirmation_requires_a_fresh_key_on_the_same_review() {
        use serde_json::json;
        for key in [Named::Enter, Named::Space] {
            let profile = tempfile::tempdir().unwrap();
            let mut app = in_world_companion(profile.path());
            app.page = Page::Room(crate::companion::SPELLBOOK);
            app.log.world.fields = json!({
                "spellbook":{"items":[{"t":1,"id":3,"n":"Nova","pv":4}]},
                "spellsctl":{"pg":"book","via":"touch","on":true,"sel":3,"mode":"bind",
                    "bind":3,"wings":{"rev":8}}
            });
            let press = Message::Key(key, Modifiers::empty(), true);
            let release = Message::Key(key, Modifiers::empty(), false);
            let _ = app.update(press.clone());
            let wings = &mut app.log.world.fields["spellsctl"]["wings"];
            wings["review"] = json!({"set":2,"pos":3});
            wings["rev"] = json!(9);
            let _ = app.update(press.clone());
            let _ = app.update(release.clone());
            assert!(app.rooms.spell_status.is_empty());
            let _ = app.update(press.clone());
            app.log.world.fields["spellsctl"]["wings"]["rev"] = json!(11);
            let _ = app.update(release.clone());
            assert!(app.rooms.spell_status.is_empty());
            let _ = app.update(press);
            let _ = app.update(release);
            assert!(!app.rooms.spell_status.is_empty());
        }
    }

    #[test]
    fn pause_wheel_enter_and_space_open_the_tab_focused_room() {
        for confirm in [Named::Enter, Named::Space] {
            let profile = tempfile::tempdir().unwrap();
            let mut app = in_world_companion(profile.path());
            let _ = app.update(Message::Pick(Page::Home));
            assert_eq!(app.page, Page::HomeMenu);

            for key in [Named::Tab, Named::Tab, Named::Tab, confirm] {
                let _ = app.update(Message::Key(key, Modifiers::empty(), true));
                let _ = app.update(Message::Key(key, Modifiers::empty(), false));
            }
            assert!(
                matches!(app.page, Page::Room(room) if room.key == "character"),
                "{confirm:?} left the companion on {:?}",
                app.page
            );
        }
    }

    #[test]
    fn pause_wheel_picks_on_stick_release_by_default() {
        let profile = tempfile::tempdir().unwrap();
        let mut app = relayed_pause_companion(profile.path());
        let talents = Sector::from_index(7).unwrap();
        let _ = app.handle_pad(PadEvent::Center(talents));
        assert_eq!(app.page, Page::HomeMenu);

        let _ = app.handle_pad(PadEvent::Aim(talents));
        let _ = app.handle_pad(PadEvent::Press(PadPress::CancelAim));
        let _ = app.handle_pad(PadEvent::Center(talents));
        assert_eq!(app.page, Page::HomeMenu);

        let _ = app.handle_pad(PadEvent::Aim(talents));
        assert_eq!(app.page, Page::HomeMenu);
        let _ = app.handle_pad(PadEvent::Center(talents));
        assert_eq!(app.page, Page::Room(TALENTS));
    }

    #[test]
    fn pause_wheel_with_saved_a_pick_waits_for_a() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("controller.json");
        Preferences::update(&path, Change::Pick(Kind::Pause, Some(Pick::Accept))).unwrap();
        let mut app = relayed_pause_companion(profile.path());
        let talents = Sector::from_index(7).unwrap();

        let _ = app.handle_pad(PadEvent::Aim(talents));
        let _ = app.handle_pad(PadEvent::Center(talents));
        assert_eq!(app.page, Page::HomeMenu);
        let _ = app.handle_pad(PadEvent::Press(PadPress::Navigate(PadButton::Accept)));
        assert_eq!(app.page, Page::Room(TALENTS));
    }

    #[test]
    fn cooldown_numbers_default_off_and_survive_restart_until_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("controller.json");
        let read = || {
            Preferences::read(&path)
                .unwrap()
                .cooldown_numbers
                .unwrap_or_default()
        };
        assert!(!read());
        Preferences::update(&path, Change::CooldownNumbers(true)).unwrap();
        Preferences::update(&path, Change::Hold(HoldTime::Long)).unwrap();
        assert!(read());
        Preferences::update(&path, Change::Defaults).unwrap();
        assert!(!read());
    }

    #[test]
    fn legacy_file_keeps_location_glyphs_and_wheel_rules_independent() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("controller.json");
        fs::write(
            &path,
            r#"{"location":"xbox","glyphs":"playstation","hold":"invalid","item_open":"hold","item_pick":"release","spell_open":"tap","spell_pick":"item"}"#,
        )
        .unwrap();
        let prefs = Preferences::read(&path).unwrap();
        assert_eq!(prefs.location, Some(Location::Xbox));
        assert_eq!(prefs.glyphs, Some(Glyphs::PlayStation));
        assert_eq!(
            prefs.hold.unwrap_or_default().duration(),
            Duration::from_millis(400)
        );
        assert_eq!(prefs.rules(Kind::Spell).open, Open::Tap);
        assert_eq!(prefs.rules(Kind::Spell).pick, Pick::Release);
        assert_eq!(prefs.rules(Kind::Left).open, Open::Hold);

        Preferences::update(&path, Change::Pick(Kind::Item, Some(Pick::Accept))).unwrap();
        let reopened = Preferences::read(&path).unwrap();
        assert_eq!(reopened.rules(Kind::Spell).pick, Pick::Accept);
        assert_eq!(reopened.glyphs, Some(Glyphs::PlayStation));

        let reset = Preferences::update(&path, Change::Defaults).unwrap();
        assert!(!path.exists());
        assert_eq!(reset.rules(Kind::Pause).open, Open::Tap);
        assert_eq!(reset.rules(Kind::Right).pick, Pick::Release);
    }
}
