//! What two DICCs say to each other. Pure, so the format has tests and a stranger's bytes can't hurt.

use crate::credit::{Blow, Wound};
use crate::fight::{Card, Event, Source};

const MARK: [u8; 4] = *b"DICC";
/// Raise this whenever the messages change. Everyone needs the same one: a DICC with another version
/// counts as not up.
const VERSION: u8 = 7;
const HELLO: u8 = 0;
const EVENTS: u8 = 1;
const CARD: u8 = 2;
const WOUNDS: u8 = 3;
/// Longest batch of events or wounds in one message.
pub const BATCH: usize = 256;
const LONGEST_NAME: usize = 64;
/// Sources on one card. Nobody uses this many in a fight.
const MOST_SOURCES: usize = 256;
/// Bosses on one card. Nobody meets this many in a fight.
const MOST_BOSSES: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// "I'm here", said every few seconds, with my character's name.
    Hello(String),
    Events(Vec<Event>),
    /// What my card adds up to right now, for someone who wasn't there from the start.
    Card(Card),
    /// What other players did to me, for them to count.
    Wounds(Vec<Wound>),
}

fn put_source(out: &mut Vec<u8>, source: Source) {
    let (kind, id) = match source {
        Source::Other => (0, 0),
        Source::Weapon(id) => (1, id),
        Source::Spell(id) => (2, id),
        Source::Item(id) => (3, id),
        Source::Talisman(id) => (4, id),
        Source::Armor(id) => (5, id),
        Source::Status(id) => (6, id.into()),
        Source::Burn(id) => (7, id),
        Source::SpiritAsh(id) => (8, id),
        Source::Skill(id) => (9, id),
        Source::Deflect => (10, 0),
        Source::Enemy(id, _) => (11, id),
        Source::Fall => (12, 0),
    };
    out.push(kind);
    out.extend(id.to_le_bytes());
    if let Source::Enemy(_, which) = source {
        out.extend(which.to_le_bytes());
    }
}

fn source_from(bytes: &mut &[u8]) -> Option<Source> {
    let ([kind], id) = (next(bytes)?, i32::from_le_bytes(next(bytes)?));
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
        9 => Source::Skill(id),
        10 => Source::Deflect,
        11 => Source::Enemy(id, u64::from_le_bytes(next(bytes)?)),
        12 => Source::Fall,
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
                    let (what, source, amount) = match *event {
                        Event::Dealt(source, n) => (0, source, n),
                        Event::Burned(source, n) => (1, source, n),
                        Event::Taken(source, n) => (2, source, n),
                        Event::Healed(source, n) => (3, source, n),
                        Event::Regen(n) => (4, Source::Other, n),
                        Event::Worn(source, n) => (5, source, n),
                        Event::Drained(n) => (6, Source::Other, n),
                    };
                    out.push(what);
                    put_source(&mut out, source);
                    out.extend(amount.to_le_bytes());
                }
            }
            Message::Card(card) => {
                out.push(CARD);
                out.extend(card.number.to_le_bytes());
                out.push(card.boss.into());
                let bosses = &card.bosses[..card.bosses.len().min(MOST_BOSSES)];
                out.push(bosses.len() as u8);
                bosses.iter().for_each(|b| out.extend(b.to_le_bytes()));
                out.extend(card.taken.to_le_bytes());
                out.extend(card.healed.to_le_bytes());
                out.extend(card.active.to_le_bytes());
                for (source, damage) in card.dealt.iter().take(MOST_SOURCES) {
                    put_source(&mut out, *source);
                    out.extend(damage.to_le_bytes());
                }
            }
            Message::Wounds(wounds) => {
                out.push(WOUNDS);
                for wound in wounds {
                    let (kind, id, more) = match wound.blow {
                        Blow::Hit { attack, weapon } => (0, attack, weapon),
                        Blow::Effect { id, state } => (1, id, state.into()),
                    };
                    out.extend(wound.by.to_le_bytes());
                    out.push(kind);
                    [id, more, wound.lost].iter().for_each(|n| out.extend(n.to_le_bytes()));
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
            EVENTS => all_of(body, event_from).map(Message::Events),
            CARD => card_from(body).map(Message::Card),
            WOUNDS => all_of(body, wound_from).map(Message::Wounds),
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
    let (number, [boss], [count]) = (u32::from_le_bytes(next(b)?), next(b)?, next(b)?);
    if usize::from(count) > MOST_BOSSES {
        return None;
    }
    let bosses = (0..count).map(|_| next(b).map(i32::from_le_bytes)).collect::<Option<Vec<_>>>()?;
    let (taken, healed) = (total(b)?, total(b)?);
    let active = Some(f64::from_le_bytes(next(b)?)).filter(|a| a.is_finite() && *a >= 0.0)?;
    let mut dealt = Vec::new();
    while !b.is_empty() && dealt.len() < MOST_SOURCES {
        dealt.push((source_from(b)?, total(b)?));
    }
    b.is_empty().then_some(Card { number, boss: boss != 0, bosses, taken, healed, active, dealt })
}

/// One after the other until the bytes run out, up to a whole batch.
fn all_of<T>(mut bytes: &[u8], one: fn(&mut &[u8]) -> Option<T>) -> Option<Vec<T>> {
    let mut all = Vec::new();
    while !bytes.is_empty() && all.len() < BATCH {
        all.push(one(&mut bytes)?);
    }
    bytes.is_empty().then_some(all)
}

fn wound_from(bytes: &mut &[u8]) -> Option<Wound> {
    let (by, [kind]) = (u64::from_le_bytes(next(bytes)?), next(bytes)?);
    let [id, more, lost] = [next(bytes)?, next(bytes)?, next(bytes)?].map(i32::from_le_bytes);
    let blow = match kind {
        0 => Blow::Hit { attack: id, weapon: more },
        1 => Blow::Effect { id, state: more.try_into().ok()? },
        _ => return None,
    };
    (lost > 0).then_some(Wound { by, blow, lost })
}

fn event_from(bytes: &mut &[u8]) -> Option<Event> {
    let ([what], source, amount) = (next(bytes)?, source_from(bytes)?, i32::from_le_bytes(next(bytes)?));
    if amount <= 0 {
        return None;
    }
    Some(match what {
        0 => Event::Dealt(source, amount),
        1 => Event::Burned(source, amount),
        2 => Event::Taken(source, amount),
        3 => Event::Healed(source, amount),
        4 => Event::Regen(amount),
        5 => Event::Worn(source, amount),
        6 => Event::Drained(amount),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_the_trip() {
        let sources = [Source::Other, Source::Weapon(177_760_100), Source::Spell(4602), Source::Item(300), Source::Talisman(9040), Source::Armor(230_000), Source::Status(260), Source::Burn(9020), Source::SpiritAsh(121_000_000), Source::Skill(302), Source::Deflect, Source::Enemy(43_111_110, u64::MAX - 1), Source::Fall];
        let mut events: Vec<Event> = sources.iter().flat_map(|s| [Event::Dealt(*s, 41), Event::Burned(*s, i32::MAX), Event::Taken(*s, 496), Event::Worn(*s, 3), Event::Healed(*s, 1)]).collect();
        events.extend([Event::Drained(6), Event::Regen(11)]);
        let card = Card { number: 7, boss: true, bosses: vec![904_730_000, -1], taken: 496, healed: i64::MAX, active: 61.25, dealt: sources.iter().map(|s| (*s, 5_000_000_000)).collect() };
        let wounds = [Blow::Hit { attack: 800_000_513, weapon: -1 }, Blow::Effect { id: 6410, state: 6 }].map(|blow| Wound { by: 76_561_199_107_402_696, blow, lost: 43 });
        for message in [Message::Card(card), Message::Card(Card::default()), Message::Events(events), Message::Hello("Aldric".into()), Message::Wounds(wounds.to_vec()), Message::Hello("Ænima 二".into()), Message::Events(vec![])] {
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
        let wound = |lost| Message::Wounds(vec![Wound { by: 1, blow: Blow::Effect { id: 1, state: 6 }, lost }]).encode();
        let whole = wound(5);
        let changed = |at: usize, to: u8| { let mut b = whole.clone(); b[at] = to; b };
        for bad in [wound(0), wound(-5), whole[..whole.len() - 1].to_vec(), changed(14, 2), changed(21, 1)] {
            assert_eq!(Message::decode(&bad), None, "{bad:?}");
        }
        let many = |n| Message::decode(&Message::Events(vec![Event::Taken(Source::Enemy(1, 2), 3); n]).encode()).is_some();
        assert!(many(BATCH) && !many(BATCH + 1));
        let card = |active, damage| Message::Card(Card { number: 1, active, dealt: vec![(Source::Other, damage)], ..Card::default() }).encode();
        let whole = card(1.0, 5);
        assert!(Message::decode(&whole).is_some());
        for bad in [whole[..whole.len() - 1].to_vec(), whole[..20].to_vec(), card(f64::NAN, 5), card(-1.0, 5), card(1.0, -5)] {
            assert_eq!(Message::decode(&bad), None, "{bad:?}");
        }
    }
}
