//! The counting rules, including a replay of a real fight from the first in-game test.

use dicc::catalog::{self, Catalog, UNNAMED_BURN};
use dicc::credit::{claim, credit, source_of, ticked, wounds, Blow, Cause, Why, Wound};
use dicc::fight::{Counter, Event::*, Fight, Hud, Line, Source::*, View};
use dicc::coop::{near, Outbox};
use dicc::game::{Bullet, Chr, Effect, Hit, Place};
use dicc::share::Message;
use dicc::traces::{Doing, Traces};

/// The installed mod's names, read once for all tests.
fn names() -> &'static Catalog {
    catalog::load(std::path::Path::new("C:/Games/Elden Ring/ConvergenceER/mod"));
    catalog::names()
}

const ME: u64 = 0xffff_ffff_1750_0000;
const FRIEND: u64 = 0xffff_ffff_1750_0001;
/// A boss's name, by its number.
const BOSS: i32 = 904_730_000;

fn chr(me: bool, team: u8) -> Chr {
    Chr { handle: if me { ME } else { 0x3c2a }, npc_param: 0, model: 0, kind: 5, team, me }
}
fn hit(weapon: i32, magic: Option<i32>) -> Hit {
    let bullet = magic.map(|magic| Bullet { id: 1, behavior: 1, magic, goods: -1, owner: ME });
    Hit { damage: 324, weapon, slot: 0, context: 0, flags: 0, attack: [0, 0], bullet_id: -1, source_kind: 1, effects: [-1; 13], bullet }
}
/// What a hit counts as by itself, with nothing cast before.
fn said(hit: &Hit) -> Option<dicc::fight::Source> {
    source_of(hit, None, None, std::iter::empty()).map(|(source, _)| source)
}
fn holding(weapon: i32) -> Doing {
    Doing { held: Some(weapon), ..Doing::default() }
}
fn bleed(from: u64, amount: f32) -> (Effect, dicc::fight::Source) {
    (Effect { id: 6400, state: 6, from, amount, part: 0 }, Status(6))
}

#[test]
fn hits_go_to_the_right_source() {
    let (me, enemy) = (chr(true, 1), chr(false, 6));
    names();
    let by_me = |h| credit(enemy, ME, 500, 400, &Cause::Hit(Some(me), said(&h).unwrap()));
    assert_eq!(by_me(hit(9_270_005, None)), [Dealt(Weapon(9_270_000), 100)]);
    assert_eq!(by_me(hit(177_760_003, Some(-1))), [Dealt(Weapon(177_760_000), 100)], "a skill's projectile is its weapon");
    assert_eq!(by_me(hit(33_000_000, Some(4000))), [Dealt(Spell(4000), 100)], "a spell is not its staff");
    assert_eq!(said(&hit(-1, Some(-1))), None);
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
    assert_eq!(claim(&mut parts, 103), None, "the load-in fill from the first test's log");
    assert_eq!(claim(&mut parts, 1), Some(0));
    assert_eq!(claim(&mut parts, 1), None, "already used");
    assert_eq!(claim(&mut [-500, 0, 0], -48), Some(0), "a killing tick takes less than it asked");
    assert_eq!(claim(&mut [7, 600, 0], 600), Some(1), "a flask is told apart from regen in the same tick");
}

#[test]
fn my_own_hp() {
    let me = chr(true, 1);
    assert_eq!(credit(me, ME, 1000, 800, &Cause::Unknown), [Worn(Other, 200)]);
    assert_eq!(credit(me, ME, 800, 1000, &Cause::Unknown), [Regen(200)], "a mod's own regen stays out of the feed");
    assert_eq!(credit(me, ME, 0, 1000, &Cause::Unknown), [], "respawning is not healing");
    assert_eq!(credit(me, ME, 500, 1000, &Cause::Reset), [], "neither is a loading screen");
    assert_eq!(credit(me, ME, 1000, 500, &Cause::Reset), []);
    assert_eq!(credit(me, ME, 1000, 700, &Cause::Fall), [Taken(Fall, 300)]);
    assert_eq!(credit(me, ME, 1000, 700, &Cause::Hit(None, Other)), [Taken(Enemy(0, 0), 300)], "a trap");
}

#[test]
fn regen_is_told_apart_from_other_healing() {
    names();
    let me = chr(true, 1);
    let asks = |id, amount: f32| (Effect { id, state: 0, from: u64::MAX, amount, part: 0 }, Other);
    // Blessed Dew Talisman and Blessing of Grace, as logged.
    let both = [asks(350_200, 4.0), asks(1_679_000, 7.0)];
    let named = |id, amount| [(asks(id, amount).0, names().effect(id).unwrap())];
    let healed = |before, after, effects: &[_]| credit(me, ME, before, after, &Cause::Effects(effects));
    assert_eq!(healed(1067, 1078, &both), [Regen(11)]);
    assert_eq!(healed(1096, 1100, &both), [Regen(4)], "stopped by full HP");
    let with_heal = [&both[..], &named(1_642_000, 195.0)].concat();
    let urgent_heal = names().effect(1_642_000).unwrap();
    assert_eq!(names().describe(urgent_heal).0, "Urgent Heal");
    assert_eq!(healed(300, 506, &with_heal), [Healed(urgent_heal, 195), Regen(11)], "a spell in the same tick keeps its own line");
    assert_eq!(healed(1000, 1100, &with_heal), [Healed(urgent_heal, 89), Regen(11)], "stopped by full HP");
    assert_eq!(healed(1085, 1100, &[asks(601, 1100.0)]), [Regen(15)], "resting at a grace isn't a spell or an item");
    assert_eq!(healed(0, 11, &both), [], "respawning is not healing");
}

fn by_name(source: dicc::fight::Source) -> &'static str {
    names().describe(source).0
}

#[test]
fn healing_is_named_by_the_mod_itself() {
    names();
    let healing = |id| names().effect(id).map(by_name);
    let expected = [
        (1_642_001, "Urgent Heal"), (1_642_401, "Erdtree Heal"), // what others get from it
        (501_012, "Flask of Crimson Tears"), (500_810, "Rowa Raisin"), (3360, "Warming Stone"), (1631, "Prayerful Strike"), (1611, "Lifesteal Fist"),
    ];
    for (id, name) in expected {
        assert_eq!(healing(id), Some(name), "effect {id}");
        assert!(!names().regen(id), "effect {id}");
    }
    // Blessed Dew Talisman, Blessing of Grace, Blessing's Boon and Icon Shield.
    assert!([350_200, 1_679_000, 1_643_000, 5_321_400].iter().all(|id| names().regen(*id)));
}

/// A flask heals through another field than everything else, and regen can tick together with it.
#[test]
fn a_flask_and_regen_are_two_changes() {
    names();
    let flask = names().effect(501_012).unwrap();
    let sip = [(Effect { id: 501_012, state: 0, from: ME, amount: 1000.0, part: 1 }, flask)];
    assert_eq!(credit(chr(true, 1), ME, 300, 1100, &Cause::Effects(&sip)), [Healed(flask, 800)]);
}

#[test]
fn what_hurt_me() {
    names();
    let me = chr(true, 1);
    let enemy = |npc_param| Chr { npc_param, ..chr(false, 48) };
    let hurt = |cause: &Cause| credit(me, ME, 1000, 900, cause);
    let hit_by = |by| match hurt(&Cause::Hit(by, Other))[..] {
        [Taken(source, 100)] => source,
        ref other => panic!("{other:?}"),
    };
    let soldier = |handle| hit_by(Some(Chr { handle, ..enemy(43_111_110) }));
    assert_eq!((by_name(soldier(1)), by_name(soldier(2))), ("Godrick Soldier", "Godrick Soldier"));
    assert!(soldier(1) == soldier(1) && soldier(1) != soldier(2), "two of them, with one name");
    assert_eq!(by_name(hit_by(Some(enemy(543_760_000)))), "Berserker Mikkaa");
    assert_eq!(by_name(hit_by(Some(enemy(-1)))), "Hit taken", "no name");
    assert_eq!(by_name(hit_by(Some(chr(false, 1)))), "Hit taken", "another player");
    assert_eq!(by_name(hit_by(None)), "Hit taken", "a trap");
    assert_eq!(by_name(hit_by(Some(me))), "Hit taken", "my own bomb");

    let by_effect = |id, state, amount| {
        let effect = Effect { id, state, from: 0x3c2a, amount, part: 0 };
        hurt(&Cause::Effects(&[(effect, dicc::traces::named(&effect).map_or(Other, |(source, _)| source))]))
    };
    assert_eq!(by_effect(21_004, 5, -16.0), [Worn(Status(5), 100)], "Scarlet Rot goes on and on");
    assert_eq!(by_effect(1, 2, -16.0), [Worn(Status(2), 100)], "so does poison");
    assert_eq!(by_effect(6400, 6, -100.0), [Taken(Status(6), 100)], "Blood Loss is over at once");
    assert_eq!(by_effect(29_000, 0, -2.0), [Worn(Burn(9010), 100)]);
    assert_eq!(by_name(Burn(9010)), "Black Flame");
    assert_eq!(by_effect(800_000_101, 152, -6.0), [Drained(100)], "what my own gear costs me all the time");
    assert_eq!(by_effect(1, 0, -6.0), [Worn(Other, 100)], "nothing knows it");
}

/// Two soldiers hit me together, then the first one again. Only its own line changes.
#[test]
fn enemies_with_one_name_have_their_own_lines() {
    let (a, b) = (Enemy(43_111_110, 1), Enemy(43_111_110, 2));
    let mut mine = Counter::new();
    let mut friends = Counter::new();
    for (now, by, n) in [(1.0, a, 100), (1.0, b, 70), (1.4, a, 50), (1.5, b, 7), (1.6, a, 1), (9.0, b, 3)] {
        mine.record(now, Taken(by, n));
        // The same hits as a friend's screen gets them.
        let Some(Message::Events(told)) = Message::decode(&Message::Events(vec![Taken(by, n)]).encode()) else { panic!() };
        told.into_iter().for_each(|e| friends.record_for(now, 7, e));
    }
    let lines = |fight: &Fight| fight.feed(9).map(|e| (e.line, e.amount, e.count)).collect::<Vec<_>>();
    let expected = [(Line::Taken(b), 3, 1), (Line::Taken(b), 77, 2), (Line::Taken(a), 151, 3)];
    assert_eq!(lines(mine.shown(9.0).unwrap()), expected);
    assert_eq!(lines(&friends.battle(9.0).unwrap().others[&7]), expected);
}

#[test]
fn only_hits_are_a_fight() {
    let quiet = [Worn(Status(2), 9), Taken(Fall, 300), Drained(6), Regen(11), Healed(Item(1), 500)];
    let mut c = Counter::new();
    quiet.iter().for_each(|e| c.record(1.0, *e));
    assert!(c.shown(1.0).is_none(), "poison after a fight, or a fall, doesn't open the card");
    c.record(2.0, Taken(Enemy(1, 1), 10));
    quiet.iter().for_each(|e| c.record(9.0, *e));
    let fight = c.shown(9.0).expect("still up");
    assert_eq!((fight.taken, fight.healed), (10 + 9 + 300 + 6, 511), "but they count while it's up");
    assert_eq!(fight.feed(9).count(), 4, "gear and regen stay out of the feed");
    assert!(c.shown(10.1).is_none(), "and they don't keep it open");
}

/// Where the game's code was when it changed my HP, from the log.
#[test]
fn falls_and_loading_screens() {
    use dicc::game::{doer, Doer};
    assert_eq!(doer(&[0x436bf9, 0x44e8d5, 0x1]), Doer::Fall);
    assert_eq!(doer(&[0x44e1ac, 0x1]), Doer::Fall, "out of the world");
    assert_eq!(doer(&[0x436b56, 0x43809a]), Doer::Reset, "more max HP");
    assert_eq!(doer(&[0x3fcd67]), Doer::Reset);
    assert_eq!(doer(&[0x436b56, 0x4415b3, 0x3faba4]), Doer::Else, "an effect");
    assert_eq!(doer(&[]), Doer::Else);
}

#[test]
fn skills_are_apart_from_their_weapon() {
    names();
    const LIONS_CLAW: i32 = 600;
    let using = Doing { skill: Some(LIONS_CLAW), ..holding(9_270_005) };
    let swing = hit(9_270_005, None);
    let shot = |behavior| Hit { bullet: Some(Bullet { id: 1, behavior, magic: -1, goods: -1, owner: ME }), ..swing };
    // A shot from the third test's log that only a skill fires, and one that every longbow does.
    let (skills_own, usual) = (shot(800_000_849), shot(105_000_300));
    let name = |t: &mut Traces, now, hit: &Hit, doing| by_name(t.hit(now, 1, hit, doing).0);

    let mut t = Traces::new();
    assert_eq!(name(&mut t, 1.0, &swing, holding(9_270_005)), "Hinokami");
    assert_eq!(t.hit(2.0, 1, &swing, using).1, Why::Animation);
    assert_eq!(name(&mut t, 2.0, &swing, using), "Lion's Claw");
    assert_eq!(name(&mut t, 2.5, &swing, holding(9_270_005)), "Hinokami", "the skill is over");
    assert_eq!(name(&mut t, 2.5, &skills_own, holding(9_270_005)), "Lion's Claw", "still flying");
    assert_eq!(name(&mut t, 2.5, &usual, holding(9_270_005)), "Hinokami", "a normal shot right after");
    assert_eq!(name(&mut t, 9.0, &skills_own, holding(9_270_005)), "Hinokami", "too late");
    assert_eq!(name(&mut t, 10.0, &hit(33_000_000, Some(4000)), using), "Glintstone Pebble", "a spell stays a spell");
}

/// From the log: the hands of Rancorous Summoning landed after its animation, and a normal attack of
/// some other weapon fires with the same last digits.
#[test]
fn rancorous_summoning() {
    const RANCOR_TOUCH: i32 = 60_520_000;
    names();
    let hands = Hit { bullet: Some(Bullet { id: 200_032_904, behavior: 306_302_900, magic: -1, goods: -1, owner: ME }), ..hit(RANCOR_TOUCH, None) };
    assert!(names().usual(306_302_900));
    let mut t = Traces::new();
    let mut lands = |now, hit: &Hit, skill| { let (source, why) = t.hit(now, 1, hit, Doing { skill, ..holding(RANCOR_TOUCH) }); (by_name(source), why) };
    assert_eq!(lands(48.0, &hands, None), ("Rancor Touch", Why::Named), "no skill seen yet");
    assert_eq!(lands(49.006, &hands, Some(889)), ("Rancorous Summoning", Why::Animation));
    for now in [52.316, 60.853, 64.150] {
        assert_eq!(lands(now, &hands, None), ("Rancorous Summoning", Why::LastSkill), "{now}");
    }
    assert_eq!(lands(64.2, &hit(RANCOR_TOUCH, None), None), ("Rancor Touch", Why::Named), "a normal swing");
}

/// From the log: Phoenix Call's shots split four times and fly for up to 7.5 seconds.
#[test]
fn long_flights() {
    const PHOENIX_CALL: i32 = 725;
    const PHOENIX_CALLER: i32 = 177_770_400;
    names();
    let last = Hit { bullet: Some(Bullet { id: 500_000_821, behavior: 500_000_804, magic: -1, goods: -1, owner: ME }), ..hit(PHOENIX_CALLER, None) };
    let mut t = Traces::new();
    t.using(370.4, Some(PHOENIX_CALL));
    assert_eq!(by_name(t.hit(375.056, 1, &last, holding(PHOENIX_CALLER)).0), "Phoenix Call");
    assert_eq!(by_name(t.hit(378.5, 1, &last, holding(PHOENIX_CALLER)).0), "Phoenix Caller", "it can't fly that long");
}

/// Several skills can share animations, so the weapon settles it.
#[test]
fn a_weapons_own_skill() {
    names();
    let skill = |file, weapon| names().skill(file, weapon).map(by_name);
    assert_eq!((skill(808, 3_090_000), skill(808, 8_070_010)), (Some("Moonlight Greatsword"), Some("Giantsflame Arc")));
    assert_eq!(skill(821, 98_300_000), Some("By the Name of the Rose"));
    assert_eq!(skill(600, 3_090_000), Some("Lion's Claw"), "from an Ash of War, not its own");
    assert_eq!(skill(749, 3_090_000), None, "no skill has these");
}

/// A bow counts as itself whatever it fires, and what's on the arrow counts as that.
#[test]
fn bows() {
    let mut t = Traces::new();
    names();
    let arrow = Hit { bullet: Some(Bullet { id: 20_000_000, behavior: 105_000_300, magic: -1, goods: -1, owner: ME }), ..hit(41_000_000, None) };
    assert_eq!(by_name(t.hit(1.0, 1, &arrow, holding(41_000_000)).0), "Longbow");
    assert_eq!(by_name(t.source(1.1, 1, &lasting(1, 2)).0), "Poison");
    assert_eq!(by_name(t.source(1.1, 1, &lasting(6400, 6)).0), "Blood Loss");
}

#[test]
fn replay_of_the_first_real_fight() {
    let (whisper, hinokami) = (Weapon(177_760_000), Weapon(9_270_000));
    let mut c = Counter::new();
    c.record(55.548, Dealt(whisper, 55));
    assert!(c.shown(63.5).is_some() && c.shown(63.6).is_none(), "gone 8 seconds after the last hit");
    let mut events: Vec<(f64, _)> = vec![
        (91.734, Dealt(whisper, 230)), (98.084, Dealt(whisper, 185)), (100.152, Taken(Other, 196)), (106.584, Dealt(whisper, 168)),
        (108.777, Healed(Other, 5)), (108.786, Dealt(Other, 10)), (109.053, Dealt(hinokami, 48)),
    ];
    let regen = [100.268, 101.283, 102.272, 103.286, 104.304, 105.300, 106.312, 107.273, 108.284, 109.377, 110.275, 111.280, 112.294, 113.276, 114.281, 115.272];
    events.extend(regen.map(|t| (t, Regen(11))));
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    events.into_iter().for_each(|(t, e)| c.record(t, e));

    let fight = c.shown(116.0).expect("still up");
    assert_eq!((fight.total(), fight.taken, fight.healed), (641, 196, 181), "all of the enemy's 641 HP");
    assert_eq!(fight.slots(5).0.iter().map(|t| (t.source, t.damage)).collect::<Vec<_>>(), [(whisper, 583), (hinokami, 48), (Other, 10)]);
    assert!((fight.per_second() - 60.8).abs() < 0.1, "{}", fight.per_second());
    assert_eq!(fight.feed(32).filter(|e| matches!(e.line, Line::Healed(_))).map(|e| e.amount).collect::<Vec<_>>(), [5], "regen is only in the total");
    assert!(c.shown(117.1).is_none(), "regen doesn't keep it open");
}

#[test]
fn healing_never_starts_a_fight() {
    let mut c = Counter::new();
    c.record(1.0, Healed(Other, 500));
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
    c.set_bosses(1.0, &[BOSS]);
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
    c.set_bosses(100.0, &[BOSS]);
    c.preview(101.0);
    c.record(101.5, Dealt(Other, 100));
    c.record(103.5, Dealt(Other, 100));
    assert_eq!(c.shown(103.5).unwrap().per_second(), 80.0, "2.5 seconds, not the 5 since the game started");
}

#[test]
fn bosses() {
    let mut c = Counter::new();
    c.record(0.0, Dealt(Other, 100));
    c.set_bosses(1.0, &[BOSS]);
    c.record(2.0, Dealt(Other, 5));
    assert_eq!(c.shown(60.0).unwrap().total(), 5, "starts from zero and stays up without hits");
    c.set_bosses(60.0, &[]);
    assert!(c.shown(67.0).is_some() && c.shown(69.0).is_none());
    c.record(80.0, Dealt(Other, 3));
    assert_eq!(c.shown(80.0).unwrap().total(), 3, "the next fight is its own");
    assert!(c.shown(89.0).is_none(), "and goes away again");
}

#[test]
fn a_boss_with_two_bars_is_one_fight() {
    let mut c = Counter::new();
    c.set_bosses(0.0, &[BOSS]);
    c.record(1.0, Dealt(Other, 100));
    c.set_bosses(50.0, &[]);
    c.set_bosses(51.0, &[BOSS]);
    c.record(52.0, Dealt(Other, 10));
    assert_eq!(c.shown(52.0).unwrap().total(), 110);
    c.set_bosses(60.0, &[]);
    c.set_bosses(75.0, &[BOSS]);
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
    Effect { id, state, from: ME, amount: -4.0, part: 0 }
}
fn leaving(hit: Hit, effects: &[i32]) -> Hit {
    let mut all = [-1; 13];
    all[..effects.len()].copy_from_slice(effects);
    Hit { effects: all, ..hit }
}

#[test]
fn burns_are_their_own_source() {
    let mut t = Traces::new();
    t.hit(1.0, 1, &leaving(hit(9_270_000, None), &[108_500]), Doing::default());
    let mut name = |id, state| names().describe(t.source(1.1, 1, &lasting(id, state)).0);
    for (id, state, expected) in [(108_500, 0, "Immolation"), (500_000_923, 0, "Immolation"), (6850, 0, "Destined Death"), (6400, 6, "Blood Loss"), (1, 2, "Poison"), (1, 5, "Scarlet Rot"), (1, 0, "Burn")] {
        let (found, icon) = name(id, state);
        assert_eq!(found, expected);
        assert!(names().picture(icon.expect("has an icon")).is_some());
    }
    assert_eq!(t.source(1.1, 1, &lasting(108_500, 0)).0, t.source(1.1, 1, &lasting(500_000_923, 0)).0, "one tile for all Immolation");
}

#[test]
fn a_spell_that_is_the_damage_stays_that_spell() {
    let (curse, vines) = (Spell(4600), Spell(4920));
    let cast = |spell| hit(33_000_000, Some(spell));
    let mut t = Traces::new();
    assert_eq!(t.source(0.0, 1, &lasting(CURSE, 0)).0, UNNAMED_BURN, "nothing known yet");
    t.hit(1.0, 1, &cast(4600), Doing::default());
    assert_eq!(t.source(1.1, 1, &lasting(CURSE, 0)).0, curse, "a projectile's effect belongs to the hit it came with");
    t.hit(1.2, 1, &leaving(cast(4920), &[6903, VINES]), Doing::default());
    assert_eq!(t.source(1.3, 1, &lasting(VINES, 0)).0, vines);
    assert_eq!(t.source(1.3, 1, &lasting(CURSE, 0)).0, curse, "casting something else doesn't move one already going");
    assert_eq!(t.source(1.5, 2, &lasting(VINES, 0)).0, UNNAMED_BURN, "another enemy");
    assert_eq!(t.source(9.0, 1, &lasting(VINES, 0)).0, vines, "slow effects keep their source");
    t.hit(20.0, 1, &cast(4600), Doing::default());
    assert_eq!(t.source(20.1, 1, &lasting(VINES, 0)).0, curse, "a new application");
}

fn aura(behavior: i32) -> Hit {
    Hit { bullet: Some(Bullet { id: 1, behavior, magic: -1, goods: -1, owner: ME }), ..hit(-1, None) }
}

#[test]
fn an_unknown_aura_goes_to_the_weapon_in_hand() {
    names();
    let (hinokami, blightreaver) = (holding(9_270_005), holding(177_760_103));
    let mut t = Traces::new();
    assert_eq!(t.hit(0.0, 1, &aura(77), hinokami).0, Weapon(9_270_000));
    assert_eq!(t.hit(5.0, 2, &aura(77), blightreaver).0, Weapon(9_270_000), "swapping while it runs changes nothing");
    assert_eq!(t.hit(5.0, 2, &aura(78), blightreaver).0, Weapon(177_760_100), "another aura");
    assert_eq!(t.hit(34.9, 2, &aura(77), blightreaver).0, Weapon(9_270_000), "still the same one, 30 seconds after its last hit");
    assert_eq!(t.hit(65.0, 2, &aura(77), blightreaver).0, Weapon(177_760_100), "started again");
    assert_eq!(names().describe(t.hit(65.0, 2, &aura(3120), hinokami).0).0, "Tyrant's Cataclysm", "a known aura doesn't care what I hold");
    assert_eq!(t.hit(65.0, 2, &hit(-1, None), hinokami).0, Weapon(9_270_000), "without a projectile too");
}

#[test]
fn effects_are_named_by_the_mod_itself() {
    let mut t = Traces::new();
    names();
    t.hit(1.0, 1, &hit(9_270_000, None), Doing::default());
    let mut name = |id| names().describe(t.source(1.1, 1, &lasting(id, 0)).0);
    let expected = [
        (6730, "Frostbite"), (6970, "Soul Drain"), (390_450, "Jewel of the Immovable"), (391_610, "Jewel of the Forge"),
        (7_002_306, "Night's Cavalry Helm"), (1_460_700, "Curse of Midnight"), (1_632_202, "March of the Formless Horde"),
        (1621, "Poison Moth Flight"),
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
        names().describe(t.hit(1.0, 1, &Hit { bullet, ..hit(-1, None) }, holding(9_270_000)).0).0
    };
    assert_eq!(name(460, 1), "Jewel of the Reckless", "a talisman's shockwave");
    assert_eq!(name(450, 1), "Braided Cord Robe", "armor");
    assert_eq!(name(1, 210_692_051), "Electrocharge", "by the projectile's number");
    assert_eq!(name(800_000_453, 1), "Deflect", "the shockwave of a deflect");
    assert_eq!(name(77, 1), "Hinokami", "names nothing, so the weapon in hand");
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
    boss.set_bosses(0.0, &[BOSS]);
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
        let (id, messages) = (pcs[from].id, pcs[from].outbox.take(now, &[]));
        for message in messages {
            match Message::decode(&message.encode()).expect("understood") {
                Message::Events(events) => events.iter().for_each(|e| pcs[to].counter.record_for(now, id, *e)),
                Message::Card(card) => pcs[to].counter.set_card(now, id, &card),
                Message::Hello(_) | Message::Wounds(_) => {}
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
    pcs[1].does(1.0, Taken(Other, 50));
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
        pcs[0].does(f64::from(t), Taken(Other, 30));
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
    pcs[0].outbox.take(0.0, &[]);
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
    pcs[0].counter.set_bosses(0.0, &[BOSS]);
    pcs[1].counter.set_bosses(0.0, &[BOSS]);
    stand(&mut pcs, 0.0, true);
    deliver(&mut pcs, 0.0, true);
    pcs.iter_mut().for_each(|pc| pc.does(1.0, Dealt(Weapon(1), 100)));
    deliver(&mut pcs, 1.0, true);
    // They die and wake up far away, where another fight waits.
    pcs[1].counter.set_bosses(2.0, &[]);
    stand(&mut pcs, 2.0, false);
    pcs[0].does(5.0, Dealt(Weapon(1), 50));
    deliver(&mut pcs, 5.0, true);
    deliver(&mut pcs, 12.0, true);
    pcs[1].does(20.0, Dealt(Weapon(1), 7));
    deliver(&mut pcs, 20.0, true);
    assert_eq!(pcs[0].total(20.0, 2), Some(100), "what they did in my fight stays, the rest isn't in it");
    pcs[1].counter.set_bosses(21.0, &[BOSS]);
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
    pcs[0].counter.set_bosses(1.0, &[BOSS]);
    pcs[0].does(1.1, Dealt(Weapon(1), 5));
    deliver(&mut pcs, 1.1, false);
    pcs[1].counter.set_bosses(1.4, &[BOSS]);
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
        pcs[0].counter.set_bosses(1.0, &[BOSS]);
        for t in 1..20 {
            pcs[0].does(f64::from(t), Dealt(Weapon(1), 1000));
            deliver(&mut pcs, f64::from(t), t % 2 == 0);
        }
        // On the way there they hit something small.
        pcs[1].does(19.0, Dealt(Weapon(2), 60));
        deliver(&mut pcs, 19.0, false);
        stand(&mut pcs, 19.5, true);
        assert_eq!(pcs[0].total(19.5, 2), Some(if waits_nearby { 60 } else { 0 }), "what they did far away isn't part of my boss fight");
        pcs[1].counter.set_bosses(20.0, &[BOSS]);
        stand(&mut pcs, 20.0, true);
        pcs[1].does(20.5, Dealt(Weapon(2), 300));
        deliver(&mut pcs, 20.5, false);
        stand(&mut pcs, 20.6, true);
        assert_eq!((pcs[1].total(20.6, 1), pcs[1].total(20.6, 2)), (Some(19_000), Some(300)), "they see my whole boss fight, but not what I did before it");
        assert_eq!(pcs[0].total(20.6, 2), Some(if waits_nearby { 360 } else { 300 }));
    }
}

/// One shoots from the other end of the arena, further away than fights are usually shared.
#[test]
fn an_archer_far_from_the_boss_is_in_the_fight() {
    let mut pcs = Pc::pair();
    let far = |pcs: &mut [Pc; 2], now: f64| { stand(pcs, now, false); deliver(pcs, now, now as u32 % 2 == 0) };
    far(&mut pcs, 0.0);
    pcs.iter_mut().for_each(|pc| pc.counter.set_bosses(1.0, &[BOSS]));
    pcs[0].does(1.5, Dealt(Weapon(1), 500));
    deliver(&mut pcs, 1.5, false);
    assert_eq!(pcs[1].total(1.5, 1), Some(500), "the first arrow already shows, before they hit anything");
    pcs[1].does(1.6, Dealt(Weapon(2), 80));
    for t in 2..30 {
        pcs[0].does(f64::from(t), Dealt(Weapon(1), 100));
        pcs[1].does(f64::from(t), Dealt(Weapon(2), 10));
        far(&mut pcs, f64::from(t));
    }
    let both = |pcs: &[Pc; 2], now: f64| [(0, 1), (1, 1), (0, 2), (1, 2)].map(|(pc, of): (usize, u64)| pcs[pc].total(now, of));
    assert_eq!(both(&pcs, 29.0), [Some(3300), Some(3300), Some(360), Some(360)], "both screens say the same");
    // One of them gets the second phase's health bar earlier. It has another name.
    pcs[0].counter.set_bosses(30.0, &[BOSS + 1]);
    pcs[0].does(30.0, Dealt(Weapon(1), 7));
    far(&mut pcs, 30.0);
    pcs[1].does(30.5, Dealt(Weapon(2), 3));
    deliver(&mut pcs, 30.5, false);
    assert_eq!(both(&pcs, 30.5), [Some(3307), Some(3307), Some(363), Some(363)]);
    // The boss dies on one screen a moment before the archer's last arrow lands.
    pcs[1].counter.set_bosses(31.0, &[]);
    pcs[0].does(31.2, Dealt(Weapon(1), 1000));
    far(&mut pcs, 31.2);
    assert_eq!(pcs[1].total(31.2, 1), Some(4307));
    // Afterwards each has their own fights again.
    pcs[0].counter.set_bosses(31.3, &[]);
    far(&mut pcs, 50.0);
    pcs[0].does(51.0, Dealt(Weapon(1), 9));
    far(&mut pcs, 52.0);
    assert!(pcs[1].counter.battle(52.0).is_none());
    pcs[1].does(53.0, Dealt(Weapon(2), 4));
    deliver(&mut pcs, 53.0, true);
    assert_eq!((pcs[1].total(53.0, 2), pcs[1].total(53.0, 1)), (Some(4), None));
}

#[test]
fn two_different_bosses_far_apart_are_two_fights() {
    let mut pcs = Pc::pair();
    stand(&mut pcs, 0.0, false);
    deliver(&mut pcs, 0.0, true);
    pcs[0].counter.set_bosses(1.0, &[BOSS]);
    pcs[1].counter.set_bosses(1.0, &[BOSS + 9]);
    for t in 2..12 {
        pcs.iter_mut().for_each(|pc| pc.does(f64::from(t), Dealt(Weapon(1), 100)));
        stand(&mut pcs, f64::from(t), false);
        deliver(&mut pcs, f64::from(t), true);
    }
    assert_eq!((pcs[0].total(11.0, 1), pcs[0].total(11.0, 2)), (Some(1000), None));
    assert_eq!((pcs[1].total(11.0, 2), pcs[1].total(11.0, 1)), (Some(1000), None));
}

#[test]
fn my_boss_starts_from_zero_while_a_friend_fights_something_else_nearby() {
    let mut pcs = Pc::pair();
    stand(&mut pcs, 0.0, true);
    pcs[1].does(0.0, Dealt(Weapon(2), 800));
    deliver(&mut pcs, 0.0, true);
    pcs[0].counter.set_bosses(1.0, &[BOSS]);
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
    c.record_for(0.0, 7, Healed(Other, 500));
    c.record_for(1.0, 7, Taken(Other, 300));
    c.record_for(2.0, 7, Taken(Other, 300));
    assert!(c.battle(2.0).is_none());
    c.record(3.0, Dealt(Weapon(1), 1));
    c.set_near(4.0, 7, true);
    let theirs = c.battle(4.0).unwrap().others[&7].clone();
    assert_eq!((theirs.taken, theirs.healed), (600, 0), "pieced together from what I saw");
    c.set_near(5.0, 7, false);
    (6..20).for_each(|t| c.record(f64::from(t), Dealt(Weapon(1), 1)));
    c.set_near(20.0, 7, true);
    c.record_for(20.0, 7, Taken(Other, 5));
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
            8 => pcs[who].does(now, Taken(Other, 1 + roll(90) as i32)),
            9 => pcs[who].does(now, Healed(Other, 1 + roll(90) as i32)),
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
    // Seen in real sessions: 6 to 40 metres apart, but one of us stood on something from a bigger square.
    for (mine, theirs) in [(0x3c2a_2200, 0x3c0a_0802), (0x3c0a_0802, 0x3c2b_2100), (0x3c12_1501, 0x3c25_2b00), (0x3c15_1101, 0x3c0a_0802), (0x3c2b_2300, 0x3c0a_080c)] {
        assert!(near(false, at(mine, 0.0), at(theirs, 40.0)) && near(false, at(theirs, 0.0), at(mine, 40.0)), "{mine:x} {theirs:x}");
        assert!(!near(true, at(mine, 0.0), at(theirs, 130.0)));
    }
    assert!(!near(true, at(0x3c2e_2200, 0.0), at(0x3c0a_0802, 5.0)), "but not two squares from its edge");
    assert!(near(true, None, at(tile, 0.0)) && !near(false, None, at(tile, 0.0)), "my loading screen changes nothing");
}

#[test]
fn whose_dicc_is_up() {
    let them = [dicc::game::Player { id: 7, name: None, chr: 0, handle: 0, at: None, me: false }];
    let mut heard = dicc::coop::Heard::default();
    heard.seen(0.0, &them);
    assert_eq!(heard.up(3.0, 7), None, "too early to tell");
    assert_eq!(heard.up(10.5, 7), Some(false), "never said hello");
    assert!(heard.from(11.0, 7) && !heard.from(11.0, 8), "strangers are ignored");
    assert_eq!((heard.up(20.0, 7), heard.up(21.5, 7)), (Some(true), Some(false)));
    heard.seen(22.0, &[]);
    assert_eq!(heard.up(22.0, 7), None, "left the session");
}

/// A hit with Clawmark Seal in hand, by a projectile that doesn't say which spell it is.
fn split_from(bullet: i32) -> Hit {
    Hit { bullet: Some(Bullet { id: bullet, behavior: -1, magic: -1, goods: -1, owner: ME }), ..hit(34_040_000, None) }
}

#[test]
fn what_a_spell_splits_into_is_still_that_spell() {
    names();
    let name = |hit: &Hit| names().describe(said(hit).unwrap()).0;
    assert_eq!(name(&split_from(10_620_101)), "Black Flame Burst");
    assert_eq!(name(&split_from(10_623_115)), "Pursuing Black Flame", "numbered like Black Flame Wave");
    assert_eq!(name(&split_from(210_780_107)), "Knight's Serpent Nest", "numbered like Serpentine Ignition");
    assert_eq!(name(&split_from(1)), "Clawmark Seal", "nothing known about it");
    let swing = Hit { attack: [69_112, 1], ..hit(34_040_000, None) };
    assert_eq!(name(&swing), "Ancient Dragonclaw", "no projectile at all");
    let bash = Hit { attack: [800_405_200, 1], ..hit(33_710_000, None) };
    assert_eq!(name(&bash), "Dark Moon Ring", "a staff's own move is no spell");
    let mut skill = split_from(10_622_000);
    skill.bullet.as_mut().unwrap().behavior = 900_000_804;
    assert_eq!(name(&skill), "Clawmark Seal", "a skill that borrows Black Firestorm's flames is its weapon");
}

#[test]
fn the_last_cast_settles_what_spells_share() {
    names();
    let id = |name: &str| names().all().find_map(|(s, n, _)| match s { Spell(id) if n == name => Some(id), _ => None }).unwrap();
    let (spikes, pyroclasm, pebble) = (id("Molten Spikes"), id("Pyroclasm"), id("Glintstone Pebble"));
    let casting = |spell| Doing { cast: Some(spell), ..Doing::default() };
    let both = split_from(10_489_011);
    let mut t = Traces::new();
    assert_eq!(t.hit(1.0, 1, &both, casting(spikes)).0, Spell(spikes));
    assert_eq!(t.hit(2.0, 1, &both, casting(pyroclasm)).0, Spell(pyroclasm));
    assert_eq!(t.hit(3.0, 2, &both, casting(pebble)).0, Spell(pyroclasm), "cast something else since, so the one that hit before");
    assert_eq!(t.hit(4.0, 1, &split_from(1), casting(pebble)).0, Spell(pebble), "unknown, but only a spell comes out of a seal like this");
    let sword = Hit { weapon: 9_270_005, ..split_from(1) };
    assert_eq!(t.hit(5.0, 1, &sword, casting(pebble)).0, Weapon(9_270_000), "a sword casts nothing");
}

#[test]
fn the_log_says_why() {
    names();
    let why = |hit: &Hit, doing| Traces::new().hit(1.0, 1, hit, doing).1;
    let casting = |spell| Doing { cast: Some(spell), ..Doing::default() };
    assert_eq!(why(&hit(9_270_005, None), Doing::default()), Why::Named);
    assert_eq!(why(&split_from(10_620_101), Doing::default()), Why::Files);
    assert_eq!(why(&split_from(1), casting(4000)), Why::LastCast);
    assert_eq!(why(&aura(77), holding(9_270_005)), Why::HeldWeapon);
    assert_eq!(why(&aura(77), Doing::default()), Why::Unknown);
    let mut t = Traces::new();
    t.hit(1.0, 1, &hit(33_000_000, Some(4600)), Doing::default());
    let curse = t.source(1.1, 1, &lasting(1_460_000, 0)).1;
    assert!(matches!(curse, Why::Files | Why::HitBefore), "{curse:?}");
}

#[test]
fn a_jewels_version_is_the_same_spell() {
    names();
    let name = |spell| names().describe(names().spell(spell)).0;
    assert_eq!((name(4396), name(4390), name(4395)), ("Cragbolt Trio", name(4395), name(4390)));
    assert_eq!(said(&hit(33_000_000, Some(4396))), Some(names().spell(4396)));
}

#[test]
fn thrown_items_are_their_own_source() {
    let mut pot = hit(9_270_005, Some(-1));
    pot.bullet.as_mut().unwrap().goods = 300;
    let (source, _) = Traces::new().hit(0.0, 1, &pot, Doing::default());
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

const MY_ID: u64 = 76_561_199_000_000_001;

#[test]
fn only_what_players_do_is_theirs_to_count() {
    let swing = Hit { attack: [800_000_513, 1], ..hit(177_770_000, None) };
    // What gets sent, when the only other player is ME.
    let sent = |lost, hit: Option<&Hit>, cause: &Cause| {
        let mut outbox = Outbox::new();
        outbox.wounds(0.0, &wounds(lost, hit, cause));
        told(outbox.take(0.1, &[(ME, MY_ID)]))
    };
    let by = |chr| sent(43, Some(&swing), &Cause::Hit(chr, Other));
    assert_eq!(by(Some(chr(true, 1))), [Wound { by: MY_ID, blow: Blow::Hit { attack: 800_000_513, weapon: 177_770_000 }, lost: 43 }]);
    assert_eq!((by(Some(chr(false, 6))), by(None)), (vec![], vec![]), "an enemy, and a trap");
    let both = [bleed(ME, -300.0), bleed(FRIEND, -100.0)];
    let blow = Blow::Effect { id: 6400, state: 6 };
    assert_eq!(sent(200, None, &Cause::Effects(&both)), [Wound { by: MY_ID, blow, lost: 150 }], "split like on an enemy");
    assert_eq!(sent(43, None, &Cause::Fall), []);
    let nobodys = [bleed(dicc::game::NOBODY, -300.0)];
    let mut outbox = Outbox::new();
    outbox.wounds(0.0, &wounds(43, None, &Cause::Effects(&nobodys)));
    assert_eq!(told(outbox.take(0.1, &[(dicc::game::NOBODY, MY_ID)])), [], "poison from the ground, while a friend is still loading");
}

fn told(messages: Vec<Message>) -> Vec<Wound> {
    messages.into_iter().filter_map(|m| if let Message::Wounds(w) = m { Some(w) } else { None }).flatten().collect()
}

/// From both logs of a duel: 11 hits came up to 0.06 seconds before the attacker was on the list of
/// players, and got lost.
#[test]
fn hits_from_someone_who_just_loaded_in() {
    let hurt = Wound { by: FRIEND, blow: Blow::Hit { attack: 900_110, weapon: 177_770_000 }, lost: 148 };
    let enemys = Wound { by: 0x3c2a, ..hurt };
    let mut outbox = Outbox::new();
    outbox.wounds(1366.596, &[hurt, enemys]);
    assert_eq!(told(outbox.take(1366.60, &[])), []);
    assert_eq!(told(outbox.take(1366.70, &[(FRIEND, MY_ID)])), [Wound { by: MY_ID, ..hurt }]);
    assert_eq!(told(outbox.take(1366.80, &[(FRIEND, MY_ID), (0x3c2a, 5)])), [Wound { by: 5, ..enemys }], "each goes out once");
    outbox.wounds(1370.0, &[hurt]);
    outbox.take(1371.5, &[]);
    assert_eq!(told(outbox.take(1371.6, &[(FRIEND, MY_ID)])), [], "too long ago");
}

/// From the logs: the game never says who caused frostbite, but the hit that filled it up came right before.
#[test]
fn frostbite_belongs_to_whoever_hit_last_with_frost() {
    const ENEMY: u64 = 0x3c2a;
    names();
    // As it is in the logs: without a status kind.
    let burst = Effect { from: dicc::game::NOBODY, ..lasting(6730, 0) };
    let icy = leaving(hit(9_270_005, None), &[107_511]);
    let mut t = Traces::new();
    assert_eq!(t.owned(1.0, ENEMY, burst).from, dicc::game::NOBODY, "nobody hit it");
    t.chilled(1.0, ENEMY, ME, &icy);
    t.chilled(1.01, ENEMY, FRIEND, &hit(9_270_005, None));
    let mine = t.owned(1.137, ENEMY, burst);
    assert_eq!(mine.from, ME, "the friend's hit had no frost");
    let source = t.source(1.137, ENEMY, &mine).0;
    assert_eq!((source, by_name(source)), (Status(260), "Frostbite"));
    assert_eq!(credit(chr(false, 7), ME, 1011, 0, &Cause::Effects(&[(mine, source)])), [Dealt(Status(260), 1011)]);
    assert_eq!(t.owned(1.137, 0x77, burst).from, dicc::game::NOBODY, "someone else's frostbite");
    t.chilled(1.2, ENEMY, FRIEND, &icy);
    assert_eq!(t.owned(1.21, ENEMY, burst).from, FRIEND);
    assert_eq!(t.owned(3.0, ENEMY, burst).from, dicc::game::NOBODY, "too long after");
    let poison = Effect { from: dicc::game::NOBODY, ..lasting(1, 2) };
    assert_eq!(t.owned(1.21, ENEMY, poison).from, dicc::game::NOBODY, "only frostbite");
    assert_eq!(t.owned(1.21, ENEMY, Effect { from: ME, ..burst }).from, ME, "unless the game does say");
}

/// From the log: a bow skill's last arrows land after its animation, and a normal attack of some other
/// weapon fires the same move.
#[test]
fn a_skills_last_arrows() {
    const BOW: i32 = 41_070_000;
    names();
    let arrow = |bullet, behavior| Hit { bullet: Some(Bullet { id: bullet, behavior, magic: -1, goods: -1, owner: ME }), ..hit(BOW, None) };
    let (skills, normal) = (arrow(20_000_420, 105_004_820), arrow(20_000_400, 105_004_300));
    let mut t = Traces::new();
    let during = Doing { skill: Some(701), ..holding(BOW) };
    let skill = t.hit(5958.23, 1, &skills, during).0;
    assert!(matches!(skill, Skill(_)), "{skill:?}");
    assert_eq!(t.hit(5959.58, 1, &skills, holding(BOW)).0, skill);
    assert_eq!(t.hit(5959.60, 1, &normal, holding(BOW)).0, Weapon(BOW), "a normal arrow in between");
    assert_eq!(t.hit(5960.12, 1, &skills, holding(BOW)).0, skill);
    assert_eq!(t.hit(5970.0, 1, &skills, holding(BOW)).0, Weapon(BOW), "much later it's a normal attack");
}

/// In a duel the game's HUD may be hidden for good, so there are only the hits to go by.
#[test]
fn a_fight_without_a_hud_lasts_longer() {
    let mut c = Counter::new();
    hud(&mut c, 0.0, 1.0, None);
    c.record(1.0, Dealt(Weapon(1), 100));
    hud(&mut c, 1.0, 18.0, None);
    assert!(c.shown(18.0).is_some(), "circling each other");
    c.record(18.0, Dealt(Weapon(1), 100));
    assert_eq!(c.shown(18.0).unwrap().total(), 200, "still the same fight");
    hud(&mut c, 18.0, 39.0, None);
    assert!(c.shown(39.0).is_none(), "but not forever");
}

/// The duel with the Judicator's Rulebook, where my slots stayed empty: my game runs my hits on another
/// player without damage, and theirs says what landed.
#[test]
fn a_duel_names_what_i_hit_with() {
    names();
    let (mut traces, mut mine) = (Traces::new(), Counter::new());
    let swing = |attack, weapon, skill: Option<i32>, traces: &mut Traces| {
        let h = leaving(Hit { attack: [attack, 1], ..hit(weapon, None) }, &[6410, 108_500]);
        traces.hit(1.0, FRIEND, &h, Doing { skill, ..Doing::default() }).0
    };
    let normal = swing(86_223_020, 177_770_000, None, &mut traces);
    let skill = swing(302_305_908, 3_710_005, Some(621), &mut traces);
    let spell = traces.hit(1.0, FRIEND, &Hit { attack: [44, 1], ..hit(33_000_000, Some(4000)) }, Doing::default()).0;
    assert!(matches!((normal, skill, spell), (Weapon(177_770_000), Skill(_), Spell(4000))), "{normal:?} {skill:?} {spell:?}");

    let hurt = |attack, weapon, lost| Wound { by: MY_ID, blow: Blow::Hit { attack, weapon }, lost };
    let ticks = |id, state, lost| Wound { by: MY_ID, blow: Blow::Effect { id, state }, lost };
    let told = Message::Wounds(vec![hurt(302_305_908, 3_710_005, 510), hurt(86_223_020, 177_770_000, 43), hurt(44, 33_000_000, 300), hurt(5, 9_270_005, 7), ticks(6410, 6, 290), ticks(108_500, 0, 4)]);
    let Some(Message::Wounds(told)) = Message::decode(&told.encode()) else { panic!("not understood") };
    let mut whys = vec![];
    for w in told {
        let (source, why) = traces.landed(1.2, FRIEND, w.blow);
        whys.push(why);
        mine.record(1.2, if matches!(w.blow, Blow::Hit { .. }) { Dealt(source, w.lost) } else { ticked(source, w.lost) });
    }
    assert_eq!(whys[..4], [Why::SameAttack, Why::SameAttack, Why::SameAttack, Why::Named], "one my game never saw land has its weapon");
    let slots: Vec<_> = mine.shown(1.2).unwrap().slots(9).0.iter().map(|t| (t.source, t.damage)).collect();
    assert_eq!(slots[..5], [(skill, 510), (spell, 300), (Status(6), 290), (normal, 43), (Weapon(9_270_000), 7)]);
    assert!(slots.len() == 6 && slots[5].0 != Other && slots[5].1 == 4, "the burn has a name: {slots:?}");
    let feed: Vec<_> = mine.shown(1.2).unwrap().feed(9).filter(|e| e.line == Line::Dealt(Status(6))).map(|e| e.count).collect();
    assert_eq!(feed, [1], "bleeding is a hit");
}

type Sums = std::collections::HashMap<dicc::fight::Source, i32>;

/// Lines are "time hit victim change weapon spell behaviour carried projectile swing" (-1 for none) or "time eff victim change id,state,from,asks...".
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
            if let (Some(bullet), Some(swing)) = (part.get(8), part.get(9)) {
                h.attack[0] = swing.parse().unwrap();
                h.bullet = h.bullet.map(|b| Bullet { id: bullet.parse().unwrap(), ..b }).filter(|b| b.id > 0);
            }
            let (source, _) = traces.hit(now, victim, &leaving(h, &carried), Doing::default());
            credit(enemy, ME, before, before + lost, &Cause::Hit(Some(chr(true, 1)), source))
        } else {
            let effects: Vec<_> = part[4..].iter().map(|e| {
                let f: Vec<&str> = e.split(',').collect();
                let e = Effect { id: f[0].parse().unwrap(), state: f[1].parse().unwrap(), from: u64::from_str_radix(f[2], 16).unwrap(), amount: f[3].parse().unwrap(), part: 0 };
                (e, if e.from == ME { traces.source(now, victim, &e).0 } else { Other })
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
    assert_eq!((named(&sums, "Dreadscale Odachi"), named(&sums, "Tyrant's Cataclysm")), (23_822, 29 * 41), "its skill's aura is apart");
    assert_eq!(named(&sums, "Electrocharge"), 534 + 8 * 150, "with its aura");
}

/// Every spell hit from the first two days of playing, where a third of them showed as the seal.
#[test]
fn replay_of_the_spells() {
    let sums = replay(include_str!("spells.txt"));
    let mut found: Vec<_> = sums.keys().map(|s| names().describe(*s).0).collect();
    found.sort_unstable();
    assert_eq!(found, [
        "Ancient Dragonclaw", "Black Flame Burst", "Burrowing Black Flame", "Dark Moon Ring", "Discus of Light", "Electrocharge", "Helphen's Glare",
        "Knight's Serpent Nest", "Morgott's Spear", "Pursuing Black Flame", "Rebuff", "Scouring Black Flame", "Storm Gust",
    ]);
    assert_eq!(named(&sums, "Black Flame Burst"), 4727);
}
