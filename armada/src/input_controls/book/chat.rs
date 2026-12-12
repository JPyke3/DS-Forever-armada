use super::*;
use crate::world::chat::Available;
pub(crate) use crate::world::chat::Channel;

pub(crate) const MAX_BYTES: usize = 255;

// Older keyboards can still type UTF-8 prefixes, but cannot verify a destination.
pub(in crate::input_controls) fn command_row(
    width: u32,
    columns: &[u32],
) -> Result<(u32, u32), &'static str> {
    match width {
        12 => Ok((26, 12)),
        8 if columns.iter().all(|col| matches!(col, 2 | 3)) => Ok((26, 8)),
        _ => Err(BAD_CELL),
    }
}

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

impl Channel {
    pub(crate) fn label(&self) -> &str {
        match self {
            Self::Say => "Say",
            Self::Yell => "Yell",
            Self::Party => "Party",
            Self::Raid => "Raid",
            Self::Guild => "Guild",
            Self::Named(name) | Self::Whisper(name) => name,
        }
    }

    fn wire(&self) -> (&'static str, u32, u32) {
        match self {
            Self::Say => ("SAY", 16, 5),
            Self::Party => ("PARTY", 17, 6),
            Self::Raid => ("RAID", 18, 7),
            Self::Guild => ("GUILD", 19, 8),
            Self::Yell => ("YELL", 20, 9),
            Self::Whisper(_) => ("WHISPER", 22, 10),
            Self::Named(_) => ("CHANNEL", 11, 11),
        }
    }

    fn recipient(&self, can: &Available) -> Option<Recipient> {
        match self {
            Self::Named(name) => can.joined(name).map(|joined| Recipient {
                text: joined.number.to_string(),
                joined_name: Some(joined.full_name.clone()),
            }),
            Self::Whisper(name) => Some(Recipient {
                text: name.clone(),
                joined_name: None,
            }),
            _ => None,
        }
    }
}

#[derive(PartialEq, Eq)]
struct Recipient {
    text: String,
    joined_name: Option<String>,
}

fn matches_buffer(doc: &Map<String, Value>, len: &str, hash: &str, text: &str) -> bool {
    let expected = text
        .bytes()
        .fold(0u64, |h, b| (h * 31 + u64::from(b)) % 16777213);
    doc.get(len).and_then(Value::as_u64) == Some(text.len() as u64)
        && doc.get(hash).and_then(Value::as_u64) == Some(expected)
}

fn letters(body: &str, check: PadCell) -> VecDeque<PadCell> {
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
    cells.push_back(check);
    cells
}

#[derive(Clone, Copy)]
enum Buffer {
    Recipient,
    Body,
}

enum Phase {
    Clear,
    Typing(Buffer, VecDeque<PadCell>),
    Check(Buffer),
    Ready { expires: SystemTime },
    Sent,
}

struct Submission {
    channel: Channel,
    group: &'static str,
    body: String,
    recipient: Option<Recipient>,
    capture: SystemTime,
    phase: Phase,
    since: SystemTime,
    cancelled: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct Feed {
    session: Option<(u64, Available)>,
    last: u64,
    pending: Option<Submission>,
    result: Option<Result<(Channel, String), &'static str>>,
}

impl Feed {
    pub(super) fn cancel(&mut self) {
        if let Some(s) = self.pending.take() {
            s.cancelled.store(true, Ordering::Release);
            self.result = Some(Err(if matches!(s.phase, Phase::Sent) {
                "Send unconfirmed. Check WoW before trying again."
            } else {
                "Send cancelled. Check your draft and channel."
            }));
        }
    }

    pub(super) fn interrupted(&mut self) -> Self {
        self.cancel();
        Self {
            result: self.result.take().filter(Result::is_err),
            ..Self::default()
        }
    }

    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: SystemTime) {
        match doc.get("type").and_then(Value::as_str) {
            Some("chat") => {
                let session = doc
                    .get("chat")
                    .filter(|c| c["v"] == "chat43")
                    .and_then(|c| Some((c["s"].as_u64()?, Available::read(c)?)));
                if self.session.as_ref().map(|s| s.0) != session.as_ref().map(|s| s.0) {
                    self.cancel();
                    self.last = 0;
                } else if let Some(s) = &self.pending
                    && let Some((_, can)) = &session
                    && (can.group.wire().0 != s.group
                        || !can.allows(&s.channel)
                        || s.channel.recipient(can) != s.recipient)
                {
                    self.cancel();
                }
                self.session = session;
                return;
            }
            Some("chatq") => {
                // A type change can arrive after the body check, before the send tap.
                if let Some(s) = &self.pending
                    && stamp >= s.since
                    && !(matches!(s.phase, Phase::Clear)
                        && doc.get("v").is_some_and(|v| v == "chat43")
                        && doc.get("op").is_some_and(|v| v == "type")
                        && doc.get("ok").is_some_and(|v| v == true)
                        && doc.get("ty").and_then(Value::as_str) == Some(s.channel.wire().0))
                {
                    self.cancel();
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
        let op = doc.get("op").and_then(Value::as_str);
        let row = doc.get("row").and_then(Value::as_str);
        let matches =
            |key: &str, expected: u64| doc.get(key).and_then(Value::as_u64) == Some(expected);
        if !doc.get("ok").is_some_and(|v| v == true)
            || doc.get("ty").and_then(Value::as_str) != Some(s.channel.wire().0)
            || doc.contains_key("field")
        {
            self.cancel();
            return;
        }
        let body = doc.get("into").is_some_and(|v| v == "body");
        let target_ok = s
            .recipient
            .as_ref()
            .is_none_or(|target| matches_buffer(doc, "tlen", "th", &target.text));
        match (&s.phase, op) {
            (Phase::Clear, Some("clear"))
                if body
                    && row == Some("chq")
                    && matches("len", 0)
                    && matches("h", 0)
                    && matches("col", 13) =>
            {
                s.phase = if let Some(recipient) = &s.recipient {
                    let mut keys = letters(&recipient.text, ("chq", 15));
                    keys.push_front(("chq", 13));
                    keys.push_front(("chq", 14));
                    Phase::Typing(Buffer::Recipient, keys)
                } else {
                    Phase::Typing(Buffer::Body, letters(&s.body, ("chcmd", 4)))
                };
            }
            (Phase::Check(Buffer::Recipient), Some("body")) => {
                if body
                    && target_ok
                    && row == Some("chq")
                    && matches("col", 15)
                    && matches_buffer(doc, "len", "h", "")
                {
                    s.phase = Phase::Typing(Buffer::Body, letters(&s.body, ("chcmd", 4)));
                } else {
                    self.cancel();
                }
            }
            (Phase::Check(Buffer::Body), Some("body")) => {
                let checked = doc.get("checked").unwrap_or(&Value::Null);
                let target = s
                    .recipient
                    .as_ref()
                    .map_or("", |target| target.text.as_str());
                let joined_name = s
                    .recipient
                    .as_ref()
                    .and_then(|target| target.joined_name.as_deref());
                if body
                    && target_ok
                    && row == Some("chcmd")
                    && matches("col", 4)
                    && matches_buffer(doc, "len", "h", &s.body)
                    && checked["body"].as_str() == Some(s.body.as_str())
                    && checked["target"].as_str() == Some(target)
                    && checked["channelName"].as_str() == joined_name
                    && checked["group"].as_str() == Some(s.group)
                {
                    s.phase = Phase::Ready {
                        expires: stamp + POST_TIME,
                    };
                } else {
                    self.cancel();
                }
            }
            (Phase::Sent, Some("send"))
                if body
                    && target_ok
                    && row == Some("chcmd")
                    && matches("len", 0)
                    && matches("h", 0)
                    && matches("col", u64::from(s.channel.wire().2)) =>
            {
                self.result = Some(Ok((s.channel.clone(), std::mem::take(&mut s.body))));
                self.pending = None;
            }
            (Phase::Ready { .. }, _) => self.cancel(),
            (Phase::Typing(Buffer::Recipient, _) | Phase::Check(Buffer::Recipient), _) => {}
            _ if !body || (!matches!(s.phase, Phase::Clear) && !target_ok) => self.cancel(),
            _ => {}
        }
    }
}

impl InputControls {
    pub(crate) fn chat_capture(&self) -> Option<SystemTime> {
        let now = Clock::now();
        let hub = self.state.fresh_hub(now).ok()?;
        taps(hub, now, "chcmd", &[4]).ok()?;
        let chat = &self.state.book.chat;
        (chat.session.is_some() && chat.pending.is_none()).then(|| self.book_capture(Page::Chat))?
    }

    pub(crate) fn cancel_chat(&mut self) {
        self.state.book.chat.cancel();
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
        let (_, can) = chat.session.as_ref().ok_or("Waiting for WoW chat…")?;
        if !can.allows(&channel)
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
        let (_, type_column, send_column) = channel.wire();
        taps(hub, now, "chcmd", &[4, send_column])?;
        let group = can.group.wire().0;
        let recipient = channel.recipient(can);
        let cancelled = Arc::new(AtomicBool::new(false));
        self.post_chat(
            &[("chq", type_column), ("chq", 15), ("chq", 13)],
            Arc::clone(&cancelled),
            now,
            None,
        )?;
        self.state.book.chat.pending = Some(Submission {
            channel,
            group,
            body,
            recipient,
            capture,
            phase: Phase::Clear,
            since: now.wall,
            cancelled,
        });
        Ok(())
    }

    pub(in crate::input_controls) fn advance_chat(&mut self, now: Clock) {
        let Some(s) = &self.state.book.chat.pending else {
            return;
        };
        if !self
            .capture_at(Page::Chat, now)
            .is_some_and(|visit| visit.opened == s.capture)
            || !self
                .state
                .fresh_hub(now)
                .is_ok_and(|hub| hub.data["typing"] == false)
            || now.wall >= s.since + FRESH_TIME
            || matches!(s.phase, Phase::Ready { expires } if now.wall >= expires)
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
        let (cells, expires) = match &mut s.phase {
            Phase::Typing(buffer, keys) => {
                // Bound each batch to fit the transport's three-second tap deadline.
                let chunk = keys.drain(..keys.len().min(6)).collect();
                if keys.is_empty() {
                    s.phase = Phase::Check(*buffer);
                }
                (chunk, None)
            }
            Phase::Ready { expires } => {
                let expires = *expires;
                s.phase = Phase::Sent;
                (vec![("chcmd", s.channel.wire().2)], Some(expires))
            }
            _ => return,
        };
        s.since = now.wall;
        let cancelled = Arc::clone(&s.cancelled);
        if let Err(why) = self.post_chat(&cells, cancelled, now, expires) {
            self.state.book.failed(why.into());
        }
    }

    fn post_chat(
        &mut self,
        cells: &[PadCell],
        cancelled: Arc<AtomicBool>,
        now: Clock,
        expires: Option<SystemTime>,
    ) -> Result<(), &'static str> {
        let hub = self.state.fresh_hub(now)?;
        let mut batch = Vec::new();
        for &(row, col) in cells {
            let mut tap = taps(hub, now, row, &[col])?.pop().unwrap();
            if let Some(expires) = expires {
                tap.expires = tap.expires.min(expires);
            }
            batch.push(((row, col), tap));
        }
        self.send(
            Dispatch::Spaced {
                taps: batch,
                cancelled: Some(cancelled),
            },
            PostOrigin::Book,
            now.steady,
        )
        .map_err(|_| "WoW chat is unavailable.")
    }
}
