//! What two DICCs say to each other. Pure, so the format has tests and a stranger's bytes can't hurt.

use crate::fight::{Card, Event, Source};

const MARK: [u8; 4] = *b"DICC";
/// Raise this whenever the messages change. Everyone needs the same one: a DICC with another version
/// counts as not up.
const VERSION: u8 = 3;
const HELLO: u8 = 0;
const EVENTS: u8 = 1;
const CARD: u8 = 2;
/// Longest batch of events in one message.
pub const BATCH: usize = 256;
const LONGEST_NAME: usize = 64;
/// Sources on one card. Nobody uses this many in a fight.
const MOST_SOURCES: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// "I'm here", said every few seconds, with my character's name.
    Hello(String),
    Events(Vec<Event>),
    /// What my card adds up to right now, for someone who wasn't there from the start.
    Card(Card),
}

fn source_code(source: Source) -> (u8, i32) {
    match source {
        Source::Other => (0, 0),
        Source::Weapon(id) => (1, id),
        Source::Spell(id) => (2, id),
        Source::Item(id) => (3, id),
        Source::Talisman(id) => (4, id),
        Source::Armor(id) => (5, id),
        Source::Status(id) => (6, id.into()),
        Source::Burn(id) => (7, id),
        Source::SpiritAsh(id) => (8, id),
    }
}

fn source_from(kind: u8, id: i32) -> Option<Source> {
    Some(match kind {
        0 => Source::Other,
        1 => Source::Weapon(id),
        2 => Source::Spell(id),
        3 => Source::Item(id),
        4 => Source::Talisman(id),
        5 => Source::Armor(id),
        6 => Source::Status(id.try_into().ok()?),
        7 => Source::Burn(id),
        8 => Source::SpiritAsh(id),
        _ => return None,
    })
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = MARK.to_vec();
        out.push(VERSION);
        match self {
            Message::Hello(name) => {
                out.push(HELLO);
                out.extend(name.as_bytes());
            }
            Message::Events(events) => {
                out.push(EVENTS);
                for event in events {
                    let (what, (kind, id), amount) = match *event {
                        Event::Dealt(source, n) => (0, source_code(source), n),
                        Event::Burned(source, n) => (1, source_code(source), n),
                        Event::Taken(n) => (2, (0, 0), n),
                        Event::Healed(n) => (3, (0, 0), n),
                        Event::Regen(n) => (4, (0, 0), n),
                    };
                    out.extend([what, kind]);
                    out.extend(id.to_le_bytes());
                    out.extend(amount.to_le_bytes());
                }
            }
            Message::Card(card) => {
                out.push(CARD);
                out.extend(card.number.to_le_bytes());
                out.push(card.boss.into());
                out.extend(card.taken.to_le_bytes());
                out.extend(card.healed.to_le_bytes());
                out.extend(card.active.to_le_bytes());
                for (source, damage) in card.dealt.iter().take(MOST_SOURCES) {
                    let (kind, id) = source_code(*source);
                    out.push(kind);
                    out.extend(id.to_le_bytes());
                    out.extend(damage.to_le_bytes());
                }
            }
        }
        out
    }

    /// None for anything that isn't exactly this format.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(&MARK)?.strip_prefix(&[VERSION])?;
        let (kind, body) = rest.split_first()?;
        match *kind {
            HELLO if body.len() <= LONGEST_NAME => Some(Message::Hello(std::str::from_utf8(body).ok()?.into())),
            EVENTS if body.len() % 10 == 0 && body.len() <= BATCH * 10 => body.chunks_exact(10).map(event_from).collect::<Option<_>>().map(Message::Events),
            CARD => card_from(body).map(Message::Card),
            _ => None,
        }
    }
}

/// The next `N` bytes, which are then gone from `bytes`.
fn next<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (first, rest) = bytes.split_first_chunk::<N>()?;
    *bytes = rest;
    Some(*first)
}

fn card_from(mut bytes: &[u8]) -> Option<Card> {
    let b = &mut bytes;
    let total = |b: &mut &[u8]| Some(i64::from_le_bytes(next(b)?)).filter(|n| *n >= 0);
    let (number, [boss]) = (u32::from_le_bytes(next(b)?), next(b)?);
    let (taken, healed) = (total(b)?, total(b)?);
    let active = Some(f64::from_le_bytes(next(b)?)).filter(|a| a.is_finite() && *a >= 0.0)?;
    let mut dealt = Vec::new();
    while !b.is_empty() && dealt.len() < MOST_SOURCES {
        let [kind] = next(b)?;
        dealt.push((source_from(kind, i32::from_le_bytes(next(b)?))?, total(b)?));
    }
    b.is_empty().then_some(Card { number, boss: boss != 0, taken, healed, active, dealt })
}

fn event_from(bytes: &[u8]) -> Option<Event> {
    let number = |at: usize| Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let (source, amount) = (source_from(bytes[1], number(2)?)?, number(6)?);
    if amount <= 0 {
        return None;
    }
    Some(match bytes[0] {
        0 => Event::Dealt(source, amount),
        1 => Event::Burned(source, amount),
        2 => Event::Taken(amount),
        3 => Event::Healed(amount),
        4 => Event::Regen(amount),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_the_trip() {
        let sources = [Source::Other, Source::Weapon(177_760_100), Source::Spell(4602), Source::Item(300), Source::Talisman(9040), Source::Armor(230_000), Source::Status(260), Source::Burn(9020), Source::SpiritAsh(121_000_000)];
        let mut events: Vec<Event> = sources.iter().flat_map(|s| [Event::Dealt(*s, 41), Event::Burned(*s, i32::MAX)]).collect();
        events.extend([Event::Taken(496), Event::Healed(1), Event::Regen(11)]);
        let card = Card { number: 7, boss: true, taken: 496, healed: i64::MAX, active: 61.25, dealt: sources.iter().map(|s| (*s, 5_000_000_000)).collect() };
        for message in [Message::Card(card), Message::Card(Card::default()), Message::Events(events), Message::Hello("Aldric".into()), Message::Hello("Ænima 二".into()), Message::Events(vec![])] {
            assert_eq!(Message::decode(&message.encode()), Some(message));
        }
    }

    #[test]
    fn ignores_anything_else() {
        let good = Message::Events(vec![Event::Dealt(Source::Weapon(1), 5)]).encode();
        let changed = |at: usize, to: u8| { let mut b = good.clone(); b[at] = to; b };
        for bad in [vec![], b"DICC".to_vec(), good[..good.len() - 1].to_vec(), changed(0, b'X'), changed(4, VERSION - 1), changed(4, VERSION + 1), changed(5, 9), changed(6, 9), changed(7, 77), changed(15, 0xff)] {
            assert_eq!(Message::decode(&bad), None, "{bad:?}");
        }
        let card = |active, damage| Message::Card(Card { number: 1, active, dealt: vec![(Source::Other, damage)], ..Card::default() }).encode();
        let whole = card(1.0, 5);
        assert!(Message::decode(&whole).is_some());
        for bad in [whole[..whole.len() - 1].to_vec(), whole[..20].to_vec(), card(f64::NAN, 5), card(-1.0, 5), card(1.0, -5)] {
            assert_eq!(Message::decode(&bad), None, "{bad:?}");
        }
    }
}
