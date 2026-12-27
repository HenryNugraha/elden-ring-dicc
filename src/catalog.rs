//! What every source is called and looks like, read from the installed mod's files when the
//! game starts. A mod update that adds weapons or spells needs no new DLL.

use crate::fight::Source;
use crate::files::{i32_at, texts, u64_at, Container, Outcome, Row, Table};
use crate::log;
use crate::pictures::{self, Icons, Picture};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{LazyLock, OnceLock};
use std::time::Instant;

/// Burns that aren't one of the game's statuses. The files don't name them reliably, so they are
/// told apart by how they look on the enemy: the looks, the name, and the spell whose icon fits.
const BURNS: [(&[i32], &str, &str); 5] = [
    (&[9010], "Black Flame", "Black Flame Orb"),
    (&[9011, 9012], "Destined Death", "Black Blade"),
    (&[9020], "Immolation", "Flame Strike"),
    (&[5275], "Quicksilver", "Quicksilver Affliction"),
    (&[9017], "Soul Drain", "Twilight Wisp"),
];
/// The game's statuses, and what modders' notes call them.
pub const STATUSES: [u16; 7] = [2, 5, 6, 116, 260, 436, 437];
const STATUS_NOTES: [(&str, u16); 7] = [("Poison", 2), ("Scarlet Rot", 5), ("Hemorrhage", 6), ("Blight", 116), ("Frostbite", 260), ("Sleep", 436), ("Madness", 437)];
/// A burn with a look we don't know.
pub const UNNAMED_BURN: Source = Source::Burn(0);

/// Animation events that put an effect on the player.
const ADD_EFFECT: [u64; 4] = [66, 67, 331, 401];
/// Skill animations live in files numbered from here, one per kind of skill.
const SKILL_FILES: i32 = 600;
/// A skill shared by more weapons than this says nothing about which one it was.
const FEW: usize = 4;

type Names = HashMap<i32, String>;

#[derive(Default)]
pub struct Catalog {
    items: HashMap<Source, (String, u32)>,
    /// One ash can summon several characters, like a wolf pack. They count as the first one.
    ashes: HashMap<i32, i32>,
    /// What an effect that hurts counts as: a burn or status by its look, or what its note names.
    lasting: HashMap<i32, Source>,
    /// Effects that hurt once and are over.
    instant: BTreeSet<i32>,
    /// Effects that heal again and again.
    regen: BTreeSet<i32>,
    /// Whose skill or spell fires a projectile that doesn't say so itself, by its behaviour id.
    owners: HashMap<i32, Source>,
    /// What a projectile's own note or number says it belongs to.
    bullets: HashMap<i32, Source>,
    icons: Icons,
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

/// Until the files are read, or if they can't be, everything goes by a plain name.
pub fn names() -> &'static Catalog {
    static EMPTY: LazyLock<Catalog> = LazyLock::new(Catalog::default);
    CATALOG.get().unwrap_or(&EMPTY)
}

/// Reads the mod in this folder. Takes a few seconds, so it gets its own thread.
pub fn load(folder: &Path) {
    CATALOG.get_or_init(|| {
        let start = Instant::now();
        let catalog = attempt("names", || Catalog::read(folder));
        log::line(&format!(
            "read {} sources, {} icons and {} auras from {} in {:.1}s",
            catalog.items.len(), catalog.icons.len(), catalog.owners.len(), folder.display(), start.elapsed().as_secs_f32()
        ));
        catalog
    });
}

/// A file from a future mod may break any assumption in here. That should cost names, not the game.
fn attempt<T: Default>(what: &str, read: impl FnOnce() -> Outcome<T>) -> T {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read));
    let result = result.unwrap_or_else(|panic| Err(panic.downcast_ref::<String>().cloned().unwrap_or_else(|| "unexpected layout".into())));
    result.unwrap_or_else(|why| {
        log::line(&format!("could not read {what}: {why}"));
        T::default()
    })
}

impl Catalog {
    fn read(folder: &Path) -> Outcome<Self> {
        let params = Params::read(folder)?;
        let mut catalog = params.sources();
        let notes = params.notes();
        catalog.owners = params.owners(&notes, &attempt("animations", || params.skill_effects(folder)));
        // Mods reuse other weapons' projectiles, and a bow would show up as its arrows. There the
        // weapon in hand is the better guess.
        let own = |source: &Source| !matches!(source, Source::Weapon(_) | Source::Status(_));
        let bullets = params.bullets.all().filter_map(|(id, _)| Some((id, params.bullet_source(&notes, id)?.filter(own)?)));
        catalog.bullets = bullets.collect();
        params.lasting(&notes, &mut catalog);
        catalog.regen = params.regen();
        let mentioned: BTreeSet<Source> = [&catalog.owners, &catalog.bullets, &catalog.lasting].into_iter().flat_map(HashMap::values).copied().collect();
        for source in mentioned {
            if let Some(found) = params.worn_or_used(source) {
                catalog.items.entry(source).or_insert(found);
            }
        }
        let used: BTreeSet<u32> = catalog.items.values().map(|(_, icon)| *icon).collect();
        catalog.icons = attempt("icons", || Icons::load(folder, |id| used.contains(&id)));
        Ok(catalog)
    }

    pub fn same_ash(&self, npc: i32) -> i32 {
        self.ashes.get(&npc).copied().unwrap_or(npc)
    }

    /// What an effect on an enemy counts as, whoever or whatever put it there.
    pub fn lasting(&self, effect: i32) -> Option<Source> {
        self.lasting.get(&effect).copied()
    }

    pub fn instant(&self, effect: i32) -> bool {
        self.instant.contains(&effect)
    }

    pub fn regen(&self, effect: i32) -> bool {
        self.regen.contains(&effect)
    }

    /// Weapon without level and affinity. Some mod weapons, like Blightreaver, sit where an
    /// affinity of another weapon would be, and those are listed by their own id.
    pub fn weapon(&self, id: i32) -> Source {
        let own = Source::Weapon(id / 100 * 100);
        if self.items.contains_key(&own) { own } else { Source::Weapon(id / 10_000 * 10_000) }
    }

    /// Whose projectile this is, when the hit itself names no weapon, spell or item.
    pub fn owner(&self, behavior: i32, bullet: i32) -> Option<Source> {
        self.owners.get(&behavior).or_else(|| self.bullets.get(&bullet)).copied()
    }

    /// Name to show, and the icon if there is one.
    pub fn describe(&self, source: Source) -> (&str, Option<u32>) {
        if let Some((name, icon)) = self.items.get(&source) {
            return (name, Some(*icon));
        }
        match source {
            Source::Weapon(_) => ("Weapon", None),
            Source::Spell(_) => ("Spell", None),
            Source::Item(_) => ("Item", None),
            Source::Talisman(_) => ("Talisman", None),
            Source::Armor(_) => ("Armor", None),
            Source::Status(6) => ("Blood Loss", Some(pictures::BLEED)),
            Source::Status(260) => ("Frostbite", Some(pictures::FROST)),
            Source::Status(2) => ("Poison", Some(pictures::POISON)),
            Source::Status(5) => ("Scarlet Rot", Some(pictures::ROT)),
            Source::Status(436) => ("Sleep", Some(pictures::SLEEP)),
            Source::Status(437) => ("Madness", Some(pictures::MADNESS)),
            Source::Status(116) => ("Death Blight", Some(pictures::DEATH_BLIGHT)),
            Source::Status(_) => ("Effect", None),
            Source::Burn(_) => ("Burn", None),
            Source::SpiritAsh(_) => ("Spirit Ash", None),
            Source::Other => ("Other", None),
        }
    }

    pub fn picture(&self, key: u32) -> Option<Picture> {
        pictures::fixed(key).or_else(|| self.icons.picture(key))
    }

    /// Everything known, for checking it against the mod.
    pub fn all(&self) -> impl Iterator<Item = (Source, &str, u32)> {
        self.items.iter().map(|(source, (name, icon))| (*source, name.as_str(), *icon))
    }

    pub fn all_lasting(&self) -> impl Iterator<Item = (i32, Source)> + '_ {
        self.lasting.iter().map(|(effect, source)| (*effect, *source))
    }

    pub fn all_bullets(&self) -> impl Iterator<Item = (i32, Source)> + '_ {
        self.bullets.iter().map(|(bullet, source)| (*bullet, *source))
    }

    pub fn all_owners(&self) -> impl Iterator<Item = (i32, Source)> + '_ {
        self.owners.iter().map(|(behavior, source)| (*behavior, *source))
    }

    pub fn has_icon(&self, id: u32) -> bool {
        self.icons.has(id)
    }
}

/// The parameter tables and texts the catalog is worked out from.
#[derive(Default)]
struct Params {
    weapons: Table,
    goods: Table,
    magic: Table,
    summons: Table,
    effects: Table,
    behaviors: Table,
    bullets: Table,
    skills: Table,
    talismans: Table,
    armor: Table,
    weapon_names: Names,
    goods_names: Names,
    talisman_names: Names,
    armor_names: Names,
    skill_names: Names,
}

/// Names a modder's note can start with, and what each one is. A skill counts as whatever
/// weapon has it, so it has no source of its own.
type Notes<'a> = HashMap<&'a str, Option<Source>>;

/// The longest name this note starts with. "Poison Armament (Shatter)" isn't Poison.
fn noted(notes: &Notes, note: &str) -> Option<Option<Source>> {
    let note = untagged(note);
    let ends = note.char_indices().map(|(at, _)| at).chain([note.len()]).rev();
    let whole_word = |end: &usize| !note[*end..].starts_with(char::is_alphanumeric);
    ends.filter(whole_word).find_map(|end| notes.get(note[..end].trim()).copied())
}

/// Spells number their effects and projectiles after themselves: 4602 has 1460200 and 10460200,
/// and expansion spell 2004920 has 21492000 and 210492004.
fn numbered(id: i32) -> Option<i32> {
    match id {
        1_400_000..1_800_000 => Some((id - 1_000_000) / 100),
        10_400_000..10_800_000 => Some((id - 10_000_000) / 100),
        21_400_000..21_800_000 => Some((id - 21_000_000) / 100 + 2_000_000),
        210_400_000..210_800_000 => Some((id - 210_000_000) / 100 + 2_000_000),
        _ => None,
    }
}

fn weapon_icon(row: Row) -> u32 {
    row.u16(0xbe).into()
}
fn goods_icon(row: Row) -> u32 {
    row.u16(0x30).into()
}

/// The text with this id, unless it's empty or the mod's own marker for a broken entry.
fn named(names: &Names, id: i32) -> Option<&str> {
    names.get(&id).map(|n| n.trim()).filter(|n| !n.is_empty() && !n.starts_with("[ERROR]"))
}

/// "Lone Wolf Ashes +3" is the ash called Lone Wolf.
fn ash_name(goods: &str) -> &str {
    let plain = match goods.rsplit_once(" +") {
        Some((name, level)) if level.parse::<u8>().is_ok() => name,
        _ => goods,
    };
    plain.strip_suffix(" Ashes").unwrap_or(plain)
}

/// A modder's note on a row, without the [tags].
fn untagged(note: &str) -> String {
    let mut parts = note.split('[');
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |text, part| text + part.split_once(']').map_or(part, |(_, after)| after)).trim().to_owned()
}

impl Params {
    fn read(folder: &Path) -> Outcome<Self> {
        let mut p = Self::default();
        let table = |name: &str, p: &mut Self, data| match name {
            "EquipParamWeapon.param" => p.weapons = Table::new(data),
            "EquipParamGoods.param" => p.goods = Table::new(data),
            "Magic.param" => p.magic = Table::new(data),
            "BuddyParam.param" => p.summons = Table::new(data),
            "SpEffectParam.param" => p.effects = Table::new(data),
            "BehaviorParam_PC.param" => p.behaviors = Table::new(data),
            "Bullet.param" => p.bullets = Table::new(data),
            "SwordArtsParam.param" => p.skills = Table::new(data),
            "EquipParamAccessory.param" => p.talismans = Table::new(data),
            "EquipParamProtector.param" => p.armor = Table::new(data),
            _ => {}
        };
        Container::open_regulation(&folder.join("regulation.bin"))?.each(|_| true, |name, data| table(name, &mut p, data))?;
        // Burns and statuses can be told apart without any names.
        attempt("texts", || p.read_texts(folder));
        Ok(p)
    }

    fn read_texts(&mut self, folder: &Path) -> Outcome<()> {
        let texts_at = folder.join("msg/engus");
        let mut files: Vec<_> = std::fs::read_dir(&texts_at).map_err(|e| e.to_string())?.flatten().map(|f| f.path()).collect();
        files.retain(|f| f.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("item") && n.ends_with(".msgbnd.dcx")));
        // Expansion files come later in the alphabet and win over the base game's.
        files.sort();
        for file in files {
            let mut lists = [
                ("WeaponName", &mut self.weapon_names), ("GoodsName", &mut self.goods_names), ("AccessoryName", &mut self.talisman_names),
                ("ProtectorName", &mut self.armor_names), ("ArtsName", &mut self.skill_names),
            ];
            let wanted = lists.each_ref().map(|(start, _)| *start);
            Container::open(&file)?.each(
                |name| wanted.iter().any(|start| name.starts_with(start)),
                |name, data| lists.iter_mut().filter(|(start, _)| name.starts_with(*start)).for_each(|(_, list)| list.extend(texts(&data))),
            )?;
        }
        Ok(())
    }

    /// The weapon an id belongs to. One with a name and icon of its own is a weapon of its own.
    fn whole_weapon(&self, id: i32) -> i32 {
        let (base, own) = (id / 10_000 * 10_000, id / 100 * 100);
        let (Some(row), Some(name)) = (self.weapons.row(own), named(&self.weapon_names, own)) else { return base };
        let Some(base_row) = self.weapons.row(base) else { return own };
        let renamed = !name.contains(named(&self.weapon_names, base).unwrap_or_default());
        if renamed && weapon_icon(row) != weapon_icon(base_row) { own } else { base }
    }

    fn spells(&self) -> impl Iterator<Item = (i32, &str, u32)> {
        self.magic.all().filter_map(|(id, _)| Some((id, named(&self.goods_names, id)?, goods_icon(self.goods.row(id)?))))
    }

    fn sources(&self) -> Catalog {
        let mut c = Catalog::default();
        for id in self.weapons.all().map(|(id, _)| self.whole_weapon(id)).collect::<BTreeSet<_>>() {
            if let (Some(row), Some(name)) = (self.weapons.row(id), named(&self.weapon_names, id)) {
                c.items.insert(Source::Weapon(id), (name.into(), weapon_icon(row)));
            }
        }
        c.items.extend(self.spells().map(|(id, name, icon)| (Source::Spell(id), (name.into(), icon))));

        // Items that throw something. The number at 4 is a projectile only when the byte at 0x3f says so.
        let thrown = |(id, row): &(i32, Row)| row.u8(0x3f) == 1 && self.bullets.has(row.i32(4)) && !self.magic.has(*id);
        for (id, row) in self.goods.all().filter(thrown) {
            if let Some(name) = named(&self.goods_names, id) {
                c.items.insert(Source::Item(id), (name.into(), goods_icon(row)));
            }
        }

        // An ash and the characters it summons share the effect that triggers the summon.
        let mut summoned: HashMap<i32, BTreeSet<i32>> = HashMap::new();
        for (_, row) in self.summons.all().filter(|(_, row)| row.i32(4) > 0 && row.i32(8) > 0) {
            summoned.entry(row.i32(4)).or_default().insert(row.i32(8));
        }
        let mut ashes: BTreeMap<i32, (&str, u32)> = BTreeMap::new();
        for (id, row) in self.goods.all() {
            if let (Some(npcs), Some(name)) = (summoned.get(&row.i32(4)), named(&self.goods_names, id)) {
                for npc in npcs {
                    ashes.entry(*npc).or_insert((ash_name(name), goods_icon(row)));
                }
            }
        }
        let mut first: HashMap<&str, i32> = HashMap::new();
        for (npc, (name, icon)) in ashes {
            let one = *first.entry(name).or_insert(npc);
            c.ashes.insert(npc, one);
            c.items.entry(Source::SpiritAsh(one)).or_insert((name.into(), icon));
        }

        let icon_of = |spell| self.spells().find(|(_, name, _)| *name == spell).map(|(.., icon)| icon);
        for (looks, name, spell) in BURNS {
            c.items.insert(Source::Burn(looks[0]), (name.into(), icon_of(spell).unwrap_or(0)));
        }
        c.items.insert(UNNAMED_BURN, ("Burn".into(), icon_of("Flame Strike").unwrap_or(0)));
        c
    }

    /// Every name a note can start with. Where two things share a name, the later one here wins.
    fn notes(&self) -> Notes<'_> {
        let mut notes = Notes::new();
        let each = |names: &'_ Names| names.keys().copied().collect::<BTreeSet<_>>().into_iter().rev();
        notes.extend(each(&self.skill_names).filter_map(|id| Some((named(&self.skill_names, id)?, None))));
        notes.extend(each(&self.weapon_names).filter_map(|id| Some((named(&self.weapon_names, id)?, Some(Source::Weapon(self.whole_weapon(id)))))));
        notes.extend(each(&self.goods_names).filter_map(|id| Some((named(&self.goods_names, id)?, Some(Source::Item(id))))));
        notes.extend(each(&self.armor_names).filter_map(|id| Some((named(&self.armor_names, id)?, Some(Source::Armor(id))))));
        notes.extend(each(&self.talisman_names).filter_map(|id| Some((named(&self.talisman_names, id)?, Some(Source::Talisman(id))))));
        notes.extend(self.spells().map(|(id, name, _)| (name, Some(Source::Spell(id)))));
        notes.extend(STATUS_NOTES.map(|(name, status)| (name, Some(Source::Status(status)))));
        notes
    }

    /// What this effect belongs to by its own note, or by its number.
    fn effect_source(&self, notes: &Notes, id: i32) -> Option<Option<Source>> {
        noted(notes, &self.effects.note(id)).or_else(|| self.numbered_spell(id).map(Some))
    }

    fn bullet_source(&self, notes: &Notes, id: i32) -> Option<Option<Source>> {
        noted(notes, &self.bullets.note(id)).or_else(|| self.numbered_spell(id).map(Some))
    }

    fn numbered_spell(&self, id: i32) -> Option<Source> {
        numbered(id).filter(|spell| self.magic.has(*spell) && named(&self.goods_names, *spell).is_some()).map(Source::Spell)
    }

    /// Name and icon of the things that only matter when an effect belongs to them.
    fn worn_or_used(&self, source: Source) -> Option<(String, u32)> {
        let (name, icon) = match source {
            Source::Item(id) => (named(&self.goods_names, id)?, self.goods.row(id).map(goods_icon)),
            Source::Talisman(id) => (named(&self.talisman_names, id)?, self.talismans.row(id).map(|row| row.u16(0x26).into())),
            Source::Armor(id) => (named(&self.armor_names, id)?, self.armor.row(id).map(|row| row.u16(0xa6).into())),
            _ => return None,
        };
        Some((name.into(), icon.unwrap_or(0)))
    }

    /// Damage that no hit explains by itself. Looks go first, because one look is shared by
    /// everything that leaves the same burn.
    fn lasting(&self, notes: &Notes, c: &mut Catalog) {
        for (id, row) in self.effects.all().filter(|(_, row)| row.f32(0x9c) > 0.0 || row.i32(0xa0) > 0) {
            if STATUSES.contains(&row.u16(0x156)) {
                continue;
            }
            let looks = [0x170, 0x18c, 0x140].map(|at| row.i32(at));
            let burn = || BURNS.iter().find(|(known, ..)| looks.iter().any(|l| known.contains(l))).map(|(known, ..)| Source::Burn(known[0]));
            let status = || STATUSES.into_iter().find(|s| looks.contains(&i32::from(*s))).map(Source::Status);
            let own = || self.effect_source(notes, id).flatten().filter(|s| !matches!(s, Source::Weapon(_)));
            if let Some(source) = burn().or_else(status).or_else(own) {
                c.lasting.insert(id, source);
            }
            // Over before it would hurt a second time.
            let (runs, every) = (row.f32(8), row.f32(12));
            if runs == 0.0 || (runs > 0.0 && runs < every) {
                c.instant.insert(id);
            }
        }
    }

    /// Healing that ticks at least twice: until it's taken off (-1), or for two intervals or more.
    fn regen(&self) -> BTreeSet<i32> {
        let ticks = |row: &Row| row.f32(12) > 0.0 && (row.f32(8) < 0.0 || row.f32(8) >= 2.0 * row.f32(12));
        let heals = |row: &Row| row.f32(0x9c) < 0.0 || row.i32(0xa0) < 0;
        self.effects.all().filter(|(_, row)| heals(row) && ticks(row)).map(|(id, _)| id).collect()
    }

    /// Effects that skill animations put on the player, and the weapons with that skill.
    fn skill_effects(&self, folder: &Path) -> Outcome<HashMap<i32, BTreeSet<i32>>> {
        let mut users: HashMap<i32, BTreeSet<i32>> = HashMap::new();
        for (id, row) in self.weapons.all() {
            let weapon = self.whole_weapon(id);
            if let (Some(skill), Some(_)) = (self.skills.row(row.i32(408)), named(&self.weapon_names, weapon)) {
                users.entry(SKILL_FILES + i32::from(skill.u16(24))).or_default().insert(weapon);
            }
        }
        users.retain(|_, weapons| weapons.len() <= FEW);
        let users_of = |file: &str| users.get(&file.strip_prefix('a')?.strip_suffix(".tae")?.parse().ok()?);
        let mut started: HashMap<i32, BTreeSet<i32>> = HashMap::new();
        Container::open(&folder.join("chr/c0000.anibnd.dcx"))?.each(|name| users_of(name).is_some(), |name, data| {
            let weapons = users_of(name).unwrap();
            // An event is its kind, then a pointer to the values right behind it. The first is the effect.
            for at in (16..data.len().saturating_sub(3)).step_by(4) {
                if u64_at(&data, at - 8) == at as u64 && ADD_EFFECT.contains(&u64_at(&data, at - 16)) {
                    started.entry(i32_at(&data, at)).or_default().extend(weapons);
                }
            }
        })?;
        Ok(started)
    }

    /// Projectiles fired by an effect on the player carry no weapon or spell. The effect's note
    /// names what it belongs to, or a weapon's skill puts it on. Left out when more than one fits,
    /// because the weapon in hand is a better guess then.
    fn owners(&self, notes: &Notes, skill_effects: &HashMap<i32, BTreeSet<i32>>) -> HashMap<i32, Source> {
        let mut parents: HashMap<i32, BTreeSet<i32>> = HashMap::new();
        for (id, row) in self.effects.all() {
            for at in [0x128, 0x170, 0x18c] {
                parents.entry(row.i32(at)).or_default().insert(id);
            }
        }
        let above = |id: i32| parents.get(&id).into_iter().flatten().copied();
        let mut by_note: HashMap<i32, BTreeSet<Source>> = HashMap::new();
        let mut by_skill: HashMap<i32, BTreeSet<Source>> = HashMap::new();
        for (id, row) in self.effects.all() {
            let behavior = row.i32(0x98);
            let Some(bullet) = self.behaviors.row(behavior).map(|b| b.i32(12)) else { continue };
            if self.bullets.row(bullet).is_none_or(|b| b.i32(0) <= 0) {
                continue;
            }
            // The closest note that names something counts. Common effects are far from everything.
            let near: [BTreeSet<i32>; 3] = [[id].into(), above(id).collect(), above(id).flat_map(above).collect()];
            let by_effects = |ids: &BTreeSet<i32>| ids.iter().filter_map(|e| self.effect_source(notes, *e)).collect::<BTreeSet<_>>();
            let closest = near.iter().map(by_effects).chain([self.bullet_source(notes, bullet).into_iter().collect()]).find(|found| !found.is_empty());
            by_note.entry(behavior).or_default().extend(closest.into_iter().flatten().flatten());
            let started = near.iter().flatten().filter_map(|e| skill_effects.get(e)).flatten();
            by_skill.entry(behavior).or_default().extend(started.map(|weapon| Source::Weapon(*weapon)));
        }
        by_skill.retain(|behavior, _| by_note.get(behavior).is_none_or(BTreeSet::is_empty));
        let single = |(behavior, found): (i32, BTreeSet<Source>)| (found.len() == 1).then(|| Some((behavior, found.first().copied()?))).flatten();
        by_skill.into_iter().chain(by_note).filter_map(single).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_names() {
        assert_eq!(["Lone Wolf Ashes", "Lone Wolf Ashes +10", "Black Knife Tiche +3", "Mimic Tear"].map(ash_name), ["Lone Wolf", "Lone Wolf", "Black Knife Tiche", "Mimic Tear"]);
        assert_eq!(untagged("[Spell] Electrocharge [2] - Aura"), "Electrocharge  - Aura");
    }

    #[test]
    fn notes_and_numbers() {
        let notes = Notes::from([("Poison", Some(Source::Status(2))), ("Poison Armament", Some(Source::Spell(7230))), ("Poison Moth Flight", None), ("Club", Some(Source::Weapon(1)))]);
        assert_eq!(noted(&notes, "[Incantation] Poison Armament (Shatter)"), Some(Some(Source::Spell(7230))));
        assert_eq!(noted(&notes, "Poison (Cycled)"), Some(Some(Source::Status(2))));
        assert_eq!(noted(&notes, "[Weapon] Poison Moth Flight"), Some(None));
        assert_eq!((noted(&notes, "Clubhead"), noted(&notes, ""), noted(&notes, "Jab d'été")), (None, None, None));
        assert_eq!([1_460_200, 10_460_200, 21_492_000, 210_492_004, 108_500].map(numbered), [Some(4602), Some(4602), Some(2_004_920), Some(2_004_920), None]);
    }

    #[test]
    fn a_broken_file_costs_names_only() {
        assert_eq!(attempt::<Vec<u8>>("nothing", || panic!("boom")), []);
        assert_eq!(attempt::<Vec<u8>>("nothing", || Err("no file".into())), []);
    }
}
