use super::{Dialog, DialogButton, Docs};

impl Docs {
    pub(crate) fn dialog(&self) -> Option<&Dialog> {
        let dialogs = self.dialogs.as_ref()?;
        if dialogs.mode.as_deref() != Some("pad") {
            return None;
        }
        dialogs
            .list
            .iter()
            .filter(|d| d.on_top.is_none() && d.roll.is_none())
            .min_by_key(|d| (!d.pad_ab, !d.focused))
    }
}

impl Dialog {
    pub(crate) fn allowed(&self, button: &DialogButton) -> bool {
        button.enabled
            && self.never != Some(button.slot)
            && !(button.slot == 1 && self.delay.unwrap_or(0) > 0)
    }

    pub(crate) fn answer(&self, key: &str) -> Option<i64> {
        if !(self.focused || self.pad_ab) {
            return None;
        }
        let slot = self.safe.or_else(|| {
            self.buttons
                .iter()
                .find(|b| b.key.as_deref() == Some(key))
                .map(|b| b.slot)
        })?;
        if slot == 1 && (self.guarded || self.which.as_deref() == Some("QUIT")) {
            return None;
        }
        self.buttons
            .iter()
            .find(|b| b.slot == slot && self.allowed(b))
            .map(|b| b.slot)
    }

    pub(crate) fn cell(&self, slot: i64) -> Option<u32> {
        let mut buttons = self.buttons.iter().filter(|b| b.slot == slot);
        let b = buttons.next()?;
        if buttons.next().is_some() || !self.allowed(b) {
            return None;
        }
        // d37 shares the secure row with game-window and trade controls.
        let cell = match (self.id, slot, self.which.as_deref()?) {
            (i @ 1..=4, k, _) => (i - 1) * 6 + k - 1,
            (5, 1..=2, "GUILD_INVITE") => 25 + slot,
            (6, 1..=2, "QUEST_START") => 27 + slot,
            (7, 1, "RECOVER_CORPSE") => 31,
            _ => return None,
        };
        b.cell.filter(|c| i64::from(*c) == cell)
    }
}
