use std::io;
use std::mem::MaybeUninit;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::platform::touch::{TouchAim, TouchKey, bind_selected_game};
use crate::world::LOG_TIME;

mod auras;
pub(crate) mod bags;
mod bars;
pub(crate) use bars::CombatBars;
pub(crate) mod book;
pub(crate) mod context;
pub(crate) mod finder;
pub(crate) mod interact;
pub(crate) mod npc;
mod pad;
mod placement;
pub(crate) mod polestar;
pub(crate) mod professions;
mod quests;
mod quit;
use quit::Quit;
mod settings;
mod shop;
mod single;
pub(crate) mod social;
pub(crate) use single::PartyAction;
pub(crate) mod spellbook;
pub(crate) use pad::{
    PadEvent, PadPhase, PadPress, PauseAction, Sector, WheelShortcut, native::NativePad,
};
use pad::{PadLayout, PadRelay, PadTap};
use placement::CastCell;
use settings::{Attempt, Cell, Feed, Lane, Progress};
pub(crate) use settings::{Choice, Group, SETTINGS, Setting, SettingView};

const FRESH_TIME: Duration = Duration::from_secs(20);
const COOLDOWN: Duration = Duration::from_millis(300);
const POST_TIME: Duration = Duration::from_secs(3);
const HUD_SETTLE_TIME: Duration = Duration::from_secs(3);
const HUD_REPLY_TIME: Duration = Duration::from_secs(20);
pub(crate) const HUD_CLOSE_TIME: Duration =
    HUD_REPLY_TIME.saturating_mul(2).saturating_add(POST_TIME);
const MINIMAP_BIT: u32 = 1;
const HUD_BIT: u32 = 1 << 1;
const TRACKER_BIT: u32 = 1 << 2;
const CHAT_BIT: u32 = 1 << 3;

#[derive(Clone, Copy)]
pub(crate) enum HudPlacement {
    Game,
    Companion { minimap: bool, controller: bool },
}

impl HudPlacement {
    fn hide_mask(self) -> u32 {
        match self {
            Self::Game => 0,
            Self::Companion {
                minimap,
                controller,
            } => {
                TRACKER_BIT
                    | CHAT_BIT
                    | (u32::from(minimap) * MINIMAP_BIT)
                    | (u32::from(controller) * HUD_BIT)
            }
        }
    }
}

struct Tap {
    aim: TouchAim,
    published: SystemTime,
    expires: SystemTime,
}

enum Request {
    Tap(Tap),
    TapSequence(Vec<Tap>),
    GameMenuKey {
        pressed: SystemTime,
        expires: SystemTime,
    },
}

type PadCell = (&'static str, u32);

enum Dispatch {
    One(Request),
    TapBatch(Vec<Tap>, Duration),
    Spaced {
        taps: Vec<(PadCell, Tap)>,
        cancelled: Option<Arc<AtomicBool>>,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum GameMenuAction {
    Open,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TouchCast(u32);

impl TouchCast {
    const COLUMNS: u32 = 32;

    pub(crate) fn from_report(value: &Value) -> Option<Self> {
        integer(value, 0, Self::COLUMNS - 1).map(Self)
    }
}

#[derive(Clone, Copy)]
enum PostOrigin {
    Setting,
    GameMenu(GameMenuAction),
    Attack,
    Hud,
    Cast { starts_aim: bool },
    Portrait(SystemTime),
    Pad(PadTap, u32),
    Spell,
    SpellSave,
    Bag,
    Aura,
    Profession,
    Social,
    Context,
    Polestar,
    Book,
    Quest,
    TipStick,
    Interact,
    Npc,
    Shop,
    Finder,
}

pub(crate) struct InputControls {
    state: ControlState,
    requests: SyncSender<Dispatch>,
    replies: Receiver<io::Result<()>>,
    pending: Option<PostOrigin>,
    portrait_error: Option<(SystemTime, String)>,
    polestar_error: Option<String>,
}

impl InputControls {
    pub(crate) fn open(flavor: &Path, prefix: &Path, packaged_helper: &Path) -> io::Result<Self> {
        let started = SystemTime::now();
        if !packaged_helper.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "This build does not include the WoW touch transport.",
            ));
        }
        let flavor = flavor.canonicalize()?;
        let prefix = prefix.to_owned();
        let helper = packaged_helper.to_owned();
        let mut session = None;
        Self::with_transport(started, move |request| {
            let bound = match &session {
                Some(bound) => bound,
                None => session.insert(bind_selected_game(&flavor, &prefix, &helper).map_err(
                    |error| {
                        io::Error::other(format!(
                            "The running WoW Forever session could not be verified. {error}"
                        ))
                    },
                )?),
            };
            match request {
                Request::Tap(tap) => bound.post(tap.aim, tap.published, tap.expires),
                Request::TapSequence(taps) => {
                    let Some(first) = taps.first() else {
                        return Err(io::Error::other("Empty WoW input sequence."));
                    };
                    if taps
                        .iter()
                        .any(|t| t.published != first.published || t.expires != first.expires)
                    {
                        return Err(io::Error::other(
                            "WoW input timing changed during the sequence.",
                        ));
                    }
                    let cells: Vec<_> = taps.iter().map(|t| t.aim).collect();
                    bound.post_sequence(&cells, first.published, first.expires)
                }
                Request::GameMenuKey { pressed, expires } => {
                    bound.post_key(TouchKey::Escape, pressed, expires)
                }
            }
        })
    }

    fn with_transport(
        started: SystemTime,
        mut post: impl FnMut(Request) -> io::Result<()> + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, dispatches) = mpsc::sync_channel(1);
        let (reply, replies) = mpsc::channel();
        thread::Builder::new()
            .name("dsf-touch-controls".into())
            .spawn(move || {
                let mut ready_at = std::collections::HashMap::new();
                for dispatch in dispatches {
                    let result = match dispatch {
                        Dispatch::One(request) => post(request),
                        Dispatch::Spaced { taps, cancelled } => {
                            taps.into_iter().try_for_each(|(cell, tap)| {
                                // TapPad ignores a second press on the same cell within 250 ms.
                                let ready = ready_at.entry(cell).or_insert_with(Instant::now);
                                thread::sleep(ready.saturating_duration_since(Instant::now()));
                                if cancelled
                                    .as_ref()
                                    .is_some_and(|flag| flag.load(Ordering::Acquire))
                                {
                                    return Err(io::Error::other("WoW request was cancelled."));
                                }
                                post(Request::Tap(tap))?;
                                *ready = Instant::now() + COOLDOWN;
                                Ok(())
                            })
                        }
                        Dispatch::TapBatch(taps, gap) => {
                            taps.into_iter().enumerate().try_for_each(|(index, tap)| {
                                if index > 0 && !gap.is_zero() {
                                    thread::sleep(gap);
                                }
                                post(Request::Tap(tap))
                            })
                        }
                    };
                    if reply.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            state: ControlState::new(started),
            requests,
            replies,
            pending: None,
            portrait_error: None,
            polestar_error: None,
        })
    }

    pub(crate) fn busy_in_game(&self) -> bool {
        self.state
            .hub
            .as_ref()
            .is_some_and(|h| h.data["typing"] == true || h.data["combat"] == true)
    }

    /// Observe a decoded WCB document and the log line that completed it.
    pub(crate) fn observe(&mut self, doc: &Map<String, Value>, line: &[u8]) {
        self.state.observe(doc, line, Clock::now());
    }

    pub(crate) fn reset_log(&mut self) {
        self.state.interrupt_quit();
        self.state.reset_log();
    }

    /// A read error or sequence gap makes the most recent geometry unusable.
    pub(crate) fn invalidate_log(&mut self) {
        self.state.interrupt_quit();
        self.state.invalidate_log();
    }

    pub(crate) fn setting(&self, setting: &Setting) -> Option<SettingView> {
        self.setting_at(setting, Clock::now())
    }

    fn setting_at(&self, setting: &Setting, now: Clock) -> Option<SettingView> {
        let hub = self.state.fresh_hub(now).ok()?;
        let selection = self.state.feed.select(setting, hub, now)?;
        let (block, pending) = (
            self.state.settings_ready(hub, now).err(),
            self.state.setting.as_ref(),
        );
        let enabled: Vec<_> = selection
            .cells
            .iter()
            .map(|cell| cell.is_some_and(|cell| cell.aim(&hub.data).is_some()))
            .collect();
        let unavailable = !enabled.iter().any(|enabled| *enabled);
        let status = if pending.is_some_and(|attempt| std::ptr::eq(attempt.choice.setting, setting))
        {
            "Waiting for WoW to confirm…".into()
        } else if let Some((failed, reason)) = &self.state.setting_error
            && std::ptr::eq(*failed, setting)
        {
            reason.clone()
        } else if let Some(reason) = block {
            reason.into()
        } else if unavailable && selection.note.is_empty() {
            "WoW did not publish a usable control.".into()
        } else {
            selection.note.into()
        };
        Some(SettingView {
            value: selection.value,
            enabled: if block.is_some() || pending.is_some() {
                vec![false; enabled.len()]
            } else {
                enabled
            },
            detail: selection.detail,
            note: status,
        })
    }

    pub(crate) fn choose(&mut self, choice: Choice) -> io::Result<()> {
        self.choose_at(choice, Clock::now())
    }

    fn choose_at(&mut self, choice: Choice, now: Clock) -> io::Result<()> {
        self.collect_reply();
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        self.state
            .settings_ready(hub, now)
            .map_err(io::Error::other)?;
        if self.pending.is_some()
            || self.state.setting.is_some()
            || self.state.next.is_some_and(|next| now.steady < next)
        {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let selection = self
            .state
            .feed
            .select(choice.setting, hub, now)
            .ok_or_else(|| io::Error::other("WoW did not offer this setting."))?;
        if selection.value == Some(choice.index) {
            return Ok(());
        }
        let cell = selection
            .cells
            .get(choice.index)
            .copied()
            .flatten()
            .ok_or_else(|| io::Error::other("WoW did not advertise this choice."))?;
        let tap = setting_tap(hub, cell, now).map_err(io::Error::other)?;
        self.post(tap, PostOrigin::Setting, now.steady)?;
        self.state.setting = Some(Attempt::new(choice, cell, selection.readback, now));
        self.state.setting_error = None;
        Ok(())
    }

    pub(crate) fn cancel_settings(&mut self) {
        self.state.clear_requests();
    }

    pub(crate) fn game_menu(&mut self, action: GameMenuAction) {
        if let Err(error) = self.game_menu_at(action, Clock::now()) {
            self.state.menu_feedback = Some(Err(error.to_string()));
        }
    }

    pub(crate) fn game_menu_feedback(&self) -> Option<Result<GameMenuAction, &str>> {
        self.state
            .menu_feedback
            .as_ref()
            .map(|feedback| match feedback {
                Ok(action) => Ok(*action),
                Err(error) => Err(error.as_str()),
            })
    }

    fn game_menu_at(&mut self, action: GameMenuAction, now: Clock) -> io::Result<()> {
        self.collect_reply();
        if self.pending.is_some() || self.state.setting.is_some() {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        let request = match action {
            GameMenuAction::Open => {
                if hub.data["gm"]["open"].as_bool() == Some(true) {
                    self.state.menu_feedback = Some(Ok(action));
                    return Ok(());
                }
                if hub.data["typing"].as_bool() != Some(false) {
                    return Err(io::Error::other(
                        "Finish typing in WoW before opening its menu.",
                    ));
                }
                Request::GameMenuKey {
                    pressed: now.wall,
                    expires: (now.wall + POST_TIME).min(hub.published + FRESH_TIME),
                }
            }
            GameMenuAction::Quit => Request::Tap(self.state.quit_tap(now)?),
        };
        self.send(
            Dispatch::One(request),
            PostOrigin::GameMenu(action),
            now.steady,
        )?;
        self.state.menu_feedback = None;
        Ok(())
    }

    pub(crate) fn can_touch_cast(&self) -> bool {
        self.state.touch_cast_row(Clock::now()).is_some()
    }

    pub(crate) fn touch_cast(&mut self, cell: TouchCast) -> io::Result<()> {
        self.touch_cast_at(cell, Clock::now())
    }

    pub(crate) fn clear_touch_placement(&mut self) {
        self.state.placement.cancel();
    }

    pub(crate) fn capture_portrait(&mut self) -> io::Result<SystemTime> {
        self.capture_portrait_at(Clock::now())
    }

    fn capture_portrait_at(&mut self, now: Clock) -> io::Result<SystemTime> {
        self.collect_reply();
        if self.pending.is_some() || self.state.setting.is_some() || self.spell_request_pending() {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        self.state
            .settings_ready(hub, now)
            .map_err(io::Error::other)?;
        let pad = &hub.data["pad"];
        let row = TapRow::parse(pad, "auracancel").map_err(io::Error::other)?;
        let (_, column) = self
            .state
            .portrait_cell
            .filter(|(stamp, _)| {
                *stamp >= hub.first_published
                    && now
                        .wall
                        .duration_since(*stamp)
                        .is_ok_and(|age| age < FRESH_TIME)
                    && pad["rows"]["auracancel"] == 43
                    && row.columns == 40
            })
            .ok_or_else(|| io::Error::other("Waiting for WoW's character preview control."))?;
        let aim = row.aim(column).map_err(io::Error::other)?;
        self.post(
            hub.tap(aim, now),
            PostOrigin::Portrait(now.wall),
            now.steady,
        )?;
        Ok(now.wall)
    }

    pub(crate) fn take_portrait_error(&mut self) -> Option<(SystemTime, String)> {
        self.portrait_error.take()
    }

    fn touch_cast_at(&mut self, cell: TouchCast, now: Clock) -> io::Result<()> {
        self.collect_reply();
        if self.pending.is_some() || self.state.setting.is_some() {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let (hub, row) = self
            .state
            .touch_cast_row(now)
            .ok_or_else(|| io::Error::other("Waiting for live WoW touch-cast data."))?;
        let aim = row.aim(cell.0).map_err(io::Error::other)?;
        self.post_cast(CastCell::Touch(cell), hub.tap(aim, now), now)
    }

    fn post_cast(&mut self, cell: CastCell, cast: Tap, now: Clock) -> io::Result<()> {
        let viewport = (cast.aim.width, cast.aim.height);
        let placement = self
            .state
            .placement
            .target(cell, viewport, now)
            .map_err(io::Error::other)?;
        if let Some((point, deadline)) = placement {
            let tap = Tap {
                aim: point,
                expires: cast.expires.min(deadline),
                ..cast
            };
            self.post(tap, PostOrigin::Cast { starts_aim: false }, now.steady)?;
            self.state.placement.placed();
        } else {
            self.post(cast, PostOrigin::Cast { starts_aim: true }, now.steady)?;
            self.state.placement.started(cell, viewport, now.wall);
        }
        Ok(())
    }

    pub(crate) fn tick(&mut self, in_world: bool) {
        self.tick_at(in_world, Clock::now());
    }

    pub(crate) fn take_armada_pad(&mut self) -> Option<PadEvent> {
        self.state.armada_pad.take()
    }

    pub(crate) fn set_armada_pad_phase(&mut self, phase: PadPhase) {
        self.state
            .armada_pad
            .request(PadTap::Phase(phase), Instant::now());
    }

    pub(crate) fn queue_pause_action_and_release(&mut self, action: PauseAction) -> io::Result<()> {
        self.queue_pause_action_and_release_at(action, Clock::now())
    }

    fn queue_pause_action_and_release_at(
        &mut self,
        action: PauseAction,
        now: Clock,
    ) -> io::Result<()> {
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        self.state
            .settings_ready(hub, now)
            .map_err(io::Error::other)?;
        if hub.pad_layout.is_none() {
            return Err(io::Error::other("WoW did not offer the pause actions."));
        }
        self.state
            .armada_pad
            .request(PadTap::Action(action), now.steady);
        Ok(())
    }

    pub(crate) fn release_armada_pad(&mut self) -> bool {
        self.state.armada_pad.request_release(Instant::now());
        self.service_pad_release()
    }

    pub(crate) fn close_armada_pad(&mut self) {
        self.state.armada_pad.request_close(Instant::now());
        self.service_pad_release();
    }

    pub(crate) fn service_pad_release(&mut self) -> bool {
        let now = Clock::now();
        self.collect_reply();
        self.service_armada_pad(false, now);
        self.state.armada_pad.releasing(now.steady)
    }

    fn tick_at(&mut self, in_world: bool, now: Clock) {
        self.collect_reply();
        self.service_quit(in_world, now);
        if !in_world {
            self.cancel_spell_request();
            self.state.clear_requests();
            self.state.armada_pad.invalidate(false);
            return;
        }
        if matches!(self.state.quit, Quit::Queued(_) | Quit::Sent { .. }) {
            self.service_armada_pad(false, now);
            return;
        }
        self.advance_search(now);
        self.advance_spell(now);
        self.advance_book(now);
        self.advance_chat(now);
        if let Some(mut attempt) = self.state.setting.take() {
            let result = self.advance_setting(&mut attempt, now);
            match result {
                Ok(false) => self.state.setting = Some(attempt),
                Ok(true) => {}
                Err(error) => {
                    self.state.setting_error = Some((attempt.choice.setting, error.to_string()));
                }
            }
        }
        if let Some(event) = self.state.attack.take()
            && self.pending.is_none()
            && self.state.setting.is_none()
            && self.state.next.is_none_or(|next| now.steady >= next)
            && let Some(tap) = self.state.attack_tap(event, now)
            && let Err(error) = self.post(tap, PostOrigin::Attack, now.steady)
        {
            eprintln!("DS Forever start attack: {error}");
        }
        self.service_armada_pad(true, now);
    }

    fn service_armada_pad(&mut self, renew: bool, now: Clock) {
        let Ok(hub) = self.state.fresh_hub(now) else {
            self.state.armada_pad.invalidate(false);
            return;
        };
        if hub.pad_layout.is_none() {
            self.state.armada_pad.invalidate(false);
            return;
        }
        if self
            .state
            .armada_pad
            .context
            .as_ref()
            .is_some_and(|(_, at)| now.wall >= *at + FRESH_TIME)
        {
            self.state.armada_pad.request_close(now.steady);
        }
        if self.state.settled_at.is_some_and(|at| now.steady < at)
            || self.pending.is_some()
            || self.state.setting.is_some()
            || self.state.next.is_some_and(|next| now.steady < next)
        {
            return;
        }
        let boot = self.state.boot.expect("fresh hub has a boot");
        if let Some(command) = self.state.armada_pad.next_tap(renew, now.steady) {
            let hub = self.state.hub.as_ref().expect("validated hub");
            if matches!(command, PadTap::Action(_)) && self.state.settings_ready(hub, now).is_err()
            {
                return;
            }
            let layout = hub.pad_layout.as_ref().expect("validated pause layout");
            let Some(aim) = layout.aim(command) else {
                return;
            };
            let tap = hub.tap(aim, now);
            if let Err(error) = self.post(tap, PostOrigin::Pad(command, boot), now.steady) {
                self.pad_post_error(command, error);
            }
        }
    }

    fn pad_post_error(&mut self, command: PadTap, error: io::Error) {
        match command {
            PadTap::Action(_) => eprintln!("DS Forever pause action: {error}"),
            PadTap::Release | PadTap::Close => {}
            PadTap::Renew | PadTap::Phase(_) => {
                self.state.armada_pad.request_release(Instant::now())
            }
        }
    }

    fn advance_setting(&mut self, attempt: &mut Attempt, now: Clock) -> io::Result<bool> {
        if now.steady >= attempt.reply_by {
            return Err(io::Error::other("WoW did not confirm the choice."));
        }
        if self.pending.is_some() {
            return Ok(false);
        }
        let Ok(hub) = self.state.fresh_hub(now) else {
            return Ok(false);
        };
        let Some(selection) = self.state.feed.select(attempt.choice.setting, hub, now) else {
            return Ok(false);
        };
        match attempt.progress(&selection, now) {
            Progress::Waiting => Ok(false),
            Progress::Confirmed => Ok(true),
            Progress::Refused(reason) => Err(io::Error::other(reason)),
            Progress::FollowUp(cell) => {
                if self.state.next.is_some_and(|next| now.steady < next) {
                    return Ok(false);
                }
                self.state
                    .settings_ready(hub, now)
                    .map_err(io::Error::other)?;
                let tap = setting_tap(hub, cell, now).map_err(io::Error::other)?;
                self.post(tap, PostOrigin::Setting, now.steady)?;
                attempt.advance(cell, selection.readback, now);
                Ok(false)
            }
        }
    }

    /// Return true when the desired shared layout is observed or no restore is owed.
    pub(crate) fn sync_hud(&mut self, placement: HudPlacement) -> bool {
        self.sync_hud_at(placement, Clock::now())
    }

    fn sync_hud_at(&mut self, placement: HudPlacement, now: Clock) -> bool {
        self.collect_reply();
        if matches!(placement, HudPlacement::Game) && self.state.hud_attempt.is_none() {
            return true;
        }
        if self.pending.is_some()
            || matches!(self.state.quit, Quit::Queued(_))
            || self.state.setting.is_some()
            || self.state.settled_at.is_some_and(|at| now.steady < at)
        {
            return false;
        }
        match self.state.sync_hud(placement.hide_mask(), now) {
            HudSync::Done => true,
            HudSync::Waiting => false,
            HudSync::Post(tap, attempt) => {
                match self.post(tap, PostOrigin::Hud, now.steady) {
                    Ok(()) => self.state.hud_attempt = Some(attempt),
                    Err(error) => eprintln!("DS Forever controller HUD: {error}"),
                }
                false
            }
        }
    }

    fn post(&mut self, tap: Tap, origin: PostOrigin, now: Instant) -> io::Result<()> {
        self.send(Dispatch::One(Request::Tap(tap)), origin, now)
    }

    fn post_batch(&mut self, taps: Vec<Tap>, origin: PostOrigin, now: Instant) -> io::Result<()> {
        self.send(Dispatch::TapBatch(taps, Duration::ZERO), origin, now)
    }

    fn send(&mut self, dispatch: Dispatch, origin: PostOrigin, now: Instant) -> io::Result<()> {
        self.requests
            .try_send(dispatch)
            .map_err(|_| io::Error::other("WoW touch transport is unavailable"))?;
        self.pending = Some(origin);
        self.state.next = Some(now + COOLDOWN);
        Ok(())
    }

    fn collect_reply(&mut self) {
        let Some(origin) = self.pending else {
            return;
        };
        let result = match self.replies.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err(io::Error::other("WoW touch transport is unavailable"))
            }
        };
        self.pending = None;
        if let PostOrigin::GameMenu(action) = origin {
            if matches!(action, GameMenuAction::Quit)
                && matches!(self.state.quit, Quit::Sent { .. })
                && let Err(error) = &result
            {
                self.state.quit = Quit::Failed(error.to_string());
            }
            self.state.menu_feedback =
                Some(result.map(|()| action).map_err(|error| error.to_string()));
            return;
        }
        if let PostOrigin::Pad(command, boot) = origin {
            if self.state.boot == Some(boot) {
                match result {
                    Ok(()) => self.state.armada_pad.posted(command),
                    Err(error) => self.pad_post_error(command, error),
                }
            }
            return;
        }
        if let Err(error) = result {
            match origin {
                PostOrigin::Setting => {
                    if let Some(attempt) = self.state.setting.take() {
                        self.state.setting_error =
                            Some((attempt.choice.setting, error.to_string()));
                    }
                }
                PostOrigin::Attack => eprintln!("DS Forever start attack: {error}"),
                PostOrigin::Hud => eprintln!("DS Forever controller HUD: {error}"),
                PostOrigin::Spell => {
                    self.cancel_spell_request();
                    self.state.spells.status = error.to_string();
                }
                PostOrigin::SpellSave => self.spell_save_transport_failed(error),
                PostOrigin::Book => self.state.book.failed(error.to_string()),
                PostOrigin::Social => self.state.social.finish(&error.to_string()),
                PostOrigin::Profession => self.state.professions.fail(&error.to_string()),
                PostOrigin::TipStick => eprintln!("DS Forever tooltip stick: {error}"),
                PostOrigin::Interact => self.state.interact.error = Some(error.to_string()),
                PostOrigin::Finder => self.state.finder.failed(error.to_string()),
                PostOrigin::Shop => self.state.shop.failed(error),
                PostOrigin::Npc => {
                    self.leave_npc();
                    self.state.npc.status = error.to_string();
                }
                PostOrigin::Aura => self.state.auras.finish(&error.to_string()),
                PostOrigin::Quest => self.state.quests.failed(error),
                PostOrigin::Context => eprintln!("DS Forever context menu: {error}"),
                PostOrigin::Polestar => self.polestar_error = Some(error.to_string()),
                PostOrigin::Bag => self.state.bags.status = error.to_string(),
                PostOrigin::Cast { starts_aim } => {
                    if starts_aim {
                        self.state.placement.cancel();
                    }
                    eprintln!("DS Forever touch cast: {error}");
                }
                PostOrigin::Portrait(requested) => {
                    self.portrait_error = Some((requested, error.to_string()));
                }
                PostOrigin::GameMenu(_) | PostOrigin::Pad(..) => {}
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Clock {
    wall: SystemTime,
    steady: Instant,
}

impl Clock {
    fn now() -> Self {
        Self {
            wall: SystemTime::now(),
            steady: Instant::now(),
        }
    }
}

#[derive(PartialEq)]
enum WorldPhase {
    Ready,
    Loading,
    LoggedOut,
}

#[derive(Clone, Copy)]
struct HudAttempt {
    owned: u32,
    column: u32,
    changed: u32,
    count: u8,
    reply_by: Instant,
}

enum HudSync {
    Done,
    Waiting,
    Post(Tap, HudAttempt),
}

struct ControlState {
    started: SystemTime,
    phase: WorldPhase,
    boot: Option<u32>,
    hub: Option<FreshHub>,
    live_cast_hud: bool,
    placement: placement::CastPlacement,
    hub_first: Option<SystemTime>,
    feed: Feed,
    bars: bars::Bars,
    spells: spellbook::SpellFeed,
    book: book::Book,
    single: single::SingleScreen,
    quests: quests::QuestFeed,
    interact: interact::Feed,
    npc: npc::Feed,
    shop: shop::Feed,
    finder: finder::Feed,
    bags: bags::BagFeed,
    professions: professions::Feed,
    social: social::Feed,
    auras: auras::AuraFeed,
    portrait_cell: Option<(SystemTime, u32)>,
    setting: Option<Attempt>,
    setting_error: Option<(&'static Setting, String)>,
    menu_feedback: Option<Result<GameMenuAction, String>>,
    attack_seen: u32,
    attack: Option<AttackEvent>,
    hud_attempt: Option<HudAttempt>,
    next: Option<Instant>,
    settled_at: Option<Instant>,
    armada_pad: PadRelay,
    quit: Quit,
}

impl ControlState {
    fn new(started: SystemTime) -> Self {
        Self {
            started,
            phase: WorldPhase::Ready,
            boot: None,
            hub: None,
            live_cast_hud: false,
            placement: Default::default(),
            hub_first: None,
            feed: Feed::default(),
            bars: Default::default(),
            spells: Default::default(),
            book: Default::default(),
            single: Default::default(),
            quests: Default::default(),
            interact: Default::default(),
            npc: Default::default(),
            shop: Default::default(),
            finder: Default::default(),
            bags: Default::default(),
            professions: Default::default(),
            social: Default::default(),
            auras: Default::default(),
            portrait_cell: None,
            setting: None,
            setting_error: None,
            menu_feedback: None,
            attack_seen: 0,
            attack: None,
            hud_attempt: None,
            next: None,
            settled_at: None,
            armada_pad: PadRelay::default(),
            quit: Quit::Idle,
        }
    }

    fn reset_log(&mut self) {
        self.phase = WorldPhase::Ready;
        self.single = Default::default();
        self.placement = Default::default();
        self.invalidate_log();
        self.hub_first = None;
        self.attack_seen = 0;
        self.settled_at = None;
    }

    fn invalidate_log(&mut self) {
        self.hub = None;
        self.spells = Default::default();
        self.bags.reset_reports();
        self.portrait_cell = None;
        self.live_cast_hud = false;
        self.feed = Feed::default();
        self.bars = Default::default();
        self.armada_pad.invalidate(false);
        self.clear_requests();
    }

    fn clear_requests(&mut self) {
        self.placement.cancel();
        self.quests = Default::default();
        self.professions = Default::default();
        self.social = Default::default();
        self.npc = Default::default();
        self.shop = Default::default();
        self.finder = Default::default();
        self.auras = Default::default();
        self.book.invalidate();
        self.interact = Default::default();
        self.setting = None;
        self.setting_error = None;
        self.menu_feedback = None;
        self.attack = None;
    }

    fn observe(&mut self, doc: &Map<String, Value>, line: &[u8], now: Clock) {
        let started = self.started;
        let stamp =
            || publication_time(line, now.wall).filter(|at| started <= *at && *at <= now.wall);
        if self.phase == WorldPhase::Ready
            && bags::controller(doc).is_some()
            && let Some(at) = bags::live_publication(line, started, now.wall)
        {
            self.bags.observe(doc, at);
        }
        if self.phase == WorldPhase::Ready
            && matches!(
                doc.get("type").and_then(Value::as_str),
                Some("interact" | "dialogs" | "interactack")
            )
        {
            self.interact.observe(doc, stamp());
        }
        if self.phase == WorldPhase::Ready
            && matches!(
                doc.get("type").and_then(Value::as_str),
                Some("interact" | "interactack" | "chatt" | "dialogs")
            )
        {
            self.npc.observe(doc, stamp());
        } else if self.phase == WorldPhase::Ready && doc.get("type").is_some_and(|t| t == "gwin") {
            self.shop.observe(doc, stamp());
        }
        match doc.get("type").and_then(Value::as_str) {
            Some("gf" | "gfcat" | "gfack") if self.phase == WorldPhase::Ready => {
                self.finder.observe(doc, stamp());
            }
            Some("quests" | "questack") if self.phase == WorldPhase::Ready && stamp().is_some() => {
                self.quests.observe(doc);
            }
            Some("tipstick") => {
                if let Some(at) = stamp()
                    && self
                        .fresh_hub(now)
                        .is_ok_and(|hub| at >= hub.first_published)
                    && now
                        .wall
                        .duration_since(at)
                        .is_ok_and(|delta| delta < Duration::from_millis(500))
                    && let Some(y @ -100..=100) = doc.get("y").and_then(Value::as_i64)
                {
                    self.book.tip_axis(at, y, now);
                }
            }
            Some("hello") => {
                self.interrupt_quit();
                self.reset_log();
                if stamp().is_some() {
                    self.settled_at = Some(now.steady + HUD_SETTLE_TIME);
                }
            }
            Some("bye") => {
                if doc.get("boot").and_then(boot_number) == self.boot {
                    self.hud_attempt = None;
                }
                self.reset_log();
                self.phase = WorldPhase::LoggedOut;
            }
            Some("load") => {
                if let Some(on) = doc.get("on").and_then(Value::as_bool) {
                    self.hub = None;
                    self.live_cast_hud = false;
                    self.spells = Default::default();
                    self.bags.reset_reports();
                    self.portrait_cell = None;
                    self.feed.clear_loading();
                    self.bars = Default::default();
                    self.armada_pad.invalidate(false);
                    self.clear_requests();
                    if self.phase != WorldPhase::LoggedOut {
                        self.phase = if on {
                            WorldPhase::Loading
                        } else {
                            WorldPhase::Ready
                        };
                    }
                    if !on && stamp().is_some() {
                        self.settled_at = Some(now.steady + HUD_SETTLE_TIME);
                    }
                }
            }
            Some("hub") => {
                let Some(stamp) = stamp().filter(|_| self.phase != WorldPhase::LoggedOut) else {
                    self.invalidate_log();
                    return;
                };
                let age = now.wall.duration_since(stamp).expect("validated stamp");
                let hub = doc.get("hub").unwrap_or(&Value::Null);
                let boot = boot_number(&hub["boot"]);
                if age >= FRESH_TIME
                    || boot.is_none()
                    || self
                        .hub
                        .as_ref()
                        .is_some_and(|current| stamp < current.published)
                {
                    self.invalidate_log();
                    return;
                }
                if boot != self.boot {
                    if self.boot.is_some() {
                        self.interrupt_quit();
                        self.single = Default::default();
                        self.spells = Default::default();
                        self.bags.reset_reports();
                        self.portrait_cell = None;
                        self.feed = Feed::default();
                        self.bars = Default::default();
                        self.live_cast_hud = false;
                        self.placement = Default::default();
                        self.clear_requests();
                    }
                    self.boot = boot;
                    self.armada_pad.invalidate(true);
                    self.hub_first = Some(stamp);
                    self.hud_attempt = None;
                    self.attack_seen = 0;
                }
                if hub["combat"] != false || hub["typing"] != false {
                    self.social.cancel();
                    self.auras = Default::default();
                }
                let pad_layout = if hub["combat"].as_bool() == Some(false)
                    && (hub["typing"].as_bool() == Some(false)
                        || hub["typing"].as_bool() == Some(true) && self.armada_pad.tool())
                {
                    PadLayout::parse(hub)
                } else {
                    None
                };
                if pad_layout.is_none() {
                    self.armada_pad.invalidate(false);
                }
                self.hub = Some(FreshHub {
                    published: stamp,
                    first_published: *self.hub_first.get_or_insert(stamp),
                    expires: now.steady + FRESH_TIME - age,
                    data: hub.clone(),
                    layout: HudLayout::parse(hub),
                    pad_layout,
                });
            }
            Some("gamemenu" | "gmack") if let Some(stamp) = stamp() => {
                self.observe_game_menu(doc, stamp, now);
            }
            Some("auras") if self.phase == WorldPhase::Ready => {
                self.auras.observe(doc, stamp());
            }
            Some("auraack") if let Some(stamp) = stamp() => {
                self.auras.acknowledge(doc, stamp);
            }
            Some("pmenu") => {
                let capture = self.fresh_hub(now).ok().and_then(|hub| {
                    let at = stamp()?;
                    if hub.pad_layout.is_none()
                        || at < hub.first_published
                        || doc.get("boot").and_then(boot_number) != self.boot
                        || doc.contains_key("again")
                    {
                        return None;
                    }
                    Some((crate::world::PlayerMenu::parse(doc)?, at))
                });
                self.armada_pad.menu(capture, now);
            }
            Some("armadapad") => {
                if let Ok(hub) = self.fresh_hub(now)
                    && hub.pad_layout.is_some()
                    && let Some(stamp) = stamp().filter(|at| *at >= hub.first_published)
                    && let Some(boot) = self.boot
                {
                    self.armada_pad.observe(doc, boot, stamp, now);
                }
            }
            Some("padaim") => {
                if let Ok(hub) = self.fresh_hub(now)
                    && let Some(published) = stamp().filter(|at| *at >= hub.first_published)
                    && doc.get("v").and_then(Value::as_str) == Some("pad28")
                    && let Some(report) = crate::world::Placement::parse(doc)
                {
                    self.placement.observe(report, published, now);
                }
            }
            Some("atkgo") if self.phase == WorldPhase::Ready => {
                self.attack = None;
                if let Some(stamp) = stamp()
                    && let Some(count) = doc.get("n").and_then(|n| integer(n, 1, (1 << 30) - 1))
                    && count > self.attack_seen
                {
                    self.attack_seen = count;
                    if doc.get("row").and_then(Value::as_str) == Some("party")
                        && doc.get("col").and_then(Value::as_u64) == Some(36)
                        && let Some(version) = doc.get("v").and_then(Value::as_str)
                    {
                        self.attack = Some(AttackEvent {
                            stamp,
                            version: version.into(),
                        });
                    }
                }
            }
            Some("full" | "pos")
                if self.phase == WorldPhase::Ready
                    && doc
                        .get("actionbar")
                        .and_then(|bar| bar["hud"].as_object())
                        .is_some_and(|hud| !hud.is_empty()) =>
            {
                self.live_cast_hud = stamp()
                    .and_then(|stamp| now.wall.duration_since(stamp).ok())
                    .is_some_and(|age| age < FRESH_TIME);
            }
            kind if self.phase == WorldPhase::Ready => {
                let stamp = stamp();
                if matches!(kind, Some("social" | "socialack")) {
                    self.social.observe(doc, stamp, now);
                }
                if let Some(
                    kind @ ("prof" | "profrec" | "profpad" | "profack" | "interact" | "dsfreset"),
                ) = kind
                {
                    self.professions.observe(kind, doc, stamp, now);
                }
                if let Some(stamp) = stamp.filter(|stamp| {
                    now.wall
                        .duration_since(*stamp)
                        .is_ok_and(|age| age < FRESH_TIME)
                }) {
                    if doc["type"] == "padmap"
                        && let Some(dpad) = doc.get("m").and_then(|m| m.get("dpad"))
                    {
                        self.bars.observe(dpad);
                        self.single.observe(dpad);
                    }
                    self.spells.observe(doc, stamp);
                    self.book.observe(doc, stamp);
                    self.feed.observe(doc, stamp, now);
                    if doc.get("type").and_then(Value::as_str) == Some("character")
                        && let Some(grid) = doc.get("c").and_then(|character| character.get("grid"))
                    {
                        self.portrait_cell =
                            integer(&grid["portrait"], 3, 39).map(|column| (stamp, column));
                    }
                }
            }
            _ => {}
        }
    }

    fn fresh_hub(&self, now: Clock) -> Result<&FreshHub, &'static str> {
        self.hub
            .as_ref()
            .filter(|hub| {
                self.phase == WorldPhase::Ready
                    && now.steady < hub.expires
                    && now
                        .wall
                        .duration_since(hub.published)
                        .is_ok_and(|age| age < FRESH_TIME)
            })
            .ok_or("Waiting for fresh WoW TapPad data")
    }

    fn touch_cast_row(&self, now: Clock) -> Option<(&FreshHub, TapRow)> {
        let hub = self.fresh_hub(now).ok()?;
        if !self.live_cast_hud || hub.data["typing"].as_bool() != Some(false) {
            return None;
        }
        let pad = &hub.data["pad"];
        let row = TapRow::parse(pad, "tcast").ok()?;
        (pad["rows"]["tcast"].as_u64() == Some(34) && row.columns == TouchCast::COLUMNS)
            .then_some((hub, row))
    }

    fn settings_ready(&self, hub: &FreshHub, now: Clock) -> Result<(), &'static str> {
        if hub.data["typing"].as_bool() != Some(false)
            || hub.data["combat"].as_bool() != Some(false)
        {
            return Err("WoW is typing or in combat.");
        }
        if self.settled_at.is_some_and(|at| now.steady < at) {
            return Err("Waiting for WoW to finish loading.");
        }
        Ok(())
    }

    fn attack_tap(&self, event: AttackEvent, now: Clock) -> Option<Tap> {
        let hub = self.fresh_hub(now).ok()?;
        let deadline = event.stamp + Duration::from_secs(1);
        if deadline <= now.wall
            || event.stamp < hub.first_published
            || self.settled_at.is_some_and(|at| now.steady < at)
            || hub.data["typing"].as_bool() != Some(false)
            || !hub.data["combat"].is_boolean()
            || hub.data["hv"].as_str() != Some(event.version.as_str())
            || !self.feed.attack_enabled(&hub.data)
        {
            return None;
        }
        let mut tap = hub.tap(Cell(Lane::Party, 36).aim(&hub.data)?, now);
        tap.expires = tap.expires.min(deadline);
        Some(tap)
    }

    fn sync_hud(&mut self, requested: u32, now: Clock) -> HudSync {
        let Ok(hub) = self.fresh_hub(now) else {
            return HudSync::Waiting;
        };
        let Some(layout) = &hub.layout else {
            return HudSync::Waiting;
        };
        let requested = requested & layout.managed;
        let mut last = self.hud_attempt;
        let owned = last.map_or(0, |attempt| attempt.owned);
        let restore = owned & layout.managed & !requested;
        let changing = (layout.want ^ layout.hidden) & layout.advertised;
        if let Some(attempt) = &mut last {
            let accepted = (layout.want ^ attempt.column) & attempt.changed == 0;
            if accepted && changing & attempt.changed == 0 {
                attempt.changed = 0;
                attempt.count = 0;
            } else if now.steady < attempt.reply_by && !(accepted && restore & layout.want != 0) {
                return HudSync::Waiting;
            }
        }

        // Hub applies deferred changes from its last absolute mask when combat ends.
        let settled = !layout.pending && changing == 0;
        let hide = if settled {
            requested & !layout.hidden
        } else {
            0
        };
        let observed = layout.hidden | (layout.want & !layout.advertised);
        let (base, retry, show) = if layout.pending {
            (layout.want, 0, restore & layout.want)
        } else {
            let retry = requested & owned & layout.want & !layout.hidden;
            (observed, retry, restore & (layout.want | layout.hidden))
        };
        let column = (base | hide | retry) & !restore;
        let changed = hide | retry | show;
        let owned = owned & (!restore | layout.want | layout.hidden);
        if changed == 0 {
            let done = owned & !requested == 0
                && (requested == 0 || settled && requested & !layout.hidden == 0);
            self.hud_attempt = last.filter(|_| owned != 0).map(|mut attempt| {
                attempt.owned = owned;
                attempt
            });
            return if done {
                HudSync::Done
            } else {
                HudSync::Waiting
            };
        }
        let count = last
            .filter(|attempt| {
                changed & !attempt.changed == 0 && (attempt.column ^ column) & changed == 0
            })
            .map_or(0, |attempt| attempt.count);
        if count >= 2 || self.next.is_some_and(|next| now.steady < next) {
            return HudSync::Waiting;
        }
        let Some(aim) = layout.row.as_ref().and_then(|row| row.aim(column).ok()) else {
            return HudSync::Waiting;
        };
        HudSync::Post(
            hub.tap(aim, now),
            HudAttempt {
                owned: owned | hide,
                column,
                changed,
                count: count + 1,
                reply_by: now.steady + HUD_REPLY_TIME,
            },
        )
    }
}

struct FreshHub {
    published: SystemTime,
    expires: Instant,
    first_published: SystemTime,
    data: Value,
    layout: Option<HudLayout>,
    pad_layout: Option<PadLayout>,
}

impl FreshHub {
    fn tap(&self, aim: TouchAim, now: Clock) -> Tap {
        let lifetime = POST_TIME.min(self.expires - now.steady);
        Tap {
            aim,
            published: self.published,
            expires: (now.wall + lifetime).min(self.published + FRESH_TIME),
        }
    }
}

struct AttackEvent {
    stamp: SystemTime,
    version: String,
}

fn setting_tap(hub: &FreshHub, cell: Cell, now: Clock) -> Result<Tap, &'static str> {
    Ok(hub.tap(cell.aim(&hub.data).ok_or(BAD_CELL)?, now))
}

struct HudLayout {
    advertised: u32,
    managed: u32,
    hidden: u32,
    want: u32,
    pending: bool,
    row: Option<TapRow>,
}

impl HudLayout {
    fn parse(hub: &Value) -> Option<Self> {
        let hs = &hub["hs"];
        let pad = &hub["pad"];
        if hub["row"].as_str() != Some("ui")
            || pad["rows"]["ui"].as_u64() != Some(1)
            || !(integer(&pad["sizes"]["ui"], 32, 40).is_some() || pad["sizes"]["ui"] == 60)
        {
            return None;
        }
        let pending = hub["pending"].as_bool()?;
        let elements = hub["els"].as_array()?;
        if !(1..=5).contains(&elements.len()) {
            return None;
        }
        let mut seen = 0;
        let mut mask = 0;
        let mut managed = 0;
        for element in elements {
            let bit = 1 << integer(&element["bit"], 0, 4)?;
            let hidden = element["hidden"].as_bool()?;
            if seen & bit != 0 {
                return None;
            }
            seen |= bit;
            let fixed = match element["id"].as_str()? {
                "minimap" => MINIMAP_BIT,
                "hud" => HUD_BIT,
                "tracker" => TRACKER_BIT,
                "chat" => CHAT_BIT,
                _ => 0,
            };
            if fixed != 0 && bit != fixed {
                return None;
            }
            managed |= fixed;
            if fixed == HUD_BIT {
                if hs["v"].as_str() != Some("hs2") {
                    return None;
                }
                let controller_hidden = match hs.get("ch") {
                    None => false,
                    Some(value) => value.as_bool()?,
                };
                let shared_hidden = match hs.get("bit") {
                    None => false,
                    Some(value) => value.as_bool()?,
                };
                let consistent = match hs.get("c") {
                    None => hidden == controller_hidden,
                    Some(value) => match value.as_str()? {
                        "on" => shared_hidden == hidden && !controller_hidden,
                        "off" => shared_hidden == hidden && controller_hidden,
                        _ => false,
                    },
                };
                if !consistent {
                    return None;
                }
            }
            if hidden {
                mask |= bit;
            }
        }
        let wanted = match hub.get("want") {
            None if !pending => mask,
            None => return None,
            Some(value) => integer(value, 0, 31)?,
        };
        Some(Self {
            advertised: seen,
            managed,
            hidden: mask,
            want: wanted,
            pending,
            row: TapRow::parse(pad, "ui").ok(),
        })
    }
}

const BAD_CELL: &str = "WoW did not publish a unique TapPad cell";
const UNSAFE_CELL: &str = "TapPad cell is outside its safe band";

#[derive(PartialEq)]
struct TapRow {
    width: u32,
    height: u32,
    columns: u32,
    x: f64,
    top: f64,
    cell_width: f64,
    cell_height: f64,
}

impl TapRow {
    fn parse(pad: &Value, row: &str) -> Result<Self, &'static str> {
        let get = || {
            let rows = pad["rows"].as_object()?;
            let index = integer(rows.get(row)?, 0, 55)?;
            // Armada: the pause row is 60 columns wide (its own cells sit at 40-59)
            let total = integer(&pad["cols"], 1, 60)?;
            let size = integer(&pad["sizes"][row], 1, total)?;
            let unique = rows
                .values()
                .filter(|other| other.as_u64() == Some(u64::from(index)))
                .count()
                == 1;
            (pad["v"].as_str() == Some("pad28") && unique).then_some((index, size))
        };
        let (index, columns) = get().ok_or(BAD_CELL)?;

        let dimensions = || {
            Some((
                integer(&pad["pw"], 100, 16384)?,
                integer(&pad["ph"], 100, 16384)?,
            ))
        };
        let (width, height) = dimensions().ok_or("WoW published invalid screen dimensions")?;
        let (w, h) = (f64::from(width), f64::from(height));
        let geometry = || {
            Some((
                number(&pad["x"], 0., w)?,
                number(&pad["y"], 0., h)?,
                number(&pad["cw"], 2., w)?,
                number(&pad["ch"], 2., h)?,
                number(&pad["popupTop"], 0., h)?,
            ))
        };
        let (x, y, cell_width, cell_height, popup) =
            geometry().ok_or("WoW published invalid TapPad geometry")?;
        let offset = match pad.get("off") {
            None => None,
            Some(value) => value
                .as_object()
                .ok_or("WoW published invalid TapPad offsets")?
                .get(row),
        };
        let top = match offset {
            None => y + f64::from(index) * cell_height,
            Some(value) => number(value, 0., h).ok_or(UNSAFE_CELL)?,
        };
        if top + cell_height > popup {
            return Err(UNSAFE_CELL);
        }
        Ok(Self {
            width,
            height,
            columns,
            x,
            top,
            cell_width,
            cell_height,
        })
    }

    fn aim(&self, column: u32) -> Result<TouchAim, &'static str> {
        if column >= self.columns {
            return Err(BAD_CELL);
        }
        let left = self.x + f64::from(column) * self.cell_width;
        let right = left + self.cell_width;
        if right > f64::from(self.width) {
            return Err(UNSAFE_CELL);
        }
        Ok(TouchAim {
            width: self.width,
            height: self.height,
            left,
            top: self.top,
            right,
            bottom: self.top + self.cell_height,
        })
    }
}

fn boot_number(value: &Value) -> Option<u32> {
    integer(value, 0, (1 << 30) - 1)
}

fn integer(value: &Value, first: u32, last: u32) -> Option<u32> {
    let integer = u32::try_from(value.as_u64()?).ok()?;
    (first..=last).contains(&integer).then_some(integer)
}

fn number(value: &Value, first: f64, last: f64) -> Option<f64> {
    let number = value.as_f64()?;
    (first..=last).contains(&number).then_some(number)
}

pub(crate) fn publication_time(line: &[u8], now: SystemTime) -> Option<SystemTime> {
    let fields = LOG_TIME.captures(line)?;
    let parse = |index: usize| {
        std::str::from_utf8(fields.get(index)?.as_bytes())
            .ok()?
            .parse::<i32>()
            .ok()
    };
    let (month, day, hour, minute, second, millis) = (
        parse(1)?,
        parse(2)?,
        parse(3)?,
        parse(4)?,
        parse(5)?,
        parse(6)?,
    );
    let local = local_time(now)?;
    (local.tm_year - 1..=local.tm_year + 1)
        .filter_map(|year| {
            [-1, 0, 1]
                .into_iter()
                .filter_map(|is_dst| {
                    let mut date = libc::tm {
                        tm_year: year,
                        tm_mon: month - 1,
                        tm_mday: day,
                        tm_hour: hour,
                        tm_min: minute,
                        tm_sec: second,
                        tm_isdst: is_dst,
                        ..local
                    };
                    // mktime converts a local calendar time and normalizes date.
                    let secs = u64::try_from(unsafe { libc::mktime(&mut date) }).ok()?;
                    if (
                        date.tm_year,
                        date.tm_mon,
                        date.tm_mday,
                        date.tm_hour,
                        date.tm_min,
                        date.tm_sec,
                    ) != (year, month - 1, day, hour, minute, second)
                    {
                        return None;
                    }
                    UNIX_EPOCH.checked_add(Duration::new(secs, millis as u32 * 1_000_000))
                })
                .min()
        })
        .min_by_key(|at| {
            at.duration_since(now)
                .unwrap_or_else(|error| error.duration())
        })
}

fn local_time(at: SystemTime) -> Option<libc::tm> {
    let seconds = at
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs()
        .try_into()
        .ok()?;
    let mut local = MaybeUninit::<libc::tm>::uninit();
    // localtime_r initializes the supplied structure on success.
    if unsafe { libc::localtime_r(&seconds, local.as_mut_ptr()) }.is_null() {
        return None;
    }
    Some(unsafe { local.assume_init() })
}

#[cfg(test)]
pub(crate) fn test_timestamp(at: SystemTime) -> String {
    tests::prefix(at)
}

#[cfg(test)]
mod tests;
