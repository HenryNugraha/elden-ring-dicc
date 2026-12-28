//! The three hooks. HP changes are only counted in `set_hp`; the other two hooks just note
//! what is going on, so a change is never counted twice and never goes missing.

use crate::coop::{self, MATES};
use crate::credit::{claim, credit, healing, ticked, wounds, Blow, Cause, SPIRIT_ASH_TEAM, Why, Wound};
use crate::fight::{Counter, Event, Source};
use crate::game::{self, Chr, Doer, Effect, Hit, Site};
use crate::log;
use crate::traces::{named, Doing, Traces};
use hudhook::mh::{MH_EnableHook, MH_Initialize, MhHook};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::fmt::Write;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;
use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;

type HitFn = unsafe extern "system" fn(usize, usize, usize, u8, u8);
type TickFn = unsafe extern "system" fn(usize, i32, *mut u64, *mut u8, *mut [i32; 3], u8);
type SetHpFn = unsafe extern "system" fn(usize, i32, u8, f32, f32, u8);

static BASE: AtomicUsize = AtomicUsize::new(0);
static HIT: AtomicUsize = AtomicUsize::new(0);
static TICK: AtomicUsize = AtomicUsize::new(0);
static SET_HP: AtomicUsize = AtomicUsize::new(0);

/// Filled by the game's threads, read by the overlay.
pub static COUNTER: Mutex<Counter> = Mutex::new(Counter::new());
static TRACES: Mutex<Traces> = Mutex::new(Traces::new());
static CLOCK: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Seconds on the clock every fight is timed with.
pub fn now() -> f64 {
    CLOCK.elapsed().as_secs_f64()
}

/// Told every frame, because a skill's projectile can land after its animation.
pub fn watch(base: usize) {
    let skill = game::my_skill(base);
    TRACES.lock().unwrap().using(now(), skill);
}

/// A hit being applied on this thread right now.
#[derive(Clone, Copy)]
struct Landing {
    victim: usize,
    attacker: Option<Chr>,
    hit: Hit,
    /// What it counts as, if I'm the attacker.
    source: Source,
    why: Why,
    doing: Doing,
}

/// The last effect tick worked out on this thread. The game applies it right after.
struct Tick {
    victim: usize,
    from: u64,
    /// HP changes it announced that haven't happened yet.
    parts: [i32; 3],
    effects: Vec<Effect>,
}

thread_local! {
    static LANDING: Cell<Option<Landing>> = const { Cell::new(None) };
    static LAST_TICK: RefCell<Option<Tick>> = const { RefCell::new(None) };
}

unsafe extern "system" fn on_hit(module: usize, attacker: usize, info: usize, dead: u8, no_damage: u8) {
    let original: HitFn = std::mem::transmute(HIT.load(Relaxed));
    let base = BASE.load(Relaxed);
    let mut landing = Landing { victim: game::owner(module), attacker: game::chr(base, attacker), hit: game::hit(info), source: Source::Other, why: Why::NotMine, doing: Doing::default() };
    // Before the hit lands, because its effects can start hurting right away.
    if let (Some(victim), Some(attacker)) = (game::chr(base, landing.victim), landing.attacker) {
        let mut traces = TRACES.lock().unwrap();
        traces.chilled(now(), victim.handle, attacker.handle, &landing.hit);
        if attacker.me {
            landing.doing = Doing { held: game::held_weapon(base), cast: game::last_cast(base), skill: game::my_skill(base) };
            (landing.source, landing.why) = traces.hit(now(), victim.handle, &landing.hit, landing.doing);
        }
    }
    // Hits can nest (a hit that triggers another), so put the outer one back afterwards.
    let outer = LANDING.replace(Some(landing));
    original(module, attacker, info, dead, no_damage);
    LANDING.set(outer);
}

unsafe extern "system" fn on_tick(effects: usize, max_hp: i32, from: *mut u64, tag: *mut u8, out: *mut [i32; 3], flag: u8) {
    let original: TickFn = std::mem::transmute(TICK.load(Relaxed));
    let ticking = game::ticking_effects(effects, max_hp);
    original(effects, max_hp, from, tag, out, flag);
    let total = out.read_unaligned();
    let tick = (total != [0; 3]).then(|| Tick { victim: game::read(effects, 0x10), from: from.read_unaligned(), parts: total, effects: ticking });
    LAST_TICK.with(|last| *last.borrow_mut() = tick);
}

unsafe extern "system" fn on_set_hp(data: usize, new_hp: i32, a: u8, b: f32, c: f32, d: u8) {
    let original: SetHpFn = std::mem::transmute(SET_HP.load(Relaxed));
    let before = game::hp(data);
    let victim = game::owner(data);
    let landing = LANDING.get().filter(|l| l.victim == victim);
    let ticked = LAST_TICK.with_borrow_mut(|last| {
        let tick = last.as_mut().filter(|t| landing.is_none() && t.victim == victim)?;
        claim(&mut tick.parts, new_hp - before)
    });
    original(data, new_hp, a, b, c, d);
    let after = game::hp(data);
    if after != before {
        report(data, victim, (before, after), landing, ticked);
    }
}

unsafe fn report(data: usize, victim: usize, (before, after): (i32, i32), landing: Option<Landing>, ticked: Option<usize>) {
    let base = BASE.load(Relaxed);
    let Some(chr) = game::chr(base, victim) else { return };
    let (from, effects) = LAST_TICK.with_borrow(|last| match (last, ticked) {
        (Some(tick), Some(part)) => (tick.from, tick.effects.iter().filter(|e| e.part == part).copied().collect()),
        _ => (game::NOBODY, Vec::new()),
    });
    let callers = callers(base);
    let me = game::chr(base, game::main_player(base)).map_or(game::NOBODY, |c| c.handle);
    let (effects, mut why): (Vec<(Effect, Source)>, Vec<Why>) = {
        let mut traces = TRACES.lock().unwrap();
        let effects: Vec<Effect> = effects.into_iter().map(|e: Effect| traces.owned(now(), chr.handle, e)).collect();
        let mut source = |e: &Effect| match chr.me {
            false if e.from == me => traces.source(now(), chr.handle, e),
            false => (Source::Other, Why::NotMine),
            true => named(e).unwrap_or((Source::Other, Why::Unknown)),
        };
        effects.into_iter().map(|e| (e, source(&e))).map(|(e, (source, why))| ((e, source), why)).unzip()
    };
    let cause = match landing {
        Some(l) => {
            why = vec![l.why];
            Cause::Hit(l.attacker, l.source)
        }
        None => match game::doer(&callers) {
            Doer::Fall => Cause::Fall,
            Doer::Reset => Cause::Reset,
            Doer::Else if ticked.is_some() => Cause::Effects(&effects),
            Doer::Else => Cause::Unknown,
        },
    };
    let events = credit(chr, me, before, after, &cause);
    count(&events);
    if !chr.me {
        someone_else(victim, chr, before, after, &cause);
    } else if after < before {
        coop::tell_wounds(now(), &wounds(before - after, landing.as_ref().map(|l| &l.hit), &cause));
    }
    // Enemies filling up while an area loads would bury everything else in the log.
    if log::on() && (chr.me || after < before) {
        describe(base, data, chr, (before, after), landing.map(|l| (l.hit, l.doing)), &cause, from, &format!("{events:?} why {why:?}"), &callers);
    }
}

/// Adds what I did or went through to my fight, and tells the others.
fn count(events: &[Event]) {
    if events.is_empty() {
        return;
    }
    let now = now();
    let mut counter = COUNTER.lock().unwrap();
    // The others hear of a new battle before the hit that started it.
    events.iter().for_each(|e| counter.begin(now, *e));
    coop::tell(&counter.my_card(now), events);
    events.iter().for_each(|e| counter.record(now, *e));
}

/// Another player's DICC says what I did to them. `victim` is their character's handle on my PC.
pub fn landed(victim: u64, wounds: &[Wound]) {
    let event = |wound: &Wound| {
        let (source, why) = TRACES.lock().unwrap().landed(now(), victim, wound.blow);
        log::line(&format!("LANDED on player {victim:x}: {wound:?} counted {source:?} why {why:?}"));
        match wound.blow {
            Blow::Hit { .. } => Event::Dealt(source, wound.lost),
            Blow::Effect { .. } => ticked(source, wound.lost),
        }
    };
    count(&wounds.iter().map(event).collect::<Vec<_>>());
}

/// HP of enemies, and of players whose DICC doesn't tell me about it.
fn someone_else(victim: usize, chr: Chr, before: i32, after: i32, cause: &Cause<'_>) {
    let mate = MATES.lock().unwrap().iter().find(|m| m.chr == victim).map(|m| (m.id, m.up));
    let change = after - before;
    let mut counter = COUNTER.lock().unwrap();
    match mate {
        Some((id, Some(false))) if change < 0 => counter.record_for(now(), id, Event::Taken(Source::Other, -change)),
        Some((id, Some(false))) if before > 0 => healing(change, cause).into_iter().for_each(|e| counter.record_for(now(), id, e)),
        None if change < 0 && chr.team != SPIRIT_ASH_TEAM => counter.enemy_lost(now(), -change),
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn describe(base: usize, data: usize, victim: Chr, (before, after): (i32, i32), hit: Option<(Hit, Doing)>, cause: &Cause<'_>, from: u64, counted: &str, callers: &[usize]) {
    let mut text = format!("HP {:+} ({before} -> {after} of {}) on {}", after - before, game::max_hp(data), who(Some(victim)));
    match (cause, hit) {
        (Cause::Hit(attacker, _), Some((hit, doing))) => {
            let _ = write!(
                text,
                " | HIT by {} damage={} weapon={} slot={} context={} flags={:#x} attack={:?} bullet_id={} source_kind={}",
                who(*attacker), hit.damage, hit.weapon, hit.slot, hit.context, hit.flags, hit.attack, hit.bullet_id, hit.source_kind
            );
            let carried: Vec<i32> = hit.effects.into_iter().filter(|id| *id > 0).collect();
            let _ = write!(text, " effects={carried:?} cast={}", doing.cast.unwrap_or(-1));
            if attacker.is_some_and(|a| a.me) {
                let _ = write!(text, " animations={:?}", game::my_animations(base));
            }
            if let Some(b) = hit.bullet {
                let _ = write!(text, " BULLET id={} behavior={} magic={} goods={} owner={:x}", b.id, b.behavior, b.magic, b.goods, b.owner);
            }
        }
        (Cause::Effects(effects), _) => {
            let _ = write!(text, " | EFFECT from={from:x}");
            for (e, _) in *effects {
                let _ = write!(text, " [id={} state={} from={:x} asks={:+.1}]", e.id, e.state, e.from, e.amount);
            }
        }
        (Cause::Fall, _) => text.push_str(" | FALL"),
        (Cause::Reset, _) => text.push_str(" | RESET"),
        _ => text.push_str(" | OTHER"),
    }
    let _ = write!(text, " | counted {counted} | via");
    for at in callers {
        let _ = write!(text, " {at:x}");
    }
    log::line(&text);
}

fn who(chr: Option<Chr>) -> String {
    match chr {
        None => "nobody".into(),
        Some(c) => format!(
            "{}(handle={:x} npc={} model={} kind={} team={})",
            if c.me { "ME" } else { "chr" }, c.handle, c.npc_param, c.model, c.kind, c.team
        ),
    }
}

/// Which game functions led here, the closest first, as offsets in the exe.
unsafe fn callers(base: usize) -> Vec<usize> {
    let mut frames = [std::ptr::null_mut::<c_void>(); 12];
    let count = RtlCaptureStackBackTrace(0, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut());
    let offsets = frames[..count as usize].iter().map(|frame| (*frame as usize).wrapping_sub(base));
    offsets.filter(|offset| *offset < 0x5e0_0000).collect()
}

pub unsafe fn hook(base: usize, site: &Site, detour: *mut c_void, original: &AtomicUsize) -> Result<*mut c_void, String> {
    let target = (base + site.rva) as *mut c_void;
    let head: [u8; 12] = game::read(target as usize, 0);
    // A jump at the start means another mod already hooked it, which stacks fine.
    if head != site.head && head[0] != 0xe9 && head[..2] != [0xff, 0x25] {
        return Err(format!("'{}' looks different in this game version ({head:02x?})", site.name));
    }
    let hook = MhHook::new(target, detour).map_err(|e| format!("could not hook '{}': {e:?}", site.name))?;
    original.store(hook.trampoline() as usize, Relaxed);
    log::line(&format!("hooked '{}'{}", site.name, if head == site.head { "" } else { " on top of another mod" }));
    Ok(target)
}

/// All three or nothing: a half-hooked set would credit damage wrongly.
pub unsafe fn install(base: usize) -> Result<(), String> {
    BASE.store(base, Relaxed);
    // Says "already initialised" when the overlay got there first, which is fine.
    let _ = MH_Initialize();
    let targets = [
        hook(base, &game::HIT, on_hit as *mut c_void, &HIT)?,
        hook(base, &game::EFFECT_TICK, on_tick as *mut c_void, &TICK)?,
        hook(base, &game::SET_HP, on_set_hp as *mut c_void, &SET_HP)?,
    ];
    for target in targets {
        MH_EnableHook(target).ok().map_err(|e| format!("could not switch a hook on: {e:?}"))?;
    }
    Ok(())
}
