//! Reads the installed mod the way the DLL does when the game starts.

use dicc::catalog::{self, names};
use dicc::fight::Source::*;
use dicc::pictures;
use std::path::Path;

#[test]
fn reads_the_installed_mod() {
    let folder = Path::new("C:/Games/Elden Ring/ConvergenceER/mod");
    if !folder.exists() {
        return eprintln!("skipped: mod not installed here");
    }
    let log = std::env::temp_dir().join("dicc-catalog.log");
    let _ = std::fs::remove_file(&log);
    dicc::log::open(&log);
    catalog::load(folder);
    std::thread::sleep(std::time::Duration::from_millis(600));
    let log = std::fs::read_to_string(&log).unwrap();
    println!("{log}");
    assert!(!log.contains("could not read"));
    for (source, name) in [
        (Weapon(177_760_000), "Death's Whisper"), (Weapon(177_760_100), "Blightreaver"), (Weapon(9_270_000), "Hinokami"),
        (Spell(4000), "Glintstone Pebble"), (Item(300), "Fire Pot"), (SpiritAsh(121_000_000), "Black Knife Tiche"), (Burn(9020), "Immolation"), (catalog::UNNAMED_BURN, "Burn"),
    ] {
        let (found, icon) = names().describe(source);
        assert_eq!(found, name);
        let picture = names().picture(icon.expect("has an icon")).unwrap_or_else(|| panic!("{name}'s icon decodes"));
        assert_eq!((picture.width, picture.height, picture.rgba.len()), (96, 96, 96 * 96 * 4));
    }
    assert_eq!(names().describe(Weapon(110_000)).0, "Unarmed", "bare hands have no icon in the game either");
    assert_eq!(names().describe(Weapon(1)), ("Weapon", None), "unknown ids still get a name");
    assert_eq!(names().owner(3120, -1).map(|s| names().describe(s).0), Some("Tyrant's Cataclysm"), "the aura of Dreadscale Odachi's skill");

    // For comparing by hand: everything it knows, and any icon.
    let Ok(out) = std::env::var("DICC_DUMP") else { return };
    let mut text: Vec<String> = names().all().map(|(s, name, icon)| format!("{s:?}\t{icon}\t{}\t{name}", names().has_icon(icon))).collect();
    text.extend(names().all_owners().map(|(b, s)| format!("owner {b}\t{s:?}")));
    text.extend(names().all_bullets().map(|(b, s)| format!("bullet {b}\t{s:?}")));
    text.extend(names().all_effects().map(|(e, s)| format!("effect {e}\t{s:?}")));
    std::fs::write(Path::new(&out).join("catalog.txt"), text.join("\n")).unwrap();
    for id in std::env::var("DICC_ICONS").unwrap_or_default().split(',').filter_map(|i| i.parse().ok()) {
        std::fs::write(Path::new(&out).join(format!("{id}.rgba")), names().picture(id).unwrap().rgba).unwrap();
    }
}

#[test]
fn the_fixed_art_decodes() {
    for key in [pictures::PANEL, pictures::CURSOR, pictures::BAND, pictures::GOLD_LINE, pictures::FLASK, pictures::BLEED, pictures::FROST, pictures::POISON, pictures::ROT, pictures::SLEEP, pictures::MADNESS, pictures::DEATH_BLIGHT, pictures::SHADE] {
        let p = pictures::fixed(key).expect("decodes");
        assert_eq!(p.rgba.len(), (p.width * p.height * 4) as usize);
    }
}
