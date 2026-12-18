//! Ross Recovery (M3-8, §9): das Werkzeug des Rescue-Mini-Builds.
//!
//! Der Rettungsstand ist ein **Zustand** (A/B-Slot, §8) — Rescue ist das
//! **Werkzeug**, das ihn wiederherstellt, wenn der Boot es selbst nicht
//! mehr schafft. Alles hier ist reine `no_std`-Logik auf dem
//! `rossblk::BlockDevice`-Trait, damit der Host sie prueft und der
//! Mini-Build sie dockt: Bestand aufnehmen, Rollback auf den guten Slot,
//! Modulsperrliste (§9: defektes Modul deaktivieren), Diagnose-Bericht
//! und signierte Paketpruefung (`paket`).
//!
//! Die State-Partition traegt drei Saetze fester LBA-A Staende:
//! LBA 0 Boot-Zustand (`rossblk::zustand`), LBA 1 Kontentop
//! (`rossinstall::nutzer`), LBA 2 Modulsperrliste (`sperren`).
//! Der Kernel liest dieselben Adressen — es gibt genau eine Wahrheit.
//!
//! Grundregel des Werkzeugs: **pruefen, dann schreiben, dann
//! zuruecklesen.** Jeder Fehler benennt die Stufe; ein Rollback gilt erst
//! mit der Ruecklesung, und die Anti-Rollback-Boden bleiben, was sie sind
//! — ein Rescue, der den Boden senkte, waere ein Einbrecher mit Werkzeug.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use rossblk::gpt;
use rossblk::zustand::{Bootzustand, MAX_VERSUCHE};
use rossblk::{plan, BlockDevice, LBA_BYTES};
use rossbtrfs::{Art, Btrfs};
use rossinstall::nutzer::{Kontentop, KONTO_LBA_ABSTAND};
use rossmod::identity::Role;

pub mod paket;
pub mod sperren;

pub use sperren::Sperren;

/// Abstand der Modulsperrliste vom State-Anfang (LBA 2, siehe Doku oben).
pub use sperren::SPERR_LBA_ABSTAND;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum RecoveryFehler {
    /// Blockgroesse nicht 512 — Ross-Scheiben sprechen LBAs.
    Blockgroesse,
    /// Keine GPT — das ist keine Ross-Scheibe (Fremdplatte oder leer).
    KeineGpt,
    /// GPT ohne Ross-Plan (Wurzel A fehlt oder Rollen streiten).
    KeinPlan,
    /// Die State-Rolle fehlt — ohne Zustand kein Boot, kein Rollback.
    KeinState,
    /// LBA-Rechnung ueber dem Ende — korrupte Partitionsgrenzen.
    Grenze,
    /// Das Geraet meldete Hardware-/Medienfehler.
    Io,
}

/// Was auf einer Ross-Scheibe gilt — der Aufnahme-Bogen des Rescue-Baus.
/// Unlesbares ist nicht „leer", sondern benennt den Schaden: `konten`
/// und `sperren` tragen `Some(...)` nur nach gelungener strenger Pruefung.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Bestand {
    pub root_a_erste_lba: u64,
    pub root_b_erste_lba: u64,
    pub state_erste_lba: u64,
    /// Der Boot-Zustand — `None` auf einer nie beschriebenen State-LBA.
    pub zustand: Option<Bootzustand>,
    /// Zahl der Konten im Kontentop; `None` = keins oder unlesbar.
    pub konten: Option<usize>,
    /// Der Grund, warum `konten`/`sperren` keins sind (fur den Bericht).
    pub konten_schaden: Option<String>,
    /// Die Modulsperrliste; `None` = keine (LBA null) oder unlesbar.
    pub sperren: Option<Vec<String>>,
    pub sperren_schaden: Option<String>,
}

/// Die Rollen-Kanten einer Scheibe: Plan + Boot-Zustand + Konten + Sperren.
pub fn bestand(dev: &dyn BlockDevice) -> Result<Bestand, RecoveryFehler> {
    if dev.block_size() != LBA_BYTES {
        return Err(RecoveryFehler::Blockgroesse);
    }
    let tabelle = gpt::parse(dev).map_err(|_| RecoveryFehler::KeineGpt)?;
    let layout = plan::resolve(&tabelle).map_err(|_| RecoveryFehler::KeinPlan)?;
    let state = layout.state.ok_or(RecoveryFehler::KeinState)?;
    let zustand = Bootzustand::lies(dev, state.first_lba);
    let lba = |abstand: u64| {
        state
            .first_lba
            .checked_add(abstand)
            .ok_or(RecoveryFehler::Grenze)
    };
    let (konten, konten_schaden) = match Kontentop::lies(dev, lba(KONTO_LBA_ABSTAND)?) {
        Ok(Some(top)) => (Some(top.anzahl()), None),
        Ok(None) => (None, None),
        Err(f) => (None, Some(alloc::format!("{f:?}"))),
    };
    let (sperren, sperren_schaden) = match Sperren::lies(dev, lba(SPERR_LBA_ABSTAND)?) {
        Ok(Some(liste)) => (Some(liste.namen().to_vec()), None),
        Ok(None) => (None, None),
        Err(f) => (None, Some(alloc::format!("{f:?}"))),
    };
    Ok(Bestand {
        root_a_erste_lba: layout.root_a.first_lba,
        root_b_erste_lba: layout.root_b.first_lba,
        state_erste_lba: state.first_lba,
        zustand,
        konten,
        konten_schaden,
        sperren,
        sperren_schaden,
    })
}

/// Eine Wurzel des Systems (read-only, §9): Inventar des Wurzelverzeich-
/// nisses mit Art und Groesse je Eintrag. Ein Slot ohne Dateisystem ist
/// fur den Rescue-Bericht eine Zeile — kein Abbruch des ganzen Bogens.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Inventur {
    pub eintrage: Vec<String>,
    pub dateien: usize,
    pub ordner: usize,
}

/// Das Inventar einer Slot-Wurzel; `Err` nur, wenn kein Dateisystem
/// montierbar ist (dann sagt der Bericht, welcher Slot blind bleibt).
pub fn inventur(dev: &dyn BlockDevice, wurzel_lba: u64) -> Result<Inventur, RecoveryFehler> {
    let fs = Btrfs::oeffnen(dev, wurzel_lba).map_err(|_| RecoveryFehler::KeinPlan)?;
    let liste = fs.liste("/").map_err(|_| RecoveryFehler::Io)?;
    let mut eintrage = Vec::new();
    let mut dateien = 0;
    let mut ordner = 0;
    for e in liste {
        let name = String::from_utf8_lossy(&e.name).into_owned();
        match e.art {
            Art::Verzeichnis => ordner += 1,
            _ => dateien += 1,
        }
        eintrage.push(alloc::format!("{} ({} B, {:?})", name, e.groesse, e.art));
    }
    Ok(Inventur {
        eintrage,
        dateien,
        ordner,
    })
}

/// Der Rollback auf den Rettungsstand (§9): der Ziel-Slot bootet wieder
/// und gilt als gut, angehaengte Versuche sind vorbei. Die Anti-Rollback-
/// Boeden bleiben unveraendert — ein Rescue senkt keine Boden, sonst
/// kaeme jedes zurueckgezogene Paket wieder ins Haus.
///
/// Der geschriebene Zustand gilt erst mit der Ruecklesung
/// (`Bootzustand::schreibe` bestaetigt selbst).
pub fn rollback(
    dev: &mut dyn BlockDevice,
    state_erste_lba: u64,
    ziel: rosslib::Slot,
) -> Result<Bootzustand, RecoveryFehler> {
    if dev.block_size() != LBA_BYTES {
        return Err(RecoveryFehler::Blockgroesse);
    }
    let alt = Bootzustand::lies(dev, state_erste_lba).unwrap_or_else(Bootzustand::anfang);
    let neu = Bootzustand {
        aktiv: ziel,
        gut: ziel,
        versuche: 0,
        boden_nonce: alt.boden_nonce,
        anhaenge_nonce: alt.anhaenge_nonce,
        generation: alt.generation.saturating_add(1),
    };
    neu.schreibe(dev, state_erste_lba)
        .map_err(|_| RecoveryFehler::Io)?;
    Ok(neu)
}

/// Der Diagnose-Bericht des Rescue-Baus (§9: „Systemdiagnose"): eine
/// textfeste Aufnahme des Zustands, wie er ist — auch wenn Teile
/// unlesbar sind. Der Mini-Build druckt, was hier steht; die Logik des
/// Wartens liegt nicht im Wort.
pub fn bericht(b: &Bestand) -> String {
    let mut t = String::from("Ross Rescue — Bestand\n");
    match b.zustand {
        Some(z) => {
            let slot = |s: rosslib::Slot| match s {
                rosslib::Slot::A => 'A',
                rosslib::Slot::B => 'B',
            };
            t.push_str(&alloc::format!(
                "Boot: aktiv {}, gut {}, Versuche {}/{}, Boden {}, anhaengig {} (Gen {})\n",
                slot(z.aktiv),
                slot(z.gut),
                z.versuche,
                MAX_VERSUCHE,
                z.boden_nonce,
                z.anhaenge_nonce,
                z.generation,
            ));
        }
        None => t.push_str("Boot: kein Zustand gelesen — nie beschrieben?\n"),
    }
    t.push_str(&alloc::format!(
        "Slots: Root A ab LBA {}, Root B ab LBA {}, State ab LBA {}\n",
        b.root_a_erste_lba,
        b.root_b_erste_lba,
        b.state_erste_lba
    ));
    match (b.konten, &b.konten_schaden) {
        (Some(n), _) => t.push_str(&alloc::format!("Konten: {n}\n")),
        (None, Some(s)) => t.push_str(&alloc::format!("Konten: unlesbar — {s}\n")),
        (None, None) => t.push_str("Konten: keins (Ersteinrichtung steht aus)\n"),
    }
    match (&b.sperren, &b.sperren_schaden) {
        (Some(liste), _) if !liste.is_empty() => {
            t.push_str(&alloc::format!("Gesperrte Module: {}\n", liste.join(", ")))
        }
        (Some(_), _) => t.push_str("Gesperrte Module: keine\n"),
        (None, Some(s)) => t.push_str(&alloc::format!("Modulliste: unlesbar — {s}\n")),
        (None, None) => t.push_str("Modulliste: keine\n"),
    }
    t
}

/// Kurzfassung fuer Meldungen: Name des Rollen-Traegers je Slot mit
/// Boot-Flagge — der Mini-Build zeigt sie neben dem Inventar.
pub fn rollen_text(b: &Bestand) -> String {
    let Some(z) = b.zustand else {
        return String::from("Slot A/B — kein Zustand");
    };
    let aktiv = match z.aktiv {
        rosslib::Slot::A => b.root_a_erste_lba,
        rosslib::Slot::B => b.root_b_erste_lba,
    };
    alloc::format!(
        "aktiv ab LBA {aktiv}, Rettungsstand {}",
        match z.gut {
            rosslib::Slot::A => "A",
            rosslib::Slot::B => "B",
        }
    )
}

/// Rollen fuer die Kontenliste (Diagnostic-Ansicht des Rescue-Berichts):
/// die Rolle eines Kontos als Wort, ohne die Konten zu veraendern.
pub fn rolle_text(rolle: Role) -> &'static str {
    match rolle {
        Role::Admin => "Admin",
        Role::Standard => "Standard",
    }
}
