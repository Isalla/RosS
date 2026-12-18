//! Goldproben des gefuehrten Flows (M3-7b): Reihenfolge, Ablehnungen,
//! Ausfuehrung auf der RAM-Scheibe und das Kontentop, das dabei entsteht.
//! Der Flow ist ein Zustandautomat — jede Antwort auf dem falschen
//! Schritt ist ein benannter Fehler, nie eine stille Neuinterpretation.

use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;
use rossblk::{BlockDevice, BlockError, Guid, LBA_BYTES};
use rossinstall::fluss::{AusfuehrFehler, Fluss, FlussFehler, Schritt};
use rossinstall::nutzer::{Kontentop, KONTO_LBA_ABSTAND};
use rossinstall::{Fehler, ROSS_MINDEST_LBAS, STATE_ANFANG};
use rossmod::identity::Role;
use rossshell::sitzung::Ziel;

extern crate alloc;

const SYSTEM: &[u8] = include_bytes!("../../rossbtrfs/testfixtures/btrfs_gold.img");
const GUID: Guid = Guid(*b"ROSS-fluss-schei");

struct RamScheibe(Vec<u8>);

impl RamScheibe {
    fn leer() -> RamScheibe {
        RamScheibe(vec![0u8; ROSS_MINDEST_LBAS as usize * LBA_BYTES])
    }
}

impl BlockDevice for RamScheibe {
    fn block_size(&self) -> usize {
        LBA_BYTES
    }
    fn block_count(&self) -> u64 {
        (self.0.len() / LBA_BYTES) as u64
    }
    fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
        let a = first_lba as usize * LBA_BYTES;
        if out.is_empty() || a + out.len() > self.0.len() {
            return Err(BlockError::OutOfRange);
        }
        out.copy_from_slice(&self.0[a..a + out.len()]);
        Ok(())
    }
    fn write_blocks(&mut self, first_lba: u64, data: &[u8]) -> Result<(), BlockError> {
        let a = first_lba as usize * LBA_BYTES;
        if data.is_empty() || a + data.len() > self.0.len() {
            return Err(BlockError::OutOfRange);
        }
        self.0[a..a + data.len()].copy_from_slice(data);
        Ok(())
    }
}

fn angebot() -> Vec<rossinstall::fluss::ScheibeInfo> {
    vec![
        rossinstall::fluss::ScheibeInfo {
            lbas: 40_000,
            betrieb: false,
            name: "klein".to_string(),
        },
        rossinstall::fluss::ScheibeInfo {
            lbas: ROSS_MINDEST_LBAS,
            betrieb: false,
            name: "frei".to_string(),
        },
        rossinstall::fluss::ScheibeInfo {
            lbas: 100_000,
            betrieb: true,
            name: "alt-betrieb".to_string(),
        },
    ]
}

/// Scheibe waehlen, Admin setzen — der Unterbau fast aller Proben.
fn bis_admin(fluss: &mut Fluss) {
    fluss.biete_scheiben(angebot()).expect("angebot");
    fluss.waehle_scheibe(1, false).expect("freie scheibe");
    fluss
        .setze_admin("anna", "sicher-geheim-1", "sicher-geheim-1")
        .expect("admin");
}

#[test]
fn flow_schreitet_in_fester_reihenfolge() {
    let mut fluss = Fluss::neu();
    assert_eq!(fluss.schritt(), Schritt::Scheibe);
    // Eine spaete Antwort vorne ist ein Fehler, keine Interpretation.
    assert_eq!(
        fluss.setze_admin("anna", "sicher-geheim-1", "sicher-geheim-1"),
        Err(FlussFehler::FalscherSchritt(Schritt::Scheibe))
    );
    assert_eq!(
        fluss.setze_ziel(Ziel::Desktop),
        Err(FlussFehler::FalscherSchritt(Schritt::Scheibe))
    );
    fluss.biete_scheiben(angebot()).expect("angebot");
    assert_eq!(
        fluss.setze_zeitland("Europe/Berlin", "DE"),
        Err(FlussFehler::FalscherSchritt(Schritt::Scheibe))
    );
    bis_admin(&mut fluss);
    assert_eq!(fluss.schritt(), Schritt::Weitere);
    fluss
        .weiterer_nutzer("bob", Role::Standard, "anderes-geheim")
        .expect("bob");
    fluss.weitere_fertig().expect("liste zu");
    assert_eq!(fluss.schritt(), Schritt::ZeitLand);
    fluss
        .setze_zeitland("Europe/Berlin", "DE")
        .expect("zeit/land");
    assert_eq!(fluss.schritt(), Schritt::Ziel);
    fluss.setze_ziel(Ziel::Headless).expect("ziel");
    assert!(fluss.ist_fertig());
}

#[test]
fn scheibenwahl_prueft_groesse_und_freiheit() {
    let mut fluss = Fluss::neu();
    // Ohne Angebot gibt es nichts zu waehlen.
    assert_eq!(fluss.waehle_scheibe(0, true), Err(FlussFehler::KeinAngebot));
    fluss.biete_scheiben(angebot()).expect("angebot");
    assert_eq!(
        fluss.waehle_scheibe(0, false),
        Err(FlussFehler::ScheibeUngeeignet),
        "40 000 LBAs tragen das Layout nicht"
    );
    assert_eq!(
        fluss.waehle_scheibe(2, false),
        Err(FlussFehler::ScheibeUnfrei),
        "Betriebsplatte nur mit Bestaetigung"
    );
    fluss.waehle_scheibe(2, true).expect("bestaetigt frei");
    assert_eq!(fluss.schritt(), Schritt::Admin);
    assert_eq!(
        fluss.waehle_scheibe(1, false),
        Err(FlussFehler::FalscherSchritt(Schritt::Admin)),
        "nach der Wahl ist die Wahl entschieden"
    );
}

#[test]
fn kennwort_und_namen_haben_harte_schwellen() {
    let mut fluss = Fluss::neu();
    fluss.biete_scheiben(angebot()).expect("angebot");
    fluss.waehle_scheibe(1, false).expect("scheibe");
    // Zu kurz, identisch mit dem Namen, Wiederholung daneben.
    assert_eq!(
        fluss.setze_admin("anna", "kurz", "kurz"),
        Err(FlussFehler::KennwortSchwach)
    );
    assert_eq!(
        fluss.setze_admin("anna", "anna", "anna"),
        Err(FlussFehler::KennwortSchwach)
    );
    assert_eq!(
        fluss.setze_admin("anna", "in-annas-namen", "in-annas-namen"),
        Err(FlussFehler::KennwortSchwach),
        "der Name im Passwort zaehlt nicht als Geheimnis"
    );
    assert_eq!(
        fluss.setze_admin("anna", "sicher-geheim-1", "vertippt-1234"),
        Err(FlussFehler::KennwortSchwach)
    );
    // Name: Grossbuchstabe und Leerzeichen sind verboten.
    assert_eq!(
        fluss.setze_admin("Anna", "sicher-geheim-1", "sicher-geheim-1"),
        Err(FlussFehler::NameUngueltig)
    );
    assert_eq!(
        fluss.setze_admin("anna m", "sicher-geheim-1", "sicher-geheim-1"),
        Err(FlussFehler::NameUngueltig)
    );
    // Nach jedem Fehlversuch bleibt der Schritt offen — kein Schrittverlust.
    assert_eq!(fluss.schritt(), Schritt::Admin);
    fluss
        .setze_admin("anna", "sicher-geheim-1", "sicher-geheim-1")
        .expect("nach korrekter antwort geht es weiter");
    // Doppelname in der Liste weiterer Nutzer.
    assert_eq!(
        fluss.weiterer_nutzer("anna", Role::Standard, "anderes-geheim"),
        Err(FlussFehler::NameDoppelt)
    );
    fluss
        .weiterer_nutzer("bob", Role::Standard, "anderes-geheim")
        .expect("bob");
    assert_eq!(
        fluss.weiterer_nutzer("bob", Role::Admin, "noch-eins-1"),
        Err(FlussFehler::NameDoppelt)
    );
}

#[test]
fn zeit_und_land_kennen_nur_die_form() {
    let mut fluss = Fluss::neu();
    bis_admin(&mut fluss);
    fluss.weitere_fertig().expect("keine weiteren");
    assert_eq!(
        fluss.setze_zeitland("", "DE"),
        Err(FlussFehler::ZeitzoneUngueltig)
    );
    assert_eq!(
        fluss.setze_zeitland("Europe Berlin", "DE"),
        Err(FlussFehler::ZeitzoneUngueltig),
        "Leerzeichen gehoeren nicht in eine Zone"
    );
    assert_eq!(
        fluss.setze_zeitland("Europe/Berlin", "de"),
        Err(FlussFehler::LandUngueltig)
    );
    assert_eq!(
        fluss.setze_zeitland("Europe/Berlin", "DEU"),
        Err(FlussFehler::LandUngueltig)
    );
    fluss.setze_zeitland("Europe/Berlin", "DE").expect("gut");
}

#[test]
fn ausfuehren_legt_layout_und_kontentop_an() {
    let mut scheibe = RamScheibe::leer();
    let mut fluss = Fluss::neu();
    // Vor der Fertigstellung fuehrt nichts aus.
    assert_eq!(
        fluss.ausfuehren(&mut scheibe, GUID, SYSTEM, None, b"bootzeit"),
        Err(AusfuehrFehler::NichtFertig(Schritt::Scheibe))
    );
    bis_admin(&mut fluss);
    fluss
        .weiterer_nutzer("bob", Role::Standard, "anderes-geheim")
        .expect("bob");
    fluss
        .weiterer_nutzer("cla", Role::Admin, "drittes-geheim")
        .expect("cla");
    fluss.weitere_fertig().expect("liste zu");
    fluss
        .setze_zeitland("Europe/Berlin", "DE")
        .expect("zeit/land");
    fluss.setze_ziel(Ziel::Desktop).expect("ziel");
    let lauf = fluss
        .ausfuehren(&mut scheibe, GUID, SYSTEM, None, b"bootzeit-1234")
        .expect("ausgefuehrt");
    assert_eq!(lauf.kontos, 3);
    assert_eq!(lauf.scheibe, 1);
    assert_eq!(lauf.zeitzone, "Europe/Berlin");
    assert_eq!(lauf.land, "DE");
    assert_eq!(lauf.ziel, Ziel::Desktop);
    assert_eq!(lauf.bericht.system_b, SYSTEM.len());

    // Das Kontentop liegt auf der State-Partition und kennt alle drei.
    let top = Kontentop::lies(&scheibe, STATE_ANFANG + KONTO_LBA_ABSTAND)
        .expect("lesbar")
        .expect("angelegt");
    assert_eq!(top.anzahl(), 3);
    assert_eq!(
        top.pruefe(b"sicher-geheim-1"),
        Some((0, Role::Admin)),
        "anna ist admin"
    );
    assert_eq!(
        top.pruefe(b"anderes-geheim"),
        Some((1, Role::Standard)),
        "bob ist standard"
    );
    assert_eq!(
        top.pruefe(b"drittes-geheim"),
        Some((2, Role::Admin)),
        "cla ist admin"
    );
    assert_eq!(top.pruefe(b"sicher-geheim-2"), None);

    // Klartexte sind weg — der Flow trägt sie nicht mehr durch die Gegend.
    assert!(!format!("{fluss:?}").contains("sicher-geheim-1"));
    assert!(!format!("{fluss:?}").contains("anderes-geheim"));

    // Ein Flow fuehrt genau einmal aus.
    assert_eq!(
        fluss.ausfuehren(&mut scheibe, GUID, SYSTEM, None, b"bootzeit-1234"),
        Err(AusfuehrFehler::Ausgefuehrt)
    );
}

#[test]
fn ausfuehren_gibt_scheibenfehler_weiter() {
    // Read-only-Scheibe: die Installation scheitert, der Flow benennt es.
    struct NurLesen(Vec<u8>);
    impl BlockDevice for NurLesen {
        fn block_size(&self) -> usize {
            LBA_BYTES
        }
        fn block_count(&self) -> u64 {
            (self.0.len() / LBA_BYTES) as u64
        }
        fn read_blocks(&self, first_lba: u64, out: &mut [u8]) -> Result<(), BlockError> {
            let a = first_lba as usize * LBA_BYTES;
            if a + out.len() > self.0.len() {
                return Err(BlockError::OutOfRange);
            }
            out.copy_from_slice(&self.0[a..a + out.len()]);
            Ok(())
        }
    }
    let mut lestnur = NurLesen(vec![0u8; ROSS_MINDEST_LBAS as usize * LBA_BYTES]);
    let mut fluss = Fluss::neu();
    bis_admin(&mut fluss);
    fluss.weitere_fertig().expect("zu");
    fluss.setze_zeitland("UTC", "DE").expect("zeit/land");
    fluss.setze_ziel(Ziel::Headless).expect("ziel");
    let e = fluss
        .ausfuehren(&mut lestnur, GUID, SYSTEM, None, b"x")
        .expect_err("read-only wirft");
    assert!(
        matches!(e, AusfuehrFehler::Installation(Fehler::Scheibe(_))),
        "{e:?}"
    );
    // Nach dem Fehlschlag fuehrt der Flow nicht nochmals aus — der
    // Kernel muss bewusst neu ansetzen, nicht blind wiederholen.
    assert_eq!(
        fluss.ausfuehren(&mut lestnur, GUID, SYSTEM, None, b"x"),
        Err(AusfuehrFehler::Ausgefuehrt),
        "auch der Fehlerfall verbraucht den Flow"
    );
}

#[test]
fn salze_sind_pro_konto_verschieden_und_nachpruefbar() {
    // Gleiche Passwoerter, verschiedene Konten -> verschiedene Salze,
    // also verschiedene Hashes; beide treffen trotzdem ihre Pruefung.
    let mut scheibe = RamScheibe::leer();
    let mut fluss = Fluss::neu();
    bis_admin(&mut fluss);
    fluss
        .weiterer_nutzer("bert", Role::Standard, "sicher-geheim-1")
        .expect("bert");
    fluss.weitere_fertig().expect("zu");
    fluss.setze_zeitland("UTC", "DE").expect("zeit/land");
    fluss.setze_ziel(Ziel::Desktop).expect("ziel");
    fluss
        .ausfuehren(&mut scheibe, GUID, SYSTEM, None, b"quelle")
        .expect("ausfuehren");
    let top = Kontentop::lies(&scheibe, STATE_ANFANG + KONTO_LBA_ABSTAND)
        .expect("da")
        .expect("angelegt");
    assert_ne!(top.konten()[0].salt, top.konten()[1].salt);
    assert_eq!(
        top.pruefe(b"sicher-geheim-1"),
        Some((0, Role::Admin)),
        "pruefe liefert das erste Konto — Reihenfolge ist dokumentiert"
    );
}

#[test]
fn debug_dem_flow_sieht_man_keine_passwoerter_an() {
    // Schon vor der Ausfuehrung haelt der Flow Klartext — das Debug-Bild
    // darf ihn nicht verraten (Protokolle, Panikmeldungen, Serienspalte).
    let mut fluss = Fluss::neu();
    fluss.biete_scheiben(angebot()).expect("angebot");
    fluss.waehle_scheibe(1, false).expect("scheibe");
    fluss
        .setze_admin("anna", "sicher-geheim-1", "sicher-geheim-1")
        .expect("admin");
    let bild = format!("{fluss:?}");
    assert!(!bild.contains("sicher-geheim-1"), "{bild}");
    assert!(bild.contains("admin"), "die Struktur bleibt lesbar");
    fluss
        .weiterer_nutzer("bob", Role::Standard, "anderes-geheim")
        .expect("bob");
    assert!(!format!("{fluss:?}").contains("anderes-geheim"));
}

#[test]
fn angebot_bleibt_sichtbar_fuer_die_oberflaeche() {
    let mut fluss = Fluss::neu();
    fluss.biete_scheiben(angebot()).expect("angebot");
    let gezeigte: Vec<&str> = fluss.angebot().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(gezeigte, ["klein", "frei", "alt-betrieb"]);
}
