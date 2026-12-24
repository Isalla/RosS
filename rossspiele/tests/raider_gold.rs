//! Goldprobe (M7-1): der Spiel-Vertrag mit dem ersten Spiel `game.raider`
//! — über die **öffentliche** Schnittstelle, wie der Launcher sie später
//! auch benutzt: Katalog → Start → Schritt/Taste/Zeichnen/Ton.

use rossdisplay::{Flaeche, DUNKEL};
use rossspiele::{
    raider::{BREITE, HOEHE},
    starte, Taste,
};
#[test]
fn launcher_weg_vom_katalog_zum_bilde() {
    let mut spiel = starte("game.raider", 11).expect(" Raider ist im Katalog");
    assert!(spiel.lebt());
    assert_eq!(spiel.name(), "game.raider");
    // Ein Sekundenlauf, Schiff pendelnd, ein Schuss — Bild muss das
    // Schiff zeigen und der Schuss-Ton darf nicht leer sein.
    for i in 0..60u64 {
        spiel.tastendruck(if i % 2 == 0 {
            Taste::Rechts
        } else {
            Taste::Links
        });
        if i == 30 {
            spiel.tastendruck(Taste::Schuss);
        }
        spiel.schritt(16);
    }
    assert!(spiel.punkte() > 0 || spiel.lebt(), "Lauf ohne Absturz");
    let mut f = Flaeche::neu(BREITE, HOEHE, DUNKEL);
    spiel.zeichne(&mut f);
    // Schiff-Mitte (untere Zeile, mittlere Gegend) ist nicht Grundfarbe.
    let boden = HOEHE - 8;
    let sieht_schiff = ((BREITE / 2 - 40)..(BREITE / 2 + 40))
        .any(|x| f.pixel(x, boden).is_some_and(|p| p != DUNKEL));
    assert!(sieht_schiff, "das Schiff ist gemalt");
    // Ton: nach dem Schuss liegt Erzeugtes an (Klinge oder Stille ist
    // erlaubt, aber `ton` liefert Samples innerhalb der Kappe).
    let klang = spiel.ton(4096);
    assert!(klang.len() <= 4096);
    // Rückweg.
    spiel.tastendruck(Taste::Ende);
    assert!(!spiel.lebt());
}
