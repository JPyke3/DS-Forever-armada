use super::{CardLook, CardSize, Docks, Layout, Quest, Scene};

impl Docks {
    pub(in crate::companion) fn shows_quest(self) -> bool {
        self.quest != Quest::Off
    }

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

    pub(super) fn show_quest(&mut self, scene: Scene, visible: bool) {
        let mut docks = self.docks(scene);
        if docks.shows_quest() != visible {
            docks.quest = if visible { Quest::Map } else { Quest::Off };
            self.set_docks(scene, docks);
        }
    }
}
