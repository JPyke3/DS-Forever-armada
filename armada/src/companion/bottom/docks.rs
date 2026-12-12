use super::{Belt, CardLook, CardSize, Docks, Edge, Layout, Pane, PartyDock, Quest, Scene, Side};
use crate::platform::PadButton;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::companion) enum Widget {
    Bags,
    Quest,
    Map,
    Chat,
    Party,
    Belt,
}

impl Widget {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Bags => "Bags widget",
            Self::Quest => "Focused quest",
            Self::Map => "Map",
            Self::Chat => "Chat",
            Self::Party => "Party",
            Self::Belt => "Cast belt",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::companion) enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl TryFrom<PadButton> for Direction {
    type Error = ();

    fn try_from(button: PadButton) -> Result<Self, Self::Error> {
        match button {
            PadButton::Up => Ok(Self::Up),
            PadButton::Down => Ok(Self::Down),
            PadButton::Left => Ok(Self::Left),
            PadButton::Right => Ok(Self::Right),
            _ => Err(()),
        }
    }
}

impl Quest {
    pub(super) fn label(self) -> &'static str {
        Self::OPTIONS
            .into_iter()
            .find(|(_, value)| *value == self)
            .unwrap()
            .0
    }

    pub(in crate::companion) fn needs_party(self) -> bool {
        matches!(self, Self::OverParty | Self::UnderParty)
    }
}

impl PartyDock {
    pub(in crate::companion) fn pane(self) -> Pane {
        match self {
            Self::AboveChat | Self::BelowChat => Pane::Chat,
            Self::AboveMap | Self::BelowMap => Pane::Map,
        }
    }

    pub(in crate::companion) fn top(self) -> bool {
        matches!(self, Self::AboveChat | Self::AboveMap)
    }

    fn at(pane: Pane, top: bool) -> Self {
        match (pane, top) {
            (Pane::Chat, true) => Self::AboveChat,
            (Pane::Chat, false) => Self::BelowChat,
            (Pane::Map, true) => Self::AboveMap,
            (Pane::Map, false) => Self::BelowMap,
        }
    }
}

impl Docks {
    pub(in crate::companion) fn look(self) -> CardLook {
        match self.card_size {
            CardSize::Small if self.card_look == CardLook::Name => CardLook::Name,
            CardSize::Small => CardLook::Line,
            CardSize::Medium | CardSize::Large => CardLook::Full,
        }
    }

    pub(super) fn tap(&mut self) {
        if self.card_size == CardSize::Large {
            return;
        }
        (self.card_size, self.card_look) = match self.look() {
            CardLook::Name => (CardSize::Small, CardLook::Line),
            CardLook::Line => (CardSize::Medium, CardLook::Full),
            CardLook::Full => (CardSize::Small, CardLook::Name),
        };
    }

    pub(in crate::companion) fn quest_pane(self) -> Option<Pane> {
        match self.quest {
            Quest::Map | Quest::AboveMap | Quest::FootMap => Some(Pane::Map),
            Quest::Chat | Quest::FootChat => Some(Pane::Chat),
            Quest::OverParty | Quest::UnderParty => Some(self.party_dock.pane()),
            Quest::Off => None,
        }
    }

    fn ladder(self, pane: Pane, party: bool) -> Vec<Quest> {
        use Quest::*;
        let mut steps = match pane {
            Pane::Map => vec![FootMap, Map, AboveMap],
            Pane::Chat => vec![FootChat, Chat],
        };
        if self.party_dock.pane() == pane {
            let (index, extra) = match (self.party_dock.top(), pane) {
                (false, _) => (0, UnderParty),
                (true, Pane::Chat) => (1, UnderParty),
                (true, Pane::Map) => (steps.len(), OverParty),
            };
            if party || self.quest == extra {
                steps.insert(index, extra);
            }
        }
        steps
    }

    fn move_card(self, direction: Direction, to: Option<Pane>, party: bool) -> Quest {
        let Some(from) = self.quest_pane() else {
            return self.quest;
        };
        let steps = self.ladder(from, party);
        // Over/under also exist in the picker when the same edge already has a ladder stop.
        let i = steps
            .iter()
            .position(|&q| q == self.quest)
            .unwrap_or_else(|| {
                if self.party_dock.top() {
                    steps.len() - 1
                } else {
                    usize::from(party)
                }
            });
        if let Some(to) = to {
            if to == from {
                return self.quest;
            }
            return match self.quest {
                Quest::Map => Quest::Chat,
                Quest::Chat => Quest::Map,
                _ => {
                    let target = self.ladder(to, party);
                    target[(i * (target.len() - 1) + (steps.len() - 1) / 2) / (steps.len() - 1)]
                }
            };
        }
        let offset = if direction == Direction::Up { 1 } else { -1 };
        i.checked_add_signed(offset)
            .and_then(|next| steps.get(next))
            .copied()
            .unwrap_or(self.quest)
    }
}

impl Layout {
    pub(in crate::companion) fn docks(self, scene: Scene) -> Docks {
        match scene {
            Scene::Rest => self.rest_docks,
            Scene::Combat => self.combat_docks.unwrap_or(self.rest_docks),
            Scene::Party => self.party_docks.unwrap_or(self.rest_docks),
        }
    }

    pub(super) fn set_docks(&mut self, scene: Scene, docks: Docks) {
        if self.docks(scene) == docks {
            return;
        }
        match scene {
            Scene::Rest => {
                self.combat_docks.get_or_insert(self.rest_docks);
                self.party_docks.get_or_insert(self.rest_docks);
                self.rest_docks = docks;
            }
            Scene::Combat => self.combat_docks = Some(docks),
            Scene::Party => self.party_docks = Some(docks),
        }
    }

    pub(super) fn move_widget(
        &mut self,
        scene: Scene,
        widget: Widget,
        direction: Direction,
        party: bool,
    ) {
        let mut docks = self.docks(scene);
        let side = match direction {
            Direction::Left => Some(Side::Left),
            Direction::Right => Some(Side::Right),
            _ => None,
        };
        let pane = side.map(|s| {
            if s == docks.chat_side {
                Pane::Chat
            } else {
                Pane::Map
            }
        });
        let up = direction == Direction::Up;
        match widget {
            Widget::Bags => docks.bag_dock = pane.or(docks.bag_dock),
            Widget::Quest => docks.quest = docks.move_card(direction, pane, party),
            Widget::Chat | Widget::Map => {
                if let Some(side) = side {
                    docks.chat_side = if widget == Widget::Chat {
                        side
                    } else {
                        side.other()
                    };
                }
            }
            Widget::Party => {
                let dock = docks.party_dock;
                docks.party_dock = match pane {
                    Some(to) => PartyDock::at(to, dock.top()),
                    None => PartyDock::at(dock.pane(), up),
                };
            }
            Widget::Belt => {
                use Belt::*;
                use Edge::*;
                (self.belt, self.belt_edge) = match (pane, self.belt, self.belt_edge, up) {
                    (Some(Pane::Map), _, edge, _) => (Map, edge),
                    (Some(Pane::Chat), _, edge, _) => (Chat, edge),
                    (None, Split, _, true) => (Across, Below),
                    (None, Across, Below, true) => (Chat, Below),
                    (None, Across, Above, false) => (Chat, Above),
                    (None, Across, Below, false) => (Split, Below),
                    (None, Chat | Map, Above, true) => (Across, Above),
                    (None, Chat | Map, Below, false) => (Across, Below),
                    (_, belt, _, _) => (belt, if up { Above } else { Below }),
                };
            }
        }
        self.set_docks(scene, docks);
    }
}

impl Side {
    pub(super) fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::companion) enum Part {
    Body(Pane),
    Party,
    Quest,
}

impl Docks {
    pub(in crate::companion) fn panes(self) -> [Pane; 2] {
        match self.chat_side {
            Side::Left => [Pane::Chat, Pane::Map],
            Side::Right => [Pane::Map, Pane::Chat],
        }
    }

    pub(in crate::companion) fn column(self, pane: Pane, party: bool) -> Vec<Part> {
        let mut parts = vec![Part::Body(pane)];
        let list = party && self.party_dock.pane() == pane;
        let top = self.party_dock.top();
        if list {
            parts.insert(usize::from(!top), Part::Party);
        }
        if self.quest_pane() == Some(pane) {
            let index = match self.quest {
                Quest::Map | Quest::Off => return parts,
                Quest::Chat => 0,
                Quest::AboveMap => usize::from(list && top),
                Quest::FootChat | Quest::FootMap => parts.len() - usize::from(list && !top),
                Quest::OverParty => usize::from(!top),
                Quest::UnderParty => usize::from(!top) + usize::from(list),
            };
            parts.insert(index, Part::Quest);
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Direction::*;
    use Part::{Body, Party};
    use Quest::*;

    #[test]
    fn card_walks_columns_and_only_visits_distinct_party_stops() {
        let mut layout = Layout::default();
        for (dir, party, expected) in [
            (Up, true, AboveMap),
            (Down, true, Map),
            (Down, true, FootMap),
            (Left, true, FootChat),
            (Up, false, Chat),
            (Down, true, UnderParty),
            (Up, false, Chat),
            (Right, false, Map),
            (Left, false, Chat),
            (Down, false, FootChat),
        ] {
            layout.move_widget(Scene::Rest, Widget::Quest, dir, party);
            assert_eq!(layout.docks(Scene::Rest).quest, expected);
            assert_eq!(layout.docks(Scene::Combat).quest, Map);
        }
    }

    #[test]
    fn card_follows_the_party_and_falls_back_to_the_lists_edge_when_solo() {
        let mut layout = Layout::default();
        let scene = Scene::Party;
        layout.move_widget(scene, Widget::Party, Right, true);
        layout.move_widget(scene, Widget::Quest, Up, true);
        let pane = Pane::Map;
        assert_eq!(
            layout.docks(scene).column(pane, true),
            [Party, Part::Quest, Body(pane)]
        );
        layout.move_widget(scene, Widget::Quest, Up, true);
        assert_eq!(layout.docks(scene).quest, OverParty);
        assert_eq!(
            layout.docks(scene).column(pane, true),
            [Part::Quest, Party, Body(pane)]
        );
        layout.move_widget(scene, Widget::Party, Down, true);
        assert_eq!(
            layout.docks(scene).column(pane, true),
            [Body(pane), Part::Quest, Party]
        );
        layout.move_widget(scene, Widget::Quest, Down, true);
        assert_eq!(layout.docks(scene).quest, UnderParty);
        assert_eq!(
            layout.docks(scene).column(pane, true),
            [Body(pane), Party, Part::Quest]
        );
        assert_eq!(
            layout.docks(scene).column(pane, false),
            [Body(pane), Part::Quest]
        );
        layout.move_widget(scene, Widget::Quest, Up, false);
        assert_eq!(layout.docks(scene).quest, FootMap);
        layout.move_widget(scene, Widget::Quest, Down, false);
        assert_eq!(layout.docks(scene).quest, FootMap);
    }

    #[test]
    fn swapping_columns_changes_which_direction_reaches_the_map() {
        let mut layout = Layout::default();
        layout.move_widget(Scene::Rest, Widget::Chat, Right, false);
        assert_eq!(layout.docks(Scene::Rest).panes(), [Pane::Map, Pane::Chat]);
        layout.move_widget(Scene::Rest, Widget::Quest, Right, false);
        assert_eq!(layout.docks(Scene::Rest).quest, Chat);
        layout.move_widget(Scene::Rest, Widget::Quest, Left, false);
        assert_eq!(layout.docks(Scene::Rest).quest, Map);
    }
}
