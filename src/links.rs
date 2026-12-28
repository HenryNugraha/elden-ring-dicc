//! Follows the game's own links from a spell or item to everything it sets off. Only the first
//! projectile of a spell says which spell it is. What it splits into says nothing, and its number
//! can belong to another spell.

use crate::fight::Source;
use crate::files::{Row, Table};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Something a spell or item can set off, by its number in the game's tables.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Part {
    Swing(i32),
    Bullet(i32),
    Effect(i32),
}

/// The tables keep a kind next to each number.
fn part(kind: u8, id: i32) -> Option<Part> {
    match kind {
        _ if id <= 0 => None,
        0 => Some(Part::Swing(id)),
        1 => Some(Part::Bullet(id)),
        2 => Some(Part::Effect(id)),
        _ => None,
    }
}

/// Where a projectile keeps the effects it leaves on whoever it hits.
pub const LEAVES: [usize; 6] = [96, 108, 112, 116, 120, 124];

/// What a spell sets off directly: up to ten things, each with its kind.
pub fn of_spell(row: Row) -> Vec<Part> {
    const KINDS: [usize; 10] = [30, 32, 39, 43, 73, 97, 100, 101, 102, 103];
    const NUMBERS: [usize; 10] = [104, 108, 112, 120, 124, 128, 132, 136, 140, 144];
    KINDS.into_iter().zip(NUMBERS).filter_map(|(kind, number)| part(row.u8(kind), row.i32(number))).collect()
}

/// The tables that say what leads to what.
pub struct Tables<'a> {
    pub bullets: &'a Table,
    pub effects: &'a Table,
    pub behaviors: &'a Table,
}

impl Tables<'_> {
    fn next(&self, from: Part) -> Vec<Part> {
        match from {
            // It ends with its own swing.
            Part::Swing(_) => vec![],
            Part::Bullet(id) => self.bullets.row(id).map_or(vec![], |row| {
                // What it turns into on a hit and drops on its way, then what it leaves on whoever it hits.
                let bullets = [104, 172].map(|at| part(1, row.i32(at)));
                let effects = LEAVES.map(|at| part(2, row.i32(at)));
                bullets.into_iter().chain(effects).flatten().collect()
            }),
            Part::Effect(id) => self.effects.row(id).map_or(vec![], |row| {
                let effects = [292, 296, 300].map(|at| part(2, row.i32(at)));
                let fired = self.behaviors.row(row.i32(0x98)).and_then(|b| part(b.u8(9), b.i32(12)));
                effects.into_iter().chain([fired]).flatten().collect()
            }),
        }
    }

    fn all_from(&self, mut open: Vec<Part>) -> HashSet<Part> {
        let mut seen = HashSet::new();
        while let Some(one) = open.pop() {
            if seen.insert(one) {
                open.extend(self.next(one));
            }
        }
        seen
    }

    /// Who can set off each thing.
    pub fn owners(&self, starts: impl Iterator<Item = (Source, Vec<Part>)>) -> HashMap<Part, BTreeSet<Source>> {
        let mut owners: HashMap<Part, BTreeSet<Source>> = HashMap::new();
        for (source, first) in starts {
            for one in self.all_from(first) {
                owners.entry(one).or_default().insert(source);
            }
        }
        owners
    }
}
