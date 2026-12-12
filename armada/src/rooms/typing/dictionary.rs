use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

struct Dictionary {
    ranked: Vec<&'static str>,
    rank: HashMap<&'static str, usize>,
    common: usize,
    protected: HashSet<&'static str>,
}

static WORDS: LazyLock<Dictionary> = LazyLock::new(|| {
    let mut ranked = Vec::new();
    let mut rank = HashMap::new();
    let mut protected = HashSet::new();
    let mut common = 0;
    let mut rank_words = true;
    // Android tools/typing_words.txt at 4e4d409d4, in the original frequency order.
    for line in include_str!("words.txt").lines() {
        if line.starts_with('#') {
            if line.starts_with("# tier 3") {
                common = ranked.len();
            }
            if line.starts_with("# chat slang") {
                rank_words = false;
            }
            continue;
        }
        for w in line.split_ascii_whitespace() {
            if !rank_words || !w.bytes().all(|c| c.is_ascii_lowercase()) {
                protected.insert(w);
            } else if !rank.contains_key(w) {
                rank.insert(w, ranked.len());
                ranked.push(w);
            }
        }
    }
    Dictionary {
        ranked,
        rank,
        common,
        protected,
    }
});

pub(super) fn known(word: &str) -> bool {
    WORDS.rank.contains_key(word) || WORDS.protected.contains(word)
}

pub(super) fn completions<'a>() -> impl Iterator<Item = &'a str> {
    WORDS.ranked.iter().copied()
}

fn cost(piece: &str) -> Option<f32> {
    let rank = match piece {
        "a" | "i" => 5,
        "ok" | "okay" | "lol" | "lmao" | "lfg" | "lfm" | "brb" | "afk" | "gg" | "ty" | "thx"
        | "pls" | "plz" | "idk" | "omg" | "btw" | "wts" | "wtb" | "wtt" | "omw" | "nvm" | "tbh"
        | "imo" | "ngl" | "haha" | "hehe" | "np" | "dps" | "rn" | "atm" | "asap" | "grats"
        | "gratz" | "congrats" | "bro" | "dude" | "bruh" | "yall" | "gonna" | "wanna" | "gotta"
        | "kinda" | "dunno" | "lemme" | "gimme" | "im" | "ive" | "dont" | "cant" | "wont"
        | "lets" | "thats" | "whats" => WORDS.rank.get(piece).copied().unwrap_or(400).min(400),
        _ => {
            let rank = *WORDS.rank.get(piece)?;
            if piece.len() == 1 || (piece.len() <= 3 && rank >= WORDS.common) {
                return None;
            }
            rank
        }
    };
    Some((rank as f32 + 30.).ln() + if piece.len() == 1 { 2.5 } else { 0.5 })
}

fn split(w: &str) -> Option<String> {
    let mut best = f32::INFINITY;
    let mut cuts = None;
    for i in 1..w.len() {
        let Some(a) = cost(&w[..i]) else { continue };
        if let Some(b) = cost(&w[i..])
            && a + b < best
        {
            best = a + b;
            cuts = Some((i, None));
        }
        for j in i + 1..w.len() {
            if let (Some(b), Some(c)) = (cost(&w[i..j]), cost(&w[j..]))
                && a + b + c < best
            {
                best = a + b + c;
                cuts = Some((i, Some(j)));
            }
        }
    }
    let (i, j) = cuts?;
    let mut text = w.to_owned();
    if let Some(j) = j {
        text.insert(j, ' ');
    }
    text.insert(i, ' ');
    Some(text)
}

fn one_edit(a: &[u8], b: &[u8], swap_only: bool) -> bool {
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let i = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[i..], &b[i..]);
    if a.len() == b.len() && a.len() >= 2 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..] {
        return true;
    }
    if swap_only {
        return false;
    }
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Equal => !a.is_empty() && a[1..] == b[1..],
        std::cmp::Ordering::Less => a == &b[1..],
        std::cmp::Ordering::Greater => &a[1..] == b,
    }
}

pub(super) fn correction(w: &str) -> Option<String> {
    if !(3..=24).contains(&w.len()) || !w.bytes().all(|c| c.is_ascii_lowercase()) || known(w) {
        return None;
    }
    if w.len() >= 4
        && let Some(split) = split(w)
    {
        return Some(split);
    }
    let short = w.len() <= 4;
    let limit = if short {
        WORDS.common
    } else {
        WORDS.ranked.len()
    };
    let candidate = WORDS.ranked[..limit]
        .iter()
        .position(|other| one_edit(w.as_bytes(), other.as_bytes(), short))?;
    Some(WORDS.ranked[candidate].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_corrections_and_missing_spaces_need_no_checker() {
        for (typed, want) in [
            ("higuys", "hi guys"),
            ("thankyou", "thank you"),
            ("whereareyou", "where are you"),
            ("needatank", "need a tank"),
            ("imgoing", "im going"),
            ("okthanks", "ok thanks"),
            ("ggwell", "gg well"),
            ("onmyway", "on my way"),
            ("teh", "the"),
            ("jsut", "just"),
            ("becuase", "because"),
            ("thnks", "thanks"),
        ] {
            assert_eq!(correction(typed).as_deref(), Some(want), "{typed}");
        }
        for word in [
            "together",
            "therapist",
            "backpack",
            "stormwind",
            "hearthstone",
            "padlock",
            "habitat",
            "toppings",
            "carpet",
            "lfg",
            "wts",
            "brb",
            "dps",
        ] {
            assert_eq!(correction(word), None, "{word}");
        }
    }
}
