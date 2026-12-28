//! Turns one HP change into what the overlay counts. Pure, so every rule here has a test.

use crate::catalog::names;
use crate::fight::{Event, Source};
use crate::game::{Chr, Effect, Hit, NOBODY};

pub const SPIRIT_ASH_TEAM: u8 = 47;
/// Statuses that build up and then hit once: bleed, frost, sleep, madness, death blight.
const BURSTS: [u16; 5] = [6, 260, 436, 437, 116];

/// How a source was picked, for the log. The last few are guesses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Not my doing.
    NotMine,
    /// The hit or effect names it.
    Named,
    /// The mod's files say only this one can cause it.
    Files,
    /// My character is in this skill's animation, or was a moment ago.
    Animation,
    /// Only skills fire this, so it's the one I used last.
    LastSkill,
    /// The files leave a few, and this one was cast last.
    LastCastOfAFew,
    /// The files leave a few, and this one hit before.
    LastHitOfAFew,
    /// Not in the files, but a staff or seal fired it, so it's what I cast last.
    LastCast,
    /// Nothing names it, so it's the weapon in my hand when it started.
    HeldWeapon,
    /// An effect that started right after this hit.
    HitBefore,
    /// Another player was hurt by it, and I hit them with this attack before.
    SameAttack,
    Unknown,
}

pub enum Cause<'a> {
    /// Who hit, and what it counts as if that was me.
    Hit(Option<Chr>, Source),
    /// Each with what it counts as.
    Effects(&'a [(Effect, Source)]),
    Fall,
    /// The game put HP back to a value. Nobody was hurt or healed.
    Reset,
    Unknown,
}

/// What another player did to me. The game takes a player's HP off on their own PC, so only mine knows
/// what really landed, and only theirs knows what they did it with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wound {
    /// Their character's handle, and their Steam id once it's sent, because a handle means nothing on
    /// another PC.
    pub by: u64,
    pub blow: Blow,
    pub lost: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blow {
    /// The attack, and the weapon it names.
    Hit { attack: i32, weapon: i32 },
    /// The effect, and its status kind.
    Effect { id: i32, state: u16 },
}

/// Who took the HP I just lost, whether that's a player or not.
pub fn wounds(lost: i32, hit: Option<&Hit>, cause: &Cause) -> Vec<Wound> {
    match cause {
        Cause::Hit(Some(by), _) => {
            let wound = |hit: &Hit| Wound { by: by.handle, blow: Blow::Hit { attack: hit.attack[0], weapon: hit.weapon }, lost };
            hit.map(wound).into_iter().collect()
        }
        Cause::Effects(effects) => {
            let wound = |(e, _, lost): (&Effect, Source, i32)| Wound { by: e.from, blow: Blow::Effect { id: e.id, state: e.state }, lost };
            shares(effects, lost).map(wound).filter(|w| w.by != NOBODY).collect()
        }
        _ => vec![],
    }
}

/// `me` is my character's handle, which is how effects remember who caused them.
pub fn credit(victim: Chr, me: u64, before: i32, after: i32, cause: &Cause) -> Vec<Event> {
    let change = after - before;
    if victim.me {
        return match change {
            _ if matches!(cause, Cause::Reset) => vec![],
            1.. if before > 0 => healing(change, cause),
            // From 0 HP it is a respawn, not healing.
            0.. => vec![],
            _ => suffering(-change, cause),
        };
    }
    if change >= 0 {
        return vec![];
    }
    match cause {
        Cause::Hit(Some(by), source) if by.me => vec![Event::Dealt(*source, -change)],
        Cause::Hit(Some(by), _) if by.team == SPIRIT_ASH_TEAM => vec![Event::Dealt(Source::SpiritAsh(names().same_ash(by.npc_param)), -change)],
        Cause::Effects(effects) => my_share(effects, me, -change),
        _ => vec![],
    }
}

/// Splits a player's healing into what a spell or item did, and the rest. Regen only gets what its
/// effects asked for, so a spell in the same tick keeps its own line.
pub fn healing(change: i32, cause: &Cause) -> Vec<Event> {
    let effects = if let Cause::Effects(effects) = cause { *effects } else { &[] };
    let (regen, once): (Vec<&(Effect, Source)>, Vec<_>) = effects.iter().filter(|(e, _)| e.amount > 0.0).partition(|(e, _)| names().regen(e.id));
    let regen = change.min(regen.iter().map(|(e, _)| e.amount.ceil() as i32).sum());
    let mut quiet = regen;
    let mut events = Vec::new();
    for (source, n) in split(change - regen, &once) {
        match source {
            Source::Other => quiet += n,
            _ => events.push(Event::Healed(source, n)),
        }
    }
    if once.is_empty() {
        quiet = change;
    }
    events.extend((quiet > 0).then_some(Event::Regen(quiet)));
    events
}

/// What I lost HP to.
fn suffering(lost: i32, cause: &Cause) -> Vec<Event> {
    let effects = match cause {
        Cause::Hit(by, _) => {
            let enemy = by.filter(|b| !b.me).map_or(Source::Enemy(0, 0), |b| Source::Enemy(b.npc_param, b.handle));
            return vec![Event::Taken(enemy, lost)];
        }
        Cause::Fall => return vec![Event::Taken(Source::Fall, lost)],
        Cause::Effects(effects) => effects,
        Cause::Reset | Cause::Unknown => return vec![Event::Worn(Source::Other, lost)],
    };
    let hurting: Vec<_> = effects.iter().filter(|(e, _)| e.amount < 0.0).collect();
    if hurting.is_empty() {
        return vec![Event::Worn(Source::Other, lost)];
    }
    let event = |((source, n), (e, _)): ((Source, i32), &&(Effect, Source))| match source {
        Source::Status(s) if BURSTS.contains(&s) => Event::Taken(source, n),
        Source::Status(_) => Event::Worn(source, n),
        _ if names().drain(e.id) => Event::Drained(n),
        _ => Event::Worn(source, n),
    };
    split(lost, &hurting).into_iter().zip(&hurting).map(event).filter(|e| !matches!(e, Event::Taken(_, 0) | Event::Worn(_, 0) | Event::Drained(0))).collect()
}

/// Shares `total` out by how much each effect asked for, without losing a point to rounding.
fn split(total: i32, effects: &[&(Effect, Source)]) -> Vec<(Source, i32)> {
    let asked: f32 = effects.iter().map(|(e, _)| e.amount).sum();
    let (mut so_far, mut given) = (0.0, 0);
    let share = |(e, source): &&(Effect, Source)| {
        so_far += e.amount;
        let n = (total as f32 * so_far / asked).round() as i32 - given;
        given += n;
        (*source, n)
    };
    effects.iter().map(share).collect()
}

/// What a hit of mine counts as, or none if nothing in the hit or the mod's files says so.
/// `cast` is the spell I cast last, `skill` the one this hit would be part of, and `recent` what I hit
/// with before, the latest first.
pub fn source_of(hit: &Hit, cast: Option<i32>, skill: Option<(Source, Why)>, recent: impl Iterator<Item = Source>) -> Option<(Source, Why)> {
    let names = names();
    // A spell's hit also names the staff or seal, so the weapon is only asked when no spell fits.
    let spell_or_item = match hit.bullet {
        Some(bullet) if bullet.magic > 0 => Some((names.spell(bullet.magic), Why::Named)),
        Some(bullet) if bullet.goods > 0 => Some((Source::Item(bullet.goods), Why::Named)),
        // Whatever a weapon fires names the move that did, down to what it splits into. This names
        // no move, so it's what a spell's or item's projectile split into.
        Some(bullet) if bullet.behavior <= 0 => {
            let cast = cast.map(|id| names.spell(id));
            let by_cast = names.launched_by_one_of(bullet.id, cast.into_iter()).map(|s| (s, Why::LastCastOfAFew));
            let by_hit = || names.launched_by_one_of(bullet.id, recent).map(|s| (s, Why::LastHitOfAFew));
            let by_files = || names.launched(bullet.id).map(|s| (s, Why::Files));
            let guess = || cast.filter(|_| names.casts(hit.weapon)).map(|s| (s, Why::LastCast));
            by_cast.or_else(by_hit).or_else(by_files).or_else(guess)
        }
        Some(_) => None,
        None => names.swing(hit.attack[0]).map(|s| (s, Why::Files)),
    };
    let weapon = || (hit.weapon > 0).then(|| skill.unwrap_or((names.weapon(hit.weapon), Why::Named)));
    // An aura on me fires by itself, so it names nothing at all.
    let aura = || hit.bullet.and_then(|bullet| names.owner(bullet.behavior, bullet.id)).map(|s| (s, Why::Files));
    spell_or_item.or_else(weapon).or_else(aura)
}

fn my_share(effects: &[(Effect, Source)], me: u64, lost: i32) -> Vec<Event> {
    shares(effects, lost).filter(|(e, ..)| e.from == me).map(|(_, source, share)| ticked(source, share)).collect()
}

/// Several effects can tick together, some mine and some not. Splits the HP really lost
/// by how much each one asked for.
fn shares(effects: &[(Effect, Source)], lost: i32) -> impl Iterator<Item = (&Effect, Source, i32)> {
    let hurting = || effects.iter().filter(|(e, _)| e.amount < 0.0);
    let asked: f32 = hurting().map(|(e, _)| e.amount).sum();
    hurting().map(move |(e, source)| (e, *source, (lost as f32 * e.amount / asked).round() as i32)).filter(|(.., share)| *share > 0)
}

/// Damage an effect of mine did. A status that builds up is a hit of its own, the rest is a burn.
pub fn ticked(source: Source, damage: i32) -> Event {
    match source {
        Source::Status(s) if BURSTS.contains(&s) => Event::Dealt(source, damage),
        _ => Event::Burned(source, damage),
    }
}

/// An effect tick announces up to three HP changes. Claims the one that fits this change, so
/// the next change on the same character isn't blamed on the effect as well. Returns which one.
pub fn claim(parts: &mut [i32; 3], asked: i32) -> Option<usize> {
    let found = parts.iter().position(|part| *part != 0 && part.signum() == asked.signum() && part.abs() >= asked.abs())?;
    parts[found] = 0;
    Some(found)
}
