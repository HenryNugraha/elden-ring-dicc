//! The three hooks. HP changes are only counted in `set_hp`; the other two hooks just note
//! what is going on, so a change is never counted twice and never goes missing.

use crate::coop::{self, MATES};
use crate::credit::{claim, credit, healing, Cause, SPIRIT_ASH_TEAM};
use crate::fight::{Counter, Event, Source};
use crate::game::{self, Chr, Effect, Hit, Site};
use crate::log;
use crate::traces::Traces;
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

/// A hit being applied on this thread right now.
#[derive(Clone, Copy)]
struct Landing {
    victim: usize,
    attacker: Option<Chr>,
    hit: Hit,
    /// What it counts as, if I'm the attacker.
    source: Source,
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
    let mut landing = Landing { victim: game::owner(module), attacker: game::chr(base, attacker), hit: game::hit(info), source: Source::Other };
    // Before the hit lands, because its effects can start hurting right away.
    if let (Some(victim), true) = (game::chr(base, landing.victim), landing.attacker.is_some_and(|a| a.me)) {
        landing.source = TRACES.lock().unwrap().hit(now(), victim.handle, &landing.hit, game::held_weapon(base));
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
    let ticked = landing.is_none()
        && LAST_TICK.with_borrow_mut(|last| last.as_mut().is_some_and(|t| t.victim == victim && claim(&mut t.parts, new_hp - before)));
    original(data, new_hp, a, b, c, d);
    let after = game::hp(data);
    if after != before {
        report(data, victim, (before, after), landing, ticked);
    }
}

unsafe fn report(data: usize, victim: usize, (before, after): (i32, i32), landing: Option<Landing>, ticked: bool) {
    let base = BASE.load(Relaxed);
    let Some(chr) = game::chr(base, victim) else { return };
    let (from, effects) = LAST_TICK.with_borrow(|last| match last {
        Some(tick) if ticked => (tick.from, tick.effects.clone()),
        _ => (game::NOBODY, Vec::new()),
    });
    let me = game::chr(base, game::main_player(base)).map_or(game::NOBODY, |c| c.handle);
    let effects: Vec<(Effect, Source)> = {
        let mut traces = TRACES.lock().unwrap();
        let mut source = |e: &Effect| if e.from == me && !chr.me { traces.source(now(), chr.handle, e) } else { Source::Other };
        effects.iter().map(|e| (*e, source(e))).collect()
    };
    let cause = match landing {
        Some(l) => Cause::Hit(l.attacker, l.source),
        None if ticked => Cause::Effects(&effects),
        None => Cause::Unknown,
    };
    let events = credit(chr, me, before, after, &cause);
    if !events.is_empty() {
        let now = now();
        let mut counter = COUNTER.lock().unwrap();
        // The others hear of a new battle before the hit that started it.
        events.iter().for_each(|e| counter.begin(now, *e));
        coop::tell(&counter.my_card(now), &events);
        events.iter().for_each(|e| counter.record(now, *e));
    }
    if !chr.me {
        someone_else(victim, chr, before, after, &cause);
    }
    // Enemies filling up while an area loads would bury everything else in the log.
    if chr.me || after < before {
        describe(base, data, chr, (before, after), landing.map(|l| l.hit), &cause, from, &format!("{events:?}"));
    }
}

/// HP of enemies, and of players whose DICC doesn't tell me about it.
fn someone_else(victim: usize, chr: Chr, before: i32, after: i32, cause: &Cause<'_>) {
    let mate = MATES.lock().unwrap().iter().find(|m| m.chr == victim).map(|m| (m.id, m.up));
    let change = after - before;
    let mut counter = COUNTER.lock().unwrap();
    match mate {
        Some((id, Some(false))) if change < 0 => counter.record_for(now(), id, Event::Taken(-change)),
        Some((id, Some(false))) if before > 0 => healing(change, cause).into_iter().for_each(|e| counter.record_for(now(), id, e)),
        None if change < 0 && chr.team != SPIRIT_ASH_TEAM => counter.enemy_lost(now(), -change),
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn describe(base: usize, data: usize, victim: Chr, (before, after): (i32, i32), hit: Option<Hit>, cause: &Cause<'_>, from: u64, counted: &str) {
    let mut text = format!("HP {:+} ({before} -> {after} of {}) on {}", after - before, game::max_hp(data), who(Some(victim)));
    match (cause, hit) {
        (Cause::Hit(attacker, _), Some(hit)) => {
            let _ = write!(
                text,
                " | HIT by {} damage={} weapon={} slot={} context={} flags={:#x} attack={:?} bullet_id={} source_kind={}",
                who(*attacker), hit.damage, hit.weapon, hit.slot, hit.context, hit.flags, hit.attack, hit.bullet_id, hit.source_kind
            );
            let carried: Vec<i32> = hit.effects.into_iter().filter(|id| *id > 0).collect();
            let _ = write!(text, " effects={carried:?}");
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
        _ => text.push_str(" | OTHER"),
    }
    let _ = write!(text, " | counted {counted} | via{}", callers(base));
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

/// Which game functions led here, as offsets in the exe. This names the unknown causes.
unsafe fn callers(base: usize) -> String {
    let mut frames = [std::ptr::null_mut::<c_void>(); 12];
    let count = RtlCaptureStackBackTrace(0, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut());
    let mut text = String::new();
    for frame in &frames[..count as usize] {
        let offset = (*frame as usize).wrapping_sub(base);
        if offset < 0x5e0_0000 {
            let _ = write!(text, " {offset:x}");
        }
    }
    text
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
