//! Who is playing with me, and passing hits between their DICC and mine.

use crate::credit::Wound;
use crate::fight::{Card, Event};
use crate::game::{self, Place, Player};
use crate::hooks::{self, now, COUNTER};
use crate::share::{Message, BATCH};
use crate::steam::Steam;
use crate::log;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(100);
/// Seconds between two hellos, and how long after the last one a DICC still counts as up.
const HELLO: f64 = 2.0;
const SILENT: f64 = 10.0;
/// Metres at which a friend's fight becomes mine too, and at which it stops being mine. Apart, so
/// that standing right at the edge doesn't flicker.
const NEAR: f32 = 100.0;
const FAR: f32 = 120.0;
/// How long it may take until I know which player just hit me.
const UNKNOWN: f64 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Mate {
    pub id: u64,
    pub name: String,
    /// Their character on my PC, or 0 while it isn't loaded.
    pub chr: usize,
    pub handle: u64,
    /// Their DICC is talking to mine. None while it's too early to tell.
    pub up: Option<bool>,
}

/// Everyone else in the session.
pub static MATES: Mutex<Vec<Mate>> = Mutex::new(Vec::new());
pub static OUTBOX: Mutex<Outbox> = Mutex::new(Outbox::new());

/// What the others haven't been told yet, in order. Cards and events only go in while holding the
/// counter's lock, so a card never disagrees with the hits sent before and after it.
pub struct Outbox {
    /// The last fight of mine they know of.
    number: u32,
    waiting: Vec<Message>,
    /// What hurt me, and when. Someone who just loaded in can hit me before they are on the list of
    /// players, so who that is only gets looked up when it's sent.
    wounds: Vec<(f64, Wound)>,
}

impl Outbox {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self { number: 0, waiting: Vec::new(), wounds: Vec::new() }
    }

    pub fn card(&mut self, card: &Card) {
        self.number = card.number;
        self.waiting.push(Message::Card(card.clone()));
    }

    /// `before` is my card without these events.
    pub fn events(&mut self, before: &Card, events: &[Event]) {
        if self.number != before.number {
            self.card(before);
        }
        match self.waiting.last_mut() {
            Some(Message::Events(last)) if last.len() + events.len() <= BATCH => last.extend(events),
            _ => self.waiting.push(Message::Events(events.to_vec())),
        }
    }

    pub fn wounds(&mut self, now: f64, wounds: &[Wound]) {
        self.wounds.extend(wounds.iter().map(|w| (now, *w)));
    }

    /// `players` has the handle and Steam id of each. Whatever no player did is dropped after a while.
    pub fn take(&mut self, now: f64, players: &[(u64, u64)]) -> Vec<Message> {
        let mut theirs = Vec::new();
        self.wounds.retain(|(at, wound)| {
            let player = players.iter().find(|(handle, _)| *handle == wound.by);
            theirs.extend(player.map(|(_, id)| Wound { by: *id, ..*wound }));
            player.is_none() && now - at < UNKNOWN
        });
        self.waiting.extend(theirs.chunks(BATCH).map(|w| Message::Wounds(w.to_vec())));
        std::mem::take(&mut self.waiting)
    }
}

/// Queues what I just did for everyone else's DICC. `before` is my card without it.
pub fn tell(before: &Card, events: &[Event]) {
    if !MATES.lock().unwrap().is_empty() {
        OUTBOX.lock().unwrap().events(before, events);
    }
}

/// Queues what just hurt me, for the DICC of whoever did it to count.
pub fn tell_wounds(now: f64, wounds: &[Wound]) {
    if !wounds.is_empty() {
        OUTBOX.lock().unwrap().wounds(now, wounds);
    }
}

/// Is a friend's fight mine too? `was` is the last answer, which stays while I'm in a loading screen.
pub fn near(was: bool, me: Option<Place>, friend: Option<Place>) -> bool {
    match (me, friend) {
        (Some(me), Some(friend)) => me.distance(&friend) < if was { FAR } else { NEAR },
        (Some(_), None) => false,
        (None, _) => was,
    }
}

/// When each player was first seen, and last heard.
#[derive(Default)]
pub struct Heard(HashMap<u64, (f64, Option<f64>)>);

impl Heard {
    pub fn seen(&mut self, now: f64, players: &[Player]) {
        self.0.retain(|id, _| players.iter().any(|p| p.id == *id));
        for p in players {
            self.0.entry(p.id).or_insert((now, None));
        }
    }

    /// False for someone who isn't in the session.
    pub fn from(&mut self, now: f64, id: u64) -> bool {
        self.0.get_mut(&id).map(|(_, last)| *last = Some(now)).is_some()
    }

    pub fn up(&self, now: f64, id: u64) -> Option<bool> {
        let (first, last) = self.0.get(&id)?;
        if now - last.unwrap_or(*first) < SILENT { last.map(|_| true) } else { Some(false) }
    }
}

/// Runs for as long as the game does, on its own thread.
pub fn run(base: usize) {
    let mut steam = None;
    let (mut heard, mut next_hello, mut before) = (Heard::default(), 0.0, Vec::new());
    // Names their DICC told us, for while their character isn't loaded here.
    let mut told: HashMap<u64, String> = HashMap::new();
    // Whether each friend stands near me, and whether their fight counts as mine.
    let mut together: HashMap<u64, (bool, bool)> = HashMap::new();
    loop {
        std::thread::sleep(EVERY);
        let (now, players) = (now(), game::players(base));
        let others: Vec<Player> = players.iter().filter(|p| !p.me).cloned().collect();
        heard.seen(now, &others);
        together.retain(|id, _| others.iter().any(|p| p.id == *id));
        let me = players.iter().find(|p| p.me);
        let here = me.and_then(|me| me.at);
        if steam.is_none() && !others.is_empty() {
            steam = Steam::find();
        }
        let hello = now >= next_hello;
        let messages = {
            let mut counter = COUNTER.lock().unwrap();
            counter.keep_only(&others.iter().map(|p| p.id).collect::<Vec<_>>());
            for friend in &others {
                let was = together.get(&friend.id).copied();
                // Near until I know better, or a friend would be missing for no visible reason.
                let near = near(was.is_none_or(|(near, _)| near), here, friend.at);
                let is = (near, counter.set_near(now, friend.id, near));
                if was != Some(is) {
                    together.insert(friend.id, is);
                    let metres = here.zip(friend.at).map(|(a, b)| a.distance(&b));
                    let how = match is { (true, _) => "with me", (_, true) => "with me by boss", _ => "away" };
                    log::line(&format!("{} is {how}: {metres:?} metres, me {here:x?}, them {:x?}", friend.id, friend.at));
                }
            }
            let mut outbox = OUTBOX.lock().unwrap();
            if hello && !others.is_empty() {
                // Again and again, because someone may only just have got here.
                outbox.card(&counter.my_card(now));
            }
            outbox.take(now, &others.iter().map(|p| (p.handle, p.id)).collect::<Vec<_>>())
        };
        if let Some(steam) = &steam {
            if hello {
                next_hello = now + HELLO;
                let hello = Message::Hello(unsafe { game::my_name(base) }.unwrap_or_default()).encode();
                for p in &others {
                    steam.accept(p.id);
                    steam.send(p.id, &hello);
                }
            }
            // Only to a DICC that answers, or Steam would pile them up for someone without one.
            for bytes in messages.iter().map(Message::encode) {
                for p in others.iter().filter(|p| heard.up(now, p.id) == Some(true)) {
                    steam.send(p.id, &bytes);
                }
            }
            steam.receive(|from, bytes| match Message::decode(bytes) {
                Some(message) if heard.from(now, from) => match message {
                    Message::Hello(name) if name.is_empty() => {}
                    Message::Hello(name) => drop(told.insert(from, name)),
                    Message::Events(events) => {
                        let mut counter = COUNTER.lock().unwrap();
                        events.iter().for_each(|e| counter.record_for(now, from, *e));
                    }
                    Message::Card(card) => COUNTER.lock().unwrap().set_card(now, from, &card),
                    Message::Wounds(wounds) => {
                        let mine: Vec<Wound> = wounds.into_iter().filter(|w| me.is_some_and(|me| me.id == w.by)).collect();
                        others.iter().filter(|p| p.id == from).for_each(|p| hooks::landed(p.handle, &mine));
                    }
                },
                _ => {}
            });
        }
        let name = |p: &Player| p.name.clone().or_else(|| told.get(&p.id).cloned()).unwrap_or_else(|| "Player".into());
        let mates: Vec<Mate> = others.iter().map(|p| Mate { id: p.id, name: name(p), chr: p.chr, handle: p.handle, up: heard.up(now, p.id) }).collect();
        let summary: Vec<(String, Option<bool>)> = mates.iter().map(|m| (m.name.clone(), m.up)).collect();
        if summary != before {
            log::line(&format!("playing with {summary:?}, steam {}", if steam.is_some() { "ready" } else { "not ready" }));
            before = summary;
        }
        *MATES.lock().unwrap() = mates;
    }
}
