//! Fills in what the game leaves out. Damage over time only says who did it, and an aura's hit
//! sometimes not even with what, so this remembers what I hit with and what I was holding.

use crate::catalog::{names, STATUSES, UNNAMED_BURN};
use crate::credit::{source_of, Blow, Why};
use crate::fight::Source;
use crate::game::{Effect, Hit, NOBODY};

/// Effects tick more often than this. After a longer silence it is a new application.
const FRESH: f64 = 3.0;
/// Auras can go quiet between two enemies and still be the same one.
const SAME_AURA: f64 = 30.0;
/// A skill's projectile can still land this long after the skill, or longer if it flies longer.
const FLIGHT: f64 = 3.0;
/// A projectile that landed during a skill is still that skill's this long after, even if a normal
/// attack fires the same move.
const SAME_SHOT: f64 = 2.0;
/// Frostbite sets in this soon after the hit that filled it up. The longest in the logs was 0.14.
const SETS_IN: f64 = 0.5;
const FROSTBITE: Source = Source::Status(260);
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
    why: Why,
    seen: f64,
}

/// What I'm up to when a hit lands, for hits that don't say what they came from.
#[derive(Clone, Copy, Debug, Default)]
pub struct Doing {
    /// The weapon in my hand.
    pub held: Option<i32>,
    /// The spell I cast last.
    pub cast: Option<i32>,
    /// The file with the animations of the skill I'm using.
    pub skill: Option<i32>,
}

/// What an effect counts as by itself, on anyone.
pub fn named(effect: &Effect) -> Option<(Source, Why)> {
    if STATUSES.contains(&effect.state) {
        return Some((Source::Status(effect.state), Why::Named));
    }
    names().effect(effect.id).map(|source| (source, Why::Files))
}

/// The move and the projectile of a hit, if a weapon fired it.
fn moved(hit: &Hit) -> Option<(i32, i32)> {
    hit.bullet.filter(|b| b.behavior > 0).map(|b| (b.behavior, b.id))
}

pub struct Traces {
    effects: Vec<Trace>,
    /// My latest hit on each character.
    hits: Vec<(u64, Source, f64)>,
    /// What each attack was the last time it hit each character.
    attacks: Vec<(u64, i32, Source)>,
    auras: Vec<Aura>,
    /// The last skill I used, by its file, and when I was last seen doing it.
    skill: Option<(i32, f64)>,
    /// What landed during a skill: the move and the projectile, the skill's file, and when.
    shots: Vec<((i32, i32), i32, f64)>,
    /// Who last hit each character with something that builds up frostbite, and when.
    chills: Vec<(u64, u64, f64)>,
}

impl Traces {
    pub const fn new() -> Self {
        Self { effects: Vec::new(), hits: Vec::new(), attacks: Vec::new(), auras: Vec::new(), skill: None, shots: Vec::new(), chills: Vec::new() }
    }

    /// What my character is doing, told every frame.
    pub fn using(&mut self, now: f64, skill: Option<i32>) {
        self.skill = skill.map(|file| (file, now)).or(self.skill);
    }

    /// The skill this hit is part of, if any: the one I'm using, or for a projectile that no normal
    /// attack fires or that landed during a skill just now, the one it came from.
    fn skill(&self, now: f64, hit: &Hit, using: Option<i32>) -> Option<(Source, Why)> {
        let shot = hit.bullet.map_or(0, |b| b.behavior);
        let seen_before = || self.shots.iter().find(|(s, _, at)| Some(*s) == moved(hit) && now - at < SAME_SHOT).map(|(_, file, _)| *file);
        let (file, why) = match (using, self.skill) {
            (Some(file), _) => (file, Why::Animation),
            (None, Some((file, _))) if names().only_skills(shot) => (file, Why::LastSkill),
            (None, Some((file, seen))) if shot > 0 && now - seen < names().flight(shot).max(FLIGHT) && !names().usual(shot) => (file, Why::Animation),
            _ => (seen_before()?, Why::Animation),
        };
        Some((names().skill(file, hit.weapon)?, why))
    }

    /// I hit someone. Returns what it counts as, and why.
    pub fn hit(&mut self, now: f64, victim: u64, hit: &Hit, doing: Doing) -> (Source, Why) {
        self.using(now, doing.skill);
        let skill = self.skill(now, hit, doing.skill);
        if let (Some(file), Some(shot)) = (doing.skill, moved(hit)) {
            self.shots.retain(|(s, ..)| *s != shot);
            self.shots.push((shot, file, now));
        }
        let recent = self.hits.iter().rev().map(|(_, source, _)| *source);
        let (source, why) = source_of(hit, doing.cast, skill, recent).unwrap_or_else(|| self.aura(now, hit, doing.held, skill));
        self.hits.retain(|(v, ..)| *v != victim);
        self.hits.push((victim, source, now));
        self.attacks.retain(|(v, attack, _)| (*v, *attack) != (victim, hit.attack[0]));
        self.attacks.push((victim, hit.attack[0], source));
        hit.effects.iter().filter(|id| **id > 0).for_each(|id| self.remember(now, victim, *id, source));
        // Oldest first, so long sessions don't grow without end.
        self.hits.drain(..self.hits.len().saturating_sub(MEMORY));
        self.effects.drain(..self.effects.len().saturating_sub(MEMORY));
        self.attacks.drain(..self.attacks.len().saturating_sub(MEMORY));
        self.shots.drain(..self.shots.len().saturating_sub(MEMORY));
        (source, why)
    }

    /// Anyone hit anyone.
    pub fn chilled(&mut self, now: f64, victim: u64, by: u64, hit: &Hit) {
        if names().chills(&hit.effects, hit.bullet.map(|b| b.id)) {
            self.chills.retain(|(v, ..)| *v != victim);
            self.chills.push((victim, by, now));
            self.chills.drain(..self.chills.len().saturating_sub(MEMORY));
        }
    }

    /// The game says who caused an effect, except for frostbite when it sets in. That is whoever hit
    /// this character last with something that builds it up.
    pub fn owned(&self, now: f64, victim: u64, effect: Effect) -> Effect {
        if effect.from != NOBODY || named(&effect).is_none_or(|(source, _)| source != FROSTBITE) {
            return effect;
        }
        let by = self.chills.iter().find(|(v, _, at)| *v == victim && now - at < SETS_IN).map(|(_, by, _)| *by);
        Effect { from: by.unwrap_or(NOBODY), ..effect }
    }

    /// Another player's DICC says this of mine hurt them. My game ran the same hit a moment ago, only
    /// without damage, so it's usually known. If not, the weapon has to do.
    pub fn landed(&mut self, now: f64, victim: u64, blow: Blow) -> (Source, Why) {
        match blow {
            Blow::Effect { id, state } => self.source(now, victim, &Effect { id, state, from: NOBODY, amount: 0.0, part: 0 }),
            Blow::Hit { attack, weapon } => match self.attacks.iter().find(|(v, a, _)| (*v, *a) == (victim, attack)) {
                Some((.., source)) => (*source, Why::SameAttack),
                None => {
                    let hit = Hit { damage: 0, weapon, slot: -1, context: 0, flags: 0, attack: [attack, 0], bullet_id: -1, source_kind: -1, effects: [-1; 13], bullet: None };
                    self.hit(now, victim, &hit, Doing::default())
                }
            },
        }
    }

    /// Nothing says whose hit this is, so it goes to the skill I was using or the weapon I held when
    /// it first hit. Swapping weapons while it keeps hitting changes nothing.
    fn aura(&mut self, now: f64, hit: &Hit, held: Option<i32>, skill: Option<(Source, Why)>) -> (Source, Why) {
        self.auras.retain(|a| now - a.seen < SAME_AURA);
        let attack = hit.bullet.map_or(hit.attack[0], |b| b.behavior);
        if let Some(aura) = self.auras.iter_mut().find(|a| a.attack == attack) {
            aura.seen = now;
            return (aura.source, aura.why);
        }
        let weapon = || held.map(|weapon| (names().weapon(weapon), Why::HeldWeapon));
        let Some((source, why)) = skill.or_else(weapon) else { return (Source::Other, Why::Unknown) };
        self.auras.push(Aura { attack, source, why, seen: now });
        (source, why)
    }

    fn remember(&mut self, now: f64, victim: u64, effect: i32, source: Source) {
        self.effects.retain(|t| (t.victim, t.effect) != (victim, effect));
        self.effects.push(Trace { victim, effect, source, seen: now });
    }

    /// What one of my effects on this character counts as. Statuses and burns are their own
    /// source, except when they are the whole spell, like Curse of Midnight.
    pub fn source(&mut self, now: f64, victim: u64, effect: &Effect) -> (Source, Why) {
        if let Some(found) = named(effect) {
            return found;
        }
        let cause = self.cause(now, victim, effect.id);
        match cause {
            // It hurts once and is over, so it's part of the hit.
            Some(source) if names().instant(effect.id) => (source, Why::HitBefore),
            None | Some(Source::Weapon(_) | Source::Other) => (UNNAMED_BURN, Why::Unknown),
            Some(spell) => (spell, Why::HitBefore),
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
