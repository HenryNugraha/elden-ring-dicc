//! Turns one HP change into what the overlay counts. Pure, so every rule here has a test.

use crate::catalog::names;
use crate::fight::{Event, Source};
use crate::game::{Chr, Effect, Hit};

pub const SPIRIT_ASH_TEAM: u8 = 47;
/// Statuses that build up and then hit once: bleed, frost, sleep, madness, death blight.
const BURSTS: [u16; 5] = [6, 260, 436, 437, 116];

pub enum Cause<'a> {
    /// Who hit, and what it counts as if that was me.
    Hit(Option<Chr>, Source),
    /// Each with what it counts as.
    Effects(&'a [(Effect, Source)]),
    Unknown,
}

/// `me` is my character's handle, which is how effects remember who caused them.
pub fn credit(victim: Chr, me: u64, before: i32, after: i32, cause: &Cause) -> Vec<Event> {
    let change = after - before;
    if victim.me {
        return match change {
            1.. if before > 0 => healing(change, cause),
            // From 0 HP it is a respawn, not healing.
            0.. => vec![],
            _ => vec![Event::Taken(-change)],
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

/// Splits a player's healing into regen and the rest. Regen only gets what its effects asked for,
/// so a flask in the same tick keeps its own line.
pub fn healing(change: i32, cause: &Cause) -> Vec<Event> {
    let regen = match cause {
        Cause::Effects(effects) => effects.iter().filter(|(e, _)| e.amount > 0.0 && names().regen(e.id)).map(|(e, _)| e.amount.ceil() as i32).sum(),
        _ => 0,
    };
    let regen = change.min(regen);
    [Event::Regen(regen), Event::Healed(change - regen)].into_iter().filter(|e| !matches!(e, Event::Regen(0) | Event::Healed(0))).collect()
}

/// What a hit of mine counts as, or none if nothing in the hit or the mod's files says so.
pub fn source_of(hit: &Hit) -> Option<Source> {
    match hit.bullet {
        // A spell's hit also names the staff, so the spell has to be asked first.
        Some(bullet) if bullet.magic > 0 => Some(Source::Spell(bullet.magic)),
        Some(bullet) if bullet.goods > 0 => Some(Source::Item(bullet.goods)),
        _ if hit.weapon > 0 => Some(names().weapon(hit.weapon)),
        // An aura on me fires these by itself, so they name neither.
        Some(bullet) => names().owner(bullet.behavior, bullet.id),
        None => None,
    }
}

/// Several effects can tick together, some mine and some not. Splits the HP really lost
/// by how much each one asked for.
fn my_share(effects: &[(Effect, Source)], me: u64, lost: i32) -> Vec<Event> {
    let hurting = || effects.iter().filter(|(e, _)| e.amount < 0.0);
    let asked: f32 = hurting().map(|(e, _)| e.amount).sum();
    hurting()
        .filter(|(e, _)| e.from == me)
        .map(|(e, source)| (*source, (lost as f32 * e.amount / asked).round() as i32))
        .filter(|(_, share)| *share > 0)
        .map(|(source, share)| if matches!(source, Source::Status(s) if BURSTS.contains(&s)) { Event::Dealt(source, share) } else { Event::Burned(source, share) })
        .collect()
}

/// An effect tick announces up to three HP changes. Claims the one that fits this change, so
/// the next change on the same character isn't blamed on the effect as well.
pub fn claim(parts: &mut [i32; 3], asked: i32) -> bool {
    let fits = |part: &&mut i32| **part != 0 && part.signum() == asked.signum() && part.abs() >= asked.abs();
    match parts.iter_mut().find(fits) {
        Some(part) => {
            *part = 0;
            true
        }
        None => false,
    }
}
