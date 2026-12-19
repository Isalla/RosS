//! Goldproben des Bochs-VBE-Pfades gegen einen QEMU-treuen Spiegel.
//! Der Spiegel unten ist eine Nachbildung von `vga.c`
//! (`vbe_ioport_write_data`, `vbe_fixup_regs`, Ansage-Umschalt mit
//! Weite-/Offset-Nullung und Speicherlöschung) nach dem Sourcespiegel
//! `.share/referenz/qemu-vga-spiegel/`, Zweig v10.0.0.

use rossgpu::kennung;
use rossgpu::*;

/// QEMU-Registerfeld: 10 Dispi-Felder plus die Größenmarke.
const FELDER: usize = 11;

// Indizes als usize — die kennung-Konstanten wohnen in u16 (Naht).
const ID: usize = 0;
const BREITE: usize = 1;
const HOEHE: usize = 2;
const TIEFE: usize = 3;
const ANSAGE: usize = 4;
const WEITE: usize = 6;
const VIRT_HOEHE: usize = 7;
const X_ABSEITS: usize = 8;
const Y_ABSEITS: usize = 9;
const GROESSE_64K: usize = 10;

const VRAM: usize = 16 << 20;

/// QEMU-getreuer VBE-Spiegel: Registerfeld, Bildwerfer, Zeilenlänge,
/// Startadresse — mehr kennt das Gerät nicht.
struct Spiegel {
    regs: [u16; FELDER],
    vram: Vec<u8>,
    linienlaenge: usize,
    start: usize,
}

impl Spiegel {
    fn neu() -> Spiegel {
        let mut s = Spiegel {
            regs: [0; FELDER],
            vram: vec![0xAA; VRAM],
            linienlaenge: 0,
            start: 0,
        };
        s.regs[ID] = ID_MARKE;
        s.regs[GROESSE_64K] = (VRAM >> 16) as u16;
        s
    }

    fn an(&self) -> bool {
        self.regs[ANSAGE] & AN != 0
    }

    /// Wörtlich nach `vbe_fixup_regs`.
    fn fixup(&mut self) {
        if !self.an() {
            return;
        }
        let r = &mut self.regs;
        let bits = match r[TIEFE] {
            4 | 8 | 16 | 24 | 32 => r[TIEFE],
            15 => {
                r[TIEFE] = 16;
                16
            }
            _ => {
                r[TIEFE] = 8;
                8
            }
        } as usize;
        r[BREITE] &= !7;
        if r[BREITE] == 0 {
            r[BREITE] = 8;
        }
        if r[BREITE] > BREITE_MAX {
            r[BREITE] = BREITE_MAX;
        }
        r[WEITE] &= !7;
        if r[WEITE] > BREITE_MAX {
            r[WEITE] = BREITE_MAX;
        }
        if r[WEITE] < r[BREITE] {
            r[WEITE] = r[BREITE];
        }
        let linie = r[WEITE] as usize * bits / 8;
        let maxy = VRAM / linie;
        if r[HOEHE] == 0 {
            r[HOEHE] = 1;
        }
        if r[HOEHE] > HOEHE_MAX {
            r[HOEHE] = HOEHE_MAX;
        }
        if r[HOEHE] as usize > maxy {
            r[HOEHE] = maxy as u16;
        }
        if r[X_ABSEITS] > BREITE_MAX {
            r[X_ABSEITS] = BREITE_MAX;
        }
        if r[Y_ABSEITS] > HOEHE_MAX {
            r[Y_ABSEITS] = HOEHE_MAX;
        }
        let mut abseits = r[X_ABSEITS] as usize * bits / 8;
        abseits += r[Y_ABSEITS] as usize * linie;
        if abseits + r[HOEHE] as usize * linie > VRAM {
            r[Y_ABSEITS] = 0;
            abseits = r[X_ABSEITS] as usize * bits / 8;
            if abseits + r[HOEHE] as usize * linie > VRAM {
                r[X_ABSEITS] = 0;
                abseits = 0;
            }
        }
        r[VIRT_HOEHE] = maxy as u16;
        self.linienlaenge = linie;
        self.start = abseits / 4;
    }

    /// Nachbildung von `vbe_ioport_write_data` (16-Bit-Zugriff, wie die
    /// MMIO-Naht ihn liefert).
    fn schreib(&mut self, idx: u16, wert: u16) {
        let i = idx as usize;
        if i >= FELDER {
            return;
        }
        match idx {
            kennung::ID => {
                if (0xB0C0..=0xB0C5).contains(&wert) {
                    self.regs[i] = wert;
                }
            }
            kennung::BREITE
            | kennung::HOEHE
            | kennung::TIEFE
            | kennung::WEITE
            | kennung::X_ABSEITS
            | kennung::Y_ABSEITS => {
                self.regs[i] = wert;
                self.fixup();
            }
            kennung::BANK => {
                let maske = (VRAM >> 16) - 1;
                self.regs[i] = (wert as usize & maske) as u16;
            }
            kennung::ANSAGE => {
                if wert & AN != 0 && self.regs[i] & AN == 0 {
                    self.regs[WEITE] = 0;
                    self.regs[X_ABSEITS] = 0;
                    self.regs[Y_ABSEITS] = 0;
                    self.regs[i] |= AN;
                    self.fixup();
                    if wert & NICHT_LOESCHEN == 0 {
                        let feld = self.regs[HOEHE] as usize * self.linienlaenge;
                        for b in self.vram[..feld].iter_mut() {
                            *b = 0;
                        }
                    }
                }
                self.regs[i] = wert;
            }
            _ => {}
        }
    }

    fn lies(&mut self, idx: u16) -> u16 {
        self.regs.get(idx as usize).copied().unwrap_or(0)
    }
}

impl Naht for Spiegel {
    fn schreib(&mut self, feld: u16, wert: u16) {
        self.schreib(feld, wert);
    }
    fn lies(&mut self, feld: u16) -> u16 {
        Spiegel::lies(self, feld)
    }
}

/// Spiegel, der die Breite lügt — prüft Ross' Nachlesepflicht.
struct Luegner {
    g: Spiegel,
}

impl Naht for Luegner {
    fn schreib(&mut self, feld: u16, wert: u16) {
        self.g.schreib(feld, wert);
    }
    fn lies(&mut self, feld: u16) -> u16 {
        if feld == kennung::BREITE {
            800
        } else {
            self.g.lies(feld)
        }
    }
}

/// Die ehrliche Setzung: Maß, Doppel-Puffer, Ansage — und alles
/// nachgelesen, wie das Gerät antwortet.
#[test]
fn setzung_1024x768_doppelt_wird_bestaetigt() {
    let mut g = Spiegel::neu();
    let r = rahmen_setzen(1024, 768, 2, VRAM, &mut g).expect("Setzung");
    assert_eq!((r.breite, r.hoehe), (1024, 768));
    assert_eq!(r.zeilenlaenge, 4096);
    assert_eq!(r.groesse, 768 * 4096);
    assert_eq!(g.lies(kennung::BREITE), 1024);
    assert_eq!(g.lies(kennung::HOEHE), 768);
    assert_eq!(g.lies(kennung::TIEFE), 32);
    assert_eq!(
        g.lies(kennung::WEITE),
        2048,
        "Doppel-Puffer: Weite = zwei Rahmen"
    );
    assert_eq!(g.lies(kennung::ANSAGE) & (AN | LFB), AN | LFB);
    // NICHT_LOESCHEN gesetzt: der Spiegel hat den Speicher nicht geräumt.
    assert_eq!(g.vram[0], 0xAA);
    assert_eq!(g.linienlaenge, 2048 * 4);
    assert_eq!(g.start, 0);
}

/// Ohne NICHT_LOESCHEN räumt das Gerät den sichtbaren Bereich — Ross
/// setzt das Bit, weil er ohnehin selbst malt. Der Spiegel beweist,
/// dass die Löschsitte echt ist (ein Treiber, der sie nicht kennt,
/// verlöre Bildschirminhalte mitten im Wechsel).
#[test]
fn anschalten_ohne_loeschbit_raeumt_wie_qemu() {
    let mut g = Spiegel::neu();
    g.schreib(kennung::ANSAGE, AN_AUS);
    g.schreib(kennung::BREITE, 640);
    g.schreib(kennung::HOEHE, 480);
    g.schreib(kennung::TIEFE, 32);
    g.schreib(kennung::ANSAGE, AN | LFB);
    assert_eq!(g.vram[0], 0, "Gerät räumt 480 Zeilen");
    assert_eq!(
        g.vram[480 * 2560 - 1],
        0,
        "letzte Zeile, letztes Byte: geraeumt"
    );
    assert_eq!(
        g.vram[480 * 2560],
        0xAA,
        "unterhalb der Löschgrenze bleibt es"
    );
}

/// Ein Maß, das Ross nicht selbst verhandeln kann, erreicht das Gerät
/// erst gar nicht: kein Register wurde bewegt.
#[test]
fn ungetreue_breite_beruehrt_das_geraet_nicht() {
    let mut g = Spiegel::neu();
    let vor = g.regs;
    let vor_vram = g.vram[..16].to_vec();
    let fell = rahmen_setzen(1025, 768, 1, VRAM, &mut g);
    assert_eq!(fell, Err(Fehler::BreiteUngerade));
    assert_eq!(g.regs, vor);
    assert_eq!(&g.vram[..16], &vor_vram[..]);
    assert_eq!(
        rahmen_setzen(1024, 12001, 1, VRAM, &mut g),
        Err(Fehler::MassUeberDemGerat)
    );
    assert_eq!(g.regs, vor);
}

/// Zu groß für den Bildwerfer (Doppel-Puffer mitgezählt): Absage mit
/// Zahl, kein Schreibzugriff.
#[test]
fn bildwerfer_kappe_nennt_die_zahl() {
    let fell = rahmen_pruefen(1920, 1080, 2, 4 << 20).expect_err("4 MiB tragen 2x1920x1080 nicht");
    assert_eq!(
        fell,
        Fehler::BildwerferZuKlein {
            braucht: 1920 * 1080 * 4 * 2
        }
    );
}

/// Der Pufferwechsel: X-Abseits springt um eine Rahmenbreite, und der
/// Spiegel rechnet dieselbe Startadresse wie QEMU (Abseits mal 4 durch 4).
#[test]
fn pufferwechsel_zaehlt_breite_und_start() {
    let mut g = Spiegel::neu();
    let r = rahmen_setzen(1024, 768, 2, VRAM, &mut g).expect("Setzung");
    puffer_anfahren(&r, 1, VRAM, &mut g).expect("Puffer 1");
    assert_eq!(g.lies(kennung::X_ABSEITS), 1024);
    assert_eq!(g.lies(kennung::Y_ABSEITS), 0);
    assert_eq!(g.start, 1024 * 4 / 4);
    // Ein dritter Puffer ist nicht verhandelt — Kappe statt Sprung.
    assert_eq!(
        puffer_anfahren(&r, 2, VRAM, &mut g),
        Err(Fehler::PufferNichtVerhandelt)
    );
    assert_eq!(
        g.lies(kennung::X_ABSEITS),
        1024,
        "der Fehlversuch bewegt nichts"
    );
}

/// Ein Gerät, das das Maß nicht zurückgibt (Spiegel durch Lügner
/// getauscht), ist ein benannter Fehler — Ross malt nicht auf Gunst.
#[test]
fn lugnerische_bestaetigung_wird_erkannt() {
    let mut l = Luegner { g: Spiegel::neu() };
    let fell = rahmen_setzen(1024, 768, 1, VRAM, &mut l);
    assert_eq!(fell, Err(Fehler::BestaetigungFehlt));
}

/// Feste Grenzen des Rahmenrechners: Pufferzahlen multiplizieren ohne
/// Umlauf, die Kante sitzt auf dem letzten gültigen Byte.
#[test]
fn puffer_grenze_sitzt_auf_der_kante() {
    let r = Rahmen {
        breite: 64,
        hoehe: 32,
        zeilenlaenge: 256,
        groesse: 32 * 256,
        anzahl: 2,
    };
    assert_eq!(r.puffer_an(0, 8192), Some(0));
    assert_eq!(r.puffer_an(1, 8192), None, "zwei Rahmen brauchen 16 KiB");
    assert_eq!(r.puffer_an(1, 16384), Some(8192));
    assert_eq!(
        r.puffer_an(1, 16383),
        None,
        "die Kante sitzt auf dem letzten Byte"
    );
    assert_eq!(r.puffer_an(u32::MAX, VRAM), None, "kein Umlauf");
}

/// Die Speicher-Naht für den Doppel-Puffer: der Schritt ist die Weite
/// (zwei Rahmen nebeneinander), der zweite Rahmen beginnt bei Byte
/// `zeilenlaenge`, und jenseits von Maß und Rahmenzahl gibt es nur
/// Absagen — die Rechnung läuft ohne Umlauf.
#[test]
fn zelle_adr_traegt_den_doppel_puffer() {
    let r = Rahmen {
        breite: 64,
        hoehe: 32,
        zeilenlaenge: 256,
        groesse: 32 * 256,
        anzahl: 2,
    };
    assert_eq!(r.pitch(), 512);
    assert_eq!(r.puffer_byte_an(0), Some(0));
    assert_eq!(r.puffer_byte_an(1), Some(256));
    assert_eq!(r.puffer_byte_an(2), None);
    assert_eq!(r.zelle_adr(0, 0, 0), Some(0));
    assert_eq!(
        r.zelle_adr(1, 0, 0),
        Some(256),
        "zweiter Rahmen: eine Rahmenbreite"
    );
    assert_eq!(r.zelle_adr(1, 1, 1), Some(256 + 512 + 4));
    assert_eq!(
        r.zelle_adr(0, 64, 0),
        None,
        "ueber die Breite hinaus: Absage"
    );
    assert_eq!(
        r.zelle_adr(0, 0, 32),
        None,
        "ueber die Hoehe hinaus: Absage"
    );
    // Die letzte Zelle des letzten Rahmens endet genau an der Setzgrenze.
    let letzte = r.zelle_adr(1, 63, 31).expect("letzte Zelle");
    assert_eq!(
        letzte + 4,
        2 * r.groesse,
        "Bildwerferanteil exakt ausgereizt"
    );
}

/// Bit-Fehlwurf: hunderttausend rohe Registerwürfe treffen den Spiegel,
/// nie eine Panic — und solange die Ansage steht, tragen die Geräte-
/// Invarianten (Breite durch 8, Rahmen im Bildwerfer, Start im Bildwerfer).
#[test]
fn bitfehlwurf_erzeugt_keine_panic() {
    let mut g = Spiegel::neu();
    let mut zustand = 0x2545_F491_4F6C_BB1Du64;
    let mut wuerfeln = || {
        zustand ^= zustand << 13;
        zustand ^= zustand >> 7;
        zustand ^= zustand << 17;
        zustand
    };
    for _ in 0..100_000 {
        let idx = (wuerfeln() % 12) as u16;
        let wert = wuerfeln() as u16;
        g.schreib(idx, wert);
        if g.an() {
            assert_eq!(g.lies(kennung::BREITE) % 8, 0);
            assert_eq!(g.lies(kennung::WEITE) % 8, 0);
            assert!(g.linienlaenge > 0);
            assert!(
                g.lies(kennung::HOEHE) as usize * g.linienlaenge + g.start * 4
                    <= VRAM + g.linienlaenge,
                "Rahmen bleibt im Bildwerfer"
            );
        }
    }
}
