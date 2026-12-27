//! Fills in what the game leaves out. Damage over time only says who did it, and an aura's hit
//! sometimes not even with what, so this remembers what I hit with and what I was holding.

use crate::catalog::{names, STATUSES, UNNAMED_BURN};
use crate::credit::source_of;
use crate::fight::Source;
use crate::game::{Effect, Hit};

/// Effects tick more often than this. After a longer silence it is a new application.
const FRESH: f64 = 3.0;
/// Auras can go quiet between two enemies and still be the same one.
const SAME_AURA: f64 = 30.0;
const MEMORY: usize = 256;

struct Trace {
    victim: u64,
    effect: i32,
    source: Source,
    seen: f64,
}

struct Aura {
    attack: i32,
    source: Source,
    seen: f64,
}

pub struct Traces {
    effects: Vec<Trace>,
    /// My latest hit on each character.
    hits: Vec<(u64, Source, f64)>,
    auras: Vec<Aura>,
}

impl Traces {
    pub const fn new() -> Self {
        Self { effects: Vec::new(), hits: Vec::new(), auras: Vec::new() }
    }

    /// I hit someone. Returns what it counts as.
    pub fn hit(&mut self, now: f64, victim: u64, hit: &Hit, held: Option<i32>) -> Source {
        let source = source_of(hit).unwrap_or_else(|| self.aura(now, hit, held));
        self.hits.retain(|(v, ..)| *v != victim);
        self.hits.push((victim, source, now));
        hit.effects.iter().filter(|id| **id > 0).for_each(|id| self.remember(now, victim, *id, source));
        // Oldest first, so long sessions don't grow without end.
        self.hits.drain(..self.hits.len().saturating_sub(MEMORY));
        self.effects.drain(..self.effects.len().saturating_sub(MEMORY));
        source
    }

    /// Nothing says whose hit this is, so it goes to the weapon I held when it first hit.
    /// Swapping weapons while it keeps hitting changes nothing.
    fn aura(&mut self, now: f64, hit: &Hit, held: Option<i32>) -> Source {
        self.auras.retain(|a| now - a.seen < SAME_AURA);
        let attack = hit.bullet.map_or(hit.attack[0], |b| b.behavior);
        if let Some(aura) = self.auras.iter_mut().find(|a| a.attack == attack) {
            aura.seen = now;
            return aura.source;
        }
        let Some(weapon) = held else { return Source::Other };
        let source = names().weapon(weapon);
        self.auras.push(Aura { attack, source, seen: now });
        source
    }

    fn remember(&mut self, now: f64, victim: u64, effect: i32, source: Source) {
        self.effects.retain(|t| (t.victim, t.effect) != (victim, effect));
        self.effects.push(Trace { victim, effect, source, seen: now });
    }

    /// What one of my effects on this character counts as. Statuses and burns are their own
    /// source, except when they are the whole spell, like Curse of Midnight.
    pub fn source(&mut self, now: f64, victim: u64, effect: &Effect) -> Source {
        if STATUSES.contains(&effect.state) {
            return Source::Status(effect.state);
        }
        if let Some(source) = names().lasting(effect.id) {
            return source;
        }
        let cause = self.cause(now, victim, effect.id);
        match cause {
            // It hurts once and is over, so it's part of the hit.
            Some(source) if names().instant(effect.id) => source,
            None | Some(Source::Weapon(_) | Source::Other) => UNNAMED_BURN,
            Some(spell) => spell,
        }
    }

    /// What I put this effect there with.
    fn cause(&mut self, now: f64, victim: u64, effect: i32) -> Option<Source> {
        let known = self.effects.iter_mut().find(|t| (t.victim, t.effect) == (victim, effect));
        let old = known.as_ref().map(|t| t.source);
        if let Some(trace) = known.filter(|t| now - t.seen < FRESH) {
            trace.seen = now;
            return Some(trace.source);
        }
        // A projectile's effects aren't in its hit's list, but they start together with that hit.
        let latest = self.hits.iter().find(|(v, _, t)| *v == victim && now - t < FRESH).map(|(_, source, _)| *source);
        let source = latest.or(old)?;
        self.remember(now, victim, effect, source);
        Some(source)
    }
}

impl Default for Traces {
    fn default() -> Self {
        Self::new()
    }
}
