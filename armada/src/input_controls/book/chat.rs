use super::*;

pub(crate) const MAX_BYTES: usize = 255;

pub(crate) fn validate(text: &str) -> Result<(), &'static str> {
    if text.trim().is_empty() {
        return Err("Write a message first.");
    }
    if text.len() > MAX_BYTES {
        return Err("WoW chat accepts up to 255 UTF-8 bytes.");
    }
    if text.trim_start().starts_with('/') {
        return Err("Enter slash commands in WoW.");
    }
    if text.contains('|')
        || text
            .chars()
            .any(|ch| ch.is_control() || (ch.is_whitespace() && ch != ' '))
    {
        return Err("Use one line of plain chat text.");
    }
    Ok(())
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Channel {
    #[default]
    Say,
    Party,
    Raid,
}

impl Channel {
    pub(crate) fn group(chat: &Value) -> Option<Self> {
        let can = &chat["can"];
        let party = can["party"].as_bool()?;
        Some(if can["raid"].as_bool()? {
            Self::Raid
        } else if party {
            Self::Party
        } else {
            Self::Say
        })
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Say => "Say",
            Self::Party => "Party",
            Self::Raid => "Raid",
        }
    }

    fn column(self) -> u32 {
        match self {
            Self::Say => 16,
            Self::Party => 17,
            Self::Raid => 18,
        }
    }
}

fn letters(body: &str) -> VecDeque<PadCell> {
    let mut cells = VecDeque::new();
    for byte in body.bytes() {
        let code = if byte >= 128 {
            cells.push_back(("chcmd", if byte >= 192 { 3 } else { 2 }));
            32 + u32::from(byte & 63)
        } else {
            u32::from(byte)
        };
        cells.push_back(match code {
            32..=47 => ("chq", code - 8),
            48..=87 => ("chr", code - 48),
            _ => ("chs", code - 88),
        });
    }
    cells.push_back(("chq", 15));
    cells
}

enum Phase {
    Clear,
    Typing(VecDeque<PadCell>),
    Check,
    Ready,
    Sent,
}

struct Submission {
    channel: Channel,
    body: String,
    phase: Phase,
    since: SystemTime,
}

#[derive(Default)]
pub(super) struct Feed {
    session: Option<(u64, Channel)>,
    last: u64,
    pending: Option<Submission>,
    result: Option<Result<(Channel, String), &'static str>>,
}

impl Feed {
    pub(super) fn cancel(&mut self) {
        if let Some(s) = self.pending.take() {
            self.result = Some(Err(if matches!(s.phase, Phase::Sent) {
                "Send unconfirmed. Check WoW before trying again."
            } else {
                "Send cancelled. Check your draft and channel."
            }));
        }
    }

    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: SystemTime) {
        match doc.get("type").and_then(Value::as_str) {
            Some("chat") => {
                let session = doc
                    .get("chat")
                    .filter(|c| c["v"] == "chat43")
                    .and_then(|c| Some((c["s"].as_u64()?, Channel::group(c)?)));
                if session != self.session {
                    self.cancel();
                    if self.session.map(|s| s.0) != session.map(|s| s.0) {
                        self.last = 0;
                    }
                    self.session = session;
                }
                return;
            }
            Some("chatt") if doc.get("v").is_some_and(|v| v == "chat43") => {}
            _ => return,
        }
        let Some(n) = doc
            .get("n")
            .and_then(Value::as_u64)
            .filter(|n| *n > self.last)
        else {
            return;
        };
        self.last = n;
        let Some(s) = &mut self.pending else { return };
        if stamp < s.since {
            return;
        }
        let op = doc
            .get("op")
            .filter(|_| doc.get("row").is_some_and(|r| r == "chq"))
            .and_then(Value::as_str);
        let matches =
            |key: &str, expected: u64| doc.get(key).and_then(Value::as_u64) == Some(expected);
        if !doc.get("ok").is_some_and(|v| v == true)
            || !doc
                .get("ty")
                .and_then(Value::as_str)
                .is_some_and(|ty| ty.eq_ignore_ascii_case(s.channel.label()))
            || !doc.get("into").is_some_and(|v| v == "body")
            || doc.contains_key("field")
        {
            self.cancel();
            return;
        }
        match (&s.phase, op) {
            (Phase::Clear, Some("clear"))
                if matches("len", 0) && matches("h", 0) && matches("col", 13) =>
            {
                s.phase = Phase::Typing(letters(&s.body));
            }
            (Phase::Check, Some("body")) => {
                let hash = s
                    .body
                    .bytes()
                    .fold(0u64, |h, b| (h * 31 + u64::from(b)) % 16777213);
                if matches("len", s.body.len() as u64) && matches("h", hash) && matches("col", 15) {
                    s.phase = Phase::Ready;
                } else {
                    self.cancel();
                }
            }
            (Phase::Sent, Some("send"))
                if matches("len", 0) && matches("h", 0) && matches("col", 23) =>
            {
                self.result = Some(Ok((s.channel, std::mem::take(&mut s.body))));
                self.pending = None;
            }
            (Phase::Ready, _) => self.cancel(),
            _ => {}
        }
    }
}

impl InputControls {
    pub(crate) fn chat_capture(&self) -> Option<SystemTime> {
        let chat = &self.state.book.chat;
        (chat.session.is_some() && chat.pending.is_none()).then(|| self.book_capture(Page::Chat))?
    }

    pub(crate) fn take_chat_result(&mut self) -> Option<Result<(Channel, String), &'static str>> {
        self.state.book.chat.result.take()
    }

    pub(crate) fn submit_chat(
        &mut self,
        capture: SystemTime,
        channel: Channel,
        body: String,
    ) -> Result<(), &'static str> {
        self.submit_chat_at(capture, channel, body, Clock::now())
    }

    pub(in crate::input_controls) fn submit_chat_at(
        &mut self,
        capture: SystemTime,
        channel: Channel,
        body: String,
        now: Clock,
    ) -> Result<(), &'static str> {
        validate(&body)?;
        let chat = &self.state.book.chat;
        if !chat
            .session
            .is_some_and(|(_, g)| channel == g || channel == Channel::Say)
            || !self
                .capture_at(Page::Chat, now)
                .is_some_and(|v| v.opened == capture)
        {
            return Err("Check the current chat channel.");
        }
        if chat.pending.is_some() || !self.book_idle(now) {
            return Err("WoW is busy. Try again.");
        }
        let hub = self.state.fresh_hub(now)?;
        if hub.data["typing"] != false {
            return Err("Finish typing in WoW first.");
        }
        self.post_chat(&[("chq", channel.column()), ("chq", 15), ("chq", 13)], now)?;
        self.state.book.chat.pending = Some(Submission {
            channel,
            body,
            phase: Phase::Clear,
            since: now.wall,
        });
        Ok(())
    }

    pub(in crate::input_controls) fn advance_chat(&mut self, now: Clock) {
        let Some(s) = &self.state.book.chat.pending else {
            return;
        };
        if self.capture_at(Page::Chat, now).is_none()
            || !self
                .state
                .fresh_hub(now)
                .is_ok_and(|hub| hub.data["typing"] == false)
            || now.wall >= s.since + FRESH_TIME
        {
            self.state.book.chat.cancel();
            return;
        }
        if !self.book_idle(now) {
            return;
        }
        let Some(s) = &mut self.state.book.chat.pending else {
            return;
        };
        let cells = match &mut s.phase {
            Phase::Typing(keys) => {
                // Bound each batch to fit the transport's three-second tap deadline.
                let chunk = keys.drain(..keys.len().min(6)).collect();
                if keys.is_empty() {
                    s.phase = Phase::Check;
                }
                chunk
            }
            Phase::Ready => {
                s.phase = Phase::Sent;
                vec![("chq", 23)]
            }
            _ => return,
        };
        s.since = now.wall;
        if let Err(why) = self.post_chat(&cells, now) {
            self.state.book.failed(why.into());
        }
    }

    fn post_chat(&mut self, cells: &[PadCell], now: Clock) -> Result<(), &'static str> {
        let hub = self.state.fresh_hub(now)?;
        let mut batch = Vec::new();
        for &(row, col) in cells {
            let tap = taps(hub, now, row, &[col])?.pop().unwrap();
            batch.push(((row, col), tap));
        }
        self.send(Dispatch::Spaced(batch), PostOrigin::Book, now.steady)
            .map_err(|_| "WoW chat is unavailable.")
    }
}
