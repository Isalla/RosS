//! Der Gast-Analysierer: malt den Gast-Blob symbolisch durch, bevor er
//! je in einen Gast-RIP darf.
//!
//! Der Analysierer folgt dem Code von der ersten Adresse an, verfolgt
//! Registerwerte, die aus Sofortwerten und Sprüngen entstehen, und prüft
//! jeden Speicherzugriff gegen die Gebiete, die Ross dem Gast zeigt
//! (Postkasten-Fenster und Bild). Er beantwortet die drei Fragen, die in
//! M6-2 wochenlang nur ein echter Boot beantworten konnte:
//!
//! 1. Stirbt der Gast an einem ungültigen Befehl oder einer
//!    nicht-kanonischen Adresse — und wenn ja, an welcher Stelle?
//! 2. Endet er überhaupt (bei `hlt`), oder irrt er durch den Code?
//! 3. Malt er das Bild lückenlos aus, und wie viele Wörter erreicht er?
//!
//! Adressen laufen in demselben Raum, in dem der Lauf arbeitet: Der Code
//! beginnt bei 0, Fenster und Bild tragen ihre echten GPA. Die Palette am
//! Codeende liegt damit im Code selbst — jeder Lesezugriff dorthin ist
//! erlaubt und wird als Palette-Lesung bemerkt.
//!
//! Alles ohne Heap: genau 32 Ereignisse passen in einen Bericht; was
//! darüber hinausgeht, zählt nur der Überlaufzähler.

use crate::decoder::{self, Befehl, Semantik};

/// Kleine fixed-capacity-Liste ohne Heap und ohne einen Hauch unsafe.
pub mod arrayvec {
    /// Eine Liste mit fester Höchstzahl; zählt auch über die Kapazität.
    #[derive(Clone, Debug)]
    pub struct ArrayVec<T: Copy, const N: usize> {
        fuellen: [Option<T>; N],
        besetzt: usize,
        /// Wie viele insgesamt gedrückt wurden (für Überlaufzähler).
        pub insgesamt: u64,
    }
    impl<T: Copy, const N: usize> ArrayVec<T, N> {
        /// Eine leere Liste.
        pub fn neu() -> Self {
            Self {
                fuellen: [None; N],
                besetzt: 0,
                insgesamt: 0,
            }
        }
        /// Hängt an, solange Platz ist; zählt in jedem Fall hoch.
        pub fn druecke(&mut self, wert: T) {
            self.insgesamt += 1;
            if self.besetzt < N {
                self.fuellen[self.besetzt] = Some(wert);
                self.besetzt += 1;
            }
        }
        /// Die Einträge in Reihenfolge.
        pub fn als_slice(&self) -> impl Iterator<Item = T> + '_ {
            self.fuellen[..self.besetzt].iter().copied().flatten()
        }
    }
}

/// Ein Gebiet, das Ross dem Gast zeigt: Anfangsadresse und Größe in Bytes.
#[derive(Clone, Copy, Debug)]
pub struct Gebiet {
    /// Die Gast-Physikalische Adresse des Anfangs.
    pub anfang: u64,
    /// Größe in Bytes.
    pub groesse: u64,
}

impl Gebiet {
    /// `true`, wenn `adresse` (und das Wort dahinter) ganz im Gebiet liegt.
    pub fn traegt_wort(&self, adresse: u64) -> bool {
        adresse >= self.anfang && adresse.saturating_add(4) <= self.anfang + self.groesse
    }
}

/// Die Gebiete eines Gastes.
#[derive(Clone, Copy, Debug)]
pub struct Gebiete {
    /// Das UC-Fenster (Postkasten und Brotkrumen).
    pub fenster: Gebiet,
    /// Das Bild, in das der Gast malen darf.
    pub bild: Gebiet,
    /// Die eigenen Seiten des Gasts (M6-3): Codes, Ringe, Ton-Puffer —
    /// beschriebbares Gebiet innerhalb des Gast-Blatts. `None` bei Gästen
    /// ohne eigene Daten (der M6-2-Blob braucht keines).
    pub daten: Option<Gebiet>,
    /// Das Geraetefenster (M6-3b, MMIO): die EPT laesst diese Stufe frei,
    /// jeder Zugriff ist ein Ausstieg Grund 48, den Ross dem Gerät
    /// vorlegt. Zuege hierzaehlen als Geraeteverkehr — ohne jede
    /// Speichermulation. `None` bei Gaesten ohne Geraet.
    pub geraet: Option<Gebiet>,
    /// Vorbelegung des Fensters durch Ross: (Abstand im Fenster, Wert).
    /// Der Wirt legt vor dem Einlass Wörter ab (z. B. Schacht 5 mit der
    /// Bild-GPA); nur was hier steht, kann der Gast als Lesung kennen.
    pub vorbelegt: &'static [(u64, u64)],
}

impl Gebiete {
    /// Der Wert eines vorbelegten Fensterworts, falls es ihn gibt.
    fn vorlegewert(&self, adresse: u64) -> Option<u64> {
        if adresse < self.fenster.anfang {
            return None;
        }
        let abstand = adresse - self.fenster.anfang;
        self.vorbelegt
            .iter()
            .find(|(a, _)| *a == abstand)
            .map(|(_, w)| *w)
    }
}

/// Was beim Durchgehen aufgefallen ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ereignis {
    /// Kein gültiger Ross-Befehl an dieser Stelle.
    UngueltigerBefehl {
        /// Adresse im Code (relativ zum Blobanfang).
        ip: u64,
        /// Der Grund.
        grund: &'static str,
    },
    /// Zugriff auf eine Adresse, die kein Speicher sein kann.
    NichtKanonisch {
        /// Adresse im Code.
        ip: u64,
        /// Die Adresse des Zugriffs.
        adresse: u64,
    },
    /// Zugriff außerhalb von Fenster, Bild und Code — das EPT würde
    /// #VE/#EPT werfen oder ins Loch greifen.
    AusserhalbDerGebiete {
        /// Adresse im Code.
        ip: u64,
        /// Die Adresse des Zugriffs.
        adresse: u64,
    },
    /// Zugriff über einen unbekannten Zeiger — nicht vorhersagbar.
    UnbekannterZugriff {
        /// Adresse im Code.
        ip: u64,
    },
    /// Sprungziel außerhalb des Codes.
    SprungAusDemCode {
        /// Adresse im Code.
        ip: u64,
        /// Das errechnete Ziel.
        ziel: u64,
    },
    /// Der Pfad teilt sich unbestimmt (unbekannte Bedingung, indirekter
    /// Sprung) — der Analysierer folgt dem geraden Weg weiter.
    UnbestimmterZweig {
        /// Adresse im Code.
        ip: u64,
    },
    /// Systemereignis: der Gast verlässt sich selbst.
    Systemereignis {
        /// Adresse im Code.
        ip: u64,
        /// Der Name.
        name: &'static str,
    },
    /// `ret` ohne vorangegangenen Ruf — der Gast will zurück, wo keiner
    /// ihn gerufen hat.
    FalscheRueckkehr {
        /// Adresse im Code.
        ip: u64,
    },
    /// Zu viele Schritte — wahrscheinlich eine Endlosschleife.
    SchrittGrenze {
        /// Adresse im Code.
        ip: u64,
    },
    /// Der Code endet ohne `hlt` — der Gast fällt aus dem Blob.
    CodeEndeOhneHalt {
        /// Adresse im Code.
        ip: u64,
    },
    /// Der Gast dreht eine Schleife ohne Zustandsänderung — das ist der
    /// Herzschlag (kein Fehler, aber kein Ende).
    Herzschleife {
        /// Adresse im Code.
        ip: u64,
    },
}

/// Die Obergrenze an Schritten (jeder dekodierte Befehl zählt eins).
/// Der volle Ross-Bild-Blob malt ~330 000 Wörter — mit vier Befehlen pro
/// Wort braucht das unter zwei Millionen Schritten.
pub const SCHRITTE_GRENZE: u64 = 8_000_000;

/// Der Bericht eines Durchgangs.
#[derive(Clone, Debug)]
pub struct Bericht {
    /// Dekodierte und ausgeführte Befehle.
    pub schritte: u64,
    /// Wörter, die der Gast nachweislich ins Bild schrieb.
    pub gemalte_woerter: u64,
    /// Wörter, die ins Fenster (Postkasten/Brotkrumen) geschrieben wurden.
    pub fenster_woerter: u64,
    /// Wörter, die in die eigenen Seiten (Ringe/Ton, M6-3) geschrieben wurden.
    pub daten_woerter: u64,
    /// Eingaben (`in`) vom Gerät.
    pub io_ein: u64,
    /// Ausgaben (`out`) an das Gerät.
    pub io_aus: u64,
    /// Lesezüge ins Geraetefenster (M6-3b, MMIO statt E/A).
    pub geraet_ein: u64,
    /// Schreibzüge ins Geraetefenster (M6-3b, MMIO statt E/A).
    pub geraet_aus: u64,
    /// Lesezugriffe durch unbekannte Zeiger (M6-3: used-Listen) —
    /// beobachtet, aber kein Ereignis: das EPT begrenzt den Gast.
    pub unbekannte_lese: u64,
    /// Das letzte bekannte Schreibziel im Bild.
    pub letzte_bild_addresse: Option<u64>,
    /// `true`, wenn das Bild vom ersten Wort an lückenlos gemalt wurde.
    pub lueckenlos: bool,
    /// Die Palette (oder etwas anderes im Code) wurde gelesen.
    pub palette_gelesen: bool,
    /// Der Gast endete bei `hlt`.
    pub endet_mit_halt: bool,
    /// Die Ereignisse, in Reihenfolge ihres Auftretens (Höchstzahl 32).
    pub ereignisse: arrayvec::ArrayVec<Ereignis, 32>,
}

impl Bericht {
    /// `true`, wenn nichts aufgefallen ist.
    pub fn sauber(&self) -> bool {
        self.ereignisse.insgesamt == 0
    }
    /// Die kürzeste Urteilszeile für Protokolle.
    pub fn urteil(&self) -> &'static str {
        if self.ereignisse.insgesamt > 0 {
            match self.ereignisse.als_slice().next() {
                Some(Ereignis::UngueltigerBefehl { .. }) => "Gast stirbt: ungueltiger Befehl",
                Some(Ereignis::NichtKanonisch { .. }) => "Gast stirbt: nicht-kanonische Adresse",
                Some(Ereignis::AusserhalbDerGebiete { .. }) => "Gast greift ins Nichts",
                Some(Ereignis::SchrittGrenze { .. }) => "Gast schleift endlos",
                Some(Ereignis::Herzschleife { .. }) if self.gemalte_woerter > 0 => {
                    if self.io_aus > 0 || self.geraet_aus > 0 {
                        "Gast malt, spricht zum Geraet und heartbeatet"
                    } else {
                        "Gast malt zu Ende und heartbeatet"
                    }
                }
                _ => "Gast endet unentschieden",
            }
        } else if self.endet_mit_halt {
            "Gast malt und haelt"
        } else {
            "Gast endet nicht"
        }
    }
}

/// Ein Wert oder unbekannt — die ganze Symbolik des Analysierers.
#[derive(Clone, Copy, Debug)]
struct Wert(Option<u64>);

impl Wert {
    fn zahl(v: u64) -> Self {
        Wert(Some(v))
    }
    fn unw() -> Self {
        Wert(None)
    }
}

/// Der Zustandsautomat, der den Code durchgeht.
pub struct Laufer<'a> {
    code: &'a [u8],
    gebiete: Gebiete,
    regs: [Wert; 16],
    /// Das Null-Flag, falls aus bekannten Werten entstanden.
    zf: Option<bool>,
    /// Die zwei zuletzt verglichenen Werte (für jb/jae), falls bekannt.
    vergleiche: Option<(u64, u64)>,
    /// Die aktuelle Zeigerstelle (für Prüfzeuge).
    pub ip: u64,
    schritte: u64,
    /// Der Lauf steht: ein Tod- oder Endereignis ist eingetreten.
    stand: bool,
    /// Fingerabdrücke der letzten Schritte (Schleifenerkennung).
    spuren: [u64; 8],
    spur_i: usize,
    bericht: Bericht,
}

impl<'a> Laufer<'a> {
    /// Ein frischer Durchläufer: Zeiger auf 0, Fensterbasis in RDI.
    pub fn neu(code: &'a [u8], gebiete: Gebiete) -> Self {
        let mut regs = [Wert::unw(); 16];
        // Der Kernel übergibt die Fensterbasis in RDI (Übergabe beim
        // Einlass); davon hängt jeder Fensterzugriff ab.
        regs[decoder::reg_nr::RDI as usize] = Wert::zahl(gebiete.fenster.anfang);
        Self {
            code,
            gebiete,
            regs,
            zf: None,
            vergleiche: None,
            ip: 0,
            schritte: 0,
            stand: false,
            spuren: [0; 8],
            spur_i: 0,
            bericht: Bericht {
                schritte: 0,
                gemalte_woerter: 0,
                fenster_woerter: 0,
                daten_woerter: 0,
                io_ein: 0,
                io_aus: 0,
                geraet_ein: 0,
                geraet_aus: 0,
                unbekannte_lese: 0,
                letzte_bild_addresse: None,
                lueckenlos: true,
                palette_gelesen: false,
                endet_mit_halt: false,
                ereignisse: arrayvec::ArrayVec::neu(),
            },
        }
    }

    fn ereignis(&mut self, e: Ereignis) {
        self.bericht.ereignisse.druecke(e);
        // Tod- und Endereignisse bringen den Lauf zum Stehen; Zugriffe
        // ins Nichts und unbestimmte Zweige werden nur gemeldet.
        self.stand |= matches!(
            e,
            Ereignis::UngueltigerBefehl { .. }
                | Ereignis::NichtKanonisch { .. }
                | Ereignis::SchrittGrenze { .. }
                | Ereignis::Herzschleife { .. }
                | Ereignis::SprungAusDemCode { .. }
                | Ereignis::FalscheRueckkehr { .. }
        );
    }

    /// Der Zustandsfingerabdruck des laufenden Schritts (für die
    /// Schleifenerkennung: dieselbe Stelle, dieselben Werte).
    fn fussabdruck(&self) -> u64 {
        let mut fp = self.ip.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        for (i, r) in self.regs.iter().enumerate() {
            fp ^=
                r.0.map_or(0, |v| v ^ (i as u64).wrapping_mul(0x1000_0000_0000_01B3))
                    .rotate_left(3 + i as u32);
        }
        fp ^ self.zf.map_or(0, |z| z as u64 + 1)
    }

    /// Merkt den Fingerabdruck; `true`, wenn er zum dritten Mal kommt —
    /// eine Schleife ohne Zustandsänderung (der Herzschlag).
    fn spur_pruefe_und_merke(&mut self, fp: u64) -> bool {
        let treffer = self.spuren.iter().filter(|s| **s == fp).count();
        self.spuren[self.spur_i] = fp;
        self.spur_i = (self.spur_i + 1) % 8;
        treffer >= 2
    }

    fn hol(&self, nr: u8) -> Wert {
        self.regs[nr as usize & 15]
    }

    /// Der bekannte Wert eines Registers (für Prüfzeuge und Tools).
    pub fn register(&self, nr: u8) -> Option<u64> {
        self.hol(nr).0
    }
    /// Das Null-Flag, falls bekannt.
    pub fn flag_z(&self) -> Option<bool> {
        self.zf
    }

    fn setze(&mut self, nr: u8, w: Wert) {
        self.regs[nr as usize & 15] = w;
    }

    /// Die Adresse eines Zugriffs; rip-relative Formen rechnen gegen die
    /// aktuelle Stelle (der Code beginnt bei 0 — die Palette liegt drin).
    fn zugriffs_adresse(&self, b: &Befehl) -> Option<u64> {
        if let Some(a) = b.moffs {
            return Some(a); // absolutes Immediate-Operand (M6-3b)
        }
        let m = b.modrm?;
        let modfeld = m >> 6;
        if modfeld == 3 {
            return None;
        }
        let rohf = m & 7;
        let disp = b.disp.unwrap_or(0) as u64;
        if rohf == 4 {
            let s = b.sib?;
            let basis_nr = s & 7 | if b.rex & 1 != 0 { 8 } else { 0 };
            if modfeld == 0 && (s & 7) == 5 {
                return Some(disp);
            }
            let basis = self.hol(basis_nr).0?;
            let index_nr = (s >> 3) & 7;
            let idx = if index_nr == 4 && b.rex & 2 == 0 {
                None
            } else {
                let inr = index_nr | if b.rex & 2 != 0 { 8 } else { 0 };
                Some(self.hol(inr).0?)
            };
            let skala = 1u64 << (s >> 6);
            return Some(
                basis
                    .wrapping_add(disp)
                    .wrapping_add(idx.unwrap_or(0).wrapping_mul(skala)),
            );
        }
        if modfeld == 0 && rohf == 5 {
            return Some(self.ip.wrapping_add(disp));
        }
        let basis = self.hol(b.rm).0?;
        Some(basis.wrapping_add(disp))
    }

    /// Schreibend? (Wortbreite, damit Byte-Kram nicht als Malen zählt.)
    fn schreibt_wort(&self, b: &Befehl) -> bool {
        b.schreibt_speicher()
            && !matches!(b.opcode, 0x88 | 0x8A | 0xC6 | 0xFE | 0xF6)
            && !b.zweibyte
    }

    /// Einen Speicherzugriff gegen die Gebiete prüfen und melden.
    fn zugriff(&mut self, b: &Befehl) {
        // lea rechnet nur — kein Zugriff.
        if !b.zweibyte && b.opcode == 0x8D {
            return;
        }
        let ip = self.ip;
        let schreibt = self.schreibt_wort(b);
        match self.zugriffs_adresse(b) {
            None => {
                if schreibt {
                    // Ein Schreibzugriff durch einen unbekannten Zeiger ist
                    // nicht vorhersagbar — das muss gemeldet werden.
                    self.ereignis(Ereignis::UnbekannterZugriff { ip });
                } else {
                    // Lesen durch einen unbekannten Zeiger (M6-3: der
                    // used-Zeiger kommt per `in` vom Gerät) ist harmlos:
                    // das EPT lässt den Gast ohnehin nur auf sein Blatt
                    // und das Fenster. Wir zählen es nur.
                    self.bericht.unbekannte_lese += 1;
                }
            }
            Some(adresse) => {
                if !decoder::kanonisch(adresse) {
                    self.ereignis(Ereignis::NichtKanonisch { ip, adresse });
                } else if self.gebiete.bild.traegt_wort(adresse) {
                    if schreibt {
                        let erwartet = self
                            .bericht
                            .letzte_bild_addresse
                            .map_or(self.gebiete.bild.anfang, |v| v + 4);
                        if adresse != erwartet {
                            self.bericht.lueckenlos = false;
                        }
                        self.bericht.gemalte_woerter += 1;
                        self.bericht.letzte_bild_addresse = Some(adresse);
                    }
                } else if self.gebiete.fenster.traegt_wort(adresse) {
                    if schreibt {
                        self.bericht.fenster_woerter += 1;
                    }
                } else if self.gebiete.daten.is_some_and(|d| d.traegt_wort(adresse)) {
                    // Die eigenen Seiten des Gasts (Ringe, Ton, M6-3).
                    if schreibt {
                        self.bericht.daten_woerter += 1;
                    }
                } else if self.gebiete.geraet.is_some_and(|g| g.traegt_wort(adresse)) {
                    // Das Geraetefenster (M6-3b, MMIO): kein Speicher,
                    // den der Analysierer malen oder verfolgen koennte —
                    // der Ausstieg Grund 48 legt ihn Ross vor. Zaehlt als
                    // Geraeteverkehr; der Lesewert bleibt unbekannt und
                    // wird beim Ausfuehren gesetzt.
                    if schreibt {
                        self.bericht.geraet_aus += 1;
                    } else {
                        self.bericht.geraet_ein += 1;
                    }
                } else if adresse < self.code.len() as u64 {
                    if schreibt {
                        // Der Gast schriebte in seinen eigenen Code — nie gut.
                        self.ereignis(Ereignis::AusserhalbDerGebiete { ip, adresse });
                    } else {
                        // Der Code liest sich selbst (die Palette am Ende).
                        self.bericht.palette_gelesen = true;
                    }
                } else {
                    self.ereignis(Ereignis::AusserhalbDerGebiete { ip, adresse });
                }
            }
        }
    }

    /// Führt einen dekodierten Befehl aus; gibt `false` beim Ende zurück.
    /// Freigegeben für Werkzeuge (Schritt für Schritt mit dem Beispiel).
    pub fn schritt(&mut self, b: Befehl) -> bool {
        let ip = self.ip;
        self.ip += b.laenge as u64;
        self.schritte += 1;
        if self.schritte > SCHRITTE_GRENZE {
            self.ereignis(Ereignis::SchrittGrenze { ip });
            return false;
        }
        // Schleifenerkennung: dieselbe Stelle mit demselben Zustand —
        // der Gast dreht sich im Kreis, ohne etwas zu ändern.
        let fp = self.fussabdruck();
        if self.spur_pruefe_und_merke(fp) {
            self.ereignis(Ereignis::Herzschleife { ip });
            return false;
        }
        match b.semantik {
            Semantik::Ungueltig(grund) => {
                self.ereignis(Ereignis::UngueltigerBefehl { ip, grund });
                return false;
            }
            Semantik::Halt => {
                self.bericht.endet_mit_halt = true;
                return false;
            }
            Semantik::System(name) => {
                self.ereignis(Ereignis::Systemereignis { ip, name });
                return true;
            }
            Semantik::EinAus(ist_in) => {
                // Ein/Aus zum Gerät (M6-3): kein Speicherzugriff; der Wert
                // eines `in` kommt vom Gerät und bleibt unbekannt.
                if ist_in {
                    self.setze(decoder::reg_nr::RAX, Wert::unw());
                    self.bericht.io_ein += 1;
                } else {
                    self.bericht.io_aus += 1;
                }
                return true;
            }
            Semantik::Nichtdeterministisch => {
                self.setze(decoder::reg_nr::RAX, Wert::unw());
                self.setze(decoder::reg_nr::RDX, Wert::unw());
                return true;
            }
            Semantik::Rueckkehr => {
                self.ereignis(Ereignis::FalscheRueckkehr { ip });
                return false;
            }
            Semantik::Indirekt(_) => {
                // Der Analysierer folgt dem geraden Weg und meldet den
                // Verlust — ein Ross-Blob trägt keine indirekten Sprünge.
                self.ereignis(Ereignis::UnbestimmterZweig { ip });
                return true;
            }
            Semantik::Aufruf => {
                let ziel = self.ip.wrapping_add(b.sofort.unwrap_or(0) as u64);
                self.setze(decoder::reg_nr::RSP, Wert::unw());
                return self.sprung(ip, ziel);
            }
            Semantik::Sprung => {
                let ziel = self.ip.wrapping_add(b.sofort.unwrap_or(0) as u64);
                return self.sprung(ip, ziel);
            }
            Semantik::SprungBedingt(_) => {
                let ziel = self.ip.wrapping_add(b.sofort.unwrap_or(0) as u64);
                match self.bedingung(b.opcode) {
                    Some(true) => return self.sprung(ip, ziel),
                    Some(false) => {}
                    None => {
                        self.ereignis(Ereignis::UnbestimmterZweig { ip });
                    }
                }
            }
            _ => {}
        }
        let weiter = self.ausfuehren(b);
        // Ein Todereignis im Zugriff beendet den Lauf sofort.
        if self.stand {
            false
        } else {
            weiter
        }
    }

    /// Setzt den Zeiger auf ein Sprungziel; meldet Ausbrüche.
    fn sprung(&mut self, ip: u64, ziel: u64) -> bool {
        if ziel >= self.code.len() as u64 {
            self.ereignis(Ereignis::SprungAusDemCode { ip, ziel });
            return false;
        }
        self.ip = ziel;
        true
    }

    /// Decodiert die Bedingung eines kurzen jcc; `None` = unbestimmt.
    fn bedingung(&self, op: u8) -> Option<bool> {
        match op & 0xF {
            0x4 => self.zf,                              // je
            0x5 => self.zf.map(|z| !z),                  // jne
            0x2 => self.vergleiche.map(|(a, b)| a < b),  // jb
            0x3 => self.vergleiche.map(|(a, b)| a >= b), // jae
            0x6 => self.vergleiche.map(|(a, b)| a <= b), // jbe
            0x7 => self.vergleiche.map(|(a, b)| a > b),  // ja
            _ => None,
        }
    }

    /// Ergebnisbreite: ohne REX.W löschen 32-Bit-Ziele die obere Hälfte.
    fn kuerze(&self, b: &Befehl, wert: u64) -> u64 {
        if b.rex & 8 != 0 {
            wert
        } else {
            (wert as u32) as u64
        }
    }

    /// Die Ausführung: Bewegung, Logik, Gruppen.
    fn ausfuehren(&mut self, b: Befehl) -> bool {
        if b.ist_speicherzugriff() {
            self.zugriff(&b);
        }
        match (b.zweibyte, b.opcode) {
            // mov r64/r32, imm32 (B8+rd): REX.W vorzeichenbehaftet.
            (false, 0xB8..=0xBF) => {
                let nr = (b.opcode & 7) | if b.rex & 1 != 0 { 8 } else { 0 };
                let v = if b.rex & 8 != 0 {
                    b.sofort.unwrap_or(0) as u64
                } else {
                    (b.sofort.unwrap_or(0) as u32) as u64
                };
                self.setze(nr, Wert::zahl(v));
            }
            // mov r/m, r: Ziel ist rm.
            (false, 0x89) => {
                if b.modrm.is_some_and(|m| m >> 6 == 3) {
                    let v = self.hol(b.reg);
                    self.setze(b.rm, v);
                }
            }
            // mov r, r/m: Ziel ist reg; aus dem Fenster liest der Gast
            // nur, was Ross dort vorbelegt hat (Schachtzählung).
            (false, 0x8B) => {
                if b.modrm.is_some_and(|m| m >> 6 == 3) {
                    let v = self.hol(b.rm);
                    self.setze(b.reg, v);
                } else {
                    let adr = self.zugriffs_adresse(&b);
                    match adr {
                        Some(a) => {
                            let v = self.gebiete.vorlegewert(a);
                            self.setze(b.reg, Wert(v));
                        }
                        None => self.setze(b.reg, Wert::unw()),
                    }
                }
            }
            // moffs-Laden (M6-3b, `67 A1`): eax bekommt den Wert aus dem
            // absoluten Wort — aus dem Fenster nur, was Ross vorbelegt
            // hat, aus dem Geraetefenster nie (der Ton kommt vom Geraet,
            // und der Analysierer kennt ihn nicht).
            (false, 0xA1) => {
                let adr = self.zugriffs_adresse(&b);
                match adr {
                    Some(a) => {
                        let v = self.gebiete.vorlegewert(a);
                        self.setze(decoder::reg_nr::RAX, Wert(v));
                    }
                    None => self.setze(decoder::reg_nr::RAX, Wert::unw()),
                }
            }
            // moffs-Speichern (`67 A3`): eax wandrt ins Absolute — der
            // Zugriff wurde oben gegen die Gebiete geprueft; kein
            // Register aendert sich.
            (false, 0xA3) => {}
            // lea reg, [adr] — die Adresse selbst wird der Wert.
            (false, 0x8D) => {
                let adr = self.zugriffs_adresse(&b);
                self.setze(b.reg, Wert(adr));
            }
            // push/pop: RSP wird unbekannt; das Pop-Ziel ebenfalls.
            (false, 0x50..=0x57) => {
                self.setze(decoder::reg_nr::RSP, Wert::unw());
            }
            (false, 0x58..=0x5F) => {
                let nr = (b.opcode & 7) | if b.rex & 1 != 0 { 8 } else { 0 };
                self.setze(nr, Wert::unw());
                self.setze(decoder::reg_nr::RSP, Wert::unw());
            }
            (false, 0xFF) if (b.gruppe & 7) == 0 || (b.gruppe & 7) == 1 => {
                if b.modrm.is_some_and(|m| m >> 6 == 3) {
                    let alt = self.hol(b.rm).0;
                    let neu = alt.map(|v| {
                        if (b.gruppe & 7) == 0 {
                            v.wrapping_add(1)
                        } else {
                            v.wrapping_sub(1)
                        }
                    });
                    let breit = b.rex & 8 != 0;
                    let neu = neu.map(|v| if breit { v } else { (v as u32) as u64 });
                    self.zf = neu.map(|v| if breit { v == 0 } else { (v as u32) == 0 });
                    self.vergleiche = None;
                    self.setze(b.rm, Wert(neu));
                }
            }
            (false, 0xFF) => {
                self.setze(decoder::reg_nr::RSP, Wert::unw());
            }
            (false, 0x8F) => {
                // pop r/m
                if b.modrm.is_some_and(|m| m >> 6 == 3) {
                    self.setze(b.rm, Wert::unw());
                }
                self.setze(decoder::reg_nr::RSP, Wert::unw());
            }
            // Logik Reg gegen Reg (mit Ziel rm) — 01/09/…/31.
            (false, op @ (0x01 | 0x09 | 0x11 | 0x19 | 0x21 | 0x29 | 0x31 | 0x39)) => {
                self.alu_rm_r(b, op, false)
            }
            // … und die Rückrichtung 03/0B/…/3B (Ziel reg).
            (false, op @ (0x03 | 0x0B | 0x13 | 0x1B | 0x23 | 0x2B | 0x33 | 0x3B)) => {
                self.alu_rm_r(b, op, true)
            }
            (false, 0x81 | 0x83) => self.alu_imm(b),
            // C7 /0 auf ein Register (mov r64, imm32 — vorzeichenbehaftet)
            // und C6 /0 (Byteform — Ziel wird unbekannt).
            (false, 0xC7) => {
                if b.modrm.is_some_and(|m| m >> 6 == 3) {
                    let v = b.sofort.unwrap_or(0) as u64;
                    let v = if b.rex & 8 != 0 { v } else { (v as u32) as u64 };
                    self.setze(b.rm, Wert::zahl(v));
                }
            }
            (false, 0xC6) => {
                if b.modrm.is_some_and(|m| m >> 6 == 3) {
                    self.setze(b.rm, Wert::unw());
                }
            }
            // test-Formen und das Lesen aus dem Speicher: nichts zu setzen.
            (false, 0xA8 | 0xA9 | 0x84 | 0x85) => {}
            // Schieben: Ziel unbekannt.
            (false, 0xC0 | 0xC1 | 0xD0 | 0xD1 | 0xD2 | 0xD3 | 0xF6 | 0xF7) => {
                if b.modrm.is_some_and(|m| m >> 6 == 3) {
                    self.setze(b.rm, Wert::unw());
                    self.zf = None;
                    self.vergleiche = None;
                }
            }
            _ => {
                // Alles, was der Untersatz sonst noch zulässt: Registerziele
                // werden unbekannt gemacht — nichts verschwindet stillschweigend.
                if let Some(m) = b.modrm {
                    if m >> 6 == 3 {
                        self.setze(b.reg, Wert::unw());
                        self.zf = None;
                        self.vergleiche = None;
                    }
                }
            }
        }
        true
    }

    /// Logikformen mit einer Richtung; `cmp` (39/3B) schreibt nicht.
    fn alu_rm_r(&mut self, b: Befehl, op: u8, rueckwaerts: bool) {
        if !b.modrm.is_some_and(|m| m >> 6 == 3) {
            // Mit Speicherseite: Werte bleiben unbekannt; Flags unbestimmt.
            self.zf = None;
            self.vergleiche = None;
            return;
        }
        let (ziel, quelle) = if rueckwaerts {
            (b.reg, b.rm)
        } else {
            (b.rm, b.reg)
        };
        let a = self.hol(ziel).0;
        let x = self.hol(quelle).0;
        let paar = a.zip(x);
        match op {
            0x39 | 0x3B => {
                self.vergleiche = paar;
                self.zf = paar.map(|(p, q)| p == q);
                return;
            }
            _ => {}
        }
        let e = match op {
            0x01 | 0x03 => paar.map(|(p, q)| p.wrapping_add(q)),
            0x29 | 0x2B => paar.map(|(p, q)| p.wrapping_sub(q)),
            0x31 | 0x33 => paar.map(|(p, q)| p ^ q),
            0x21 | 0x23 => paar.map(|(p, q)| p & q),
            0x09 | 0x0B => paar.map(|(p, q)| p | q),
            0x19 | 0x1B => paar.map(|(p, q)| p.wrapping_sub(q.wrapping_add(1))),
            0x11 | 0x13 => paar.map(|(p, q)| p.wrapping_add(q)),
            _ => None,
        };
        let k = e.map(|v| self.kuerze(&b, v));
        self.zf = k.map(|v| {
            if b.rex & 8 != 0 {
                v == 0
            } else {
                (v as u32) == 0
            }
        });
        self.vergleiche = None;
        self.setze(ziel, Wert(k));
    }

    /// Gruppenformen mit Immediate (81/83).
    fn alu_imm(&mut self, b: Befehl) {
        let gruppe = b.gruppe & 7;
        let imm = b.sofort.unwrap_or(0) as u64;
        if !b.modrm.is_some_and(|m| m >> 6 == 3) {
            if gruppe == 7 {
                self.zf = None;
                self.vergleiche = None;
            }
            return;
        }
        let a = self.hol(b.rm).0;
        let paar = a.zip(Some(imm));
        if gruppe == 7 {
            self.vergleiche = paar;
            self.zf = paar.map(|(p, q)| p == q);
            return;
        }
        let e = match gruppe {
            0 | 1 => paar.map(|(p, q)| p.wrapping_add(q)),
            4 => paar.map(|(p, q)| p & q),
            5 => paar.map(|(p, q)| p.wrapping_sub(q)),
            6 => paar.map(|(p, q)| p ^ q),
            7 => paar.map(|(p, q)| p.wrapping_sub(q)),
            _ => None,
        };
        let k = e.map(|v| self.kuerze(&b, v));
        self.zf = k.map(|v| {
            if b.rex & 8 != 0 {
                v == 0
            } else {
                (v as u32) == 0
            }
        });
        self.vergleiche = None;
        self.setze(b.rm, Wert(k));
    }
}

/// Geht den Blob symbolisch durch und malt ihn vor.
///
/// `code` ist der Gast-Blob (der ausführbare Teil, Palette am Ende ist
/// Teil davon und wird als Code-Lesung erkannt). Der Bericht zählt die
/// gemalten Wörter und listet alles auf, was beim echten Boot schief
/// gegangen wäre.
pub fn analysiere(code: &[u8], gebiete: Gebiete) -> Bericht {
    let mut lauf = Laufer::neu(code, gebiete);
    while lauf.ip < code.len() as u64 {
        let rest = &code[lauf.ip as usize..];
        let Some(b) = decoder::dekode(rest) else {
            lauf.ereignis(Ereignis::UngueltigerBefehl {
                ip: lauf.ip,
                grund: "Folge zu kurz oder unvollstaendig",
            });
            break;
        };
        if !lauf.schritt(b) {
            break;
        }
    }
    if !lauf.stand && lauf.ip >= code.len() as u64 && !lauf.bericht.endet_mit_halt {
        let ip = lauf.ip;
        lauf.ereignis(Ereignis::CodeEndeOhneHalt { ip });
    }
    lauf.bericht.schritte = lauf.schritte;
    lauf.bericht
}
