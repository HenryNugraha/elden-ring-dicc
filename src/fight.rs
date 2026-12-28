//! One fight: who did what, and when the overlay shows. No game or drawing code in here.
//! A `Fight` is one player's side of it, a `Battle` is everyone's who is in it with me. Friends far
//! away have fights of their own, which are only kept in case they turn up in mine.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Seconds the overlay stays after the last hit, and after recalling a fight.
pub const LINGER: f64 = 8.0;
/// The same for someone whose game never hides its HUD. Two players circle each other for longer than
/// 8 seconds, and only the HUD could say that the fight is still on.
const LINGER_BLIND: f64 = 20.0;
/// Quiet time longer than this between two hits doesn't count towards damage per second.
const PAUSE: f64 = 3.0;
/// The same thing happening again within this time is one feed line with a counter.
const MERGE: f64 = 1.5;
/// A boss bar back this soon after the last one went is the same fight, like a second phase.
const NEXT_PHASE: f64 = 3.0;
/// The game's HUD flickers when a menu closes. Gone for longer than this, it went away.
const FLICKER: f64 = 0.5;
const FEED_MEMORY: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    /// Weapon id without affinity and level.
    Weapon(i32),
    /// What a weapon does with its skill button.
    Skill(i32),
    Spell(i32),
    /// Something thrown or drunk, like a Fire Pot or a Crystal Tear.
    Item(i32),
    Talisman(i32),
    Armor(i32),
    Status(u16),
    /// Damage over time the game has no status for, like Immolation or Black Flame. Which look.
    Burn(i32),
    /// Which character the ash is.
    SpiritAsh(i32),
    /// What a deflected attack throws back.
    Deflect,
    /// Who hit me: what kind of enemy it is, and which one of them. Both are 0 for a trap.
    Enemy(i32, u64),
    Fall,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Dealt(Source, i32),
    /// Damage over time left behind by a source. Not a hit of its own.
    Burned(Source, i32),
    /// I was hit.
    Taken(Source, i32),
    /// I lost HP without being hit, like to poison.
    Worn(Source, i32),
    /// My own gear keeps costing me HP. Like regen, it only counts in the total.
    Drained(i32),
    Healed(Source, i32),
    /// Healing that keeps ticking or that nothing names. Counts as healed, but would bury
    /// everything else in the feed.
    Regen(i32),
}

impl Event {
    /// Only hits start a fight or keep one open. Regen never stops, poison goes on long after a
    /// fight, and a fall isn't one.
    fn fights(&self) -> bool {
        matches!(self, Event::Dealt(..) | Event::Burned(..) | Event::Taken(..)) && *self != Event::Taken(Source::Fall, self.amount())
    }

    fn amount(&self) -> i32 {
        match *self {
            Event::Dealt(_, n) | Event::Burned(_, n) | Event::Taken(_, n) | Event::Worn(_, n) | Event::Healed(_, n) | Event::Drained(n) | Event::Regen(n) => n,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tally {
    pub source: Source,
    pub damage: i64,
    pub last: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Dealt(Source),
    Taken(Source),
    Healed(Source),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub line: Line,
    pub first: f64,
    pub last: f64,
    /// When it last really hit, so a burn doesn't glue separate hits into one line.
    hit: f64,
    pub amount: i64,
    pub count: u32,
}

/// What a player's card adds up to, as one DICC tells it to another. Empty when they aren't fighting.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    /// Which of their fights it is. 0 is none.
    pub number: u32,
    pub boss: bool,
    /// The bosses in it so far, by name.
    pub bosses: Vec<i32>,
    pub taken: i64,
    pub healed: i64,
    pub active: f64,
    pub dealt: Vec<(Source, i64)>,
}

#[derive(Clone, Debug, Default)]
pub struct Fight {
    tallies: Vec<Tally>,
    entries: VecDeque<Entry>,
    pub taken: i64,
    pub healed: i64,
    last_hit: f64,
    active: f64,
}

impl Fight {
    fn starting(now: f64) -> Self {
        Self { last_hit: now, ..Self::default() }
    }

    pub fn total(&self) -> i64 {
        self.tallies.iter().map(|t| t.damage).sum()
    }

    pub fn per_second(&self) -> f64 {
        self.total() as f64 / self.active.max(1.0)
    }

    /// Best sources first. If they don't all fit, the last slot stands for the rest (its count).
    pub fn slots(&self, max: usize) -> (Vec<Tally>, Option<(usize, Tally)>) {
        let mut all = self.tallies.clone();
        all.sort_by_key(|t| std::cmp::Reverse(t.damage));
        if all.len() <= max {
            return (all, None);
        }
        let rest = all.split_off(max - 1);
        let sum = Tally {
            source: Source::Other,
            damage: rest.iter().map(|t| t.damage).sum(),
            last: rest.iter().map(|t| t.last).fold(0.0, f64::max),
        };
        (all, Some((rest.len(), sum)))
    }

    /// Newest first.
    pub fn feed(&self, max: usize) -> impl Iterator<Item = &Entry> {
        self.entries.iter().rev().take(max)
    }

    fn is_blank(&self) -> bool {
        self.tallies.is_empty() && self.taken == 0
    }

    /// Takes over the totals of a card. The feed stays, because cards don't carry it.
    fn set(&mut self, card: &Card) {
        let last = |source| self.tallies.iter().find(|t| t.source == source).map_or(f64::MIN, |t| t.last);
        self.tallies = card.dealt.iter().map(|(source, damage)| Tally { source: *source, damage: *damage, last: last(*source) }).collect();
        (self.taken, self.healed, self.active) = (card.taken, card.healed, card.active);
    }

    /// Adds a later fight of the same player to this one.
    fn join(&mut self, later: &Fight) {
        for t in &later.tallies {
            match self.tallies.iter_mut().find(|mine| mine.source == t.source) {
                Some(mine) => (mine.damage, mine.last) = (mine.damage + t.damage, mine.last.max(t.last)),
                None => self.tallies.push(*t),
            }
        }
        self.entries.extend(&later.entries);
        self.entries.drain(..self.entries.len().saturating_sub(FEED_MEMORY));
        self.taken += later.taken;
        self.healed += later.healed;
        self.active += later.active;
        self.last_hit = self.last_hit.max(later.last_hit);
    }

    fn add(&mut self, now: f64, event: Event) {
        if event.fights() {
            self.active += (now - self.last_hit).min(PAUSE);
            self.last_hit = now;
        }
        let amount = i64::from(event.amount());
        let line = match event {
            Event::Dealt(source, _) | Event::Burned(source, _) => Line::Dealt(source),
            Event::Taken(source, _) | Event::Worn(source, _) => Line::Taken(source),
            Event::Healed(source, _) => Line::Healed(source),
            Event::Drained(_) => {
                self.taken += amount;
                return;
            }
            Event::Regen(_) => {
                self.healed += amount;
                return;
            }
        };
        match line {
            Line::Taken(_) => self.taken += amount,
            Line::Healed(_) => self.healed += amount,
            Line::Dealt(source) => match self.tallies.iter_mut().find(|t| t.source == source) {
                Some(tally) => (tally.damage, tally.last) = (tally.damage + amount, now),
                None => self.tallies.push(Tally { source, damage: amount, last: now }),
            },
        }
        let burn = matches!(event, Event::Burned(..) | Event::Worn(..));
        let same = |e: &&mut Entry| e.line == line && now - if burn { e.last } else { e.hit } < MERGE;
        match self.entries.iter_mut().rev().find(same) {
            Some(entry) => {
                entry.last = now;
                entry.amount += amount;
                if !burn {
                    entry.hit = now;
                    entry.count += 1;
                }
            }
            None => {
                if self.entries.len() == FEED_MEMORY {
                    self.entries.pop_front();
                }
                self.entries.push_back(Entry { line, first: now, last: now, hit: now, amount, count: 1 });
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Battle {
    pub me: Fight,
    /// The other players' sides, by Steam id.
    pub others: BTreeMap<u64, Fight>,
    /// Everyone who was near me at some point of it. Only they are shown.
    pub with: BTreeSet<u64>,
    /// HP enemies lost on my screen, whoever did it.
    pub lost: i64,
}

impl Battle {
    fn side(&mut self, now: f64, player: Option<u64>) -> &mut Fight {
        match player {
            None => &mut self.me,
            Some(id) => {
                self.with.insert(id);
                self.others.entry(id).or_insert_with(|| Fight::starting(now))
            }
        }
    }

    /// Damage nobody's DICC counted, and how much of it per second. It belongs to the `missing`
    /// players, together with anything their DICC counted before it went quiet.
    pub fn leftover(&self, missing: &[u64]) -> (i64, f64) {
        let counted: i64 = self.others.iter().filter(|(id, _)| !missing.contains(id)).map(|(_, f)| f.total()).sum();
        let left = (self.lost - self.me.total() - counted).max(0);
        // Nobody timed these players, so use the longest time anyone was fighting.
        let active = self.others.values().map(|f| f.active).fold(self.me.active, f64::max);
        (left, left as f64 / active.max(1.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Slots with the feed.
    Feed,
    Slots,
    Off,
}

/// Another player, wherever they are.
struct Friend {
    /// They stand near me.
    close: bool,
    /// Their fight is mine too, because they are close or fight the same boss.
    near: bool,
    /// They came near, and my battle doesn't have what they did before that yet.
    arrived: bool,
    /// What their own screen says about their current fight.
    fight: Fight,
    /// Which fight that is, or None if no DICC of theirs ever said.
    number: Option<u32>,
    /// It is a boss fight.
    boss: bool,
    bosses: Vec<i32>,
    /// What they did in my battle before that fight.
    before: Fight,
    /// What they did in my battle, without anything from before we met.
    beside_me: Fight,
}

impl Friend {
    /// Near, because without knowing where someone is, their fight is best treated as mine.
    fn new(now: f64) -> Self {
        Self { close: true, near: true, arrived: true, fight: Fight::starting(now), number: None, boss: false, bosses: Vec::new(), before: Fight::starting(now), beside_me: Fight::starting(now) }
    }

    /// Their fight is over. `kept` is what stays of it in my battle.
    fn turn_over(&mut self, now: f64, kept: Option<&Fight>) {
        self.before = kept.cloned().unwrap_or_else(|| Fight::starting(now));
        self.beside_me = self.before.clone();
        self.fight = Fight::starting(now);
    }

    fn fighting(&self) -> bool {
        self.number.map_or(!self.fight.is_blank(), |number| number != 0)
    }

    /// Without word from their DICC, 8 quiet seconds end their fight.
    fn went_quiet(&self, now: f64) -> bool {
        self.number.is_none() && now - self.fight.last_hit > LINGER
    }
}

/// The game's own HUD.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hud {
    Up,
    /// The game put it away because nothing is going on.
    Away,
    /// A menu or cutscene is in front of it.
    Covered,
}

/// The current or last fight, plus what F6 has done.
pub struct Counter {
    battle: Option<Battle>,
    /// Counts my battles, so other DICCs can tell one from the next.
    number: u32,
    friends: BTreeMap<u64, Friend>,
    pub view: View,
    /// The game hid its HUD, and this is set to go along with it. The fight goes on counting.
    game_hides: bool,
    /// The game's HUD has been up since the last hit, so the fight isn't over.
    held: bool,
    /// The game's HUD can't be followed, so there are only the hits to go by.
    blind: bool,
    /// The game's HUD went away since the last hit. It also comes back for things like a flask, so
    /// only another hit brings this back.
    left: bool,
    /// When the game's HUD was last up, if it was since the last hit.
    hud_up: Option<f64>,
    fight_until: f64,
    recall_until: f64,
    preview_until: f64,
    boss: bool,
    boss_until: f64,
    /// Every boss in this fight so far, by name, so a friend who still sees the first phase is in it too.
    bosses: Vec<i32>,
}

impl Counter {
    pub const fn new() -> Self {
        Self { battle: None, number: 0, friends: BTreeMap::new(), view: View::Feed, game_hides: false, held: false, blind: false, left: false, hud_up: None, fight_until: 0.0, recall_until: 0.0, preview_until: 0.0, boss: false, boss_until: f64::MIN, bosses: Vec::new() }
    }

    fn fighting(&self, now: f64) -> bool {
        self.battle.is_some() && (self.boss || self.held || now < self.fight_until)
    }

    /// The fight to draw right now, if any.
    pub fn battle(&self, now: f64) -> Option<&Battle> {
        let wanted = self.view != View::Off && (self.fighting(now) && !self.game_hides && (self.boss || !self.left) || now < self.recall_until);
        let visible = wanted || now < self.preview_until;
        self.battle.as_ref().filter(|_| visible)
    }

    /// My side of it.
    pub fn shown(&self, now: f64) -> Option<&Fight> {
        self.battle(now).map(|b| &b.me)
    }

    /// Something I did.
    pub fn record(&mut self, now: f64, event: Event) {
        self.add(now, None, event);
    }

    /// Something another player did. Near me their fight is my fight, so it can start one here too.
    pub fn record_for(&mut self, now: f64, player: u64, event: Event) {
        if self.friend(now, player).near {
            // First, so a battle that starts here takes over what they did before this.
            self.begin(now, event);
        }
        let friend = self.friend(now, player);
        if event.fights() && !friend.fighting() {
            // Their clock starts now, not when I first saw them.
            friend.fight = Fight::starting(now);
        }
        if event.fights() || friend.fighting() {
            friend.fight.add(now, event);
        }
        if friend.near {
            friend.beside_me.add(now, event);
            self.add(now, Some(player), event);
        }
    }

    /// Where a player is, asked all the time. Someone who comes near brings along what they did in
    /// their fight so far. Someone who leaves keeps what they did in mine.
    /// Gives whether their fight is mine too.
    pub fn set_near(&mut self, now: f64, player: u64, close: bool) -> bool {
        self.friend(now, player).close = close;
        self.settle(now, player)
    }

    /// Whoever fights my boss counts as near, however far they stand, like an archer.
    fn settle(&mut self, now: f64, player: u64) -> bool {
        let same_boss = self.same_boss(now, player);
        let friend = self.friend(now, player);
        let near = friend.close || same_boss;
        friend.arrived |= near && !friend.near;
        friend.near = near;
        if near && self.fighting(now) {
            self.meet(now, player);
        }
        near
    }

    fn same_boss(&self, now: f64, player: u64) -> bool {
        // A little longer than the bar is up, for the last hits.
        let mine = self.boss || now - self.boss_until < LINGER;
        mine && self.friends.get(&player).is_some_and(|f| f.bosses.iter().any(|b| self.bosses.contains(b)))
    }

    /// Their DICC says what their card adds up to.
    pub fn set_card(&mut self, now: f64, player: u64, card: &Card) {
        let counted = self.counted(player);
        let friend = self.friend(now, player);
        match friend.number {
            Some(number) if number == card.number => {}
            Some(_) if friend.near => {
                // Theirs restarted while mine goes on, like when they join me at a boss. So whatever
                // they brought along belongs to another fight.
                let kept = friend.beside_me.clone();
                friend.turn_over(now, Some(&kept));
                if let Some(side) = self.battle.as_mut().and_then(|b| b.others.get_mut(&player)) {
                    *side = kept;
                }
            }
            Some(_) => friend.turn_over(now, counted.as_ref()),
            // The first word from them, so whatever I pieced together myself was only a part of it.
            None => (friend.before, friend.arrived) = (Fight::starting(now), true),
        }
        let friend = self.friend(now, player);
        (friend.number, friend.boss, friend.bosses) = (Some(card.number), card.boss, card.bosses.clone());
        friend.fight.set(card);
        // Now, because the hits that come right behind this card are already part of my fight.
        self.settle(now, player);
    }

    /// Players who left the session.
    pub fn keep_only(&mut self, players: &[u64]) {
        self.friends.retain(|id, _| players.contains(id));
    }

    /// My own card, for the others.
    pub fn my_card(&self, now: f64) -> Card {
        let Some(battle) = self.battle.as_ref().filter(|_| self.fighting(now)) else { return Card::default() };
        let me = &battle.me;
        Card { number: self.number, boss: self.boss, bosses: self.bosses.clone(), taken: me.taken, healed: me.healed, active: me.active, dealt: me.tallies.iter().map(|t| (t.source, t.damage)).collect() }
    }

    fn friend(&mut self, now: f64, player: u64) -> &mut Friend {
        let counted = self.battle.as_ref().and_then(|b| b.others.get(&player));
        let friend = self.friends.entry(player).or_insert_with(|| Friend::new(now));
        if friend.went_quiet(now) {
            friend.turn_over(now, counted);
        }
        friend
    }

    fn counted(&self, player: u64) -> Option<Fight> {
        self.battle.as_ref()?.others.get(&player).cloned()
    }

    /// Someone near is in my battle, with everything they did in their fight before we met. What
    /// they fought on the way to my boss waits until they are in the boss fight too.
    fn meet(&mut self, now: f64, player: u64) {
        let boss = self.boss;
        let friend = self.friend(now, player);
        let whole = (friend.arrived && (friend.boss || !boss)).then(|| {
            friend.arrived = false;
            let mut whole = friend.before.clone();
            whole.join(&friend.fight);
            whole
        });
        let Some(battle) = &mut self.battle else { return };
        battle.with.insert(player);
        if let Some(whole) = whole.filter(|w| !w.is_blank()) {
            battle.others.insert(player, whole);
        }
    }

    /// An empty battle, together with everyone near me.
    fn open(&mut self, now: f64) {
        self.battle = Some(Battle { me: Fight::starting(now), ..Battle::default() });
        self.number += 1;
        if !self.boss {
            self.bosses.clear();
        }
        for friend in self.friends.values_mut() {
            (friend.before, friend.beside_me) = (Fight::starting(now), Fight::starting(now));
            // Walking in on a friend's boss fight starts mine, but theirs has been going for a while.
            friend.arrived |= self.boss && friend.boss;
        }
        let near: Vec<u64> = self.friends.iter().filter(|(_, f)| f.near).map(|(id, _)| *id).collect();
        near.into_iter().for_each(|id| self.meet(now, id));
    }

    /// Opens a battle for something that starts one, and keeps it open. Does nothing twice.
    pub fn begin(&mut self, now: f64, event: Event) {
        if !event.fights() {
            return;
        }
        if !self.fighting(now) {
            self.open(now);
        }
        self.fight_until = now + if self.blind { LINGER_BLIND } else { LINGER };
        // The HUD may still be on its way, and that isn't it going away.
        (self.left, self.hud_up) = (false, None);
    }

    /// An enemy lost HP, whoever did it. Only starts a boss fight, because elsewhere enemies also
    /// hurt each other.
    pub fn enemy_lost(&mut self, now: f64, amount: i32) {
        if self.boss && self.battle.is_none() {
            self.open(now);
        }
        if self.fighting(now) {
            self.battle.iter_mut().for_each(|b| b.lost += i64::from(amount));
        }
    }

    fn add(&mut self, now: f64, player: Option<u64>, event: Event) {
        self.begin(now, event);
        let fighting = self.fighting(now);
        if let Some(battle) = self.battle.as_mut().filter(|_| fighting) {
            battle.side(now, player).add(now, event);
        }
    }

    /// Call all the time with what the game's HUD does, or None to only go by the hits. While it
    /// stays up, the battle lasts, however long nobody hits anything.
    pub fn set_game_hud(&mut self, now: f64, hud: Option<Hud>) {
        self.game_hides = matches!(hud, Some(Hud::Away | Hud::Covered));
        // A menu says nothing about it, because it covers any HUD.
        self.blind = if hud == Some(Hud::Covered) { self.blind } else { hud.is_none() };
        match hud {
            Some(Hud::Up) => {
                self.hud_up = Some(now);
                self.held = !self.left && self.fighting(now);
            }
            Some(Hud::Away) => {
                if self.hud_up.is_some_and(|up| now - up > FLICKER) {
                    (self.held, self.left, self.hud_up) = (false, true, None);
                }
            }
            Some(Hud::Covered) => {
                self.held = false;
                self.hud_up = self.hud_up.map(|_| now);
            }
            None => (self.held, self.left, self.hud_up) = (false, false, None),
        }
    }

    /// Call all the time with the bosses whose health bar is up. A boss always starts from zero.
    pub fn set_bosses(&mut self, now: f64, up: &[i32]) {
        let boss = !up.is_empty();
        if boss && !self.boss && now - self.boss_until > NEXT_PHASE {
            (self.battle, self.held) = (None, false);
            self.bosses.clear();
        } else if !boss && self.boss {
            (self.fight_until, self.boss_until) = (now + LINGER, now);
        }
        self.boss = boss;
        for name in up {
            if !self.bosses.contains(name) {
                self.bosses.push(*name);
            }
        }
    }

    /// The settings are being changed, so show something to judge them by, even when switched off:
    /// the last fight, or an empty one that the next hit replaces.
    pub fn preview(&mut self, now: f64) {
        // In a boss fight this one goes on counting, so its clock has to start now.
        if self.battle.is_none() {
            self.open(now);
        }
        self.preview_until = now + LINGER;
    }

    /// F6. While hidden, the first press brings back the last fight instead of changing view.
    pub fn press(&mut self, now: f64) {
        let visible = self.shown(now).is_some();
        self.view = match self.view {
            View::Off => View::Feed,
            view if !visible => view,
            View::Feed => View::Slots,
            View::Slots => View::Off,
        };
        self.recall_until = now + LINGER;
    }
}

impl Default for Counter {
    fn default() -> Self {
        Self::new()
    }
}
