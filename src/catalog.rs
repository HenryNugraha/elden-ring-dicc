//! What every source is called and looks like, read from the installed mod's files when the
//! game starts. A mod update that adds weapons or spells needs no new DLL.

use crate::fight::Source;
use crate::files::{i32_at, texts, u64_at, Container, Outcome, Row, Table};
use crate::links::{self, Part, Tables};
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

type Names = HashMap<i32, String>;

#[derive(Default)]
pub struct Catalog {
    items: HashMap<Source, (String, u32)>,
    /// One ash can summon several characters, like a wolf pack. They count as the first one.
    ashes: HashMap<i32, i32>,
    /// What an effect that hurts or heals counts as: a burn or status by its look, or what its note names.
    effects: HashMap<i32, Source>,
    /// Effects that hurt once and are over.
    instant: BTreeSet<i32>,
    /// Effects that hurt whoever wears something for as long as it's on.
    drains: BTreeSet<i32>,
    /// Effects that heal again and again.
    regen: BTreeSet<i32>,
    /// Effects that build up frostbite, and projectiles that leave one.
    frost: BTreeSet<i32>,
    icy: BTreeSet<i32>,
    /// Whose skill, spell or gear fires a projectile that doesn't say so itself, by its behaviour id.
    owners: HashMap<i32, Source>,
    /// The spell or item a projectile belongs to.
    bullets: HashMap<i32, Source>,
    /// Projectiles that several spells or items end in.
    shared: HashMap<i32, BTreeSet<Source>>,
    /// Spells that swing instead of shooting, by the number of the swing.
    swings: HashMap<i32, Source>,
    /// Other versions of a spell, like the one a jewel brings out, and the spell in the list.
    versions: HashMap<i32, i32>,
    /// Weapons that cast.
    casters: BTreeSet<i32>,
    skills: Skills,
    /// Moves that normal attacks use, by their behaviour id.
    usual: BTreeSet<i32>,
    /// How many seconds after a move its projectiles can still land, by its behaviour id.
    flights: HashMap<i32, f64>,
    icons: Icons,
}

/// Which skill plays an animation, by the number of the file it's in.
#[derive(Default)]
struct Skills {
    by_file: HashMap<i32, Source>,
    /// The file and skill a weapon comes with. The skill has no name if the mod left it blank.
    of_weapon: HashMap<i32, (i32, Option<Source>)>,
    /// Everything a file's animations can belong to. A skill without a name counts as its weapon.
    sharing: HashMap<i32, BTreeSet<Source>>,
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
        let skill_icons = params.skills(&mut catalog);
        params.enemies(&mut catalog);
        let notes = params.notes(&catalog);
        catalog.versions = params.versions(&notes);
        let links = params.links(&catalog);
        let known = Known { notes, links };
        let moves = attempt("animations", || Moves::read(folder));
        catalog.owners = params.owners(&known, &catalog.skills.started(&moves));
        catalog.owners.extend(attempt("script", || params.deflects(folder)).into_iter().map(|behavior| (behavior, Source::Deflect)));
        catalog.usual = params.behaviors.all().filter(|(_, row)| moves.usual.contains(&row.i32(4))).map(|(id, _)| id).collect();
        catalog.flights = params.behaviors.all().filter(|(_, row)| row.u8(9) == 1).map(|(id, row)| (id, f64::from(params.flight(row.i32(12), &mut vec![])))).collect();
        catalog.bullets = params.bullets.all().filter_map(|(id, _)| Some((id, params.launched_by(&known, id)?))).collect();
        for (part, owners) in &known.links {
            match (part, owners.first()) {
                (Part::Bullet(id), _) if owners.len() > 1 => drop(catalog.shared.insert(*id, owners.clone())),
                (Part::Swing(id), Some(spell)) if owners.len() == 1 => drop(catalog.swings.insert(*id, *spell)),
                _ => {}
            }
        }
        catalog.casters = params.casters();
        params.hurting(&known, &mut catalog);
        catalog.regen = params.regen();
        catalog.frost = params.effects.all().filter(|(_, row)| row.i32(0x1a8) > 0).map(|(id, _)| id).collect();
        catalog.icy = params.bullets.all().filter(|(_, row)| links::LEAVES.iter().any(|at| catalog.frost.contains(&row.i32(*at)))).map(|(id, _)| id).collect();
        params.healing(&known, &mut catalog);
        let mentioned: BTreeSet<Source> = [&catalog.owners, &catalog.bullets, &catalog.effects].into_iter().flat_map(HashMap::values).copied().collect();
        for source in mentioned {
            if let Some(found) = params.worn_or_used(source) {
                catalog.items.entry(source).or_insert(found);
            }
        }
        let used: BTreeSet<u32> = catalog.items.values().map(|(_, icon)| *icon).chain(skill_icons.values().flatten().copied()).collect();
        catalog.icons = attempt("icons", || Icons::load(folder, |id| used.contains(&id)));
        for (skill, icons) in skill_icons {
            if let (Some(item), Some(icon)) = (catalog.items.get_mut(&skill), icons.into_iter().find(|icon| catalog.icons.has(*icon))) {
                item.1 = icon;
            }
        }
        Ok(catalog)
    }

    pub fn same_ash(&self, npc: i32) -> i32 {
        self.ashes.get(&npc).copied().unwrap_or(npc)
    }

    /// What an effect on someone counts as, whoever or whatever put it there.
    pub fn effect(&self, effect: i32) -> Option<Source> {
        self.effects.get(&effect).copied()
    }

    pub fn instant(&self, effect: i32) -> bool {
        self.instant.contains(&effect)
    }

    pub fn regen(&self, effect: i32) -> bool {
        self.regen.contains(&effect)
    }

    /// Does a hit with these build up frostbite?
    pub fn chills(&self, effects: &[i32], bullet: Option<i32>) -> bool {
        effects.iter().any(|e| self.frost.contains(e)) || bullet.is_some_and(|b| self.icy.contains(&b))
    }

    pub fn drain(&self, effect: i32) -> bool {
        self.drains.contains(&effect)
    }

    /// The skill with its animations in this file. If several share it, the weapon settles which.
    pub fn skill(&self, file: i32, weapon: i32) -> Option<Source> {
        let own = [100, 10_000].iter().find_map(|n| self.skills.of_weapon.get(&(weapon / n * n)));
        match own {
            Some((own_file, skill)) if *own_file == file => *skill,
            _ => self.skills.by_file.get(&file).copied(),
        }
    }

    /// The game numbers what only skills do from 300 million up. This wins over `usual`, because
    /// normal attacks of other weapons can have the same last digits.
    pub fn only_skills(&self, behavior: i32) -> bool {
        behavior / 100_000_000 == 3
    }

    pub fn flight(&self, behavior: i32) -> f64 {
        self.flights.get(&behavior).copied().unwrap_or(0.0)
    }

    /// Is this move part of normal attacks? Skills can use those too.
    pub fn usual(&self, behavior: i32) -> bool {
        self.usual.contains(&behavior)
    }

    /// Weapon without level and affinity. Some mod weapons, like Blightreaver, sit where an
    /// affinity of another weapon would be, and those are listed by their own id.
    pub fn weapon(&self, id: i32) -> Source {
        let own = Source::Weapon(id / 100 * 100);
        if self.items.contains_key(&own) { own } else { Source::Weapon(id / 10_000 * 10_000) }
    }

    /// The spell as it's called in the list, whichever version of it was cast.
    pub fn spell(&self, id: i32) -> Source {
        Source::Spell(self.versions.get(&id).copied().unwrap_or(id))
    }

    pub fn casts(&self, weapon: i32) -> bool {
        self.casters.contains(&(weapon / 100 * 100))
    }

    /// The spell behind a hit without a projectile.
    pub fn swing(&self, attack: i32) -> Option<Source> {
        self.swings.get(&attack).copied()
    }

    /// The spell or item this projectile came from.
    pub fn launched(&self, bullet: i32) -> Option<Source> {
        self.bullets.get(&bullet).copied()
    }

    /// If several spells or items end in this projectile, the first of the likely ones that does.
    pub fn launched_by_one_of(&self, bullet: i32, mut likely: impl Iterator<Item = Source>) -> Option<Source> {
        let owners = self.shared.get(&bullet)?;
        likely.find(|source| owners.contains(source))
    }

    /// Whose projectile this is, when the hit itself names no weapon, spell or item.
    pub fn owner(&self, behavior: i32, bullet: i32) -> Option<Source> {
        self.owners.get(&behavior).or_else(|| self.bullets.get(&bullet)).copied()
    }

    /// Name to show, and the icon if there is one.
    pub fn describe(&self, source: Source) -> (&str, Option<u32>) {
        let kind = if let Source::Enemy(npc, _) = source { Source::Enemy(npc, 0) } else { source };
        if let Some((name, icon)) = self.items.get(&kind) {
            return (name, Some(*icon).filter(|icon| *icon > 0));
        }
        match source {
            Source::Weapon(_) => ("Weapon", None),
            Source::Skill(_) => ("Skill", None),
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
            Source::Deflect => ("Deflect", None),
            Source::Enemy(..) => ("Hit taken", None),
            Source::Fall => ("Fall", None),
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

    pub fn all_effects(&self) -> impl Iterator<Item = (i32, Source)> + '_ {
        self.effects.iter().map(|(effect, source)| (*effect, *source))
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
    /// Ashes of War.
    gems: Table,
    npcs: Table,
    weapon_names: Names,
    goods_names: Names,
    talisman_names: Names,
    armor_names: Names,
    skill_names: Names,
    npc_names: Names,
}

/// Names a modder's note can start with, and what each one is.
type Notes<'a> = HashMap<&'a str, Source>;

/// What the player's animations set off.
#[derive(Default)]
struct Moves {
    /// Effects that skills put on the player, and the files of the skills that do.
    effects: HashMap<i32, BTreeSet<i32>>,
    /// Numbers of the moves in normal attacks.
    usual: BTreeSet<i32>,
}

impl Moves {
    fn read(folder: &Path) -> Outcome<Self> {
        /// Events that make a swing, a projectile or any other move, and where its number is.
        const MOVE: [(u64, usize); 3] = [(1, 8), (2, 4), (5, 4)];
        let file = |name: &str| name.strip_prefix('a')?.strip_suffix(".tae")?.parse::<i32>().ok();
        let mut moves = Self::default();
        Container::open(&folder.join("chr/c0000.anibnd.dcx"))?.each(|name| file(name).is_some_and(|n| n < SKILL_FILES + 400), |name, data| {
            let file = file(name).unwrap();
            // An event is its kind, then a pointer to the values right behind it.
            for at in (16..data.len().saturating_sub(11)).step_by(4).filter(|at| u64_at(&data, at - 8) == *at as u64) {
                let kind = u64_at(&data, at - 16);
                if file >= SKILL_FILES {
                    if ADD_EFFECT.contains(&kind) {
                        moves.effects.entry(i32_at(&data, at)).or_default().insert(file);
                    }
                } else if let Some((_, number)) = MOVE.iter().find(|(k, _)| *k == kind) {
                    moves.usual.insert(i32_at(&data, at + number));
                }
            }
        })?;
        Ok(moves)
    }
}

impl Skills {
    /// Effects that skills put on the player, and what each can belong to.
    fn started(&self, moves: &Moves) -> HashMap<i32, BTreeSet<Source>> {
        let of = |files: &BTreeSet<i32>| files.iter().filter_map(|file| self.sharing.get(file)).flatten().copied().collect();
        moves.effects.iter().map(|(effect, files)| (*effect, of(files))).collect()
    }
}

/// Everything that says what a number belongs to.
struct Known<'a> {
    notes: Notes<'a>,
    links: HashMap<Part, BTreeSet<Source>>,
}

impl Known<'_> {
    /// The only spell or item that can set this off.
    fn linked(&self, part: Part) -> Option<Source> {
        self.links.get(&part).filter(|owners| owners.len() == 1)?.first().copied()
    }
}

/// The longest name this note starts with. "Poison Armament (Shatter)" isn't Poison.
fn noted(notes: &Notes, note: &str) -> Option<Source> {
    let note = untagged(note);
    let note = note.strip_prefix("Ash of War: ").unwrap_or(&note);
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

/// The text with this id, unless it's empty or a marker for a missing one.
fn named(names: &Names, id: i32) -> Option<&str> {
    const MARKERS: [&str; 3] = ["[ERROR]", "%null%", "DLC dummy"];
    names.get(&id).map(|n| n.trim()).filter(|n| !n.is_empty() && !MARKERS.iter().any(|m| n.starts_with(m)))
}

/// "Flask of Crimson Tears +3" without the level.
fn without_level(goods: &str) -> &str {
    match goods.rsplit_once(" +") {
        Some((name, level)) if level.parse::<u8>().is_ok() => name,
        _ => goods,
    }
}

/// "Lone Wolf Ashes +3" is the ash called Lone Wolf.
fn ash_name(goods: &str) -> &str {
    let plain = without_level(goods);
    plain.strip_suffix(" Ashes").unwrap_or(plain)
}

/// What the modder calls an enemy, without its weapon, place or strength: "Imp (Fork) - Catacombs
/// [Tier 14]", "New NPC #20: Berserker Mikkaa" or "Troll_1".
fn enemy_name(note: &str) -> String {
    let note = untagged(note);
    let note = note.strip_prefix("New NPC #").and_then(|n| n.split_once(':')).map_or(&*note, |(_, name)| name);
    let note = note.split(['(', '_', '/']).next().unwrap_or_default().split(" -").next().unwrap_or_default();
    // These notes can't hold a comma, so "Morgott- the Omen King" has a dash instead.
    note.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ').trim().replace("- ", ", ")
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
            "EquipParamGem.param" => p.gems = Table::new(data),
            "NpcParam.param" => p.npcs = Table::new(data),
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
                ("ProtectorName", &mut self.armor_names), ("ArtsName", &mut self.skill_names), ("NpcName", &mut self.npc_names),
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
        // Sorceries, incantations, and the ones that only do something to the caster.
        const SPELL_KINDS: [u8; 4] = [5, 16, 17, 18];
        let listed = |id: i32| self.goods.row(id).filter(|row| SPELL_KINDS.contains(&row.u8(0x3e)));
        self.magic.all().filter_map(move |(id, _)| Some((id, named(&self.goods_names, id)?, goods_icon(listed(id)?))))
    }

    /// Spells missing from the list, and the listed spell each one is a version of: by its note,
    /// or because the listed one turns into it.
    fn versions(&self, notes: &Notes) -> HashMap<i32, i32> {
        let listed: BTreeSet<i32> = self.spells().map(|(id, ..)| id).collect();
        let becomes: HashMap<i32, i32> = self.magic.all().filter(|(id, _)| listed.contains(id)).map(|(id, row)| (i32::from(row.u16(26) as i16), id)).collect();
        let by_note = |id| match noted(notes, &self.magic.note(id))? {
            Source::Spell(spell) => Some(spell),
            _ => None,
        };
        let unlisted = self.magic.all().filter(|(id, _)| !listed.contains(id));
        unlisted.filter_map(|(id, _)| Some((id, by_note(id).or_else(|| becomes.get(&id).copied())?))).collect()
    }

    /// Who can set off which projectile, swing or effect.
    fn links(&self, c: &Catalog) -> HashMap<Part, BTreeSet<Source>> {
        let listed = |source: &Source| c.items.contains_key(source);
        let spells = self.magic.all().map(|(id, row)| (c.spell(id), links::of_spell(row)));
        let items = self.goods.all().map(|(id, row)| (Source::Item(id), vec![Part::Bullet(row.i32(4))]));
        let tables = Tables { bullets: &self.bullets, effects: &self.effects, behaviors: &self.behaviors };
        tables.owners(spells.chain(items).filter(|(source, _)| listed(source)))
    }

    /// Weapons with one of the three marks for sorceries and incantations.
    fn casters(&self) -> BTreeSet<i32> {
        self.weapons.all().filter(|(_, row)| row.u8(261) & 0x80 != 0 || row.u8(262) & 3 != 0).map(|(id, _)| id / 100 * 100).collect()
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

    fn skill_name(&self, row: Row) -> Option<&str> {
        named(&self.skill_names, row.i32(12))
    }

    /// Skills, and who has them. Those with the same name are one. Returns the icons each could use,
    /// the best first: its own, its Ash of War's, or one of a weapon that comes with it. Many of the
    /// numbers in the files have no picture.
    fn skills(&self, c: &mut Catalog) -> HashMap<Source, Vec<u32>> {
        let file = |row: Row| SKILL_FILES + i32::from(row.u16(24));
        let mut icons: HashMap<i32, Vec<u32>> = HashMap::new();
        let own = self.skills.all().map(|(id, row)| (id, u32::from(row.u16(26))));
        let gems = self.gems.all().map(|(_, row)| (row.i32(24), u32::from(row.u16(4))));
        let weapons = self.weapons.all().map(|(_, row)| (row.i32(408), weapon_icon(row)));
        own.chain(gems).chain(weapons).for_each(|(id, icon)| icons.entry(id).or_default().push(icon));

        let mut first: HashMap<&str, i32> = HashMap::new();
        let mut known: HashMap<i32, Source> = HashMap::new();
        let mut could_use: HashMap<Source, Vec<u32>> = HashMap::new();
        for (id, row) in self.skills.all() {
            let Some(name) = self.skill_name(row) else { continue };
            let one = Source::Skill(*first.entry(name).or_insert(id));
            c.items.entry(one).or_insert((name.into(), 0));
            could_use.entry(one).or_default().extend(icons.remove(&id).unwrap_or_default());
            known.insert(id, one);
            c.skills.sharing.entry(file(row)).or_default().insert(one);
        }
        // On a weapon that didn't come with it, it must be from an Ash of War.
        let from_gems = self.gems.all().map(|(_, row)| row.i32(24)).filter_map(|id| Some((id, self.skills.row(id)?)));
        for (id, row) in from_gems.chain(self.skills.all()) {
            if let Some(skill) = known.get(&id) {
                c.skills.by_file.entry(file(row)).or_insert(*skill);
            }
        }
        for (id, row) in self.weapons.all() {
            let Some(row) = self.skills.row(row.i32(408)).map(|skill| (file(skill), known.get(&row.i32(408)).copied())) else { continue };
            let weapon = Source::Weapon(self.whole_weapon(id));
            if row.1.is_none() && c.items.contains_key(&weapon) {
                c.skills.sharing.entry(row.0).or_default().insert(weapon);
            }
            c.skills.of_weapon.insert(id / 100 * 100, row);
        }
        let parry = first.get("Parry").and_then(|id| could_use.get(&Source::Skill(*id))).cloned().unwrap_or_default();
        c.items.insert(Source::Deflect, ("Deflect".into(), 0));
        could_use.insert(Source::Deflect, parry);
        could_use
    }

    /// Most enemies only have a name in the modder's notes.
    fn enemies(&self, c: &mut Catalog) {
        for (id, row) in self.npcs.all().filter(|(id, _)| *id > 0) {
            let name = named(&self.npc_names, row.i32(12)).map_or_else(|| enemy_name(&self.npcs.note(id)), str::to_owned);
            if !name.is_empty() {
                c.items.insert(Source::Enemy(id, 0), (name, 0));
            }
        }
    }

    /// Every name a note can start with. Where two things share a name, the later one here wins.
    fn notes(&self, c: &Catalog) -> Notes<'_> {
        let mut notes = Notes::new();
        let each = |names: &'_ Names| names.keys().copied().collect::<BTreeSet<_>>().into_iter().rev();
        let skill = |(id, row)| Some((self.skill_name(row)?, Source::Skill(id))).filter(|(_, skill)| c.items.contains_key(skill));
        notes.extend(self.skills.all().filter_map(skill));
        notes.extend(each(&self.weapon_names).filter_map(|id| Some((named(&self.weapon_names, id)?, Source::Weapon(self.whole_weapon(id))))));
        // An empty flask has the same name as a full one, but does nothing.
        let (idle, useful): (Vec<_>, Vec<_>) = each(&self.goods_names).partition(|id| self.goods.row(*id).is_none_or(|row| row.i32(4) <= 0));
        notes.extend(idle.into_iter().chain(useful).filter_map(|id| Some((named(&self.goods_names, id)?, Source::Item(id)))));
        notes.extend(each(&self.armor_names).filter_map(|id| Some((named(&self.armor_names, id)?, Source::Armor(id)))));
        notes.extend(each(&self.talisman_names).filter_map(|id| Some((named(&self.talisman_names, id)?, Source::Talisman(id)))));
        notes.extend(self.spells().map(|(id, name, _)| (name, Source::Spell(id))));
        notes.extend(STATUS_NOTES.map(|(name, status)| (name, Source::Status(status))));
        notes
    }

    /// What this effect belongs to: by its own note, by what sets it off, or by its number.
    fn effect_source(&self, known: &Known, id: i32) -> Option<Source> {
        noted(&known.notes, &self.effects.note(id)).or_else(|| self.unnoted(known, Part::Effect(id), id))
    }

    /// Mods reuse projectiles of other skills, so a note about one doesn't count.
    fn bullet_source(&self, known: &Known, id: i32) -> Option<Source> {
        noted(&known.notes, &self.bullets.note(id)).or_else(|| self.unnoted(known, Part::Bullet(id), id)).filter(|s| !matches!(s, Source::Skill(_)))
    }

    /// The number comes last, because mods also build new spells out of an old one's numbers.
    fn unnoted(&self, known: &Known, part: Part, id: i32) -> Option<Source> {
        known.linked(part).or_else(|| self.numbered_spell(id))
    }

    /// How long a projectile lives, with the longest of what it turns into or drops on its way.
    /// `before` is what led to it, because some lead back to themselves.
    fn flight(&self, id: i32, before: &mut Vec<i32>) -> f32 {
        const LONGEST_CHAIN: usize = 10;
        let Some(row) = self.bullets.row(id).filter(|_| before.len() < LONGEST_CHAIN && !before.contains(&id)) else { return 0.0 };
        before.push(id);
        let next = [104, 172].map(|at| self.flight(row.i32(at), before)).into_iter().fold(0.0, f32::max);
        before.pop();
        row.f32(0x10).max(0.0) + next
    }

    /// The spell or item that launches this. Mods reuse projectiles of other weapons and skills, and a
    /// bow would show up as its arrows, so notes about those don't count here.
    fn launched_by(&self, known: &Known, id: i32) -> Option<Source> {
        let own = |source: &Source| !matches!(source, Source::Weapon(_) | Source::Skill(_) | Source::Status(_));
        noted(&known.notes, &self.bullets.note(id)).filter(own).or_else(|| self.unnoted(known, Part::Bullet(id), id))
    }

    fn numbered_spell(&self, id: i32) -> Option<Source> {
        numbered(id).filter(|spell| self.magic.has(*spell) && named(&self.goods_names, *spell).is_some()).map(Source::Spell)
    }

    /// Name and icon of the things that only matter when an effect belongs to them.
    fn worn_or_used(&self, source: Source) -> Option<(String, u32)> {
        let (name, icon) = match source {
            Source::Item(id) => (without_level(named(&self.goods_names, id)?), self.goods.row(id).map(goods_icon)),
            Source::Talisman(id) => (named(&self.talisman_names, id)?, self.talismans.row(id).map(|row| row.u16(0x26).into())),
            Source::Armor(id) => (named(&self.armor_names, id)?, self.armor.row(id).map(|row| row.u16(0xa6).into())),
            _ => return None,
        };
        Some((name.into(), icon.unwrap_or(0)))
    }

    /// Damage that no hit explains by itself. Looks go first, because one look is shared by
    /// everything that leaves the same burn.
    fn hurting(&self, known: &Known, c: &mut Catalog) {
        for (id, row) in self.effects.all().filter(|(_, row)| row.f32(0x9c) > 0.0 || row.i32(0xa0) > 0) {
            if STATUSES.contains(&row.u16(0x156)) {
                continue;
            }
            let looks = [0x170, 0x18c, 0x140].map(|at| row.i32(at));
            let burn = || BURNS.iter().find(|(known, ..)| looks.iter().any(|l| known.contains(l))).map(|(known, ..)| Source::Burn(known[0]));
            let status = || STATUSES.into_iter().find(|s| looks.contains(&i32::from(*s))).map(Source::Status);
            let own = || self.effect_source(known, id).filter(|s| !matches!(s, Source::Weapon(_)));
            if let Some(source) = burn().or_else(status).or_else(own) {
                c.effects.insert(id, source);
            }
            // Over before it would hurt a second time.
            let (runs, every) = (row.f32(8), row.f32(12));
            if runs == 0.0 || (runs > 0.0 && runs < every) {
                c.instant.insert(id);
            }
            if runs < 0.0 {
                c.drains.insert(id);
            }
        }
    }

    /// Which item, spell or skill heals once. Gear that heals stays without a name, because it does it all the time.
    fn healing(&self, known: &Known, c: &mut Catalog) {
        let used: HashMap<i32, i32> = self.goods.all().filter(|(id, row)| row.u8(0x3f) == 2 && named(&self.goods_names, *id).is_some()).map(|(id, row)| (row.i32(4), id)).collect();
        for (id, row) in self.effects.all() {
            let heals = row.f32(0x9c) < 0.0 || [0xa0, 0x2f4, 0x2f8].iter().any(|at| row.i32(*at) < 0);
            if heals && !c.regen.contains(&id) {
                let source = used.get(&id).map(|goods| Source::Item(*goods)).or_else(|| self.effect_source(known, id));
                c.effects.extend(source.filter(|s| matches!(s, Source::Item(_) | Source::Spell(_) | Source::Skill(_))).map(|s| (id, s)));
            }
        }
    }

    /// Healing that ticks at least twice: until it's taken off (-1), or for two intervals or more.
    fn regen(&self) -> BTreeSet<i32> {
        let ticks = |row: &Row| row.f32(12) > 0.0 && (row.f32(8) < 0.0 || row.f32(8) >= 2.0 * row.f32(12));
        let heals = |row: &Row| row.f32(0x9c) < 0.0 || row.i32(0xa0) < 0;
        self.effects.all().filter(|(_, row)| heals(row) && ticks(row)).map(|(id, _)| id).collect()
    }

    /// Moves that throw a deflected attack back. The mod's script names the effects that make them.
    fn deflects(&self, folder: &Path) -> Outcome<BTreeSet<i32>> {
        let script = std::fs::read(folder.join("action/script/c0000.hks")).map_err(|e| e.to_string())?;
        let script = String::from_utf8_lossy(&script);
        let effect = |line: &str| line.trim().strip_prefix("DEFLECT_REPEL_")?.split_once('=')?.1.split(',').next()?.trim().parse().ok();
        let fires = |behavior: &i32| self.behaviors.row(*behavior).is_some_and(|b| self.bullets.has(b.i32(12)));
        Ok(script.lines().filter_map(effect).filter_map(|id| Some(self.effects.row(id)?.i32(0x98))).filter(fires).collect())
    }

    /// Projectiles fired by an effect on the player carry no weapon or spell. The effect's note
    /// names what it belongs to, or a skill puts it on. Left out when more than one fits,
    /// because the weapon in hand is a better guess then.
    fn owners(&self, known: &Known, skill_effects: &HashMap<i32, BTreeSet<Source>>) -> HashMap<i32, Source> {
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
            let by_effects = |ids: &BTreeSet<i32>| ids.iter().filter_map(|e| self.effect_source(known, *e)).collect::<BTreeSet<_>>();
            let closest = near.iter().map(by_effects).chain([self.bullet_source(known, bullet).into_iter().collect()]).find(|found| !found.is_empty());
            by_note.entry(behavior).or_default().extend(closest.into_iter().flatten());
            let started = near.iter().flatten().filter_map(|e| skill_effects.get(e)).flatten();
            by_skill.entry(behavior).or_default().extend(started);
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
        for (note, name) in [
            ("Imp (Fork) - Catacombs [Tier 14]", "Imp"), ("New NPC #20: Berserker Mikkaa", "Berserker Mikkaa"), ("[Spirit Summon] Wandering Noble 3", "Wandering Noble"),
            ("Morgott- the Omen King [Boss] - Leyndell", "Morgott, the Omen King"), ("Man-Serpent_1", "Man-Serpent"), ("Man-Fly 1/2", "Man-Fly"), ("Royal Revenant -- unused", "Royal Revenant"), ("Spirit-Caller Snail (Leyndell)", "Spirit-Caller Snail"), ("", ""),
        ] {
            assert_eq!(enemy_name(note), name);
        }
        assert_eq!(untagged("[Spell] Electrocharge [2] - Aura"), "Electrocharge  - Aura");
    }

    #[test]
    fn notes_and_numbers() {
        let notes = Notes::from([("Poison", Source::Status(2)), ("Poison Armament", Source::Spell(7230)), ("Poison Moth Flight", Source::Skill(1)), ("Club", Source::Weapon(1))]);
        assert_eq!(noted(&notes, "[Incantation] Poison Armament (Shatter)"), Some(Source::Spell(7230)));
        assert_eq!(noted(&notes, "Poison (Cycled)"), Some(Source::Status(2)));
        assert_eq!(noted(&notes, "[Weapon] Poison Moth Flight"), Some(Source::Skill(1)));
        assert_eq!((noted(&notes, "Clubhead"), noted(&notes, ""), noted(&notes, "Jab d'été")), (None, None, None));
        assert_eq!([1_460_200, 10_460_200, 21_492_000, 210_492_004, 108_500].map(numbered), [Some(4602), Some(4602), Some(2_004_920), Some(2_004_920), None]);
    }

    #[test]
    fn a_broken_file_costs_names_only() {
        assert_eq!(attempt::<Vec<u8>>("nothing", || panic!("boom")), []);
        assert_eq!(attempt::<Vec<u8>>("nothing", || Err("no file".into())), []);
    }
}
