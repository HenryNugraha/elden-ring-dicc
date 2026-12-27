//! The counting rules, including a replay of a real fight from the first in-game test.

use dicc::catalog::{self, Catalog, UNNAMED_BURN};
use dicc::credit::{claim, credit, source_of, Cause};
use dicc::fight::{Counter, Event::*, Hud, Line, Source::*, View};
use dicc::coop::{near, Outbox};
use dicc::game::{Bullet, Chr, Effect, Hit, Place};
use dicc::share::Message;
use dicc::traces::Traces;

/// The installed mod's names, read once for all tests.
fn names() -> &'static Catalog {
    catalog::load(std::path::Path::new("C:/Games/Elden Ring/ConvergenceER/mod"));
    catalog::names()
}

const ME: u64 = 0xffff_ffff_1750_0000;
const FRIEND: u64 = 0xffff_ffff_1750_0001;

fn chr(me: bool, team: u8) -> Chr {
    Chr { handle: if me { ME } else { 0x3c2a }, npc_param: 0, model: 0, kind: 5, team, me }
}
fn hit(weapon: i32, magic: Option<i32>) -> Hit {
    let bullet = magic.map(|magic| Bullet { id: 1, behavior: 1, magic, goods: -1, owner: ME });
    Hit { damage: 324, weapon, slot: 0, context: 0, flags: 0, attack: [0, 0], bullet_id: -1, source_kind: 1, effects: [-1; 13], bullet }
}
fn bleed(from: u64, amount: f32) -> (Effect, dicc::fight::Source) {
    (Effect { id: 6400, state: 6, from, amount }, Status(6))
}

#[test]
fn hits_go_to_the_right_source() {
    let (me, enemy) = (chr(true, 1), chr(false, 6));
    names();
    let by_me = |h| credit(enemy, ME, 500, 400, &Cause::Hit(Some(me), source_of(&h).unwrap()));
    assert_eq!(by_me(hit(9_270_005, None)), [Dealt(Weapon(9_270_000), 100)]);
    assert_eq!(by_me(hit(177_760_003, Some(-1))), [Dealt(Weapon(177_760_000), 100)], "a skill's projectile is its weapon");
    assert_eq!(by_me(hit(33_000_000, Some(4000))), [Dealt(Spell(4000), 100)], "a spell is not its staff");
    assert_eq!(source_of(&hit(-1, Some(-1))), None);
    assert_eq!(credit(enemy, ME, 500, 400, &Cause::Hit(Some(chr(false, 47)), Other)), [Dealt(SpiritAsh(0), 100)]);
    assert_eq!(credit(enemy, ME, 500, 400, &Cause::Hit(Some(enemy), Other)), [], "enemies hurting each other");
    assert_eq!(credit(enemy, ME, 55, 0, &Cause::Hit(Some(me), Weapon(9_270_000))), [Dealt(Weapon(9_270_000), 55)], "overkill");
}

#[test]
fn effects_are_split_by_who_caused_them() {
    let enemy = chr(false, 6);
    let both = [bleed(ME, -300.0), bleed(FRIEND, -100.0)];
    assert_eq!(credit(enemy, ME, 1000, 600, &Cause::Effects(&both)), [Dealt(Status(6), 300)]);
    assert_eq!(credit(enemy, ME, 200, 0, &Cause::Effects(&both)), [Dealt(Status(6), 150)]);
    assert_eq!(credit(enemy, ME, 1000, 900, &Cause::Effects(&both[1..])), []);
}

#[test]
fn an_effect_only_explains_its_own_change() {
    let mut parts = [1, 0, 0];
    assert!(!claim(&mut parts, 103), "the load-in fill from the first test's log");
    assert!(claim(&mut parts, 1));
    assert!(!claim(&mut parts, 1), "already used");
    assert!(claim(&mut [-500, 0, 0], -48), "a killing tick takes less than it asked");
}

#[test]
fn my_own_hp() {
    let me = chr(true, 1);
    assert_eq!(credit(me, ME, 1000, 800, &Cause::Unknown), [Taken(200)]);
    assert_eq!(credit(me, ME, 800, 1000, &Cause::Unknown), [Healed(200)]);
    assert_eq!(credit(me, ME, 0, 1000, &Cause::Unknown), [], "respawning is not healing");
}

#[test]
fn regen_is_told_apart_from_other_healing() {
    names();
    let me = chr(true, 1);
    let asks = |id, amount| (Effect { id, state: 0, from: u64::MAX, amount }, Other);
    // Blessed Dew Talisman and Blessing of Grace, as logged.
    let both = [asks(350_200, 4.0), asks(1_679_000, 7.0)];
    let healed = |before, after, effects: &[_]| credit(me, ME, before, after, &Cause::Effects(effects));
    assert_eq!(healed(1067, 1078, &both), [Regen(11)]);
    assert_eq!(healed(1096, 1100, &both), [Regen(4)], "stopped by full HP");
    assert_eq!(healed(300, 911, &both), [Regen(11), Healed(600)], "a flask in the same tick");
    assert_eq!(healed(1085, 1100, &[asks(601, 1100.0)]), [Healed(15)], "resting at a grace heals once");
    assert_eq!(healed(0, 11, &both), [], "respawning is not healing");
}

#[test]
fn replay_of_the_first_real_fight() {
    let (whisper, hinokami) = (Weapon(177_760_000), Weapon(9_270_000));
    let mut c = Counter::new();
    c.record(55.548, Dealt(whisper, 55));
    assert!(c.shown(63.5).is_some() && c.shown(63.6).is_none(), "gone 8 seconds after the last hit");
    let mut events: Vec<(f64, _)> = vec![
        (91.734, Dealt(whisper, 230)), (98.084, Dealt(whisper, 185)), (100.152, Taken(196)), (106.584, Dealt(whisper, 168)),
        (108.777, Healed(5)), (108.786, Dealt(Other, 10)), (109.053, Dealt(hinokami, 48)),
    ];
    let regen = [100.268, 101.283, 102.272, 103.286, 104.304, 105.300, 106.312, 107.273, 108.284, 109.377, 110.275, 111.280, 112.294, 113.276, 114.281, 115.272];
    events.extend(regen.map(|t| (t, Regen(11))));
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    events.into_iter().for_each(|(t, e)| c.record(t, e));

    let fight = c.shown(116.0).expect("still up");
    assert_eq!((fight.total(), fight.taken, fight.healed), (641, 196, 181), "all of the enemy's 641 HP");
    assert_eq!(fight.slots(5).0.iter().map(|t| (t.source, t.damage)).collect::<Vec<_>>(), [(whisper, 583), (hinokami, 48), (Other, 10)]);
    assert!((fight.per_second() - 60.8).abs() < 0.1, "{}", fight.per_second());
    assert_eq!(fight.feed(32).filter(|e| e.line == Line::Healed).map(|e| e.amount).collect::<Vec<_>>(), [5], "regen is only in the total");
    assert!(c.shown(117.1).is_none(), "regen doesn't keep it open");
}

#[test]
fn healing_never_starts_a_fight() {
    let mut c = Counter::new();
    c.record(1.0, Healed(500));
    c.record(1.0, Regen(11));
    assert!(c.shown(1.0).is_none());
}

#[test]
fn f6() {
    let mut c = Counter::new();
    c.record(0.0, Dealt(Other, 1));
    let views: Vec<_> = (0..4).map(|_| (c.view, c.press(1.0)).0).collect();
    assert_eq!(views, [View::Feed, View::Slots, View::Off, View::Feed]);
    c.view = View::Slots;
    assert!(c.shown(20.0).is_none());
    c.press(20.0);
    assert!(c.view == View::Slots && c.shown(27.9).is_some() && c.shown(28.1).is_none(), "recalls for 8 seconds");
    c.press(40.0);
    c.record(41.0, Dealt(Other, 7));
    assert_eq!(c.shown(41.0).unwrap().total(), 7, "a recalled fight is over, so a new hit starts fresh");
}

/// The game's HUD in one state, told every tenth of a second.
fn hud(c: &mut Counter, from: f64, to: f64, hud: Option<Hud>) {
    let mut now = from;
    while now < to {
        c.set_game_hud(now, hud);
        now += 0.1;
    }
}

#[test]
fn stays_as_long_as_the_games_hud() {
    let mut c = Counter::new();
    c.record(0.0, Dealt(Other, 10));
    hud(&mut c, 0.0, 0.8, Some(Hud::Away));
    assert!(c.shown(0.7).is_none(), "the game's HUD isn't there yet");
    hud(&mut c, 0.8, 20.0, Some(Hud::Up));
    assert_eq!(c.shown(20.0).unwrap().total(), 10, "20 seconds without a hit, but the HUD is still up");
    assert!(c.shown(25.0).is_some(), "a game that freezes for a while doesn't end the fight");
    c.record(20.0, Dealt(Other, 5));
    assert_eq!(c.shown(20.0).unwrap().total(), 15, "so it's still the same fight");
    hud(&mut c, 20.0, 60.0, None);
    assert!(c.shown(60.0).is_none(), "with nothing to follow, it goes by the hits");
}

#[test]
fn a_finished_fight_stays_finished() {
    // Everything that brings the game's HUD back without a hit: E, a flask, a gesture.
    for back in [20.6, 21.0, 22.0, 24.0, 40.0] {
        let mut c = Counter::new();
        c.record(0.0, Dealt(Other, 10));
        hud(&mut c, 0.0, 20.0, Some(Hud::Up));
        hud(&mut c, 20.0, back, Some(Hud::Away));
        hud(&mut c, back, back + 6.0, Some(Hud::Up));
        assert!(c.shown(back + 0.1).is_none() && c.shown(back + 5.9).is_none(), "HUD back at {back}");
        c.record(back + 6.0, Dealt(Other, 1));
        hud(&mut c, back + 6.0, back + 7.0, Some(Hud::Up));
        assert_eq!(c.shown(back + 7.0).unwrap().total(), 1, "HUD back at {back}, and the next fight starts from zero");
    }
}

#[test]
fn hides_along_with_the_games_hud() {
    let mut c = Counter::new();
    c.record(0.0, Dealt(Other, 10));
    hud(&mut c, 0.0, 2.0, Some(Hud::Up));
    hud(&mut c, 2.0, 4.0, Some(Hud::Away));
    assert!(c.shown(3.9).is_none(), "even mid-battle");
    hud(&mut c, 4.0, 5.0, Some(Hud::Up));
    assert!(c.shown(4.9).is_none(), "only a hit brings it back");
    c.record(5.0, Dealt(Other, 10));
    hud(&mut c, 5.0, 6.0, Some(Hud::Up));
    assert_eq!(c.shown(5.9).unwrap().total(), 20, "less than 8 seconds since the last hit, so still the same fight");
    hud(&mut c, 6.0, 6.3, Some(Hud::Away));
    hud(&mut c, 6.3, 20.0, Some(Hud::Up));
    assert_eq!(c.shown(20.0).unwrap().total(), 20, "a flicker changes nothing");
    hud(&mut c, 20.0, 21.0, Some(Hud::Away));
    let view = c.view;
    c.press(21.0);
    assert!(c.view == view && c.shown(28.9).is_some() && c.shown(29.1).is_none(), "the key brings it back for 8 seconds");
    c.preview(30.0);
    assert!(c.shown(30.0).is_some(), "changing settings always shows it");
}

#[test]
fn a_menu_is_not_the_end_of_a_fight() {
    let mut c = Counter::new();
    c.record(0.0, Dealt(Other, 10));
    hud(&mut c, 0.0, 2.0, Some(Hud::Up));
    hud(&mut c, 2.0, 6.0, Some(Hud::Covered));
    assert!(c.shown(5.9).is_none());
    hud(&mut c, 6.0, 6.2, Some(Hud::Away));
    hud(&mut c, 6.2, 15.0, Some(Hud::Up));
    assert_eq!(c.shown(15.0).unwrap().total(), 10, "a quick look at a menu");
    hud(&mut c, 15.0, 30.0, Some(Hud::Covered));
    hud(&mut c, 30.0, 31.0, Some(Hud::Up));
    assert!(c.shown(31.0).is_none(), "a long one");
}

#[test]
fn a_boss_outlasts_the_games_hud() {
    let mut c = Counter::new();
    c.record(0.0, Dealt(Other, 7));
    hud(&mut c, 0.0, 1.0, Some(Hud::Up));
    c.set_boss(1.0, true);
    hud(&mut c, 1.0, 2.0, Some(Hud::Up));
    assert!(c.shown(2.0).is_none(), "nobody hit the boss yet");
    c.record(2.0, Dealt(Other, 5));
    hud(&mut c, 2.0, 30.0, Some(Hud::Up));
    hud(&mut c, 30.0, 40.0, Some(Hud::Away));
    assert!(c.shown(39.9).is_none());
    hud(&mut c, 40.0, 41.0, Some(Hud::Up));
    assert_eq!(c.shown(41.0).unwrap().total(), 5, "the boss bar is still there, so it's the same fight");
}

#[test]
fn changing_settings_shows_something() {
    let mut c = Counter::new();
    c.view = View::Off;
    c.preview(1.0);
    assert_eq!(c.shown(1.0).unwrap().total(), 0, "nothing fought yet, and switched off");
    assert!(c.shown(9.1).is_none());
    c.view = View::Slots;
    c.record(10.0, Dealt(Other, 7));
    c.preview(30.0);
    assert_eq!(c.shown(30.0).unwrap().total(), 7, "the last fight");
    c.record(31.0, Dealt(Other, 2));
    assert_eq!(c.shown(31.0).unwrap().total(), 2, "a new fight starts from zero");

    let mut c = Counter::new();
    c.set_boss(100.0, true);
    c.preview(101.0);
    c.record(101.5, Dealt(Other, 100));
    c.record(103.5, Dealt(Other, 100));
    assert_eq!(c.shown(103.5).unwrap().per_second(), 80.0, "2.5 seconds, not the 5 since the game started");
}

#[test]
fn bosses() {
    let mut c = Counter::new();
    c.record(0.0, Dealt(Other, 100));
    c.set_boss(1.0, true);
    c.record(2.0, Dealt(Other, 5));
    assert_eq!(c.shown(60.0).unwrap().total(), 5, "starts from zero and stays up without hits");
    c.set_boss(60.0, false);
    assert!(c.shown(67.0).is_some() && c.shown(69.0).is_none());
    c.record(80.0, Dealt(Other, 3));
    assert_eq!(c.shown(80.0).unwrap().total(), 3, "the next fight is its own");
    assert!(c.shown(89.0).is_none(), "and goes away again");
}

#[test]
fn a_boss_with_two_bars_is_one_fight() {
    let mut c = Counter::new();
    c.set_boss(0.0, true);
    c.record(1.0, Dealt(Other, 100));
    c.set_boss(50.0, false);
    c.set_boss(51.0, true);
    c.record(52.0, Dealt(Other, 10));
    assert_eq!(c.shown(52.0).unwrap().total(), 110);
    c.set_boss(60.0, false);
    c.set_boss(75.0, true);
    c.record(76.0, Dealt(Other, 1));
    assert_eq!(c.shown(76.0).unwrap().total(), 1, "another try starts from zero");
}

#[test]
fn extra_sources_share_the_last_slot() {
    let mut c = Counter::new();
    (1..=7).for_each(|i| c.record(0.0, Dealt(Spell(i), i * 10)));
    let (top, rest) = c.shown(0.0).unwrap().slots(5);
    assert_eq!(top.iter().map(|t| t.damage).collect::<Vec<_>>(), [70, 60, 50, 40]);
    assert_eq!(rest.map(|(n, t)| (n, t.damage)), Some((3, 60)));
}

/// Curse of Midnight's own damage: no status, and no name besides the spell's.
const CURSE: i32 = 1_460_200;
const VINES: i32 = 1_492_100;

fn lasting(id: i32, state: u16) -> Effect {
    Effect { id, state, from: ME, amount: -4.0 }
}
fn leaving(hit: Hit, effects: &[i32]) -> Hit {
    let mut all = [-1; 13];
    all[..effects.len()].copy_from_slice(effects);
    Hit { effects: all, ..hit }
}

#[test]
fn burns_are_their_own_source() {
    let mut t = Traces::new();
    t.hit(1.0, 1, &leaving(hit(9_270_000, None), &[108_500]), None);
    let mut name = |id, state| names().describe(t.source(1.1, 1, &lasting(id, state)));
    for (id, state, expected) in [(108_500, 0, "Immolation"), (500_000_923, 0, "Immolation"), (6850, 0, "Destined Death"), (6400, 6, "Blood Loss"), (1, 2, "Poison"), (1, 5, "Scarlet Rot"), (1, 0, "Burn")] {
        let (found, icon) = name(id, state);
        assert_eq!(found, expected);
        assert!(names().picture(icon.expect("has an icon")).is_some());
    }
    assert_eq!(t.source(1.1, 1, &lasting(108_500, 0)), t.source(1.1, 1, &lasting(500_000_923, 0)), "one tile for all Immolation");
}

#[test]
fn a_spell_that_is_the_damage_stays_that_spell() {
    let (curse, vines) = (Spell(4600), Spell(4920));
    let cast = |spell| hit(33_000_000, Some(spell));
    let mut t = Traces::new();
    assert_eq!(t.source(0.0, 1, &lasting(CURSE, 0)), UNNAMED_BURN, "nothing known yet");
    t.hit(1.0, 1, &cast(4600), None);
    assert_eq!(t.source(1.1, 1, &lasting(CURSE, 0)), curse, "a projectile's effect belongs to the hit it came with");
    t.hit(1.2, 1, &leaving(cast(4920), &[6903, VINES]), None);
    assert_eq!(t.source(1.3, 1, &lasting(VINES, 0)), vines);
    assert_eq!(t.source(1.3, 1, &lasting(CURSE, 0)), curse, "casting something else doesn't move one already going");
    assert_eq!(t.source(1.5, 2, &lasting(VINES, 0)), UNNAMED_BURN, "another enemy");
    assert_eq!(t.source(9.0, 1, &lasting(VINES, 0)), vines, "slow effects keep their source");
    t.hit(20.0, 1, &cast(4600), None);
    assert_eq!(t.source(20.1, 1, &lasting(VINES, 0)), curse, "a new application");
}

fn aura(behavior: i32) -> Hit {
    Hit { bullet: Some(Bullet { id: 1, behavior, magic: -1, goods: -1, owner: ME }), ..hit(-1, None) }
}

#[test]
fn an_unknown_aura_goes_to_the_weapon_in_hand() {
    names();
    let (hinokami, blightreaver) = (Some(9_270_005), Some(177_760_103));
    let mut t = Traces::new();
    assert_eq!(t.hit(0.0, 1, &aura(77), hinokami), Weapon(9_270_000));
    assert_eq!(t.hit(5.0, 2, &aura(77), blightreaver), Weapon(9_270_000), "swapping while it runs changes nothing");
    assert_eq!(t.hit(5.0, 2, &aura(78), blightreaver), Weapon(177_760_100), "another aura");
    assert_eq!(t.hit(34.9, 2, &aura(77), blightreaver), Weapon(9_270_000), "still the same one, 30 seconds after its last hit");
    assert_eq!(t.hit(65.0, 2, &aura(77), blightreaver), Weapon(177_760_100), "started again");
    assert_eq!(t.hit(65.0, 2, &aura(3120), hinokami), Weapon(97_300_000), "a known aura doesn't care what I hold");
    assert_eq!(t.hit(65.0, 2, &hit(-1, None), hinokami), Weapon(9_270_000), "without a projectile too");
}

#[test]
fn effects_are_named_by_the_mod_itself() {
    let mut t = Traces::new();
    names();
    t.hit(1.0, 1, &hit(9_270_000, None), None);
    let mut name = |id| names().describe(t.source(1.1, 1, &lasting(id, 0)));
    let expected = [
        (6730, "Frostbite"), (6970, "Soul Drain"), (390_450, "Jewel of the Immovable"), (391_610, "Jewel of the Forge"),
        (7_002_306, "Night's Cavalry Helm"), (1_460_700, "Curse of Midnight"), (1_632_202, "Siphon the Formless"),
        (1621, "Hinokami"), // Poison Moth Flight's burst: one tick, so part of the hit
    ];
    for (id, expected) in expected {
        let (found, icon) = name(id);
        assert_eq!(found, expected, "effect {id}");
        assert!(names().picture(icon.expect("has an icon")).is_some(), "{expected}'s icon decodes");
    }
}

#[test]
fn projectiles_without_a_weapon_are_named_by_the_mod_itself() {
    let mut t = Traces::new();
    names();
    let mut name = |behavior, id| {
        let bullet = Some(Bullet { id, behavior, magic: -1, goods: -1, owner: ME });
        names().describe(t.hit(1.0, 1, &Hit { bullet, ..hit(-1, None) }, Some(9_270_000))).0
    };
    assert_eq!(name(460, 1), "Jewel of the Reckless", "a talisman's shockwave");
    assert_eq!(name(450, 1), "Braided Cord Robe", "armor");
    assert_eq!(name(1, 210_692_051), "Electrocharge", "by the projectile's number");
    assert_eq!(name(800_000_453, 1), "Hinokami", "a deflect shockwave names nothing, so the weapon in hand");
}

#[test]
fn a_fight_with_others() {
    let mut c = dicc::fight::Counter::new();
    c.enemy_lost(0.0, 900);
    assert!(c.battle(0.0).is_none(), "enemies hurting each other isn't my fight");
    c.record_for(1.0, 7, dicc::fight::Event::Dealt(Weapon(1), 300));
    c.enemy_lost(1.0, 300);
    assert!(c.battle(1.0).is_some(), "a friend's hit starts it here too");
    c.record(2.0, dicc::fight::Event::Dealt(Spell(2), 200));
    c.enemy_lost(2.0, 200);
    let left = |c: &dicc::fight::Counter| { let b = c.battle(2.0).unwrap(); (b.me.total(), b.others[&7].total(), b.leftover(&[8]).0) };
    assert_eq!(left(&c), (200, 300, 0));
    c.enemy_lost(2.0, 150);
    assert_eq!(left(&c), (200, 300, 150), "what nobody counted belongs to whoever has no DICC");
    c.record_for(2.0, 7, dicc::fight::Event::Dealt(Weapon(1), 1000));
    assert_eq!(left(&c), (200, 1300, 0), "a hit I haven't seen land yet never makes it negative");
    assert_eq!(c.battle(2.0).unwrap().leftover(&[7]).0, 450, "someone whose DICC went quiet keeps what it counted");
    let mut boss = dicc::fight::Counter::new();
    boss.set_boss(0.0, true);
    boss.enemy_lost(1.0, 500);
    assert_eq!(boss.battle(1.0).unwrap().leftover(&[7]).0, 500, "a boss fight starts with anyone's hit");
}

/// Two PCs, each with its own DICC, talking through the real messages.
struct Pc {
    id: u64,
    counter: Counter,
    outbox: Outbox,
}
impl Pc {
    fn pair() -> [Pc; 2] {
        [1, 2].map(|id| Pc { id, counter: Counter::new(), outbox: Outbox::new() })
    }
    /// The same steps as hooks.rs.
    fn does(&mut self, now: f64, event: dicc::fight::Event) {
        self.counter.begin(now, event);
        self.outbox.events(&self.counter.my_card(now), &[event]);
        self.counter.record(now, event);
    }
    fn total(&self, now: f64, of: u64) -> Option<i64> {
        let battle = self.counter.battle(now)?;
        if of == self.id { Some(battle.me.total()) } else { battle.with.contains(&of).then(|| battle.others.get(&of).map_or(0, |f| f.total())) }
    }
}
fn deliver(pcs: &mut [Pc; 2], now: f64, hello: bool) {
    for (from, to) in [(0, 1), (1, 0)] {
        if hello {
            let card = pcs[from].counter.my_card(now);
            pcs[from].outbox.card(&card);
        }
        let (id, messages) = (pcs[from].id, pcs[from].outbox.take());
        for message in messages {
            match Message::decode(&message.encode()).expect("understood") {
                Message::Events(events) => events.iter().for_each(|e| pcs[to].counter.record_for(now, id, *e)),
                Message::Card(card) => pcs[to].counter.set_card(now, id, &card),
                Message::Hello(_) => {}
            }
        }
    }
}
fn stand(pcs: &mut [Pc; 2], now: f64, near: bool) {
    pcs[0].counter.set_near(now, 2, near);
    pcs[1].counter.set_near(now, 1, near);
}

#[test]
fn two_fights_apart_stay_apart() {
    let mut pcs = Pc::pair();
    stand(&mut pcs, 0.0, false);
    deliver(&mut pcs, 0.0, true);
    pcs[1].does(1.0, Dealt(Weapon(2), 900));
    pcs[1].does(1.0, Taken(50));
    deliver(&mut pcs, 1.0, false);
    assert!(pcs[0].counter.battle(1.0).is_none(), "their fight doesn't open mine");
    pcs[0].does(2.0, Dealt(Weapon(1), 100));
    deliver(&mut pcs, 2.0, true);
    assert_eq!((pcs[0].total(2.0, 1), pcs[0].total(2.0, 2)), (Some(100), None), "only me on my screen");
    assert_eq!((pcs[1].total(2.0, 2), pcs[1].total(2.0, 1)), (Some(900), None), "only them on theirs");
    for t in 3..12 {
        pcs[1].does(f64::from(t), Dealt(Weapon(2), 10));
        deliver(&mut pcs, f64::from(t), t % 2 == 0);
    }
    assert!(pcs[0].counter.battle(10.1).is_none(), "their hits don't keep mine open");
    pcs[0].does(11.0, Dealt(Weapon(1), 7));
    assert_eq!(pcs[0].total(11.0, 1), Some(7), "so my next fight starts from zero");
}

#[test]
fn whoever_arrives_mid_fight_sees_all_of_it() {
    let mut pcs = Pc::pair();
    stand(&mut pcs, 0.0, false);
    for t in 0..5 {
        pcs[0].does(f64::from(t), Dealt(Weapon(1), 1000));
        pcs[0].does(f64::from(t), Taken(30));
        deliver(&mut pcs, f64::from(t), t % 2 == 0);
    }
    pcs[1].does(4.0, Dealt(Spell(9), 40));
    deliver(&mut pcs, 4.0, false);
    stand(&mut pcs, 4.5, true);
    let (mine, theirs) = (pcs[0].counter.battle(4.5).unwrap().clone(), pcs[1].counter.battle(4.5).unwrap().clone());
    assert_eq!((theirs.others[&1].total(), theirs.others[&1].taken), (5000, 150), "they see what I did so far");
    assert_eq!(theirs.others[&1].per_second(), mine.me.per_second());
    assert_eq!(theirs.others[&1].slots(5).0.iter().map(|t| (t.source, t.damage)).collect::<Vec<_>>(), [(Weapon(1), 5000)], "by source");
    assert_eq!(mine.others[&2].total(), 40, "and I see theirs");
    pcs[0].does(5.0, Dealt(Weapon(1), 1));
    deliver(&mut pcs, 5.0, true);
    stand(&mut pcs, 5.1, true);
    assert_eq!((pcs[0].total(5.1, 1), pcs[1].total(5.1, 1)), (Some(5001), Some(5001)), "nothing twice");
}

#[test]
fn whoever_arrives_without_a_fight_sees_it_with_the_next_hit() {
    let mut pcs = Pc::pair();
    stand(&mut pcs, 0.0, false);
    pcs[0].does(0.0, Dealt(Weapon(1), 1000));
    deliver(&mut pcs, 0.0, true);
    stand(&mut pcs, 1.0, true);
    assert!(pcs[1].counter.battle(1.0).is_none());
    pcs[0].does(2.0, Dealt(Weapon(1), 5));
    deliver(&mut pcs, 2.0, false);
    assert_eq!((pcs[1].total(2.0, 1), pcs[1].total(2.0, 2)), (Some(1005), Some(0)));
}

#[test]
fn whoever_joins_the_session_mid_fight_sees_all_of_it() {
    let mut pcs = Pc::pair();
    // Nobody was listening yet.
    pcs[0].does(0.0, Dealt(Weapon(1), 3000));
    pcs[0].outbox.take();
    stand(&mut pcs, 1.0, true);
    pcs[1].does(1.0, Dealt(Weapon(2), 20));
    pcs[0].does(1.5, Dealt(Status(6), 500));
    deliver(&mut pcs, 1.5, false);
    deliver(&mut pcs, 2.0, true);
    assert_eq!((pcs[1].total(2.0, 1), pcs[0].total(2.0, 2)), (Some(3500), Some(20)));
    deliver(&mut pcs, 4.0, true);
    assert_eq!(pcs[1].total(4.0, 1), Some(3500));
}

#[test]
fn a_finished_fight_is_not_history() {
    let mut pcs = Pc::pair();
    stand(&mut pcs, 0.0, false);
    pcs[1].does(0.0, Dealt(Weapon(2), 9000));
    deliver(&mut pcs, 0.0, true);
    deliver(&mut pcs, 10.0, true);
    pcs[0].does(11.0, Dealt(Weapon(1), 100));
    stand(&mut pcs, 12.0, true);
    deliver(&mut pcs, 12.0, true);
    assert_eq!((pcs[0].total(12.0, 1), pcs[0].total(12.0, 2)), (Some(100), Some(0)));
    pcs[1].does(13.0, Dealt(Weapon(2), 60));
    deliver(&mut pcs, 13.0, false);
    assert_eq!((pcs[0].total(13.0, 2), pcs[1].total(13.0, 1)), (Some(60), Some(100)), "I was mid-fight, so they do see mine");
}

#[test]
fn leaving_and_coming_back() {
    let mut pcs = Pc::pair();
    pcs[0].counter.set_boss(0.0, true);
    pcs[1].counter.set_boss(0.0, true);
    stand(&mut pcs, 0.0, true);
    deliver(&mut pcs, 0.0, true);
    pcs.iter_mut().for_each(|pc| pc.does(1.0, Dealt(Weapon(1), 100)));
    deliver(&mut pcs, 1.0, true);
    // They die and wake up far away, where another fight waits.
    pcs[1].counter.set_boss(2.0, false);
    stand(&mut pcs, 2.0, false);
    pcs[0].does(5.0, Dealt(Weapon(1), 50));
    deliver(&mut pcs, 5.0, true);
    deliver(&mut pcs, 12.0, true);
    pcs[1].does(20.0, Dealt(Weapon(1), 7));
    deliver(&mut pcs, 20.0, true);
    assert_eq!(pcs[0].total(20.0, 2), Some(100), "what they did in my fight stays, the rest isn't in it");
    pcs[1].counter.set_boss(21.0, true);
    stand(&mut pcs, 21.0, true);
    pcs[1].does(22.0, Dealt(Weapon(1), 30));
    deliver(&mut pcs, 22.0, true);
    assert_eq!(pcs[0].total(22.0, 2), Some(130), "added to what they did before");
    assert_eq!(pcs[1].total(22.0, 1), Some(150), "and they see everything I did meanwhile");
    // A short step away and back within the same fight changes nothing.
    stand(&mut pcs, 23.0, false);
    stand(&mut pcs, 24.0, true);
    assert_eq!((pcs[0].total(24.0, 2), pcs[1].total(24.0, 1)), (Some(130), Some(150)));
}

#[test]
fn a_boss_starts_from_zero_for_friends_too() {
    let mut pcs = Pc::pair();
    stand(&mut pcs, 0.0, true);
    pcs.iter_mut().for_each(|pc| pc.does(0.0, Dealt(Weapon(1), 100)));
    deliver(&mut pcs, 0.0, true);
    pcs[0].counter.set_boss(1.0, true);
    pcs[0].does(1.1, Dealt(Weapon(1), 5));
    deliver(&mut pcs, 1.1, false);
    pcs[1].counter.set_boss(1.4, true);
    pcs[1].does(1.5, Dealt(Weapon(1), 8));
    deliver(&mut pcs, 1.5, true);
    stand(&mut pcs, 1.6, true);
    assert_eq!((pcs[0].total(1.6, 1), pcs[0].total(1.6, 2)), (Some(5), Some(8)));
}

#[test]
fn walking_in_on_a_friends_boss_fight() {
    for waits_nearby in [true, false] {
        let mut pcs = Pc::pair();
        stand(&mut pcs, 0.0, waits_nearby);
        pcs[0].does(0.0, Dealt(Weapon(1), 77));
        deliver(&mut pcs, 0.0, true);
        pcs[0].counter.set_boss(1.0, true);
        for t in 1..20 {
            pcs[0].does(f64::from(t), Dealt(Weapon(1), 1000));
            deliver(&mut pcs, f64::from(t), t % 2 == 0);
        }
        // On the way there they hit something small.
        pcs[1].does(19.0, Dealt(Weapon(2), 60));
        deliver(&mut pcs, 19.0, false);
        stand(&mut pcs, 19.5, true);
        assert_eq!(pcs[0].total(19.5, 2), Some(if waits_nearby { 60 } else { 0 }), "what they did far away isn't part of my boss fight");
        pcs[1].counter.set_boss(20.0, true);
        stand(&mut pcs, 20.0, true);
        pcs[1].does(20.5, Dealt(Weapon(2), 300));
        deliver(&mut pcs, 20.5, false);
        stand(&mut pcs, 20.6, true);
        assert_eq!((pcs[1].total(20.6, 1), pcs[1].total(20.6, 2)), (Some(19_000), Some(300)), "they see my whole boss fight, but not what I did before it");
        assert_eq!(pcs[0].total(20.6, 2), Some(if waits_nearby { 360 } else { 300 }));
    }
}

#[test]
fn my_boss_starts_from_zero_while_a_friend_fights_something_else_nearby() {
    let mut pcs = Pc::pair();
    stand(&mut pcs, 0.0, true);
    pcs[1].does(0.0, Dealt(Weapon(2), 800));
    deliver(&mut pcs, 0.0, true);
    pcs[0].counter.set_boss(1.0, true);
    pcs[0].does(1.0, Dealt(Weapon(1), 10));
    stand(&mut pcs, 1.1, true);
    deliver(&mut pcs, 1.2, true);
    assert_eq!((pcs[0].total(1.2, 1), pcs[0].total(1.2, 2)), (Some(10), Some(0)));
}

/// Nobody tells me about their fight, but my game sees what they lose and heal.
#[test]
fn a_friend_without_dicc() {
    let mut c = Counter::new();
    c.set_near(0.0, 7, false);
    c.record_for(0.0, 7, Healed(500));
    c.record_for(1.0, 7, Taken(300));
    c.record_for(2.0, 7, Taken(300));
    assert!(c.battle(2.0).is_none());
    c.record(3.0, Dealt(Weapon(1), 1));
    c.set_near(4.0, 7, true);
    let theirs = c.battle(4.0).unwrap().others[&7].clone();
    assert_eq!((theirs.taken, theirs.healed), (600, 0), "pieced together from what I saw");
    c.set_near(5.0, 7, false);
    (6..20).for_each(|t| c.record(f64::from(t), Dealt(Weapon(1), 1)));
    c.set_near(20.0, 7, true);
    c.record_for(20.0, 7, Taken(5));
    assert_eq!(c.battle(20.0).unwrap().others[&7].taken, 605, "8 quiet seconds end their fight, not what they did in mine");
}

/// Ten thousand random steps. Whatever happens, both screens agree on a fight they share.
#[test]
fn both_screens_agree() {
    let mut seed = 12345u64;
    let mut roll = |n: u64| { seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); (seed >> 33) % n };
    let (mut pcs, mut now, mut near, mut compared) = (Pc::pair(), 0.0, false, 0);
    // How often they parted since either one's battle began: after coming back, a card may hold more than one fight.
    stand(&mut pcs, 0.0, false);
    for step in 0..10_000 {
        now += [0.1, 0.4, 1.0, 9.0][[0, 0, 0, 0, 0, 0, 1, 1, 2, 3][roll(10) as usize]];
        let who = roll(2) as usize;
        match roll(12) {
            0 => near = !near,
            1..=7 => pcs[who].does(now, Dealt(Weapon(roll(3) as i32), 1 + roll(500) as i32)),
            8 => pcs[who].does(now, Taken(1 + roll(90) as i32)),
            9 => pcs[who].does(now, Healed(1 + roll(90) as i32)),
            _ => {}
        }
        stand(&mut pcs, now, near);
        deliver(&mut pcs, now, step % 5 == 0);
        for (me, them) in [(0, 1), (1, 0)] {
            let Some(battle) = pcs[me].counter.battle(now) else { continue };
            let own = pcs[them].counter.my_card(now);
            let Some(seen) = battle.others.get(&pcs[them].id) else { continue };
            assert!(seen.total() == seen.slots(9).0.iter().map(|t| t.damage).sum::<i64>());
            if near && own.number != 0 && pcs[them].total(now, pcs[me].id).is_some() {
                let said: i64 = own.dealt.iter().map(|(_, n)| n).sum();
                assert!(seen.total() >= said, "step {step}: I see {} of the {said} on their own screen", seen.total());
                compared += 1;
            }
        }
    }
    assert!(compared > 500, "{compared}");
}

#[test]
fn how_near_is_near() {
    let at = |block: u32, x: f32| Some(Place { block, spot: [x, 0.0, 0.0] });
    let (tile, next, far, cave) = (0x3c2a_2400, 0x3c2b_2500, 0x3c2c_2400, 0x1f05_0000);
    assert!(near(false, at(tile, 0.0), at(next, 99.0)) && !near(false, at(tile, 0.0), at(tile, 110.0)));
    assert!(near(true, at(tile, 0.0), at(tile, 110.0)) && !near(true, at(tile, 0.0), at(tile, 121.0)), "no flicker at the edge");
    assert!(!near(true, at(tile, 0.0), at(cave, 6.7)), "spots on different maps don't compare");
    assert!(!near(true, at(cave, 0.0), at(0x1f06_0000, 5.0)) && near(false, at(cave, 0.0), at(cave, 99.0)), "nor in two different caves");
    assert!(near(false, at(tile, 0.0), at(u32::MAX, 10.0)), "just arrived, the game doesn't know the map yet");
    assert!(!near(true, at(tile, 0.0), at(far, 5.0)), "two squares away is never near");
    assert!(!near(true, at(tile, 0.0), None), "not loaded, so not here");
    assert!(near(true, None, at(tile, 0.0)) && !near(false, None, at(tile, 0.0)), "my loading screen changes nothing");
}

#[test]
fn whose_dicc_is_up() {
    let them = [dicc::game::Player { id: 7, name: None, chr: 0, at: None, me: false }];
    let mut heard = dicc::coop::Heard::default();
    heard.seen(0.0, &them);
    assert_eq!(heard.up(3.0, 7), None, "too early to tell");
    assert_eq!(heard.up(10.5, 7), Some(false), "never said hello");
    assert!(heard.from(11.0, 7) && !heard.from(11.0, 8), "strangers are ignored");
    assert_eq!((heard.up(20.0, 7), heard.up(21.5, 7)), (Some(true), Some(false)));
    heard.seen(22.0, &[]);
    assert_eq!(heard.up(22.0, 7), None, "left the session");
}

#[test]
fn thrown_items_are_their_own_source() {
    let mut pot = hit(9_270_005, Some(-1));
    pot.bullet.as_mut().unwrap().goods = 300;
    let source = Traces::new().hit(0.0, 1, &pot, None);
    assert_eq!((source, names().describe(source).0), (Item(300), "Fire Pot"));
}

#[test]
fn mod_weapons_in_an_affinity_place() {
    let name = |id| names().describe(names().weapon(id)).0;
    assert_eq!((name(177_760_003), name(177_760_103)), ("Death's Whisper", "Blightreaver"));
    assert_eq!(name(9_270_005), "Hinokami");
    assert_eq!(names().weapon(9_000_203), Weapon(9_000_000), "a real affinity is still the same weapon");
}

#[test]
fn poison_ticks_are_not_hits() {
    let tick = [(lasting(1, 2), Status(2))];
    assert_eq!(credit(chr(false, 6), ME, 100, 90, &Cause::Effects(&tick)), [Burned(Status(2), 10)]);
}

#[test]
fn a_burn_is_not_another_hit() {
    let mut c = Counter::new();
    c.record(0.0, Dealt(Weapon(1), 100));
    (1..=15).for_each(|i| c.record(f64::from(i) * 0.2, Burned(Weapon(1), 4)));
    c.record(3.1, Dealt(Weapon(1), 100));
    let feed: Vec<_> = c.shown(3.1).unwrap().feed(5).map(|e| (e.amount, e.count)).collect();
    assert_eq!(feed, [(100, 1), (160, 1)]);
    assert_eq!(c.shown(3.1).unwrap().total(), 260);
}

type Sums = std::collections::HashMap<dicc::fight::Source, i32>;

/// Lines are "time hit victim change weapon spell behaviour carried" or "time eff victim change id,state,from,asks...".
fn replay(fight: &str) -> Sums {
    names();
    let (mut traces, mut sums) = (Traces::new(), Sums::new());
    for line in fight.lines() {
        let part: Vec<&str> = line.split(' ').collect();
        let (now, victim, lost): (f64, _, i32) = (part[0].parse().unwrap(), u64::from_str_radix(part[2], 16).unwrap(), part[3].parse().unwrap());
        let (enemy, before) = (chr(false, 6), 100_000);
        let events = if part[1] == "hit" {
            let mut h = hit(part[4].parse().unwrap(), Some(part[5].parse().unwrap()));
            h.bullet.as_mut().unwrap().behavior = part.get(6).map_or(-1, |b| b.parse().unwrap());
            let carried: Vec<i32> = part.get(7).map_or(vec![], |ids| ids.split(',').map(|id| id.parse().unwrap()).collect());
            let source = traces.hit(now, victim, &leaving(h, &carried), None);
            credit(enemy, ME, before, before + lost, &Cause::Hit(Some(chr(true, 1)), source))
        } else {
            let effects: Vec<_> = part[4..].iter().map(|e| {
                let f: Vec<&str> = e.split(',').collect();
                let e = Effect { id: f[0].parse().unwrap(), state: f[1].parse().unwrap(), from: u64::from_str_radix(f[2], 16).unwrap(), amount: f[3].parse().unwrap() };
                (e, if e.from == ME { traces.source(now, victim, &e) } else { Other })
            }).collect();
            credit(enemy, ME, before, before + lost, &Cause::Effects(&effects))
        };
        for event in events {
            if let Dealt(source, n) | Burned(source, n) = event {
                *sums.entry(source).or_default() += n;
            }
        }
    }
    let mut named: Vec<_> = sums.iter().map(|(s, n)| (*n, names().describe(*s).0)).collect();
    named.sort_by(|a, b| b.cmp(a));
    println!("{named:?}");
    sums
}

fn named(sums: &Sums, name: &str) -> i32 {
    sums.iter().filter(|(s, _)| names().describe(**s).0 == name).map(|(_, n)| n).sum()
}

/// The second in-game test, where the burns showed as Other.
#[test]
fn replay_of_the_second_test() {
    let sums = replay(include_str!("second-fight.txt"));
    assert!(!sums.contains_key(&Other));
    assert!(["Immolation", "Destined Death", "Blood Loss"].iter().all(|n| named(&sums, n) > 0));
}

/// The third, where Blightreaver was Death's Whisper and two auras were Other.
#[test]
fn replay_of_the_third_test() {
    let sums = replay(include_str!("third-fight.txt"));
    assert!(!sums.contains_key(&Other));
    assert!(named(&sums, "Blightreaver") > 0 && named(&sums, "Death's Whisper") == 0);
    assert_eq!(named(&sums, "Dreadscale Odachi"), 23_822 + 29 * 41, "with its aura");
    assert_eq!(named(&sums, "Electrocharge"), 534 + 8 * 150, "with its aura");
}
