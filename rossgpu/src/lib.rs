//! Ross Gerätebild (M5-1): der Bochs-VBE-Treiber-Kern, no_std.
//!
//! Der Crate kennt kein UEFI, kein PCI und keinen Allocator — er arbeitet
//! auf einer einzigen Naht: Register schreiben (`schreib`) und Register
//! lesen (`lies`), beide 16 Bit gegen die Bochs-Dispi-Felder eines
//! std-VGA-Geräts (QEMU: `secondary-vga`, BAR2 +0x500; EDID ebenda
//! +0x000; QEXT +0x600). Gegen einen QEMU-treuen Spiegel ist der Pfad
//! vollständig host-prüfbar (`tests/vbegold.rs`, `tests/edidgold.rs`).
//!
//! Die Zahlen sind zweifach verifiziert: QEMU-Sourcespiegel
//! `.share/referenz/qemu-vga-spiegel/` (`vga.c` `vbe_fixup_regs`/
//! `vbe_ioport_write_data`, `vga-pci.c` `pci_std_vga_mmio_region_init`,
//! `bochs-vbe.h`, Stand 19.12.2026, Zweig v10.0.0). Kernpunkte:
//!
//! * Der Geräte-Rumpf **klemmt still**: Breite wird auf /8 gerundet,
//!   die virtuelle Breite nie unter die Sichtbreite gehoben, Höhe durch
//!   das Bildwerkerschwinden begrenzt. Ross schreibt darum nur, was er
//!   vorher selbst prüft — und **liest nach jeder Setzung zurück**: was
//!   das Gerät nicht bestätigt, ist ein benannter Fehler, kein Bild.
//! * Der Ansage-Umschalt (ENABLE aus→an) setzt beim Gerät die virtuelle
//!   Breite und beideOffsets auf Null zurück und löscht den sichtbaren
//!   Bereich — die Reihenfolge ist Pflicht: abstellen, Maß setzen,
//!   anschalten, dann erst Verbreitern für Doppel-Puffer.
//! * 32 Bit tief, Byteordnung B/G/R/0 im Linearspeicher — dieselbe
//!   Folge, die Ross' `rossdisplay`-Flächen schon aufs GOP blitt.

#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

/// Register-Indizes der Bochs-Dispi-Felder (QEMU `bochs-vbe.h`).
pub mod kennung {
    pub const ID: u16 = 0x0;
    pub const BREITE: u16 = 0x1;
    pub const HOEHE: u16 = 0x2;
    pub const TIEFE: u16 = 0x3;
    pub const ANSAGE: u16 = 0x4;
    pub const BANK: u16 = 0x5;
    pub const WEITE: u16 = 0x6;
    pub const VIRT_HOEHE: u16 = 0x7;
    pub const X_ABSEITS: u16 = 0x8;
    pub const Y_ABSEITS: u16 = 0x9;
    /// Speichergröße in 64-KiB-Einheiten (nur lesbar, Feld 0xa).
    pub const GROESSE_64K: u16 = 0xa;
}

/// Ansage-Bits (QEMU `bochs-vbe.h`).
pub const AN_AUS: u16 = 0x00;
pub const AN: u16 = 0x01;
/// Lineares Adressfenster einschalten — Ross' einziger Bildweg.
pub const LFB: u16 = 0x40;
/// Den Gerätespeicher beim Anschalten nicht löschen (Ross malt ohnehin
/// den ganzen Rahmen — das Löschen wäre ein zweiter, überflüssiger Strich).
pub const NICHT_LOESCHEN: u16 = 0x80;

/// Versions-Marke, die das Gerät zurückliest (VBE 1.5).
pub const ID_MARKE: u16 = 0xB0C5;

/// Grenzen des Geräts (QEMU `bochs-vbe.h`).
pub const BREITE_MAX: u16 = 16000;
pub const HOEHE_MAX: u16 = 12000;

/// PCI-Kennung des QEMU-Bildwerks (`vga-pci.c`): 1234:1111.
pub const PCI_ANBIETER: u16 = 0x1234;
pub const PCI_BILDWERK: u16 = 0x1111;

/// BAR2-Nahtpunkte des MMIO-Fensters (`vga-pci.c`, 4 KiB groß).
pub const NAHT_BOCHS: usize = 0x500;
pub const NAHT_QEXT: usize = 0x600;
pub const NAHT_EDID: usize = 0x000;
/// QEXT-Prüfwort für Little-Endian im Linearspeicher.
pub const QEXT_KLEIN: u32 = 0x1e1e_1e1e;

/// Die einzige Naht des Treibers: 16-Bit-Registerfelder eines
/// Bochs-VBE-Geräts schreiben und lesen. Wie bei `rossnet` kennt der
/// Kern kein PCI und kein UEFI — der Andocker (Kernel) erfüllt diese
/// zwei Wege gegen BAR2, der Rest ist host-prüfbar.
pub trait Naht {
    fn schreib(&mut self, feld: u16, wert: u16);
    fn lies(&mut self, feld: u16) -> u16;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fehler {
    /// Breite nicht durch 8 teilbar oder Null — das Gerät würde still
    /// runden, Ross nicht.
    BreiteUngerade,
    /// Maß jenseits des Gerätebereichs (16000/12000).
    MassUeberDemGerat,
    /// Der Bildwerfer reicht nicht für den Rahmen (Doppel-Puffer eingerechnet).
    BildwerferZuKlein {
        /** benötigte Byte */
        braucht: usize,
    },
    /// Nachlesen nach der Setzung: das Gerät bestätigt das Maß nicht.
    BestaetigungFehlt,
    /// Byteordnung des Geräts ist nicht little endian — Ross malt nicht
    /// in eine fremde Schreibung.
    FremdeSchrift,
    /// Das Ansage-Feld meldet das Einschalten nicht.
    AnsageStehtNicht,
    /// Der Puffer wurde nicht verhandelt (nur 1 oder 2 stehen zu).
    PufferNichtVerhandelt,
}

/// Ein gerahmtes Bild: Maß, Zeilenlänge im Gerätespeicher und Größe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rahmen {
    pub breite: u16,
    pub hoehe: u16,
    /// Bytes je Zeile im Gerätespeicher (Weite mal 4).
    pub zeilenlaenge: usize,
    /// Bytes eines Rahmens (`hoehe * zeilenlaenge`).
    pub groesse: usize,
    /// Verhandelte Rahmenzahl (1 oder 2) — mehr Puffer als verhandelt
    /// sind kein Wechsel, sondern ein Sprung ins Ungesicherte.
    pub anzahl: u32,
}

impl Rahmen {
    /// Geräte-Schritt: Bytes von Zeilenanfang zu Zeilenanfang im
    /// Linearspeicher — alle verhandelten Rahmen liegen nebeneinander,
    /// darum ist der Schritt die Weite (`anzahl * zeilenlaenge`), nicht
    /// die Rahmenbreite. Wer direkt in den Linearspeicher malt, muss
    /// mit diesem Wert springen, nicht mit `zeilenlaenge`.
    pub fn pitch(&self) -> usize {
        self.zeilenlaenge * self.anzahl as usize
    }

    /// Byte, an dem der n-te Rahmen im Linearspeicher beginnt — die
    /// waagerechte Lage (X-Abseits mal 4). Jenseits der verhandelten
    /// Rahmenzahl: None, nie eine Lage im Ungesicherten.
    pub fn puffer_byte_an(&self, nr: u32) -> Option<usize> {
        if nr >= self.anzahl {
            return None;
        }
        (nr as usize).checked_mul(self.zeilenlaenge)
    }

    /// Die Speicher-Naht: Byte-Position eines Punktes im Linearspeicher.
    /// Alle Grenzen sind geprüft (Rahmenzahl, Breite, Höhe) und die
    /// Rechnung läuft ohne Umlauf — ein `None` ist eine Absage, niemals
    /// ein Schreibzugriff jenseits des verhandelten Bildwerferanteils.
    /// Die Gerätegesamtlänge `anzahl * groesse` liegt durch die Setzung
    /// ohnehin innerhalb des Bildwerfers.
    pub fn zelle_adr(&self, nr: u32, x: u32, y: u32) -> Option<usize> {
        let an = self.puffer_byte_an(nr)?;
        if x >= self.breite as u32 || y >= self.hoehe as u32 {
            return None;
        }
        let ort = an.checked_add((y as usize).checked_mul(self.pitch())?)?;
        ort.checked_add((x as usize).checked_mul(4)?)
    }

    /// Bereichspruefung fuer den n-ten Rahmen: die verhandelte
    /// Gesamtflaeche (`anzahl * groesse`) muss in den Bildwerfer passen;
    /// sonst None. Achtung: der rueckgegebene Byte-Offset
    /// (`nr * groesse`) ist ein Bereichs-Token aus senkrechter
    /// Stapelrechnung und **kein Schreibziel** — Ross legt die Rahmen
    /// waagerecht an, ihre Lage nennt [`puffer_byte_an`](Self::puffer_byte_an).
    /// Kein Aufrufer darf den Wert als Adresse benutzen.
    pub fn puffer_an(&self, nr: u32, bildwerfer: usize) -> Option<usize> {
        let ende = self.groesse.checked_mul(nr as usize + 1)?;
        if ende <= bildwerfer {
            Some(nr as usize * self.groesse)
        } else {
            None
        }
    }
}

/// Prüft ein Maß gegen die Geräte- und Speicherregeln, ohne zu schreiben.
/// `puffer` zählt die Rahmen im Doppel-Puffer-Wechsel (1 oder 2).
pub fn rahmen_pruefen(
    breite: u16,
    hoehe: u16,
    puffer: u32,
    bildwerfer: usize,
) -> Result<Rahmen, Fehler> {
    if breite == 0 || !breite.is_multiple_of(8) {
        return Err(Fehler::BreiteUngerade);
    }
    if hoehe == 0 || breite > BREITE_MAX || hoehe > HOEHE_MAX {
        return Err(Fehler::MassUeberDemGerat);
    }
    if puffer != 1 && puffer != 2 {
        return Err(Fehler::PufferNichtVerhandelt);
    }
    let zeilenlaenge = (breite as usize) * 4;
    let groesse = (hoehe as usize)
        .checked_mul(zeilenlaenge)
        .ok_or(Fehler::BildwerferZuKlein {
            braucht: usize::MAX,
        })?;
    let braucht = puffer as usize * groesse;
    if braucht > bildwerfer {
        return Err(Fehler::BildwerferZuKlein { braucht });
    }
    Ok(Rahmen {
        breite,
        hoehe,
        zeilenlaenge,
        groesse,
        anzahl: puffer,
    })
}

/// Die Setzung: schreibt den Rahmen auf das Gerät (Naht: `schreib`) und
/// liest jede Zahl zurück. Weicht das Gerät ab, ist der Fehler benannt —
/// Ross malt nicht auf einem Maß, das nur er selbst glaubt.
///
/// Reihenfolge (Gerätesitte, QEMU `vbe_ioport_write_data`): abstellen →
/// Maß und Tiefe → anschalten (inkl. LFB) → verbreitern für die
/// Doppel-Puffer (Weite = puffer mal Breite) → Puffer 0 anfahren.
pub fn rahmen_setzen(
    breite: u16,
    hoehe: u16,
    puffer: u32,
    bildwerfer: usize,
    geraet: &mut dyn Naht,
) -> Result<Rahmen, Fehler> {
    let r = rahmen_pruefen(breite, hoehe, puffer, bildwerfer)?;
    // Abstellen: der Umschalt an→an würde sonst Altlasten tragen.
    geraet.schreib(kennung::ANSAGE, AN_AUS);
    geraet.schreib(kennung::BREITE, r.breite);
    geraet.schreib(kennung::HOEHE, r.hoehe);
    geraet.schreib(kennung::TIEFE, 32);
    geraet.schreib(kennung::ANSAGE, AN | LFB | NICHT_LOESCHEN);
    // Verbreitern: erst jetzt, denn die Ansage hatte die Weite genullt.
    let weite = r.breite * puffer as u16;
    if weite <= BREITE_MAX {
        geraet.schreib(kennung::WEITE, weite);
    }
    // Nachlesen — jede Zahl, die das Gerät trägt, muss Ross' Zahl sein.
    if geraet.lies(kennung::BREITE) != r.breite
        || geraet.lies(kennung::HOEHE) != r.hoehe
        || geraet.lies(kennung::TIEFE) != 32
    {
        return Err(Fehler::BestaetigungFehlt);
    }
    if puffer == 2 && geraet.lies(kennung::WEITE) != weite {
        return Err(Fehler::BestaetigungFehlt);
    }
    if geraet.lies(kennung::ANSAGE) & (AN | LFB) != AN | LFB {
        return Err(Fehler::AnsageStehtNicht);
    }
    Ok(r)
}

/// Fährt den sichtbaren Bereich auf den n-ten Rahmen. Ross wechselt
/// **waagerecht** (Gerätesitte bei verdoppelter Weite): die Puffer
/// liegen nebeneinander, das X-Abseits springt um eine Rahmenbreite,
/// das Y-Abseits bleibt Null.
pub fn puffer_anfahren(
    r: &Rahmen,
    nr: u32,
    bildwerfer: usize,
    geraet: &mut dyn Naht,
) -> Result<(), Fehler> {
    if r.puffer_an(nr, bildwerfer).is_none() {
        return Err(Fehler::BildwerferZuKlein { braucht: 0 });
    }
    if nr >= r.anzahl {
        return Err(Fehler::PufferNichtVerhandelt);
    }
    let x = nr as usize * r.breite as usize;
    if x > u16::MAX as usize {
        return Err(Fehler::MassUeberDemGerat);
    }
    geraet.schreib(kennung::X_ABSEITS, x as u16);
    geraet.schreib(kennung::Y_ABSEITS, 0);
    if geraet.lies(kennung::X_ABSEITS) != x as u16 || geraet.lies(kennung::Y_ABSEITS) != 0 {
        return Err(Fehler::BestaetigungFehlt);
    }
    Ok(())
}

/// Das Bytebild eines Punktes in Linarspeicher-Schreibung (B/G/R/0).
pub fn pixel_bytes(b: u8, g: u8, r: u8) -> [u8; 4] {
    [b, g, r, 0]
}

pub mod edid;
