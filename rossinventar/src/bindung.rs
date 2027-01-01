//! Treiber-Bindung nach Vendor/Device/Class und das Geräte-Inventar (docs/35).
//!
//! Bindung ist hier eine **Tafel von Zeilen**, keine if-Kette im Treiber:
//! jede [`TreiberKap`] nennt optionale Kennungen (Hersteller, Produkt) und
//! Klassen-Felder (Basis, Unterklasse, Progif); eine Zeile passt, wenn
//! **alle** ihrer gesetzten Felder zum Gerät passen. Die **erste** passende
//! Zeile der Tafel gewinnt — die Tafelreihenfolge entscheidet, nicht der
//! Zufall. Damit ist virtio *eine* Bindung unter vielen: die Klassenzeile
//! `netz (02h/00h)` greift beim e1000 ebenso wie bei virtio-net, und der
//! Gerätetausch-Beweis (M17-2) prüft genau das.
//!
//! Die [`Karte`] ist das Inventar-Stück: ein Fund mit Ort, Kopf, BARs und —
//! immer — einem Ergebnis: gebundener Treibername **oder** benannter Absage-Grund
//! (S-3). Der Report (`zeilen`, `zusammenfassung`) ist reine Ausgabe, kein Code
//! (§13-Tor 4).
//!
//! M17-2 trennt zwei Fragen, die bis dahin als eine galten: **Bindung**
//! ([`treiber_tafel`], wem ein Gerät nach Klasse gehört) und **Fähigkeit**
//! ([`faehigkeits_tafel`], ob der gebaute Treiber-Code das konkrete Blech kann).
//! Der Gerätetausch-Beweis lebt von dieser Trennung: dieselbe Klassen-Zeile
//! `netz (02h/00h)` erkennt e1000 wie virtio-net, doch nur der e1000 hat eine
//! Fähigkeits-Zeile — für virtio-net bleibt eine **benannte Absage** (S-3),
//! nie ein Blindgriff in fremde Register.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use crate::pci::{Bar, BarTyp, Klassen, Kopf};

/// Ort eines Geräts auf dem Bus (Busnummer, Gerät, Funktion).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ort {
    pub bus: u8,
    pub geraet: u8,
    pub funktion: u8,
}

impl Ort {
    /// Kanonische Kurzform `bb:gg.f` für Report und Log.
    #[must_use]
    pub fn text(&self) -> String {
        format!("{:02x}:{:02x}.{:x}", self.bus, self.geraet, self.funktion)
    }
}

/// Warum ein Gerät **keinen** Treiber bekam — benannt, nie verschluckt (S-3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KarteGrund {
    /// Kein Zeile der Tafel passte; die Klasse steht auf der Karte.
    KeinTreiber,
}

/// Eine Zeile der Treiber-Tafel. Mindestens ein Feld ist gesetzt
/// (Konstruktoren bürgen dafür); gesetzte Felder müssen **alle** passen.
#[derive(Clone, Copy, Debug)]
pub struct TreiberKap {
    pub treiber: &'static str,
    pub hersteller: Option<u16>,
    pub produkt: Option<u16>,
    pub basis: Option<u8>,
    pub unter: Option<u8>,
    pub progif: Option<u8>,
}

impl TreiberKap {
    /// Bindung nach exakter Hersteller/Produkt-Kennung (Vendor/Device-ID).
    #[must_use]
    pub fn nach_ids(treiber: &'static str, hersteller: u16, produkt: u16) -> Self {
        TreiberKap {
            treiber,
            hersteller: Some(hersteller),
            produkt: Some(produkt),
            basis: None,
            unter: None,
            progif: None,
        }
    }

    /// Bindung nach Klasse (Basis + Unterklasse), Progif gleichgültig.
    #[must_use]
    pub fn nach_unterklasse(treiber: &'static str, basis: u8, unter: u8) -> Self {
        TreiberKap {
            treiber,
            hersteller: None,
            produkt: None,
            basis: Some(basis),
            unter: Some(unter),
            progif: None,
        }
    }

    /// Bindung nach Basisklasse allein (grobe Zeile, z. B. 06h = Brücken).
    #[must_use]
    pub fn nach_basisklasse(treiber: &'static str, basis: u8) -> Self {
        TreiberKap {
            treiber,
            hersteller: None,
            produkt: None,
            basis: Some(basis),
            unter: None,
            progif: None,
        }
    }

    /// Bindung auf volle Klassenangabe (Basis + Unterklasse + Progif) — für
    /// Fähigkeits-Zeilen, die exakt nehmen, was der gebaute Code erwiesen hat.
    #[must_use]
    pub fn nach_progif(treiber: &'static str, basis: u8, unter: u8, progif: u8) -> Self {
        TreiberKap {
            treiber,
            hersteller: None,
            produkt: None,
            basis: Some(basis),
            unter: Some(unter),
            progif: Some(progif),
        }
    }

    /// Past die Zeile auf diesen Kopf? Nur gesetzte Felder zählen.
    #[must_use]
    pub fn passt(&self, kopf: &Kopf) -> bool {
        self.hersteller.is_none_or(|w| w == kopf.hersteller)
            && self.produkt.is_none_or(|w| w == kopf.produkt)
            && self.basis.is_none_or(|w| w == kopf.basisklasse)
            && self.unter.is_none_or(|w| w == kopf.unterklasse)
            && self.progif.is_none_or(|w| w == kopf.progif)
    }
}

/// Ross' Standard-Tafel zur Bootzeit (M17-1/M17-2): Klassen-Bindungen,
/// **keine** Vendor-Sonderwege — der Tauschbeweis soll zeigen, dass dieselbe
/// Zeile jedes q35-Gerät ihrer Klasse erwischt. Reihenfolge ist Programm:
/// die genauere Zeile steht vor der groben.
#[must_use]
pub fn treiber_tafel() -> Vec<TreiberKap> {
    vec![
        TreiberKap::nach_unterklasse("nvme", 0x01, 0x08),
        TreiberKap::nach_unterklasse("ahci", 0x01, 0x06),
        TreiberKap::nach_basisklasse("masse", 0x01),
        TreiberKap::nach_unterklasse("netz", 0x02, 0x00),
        // VGA (03h/00h) bleibt Absicht ohne Bindung: die Firmware hält den
        // GOP-Kopf. Ross' eigener Bildwerk-Kopf ist 03h/80h.
        TreiberKap::nach_unterklasse("bildwerk", 0x03, 0x80),
        TreiberKap::nach_unterklasse("ton", 0x04, 0x03),
        TreiberKap::nach_unterklasse("usb", 0x0c, 0x03),
        TreiberKap::nach_basisklasse("bruecke", 0x06),
    ]
}

/// Bindungsentscheid: erste passende Zeile, sonst `None`.
#[must_use]
pub fn binden(kopf: &Kopf, tafel: &[TreiberKap]) -> Option<&'static str> {
    tafel
        .iter()
        .find(|kap| kap.passt(kopf))
        .map(|kap| kap.treiber)
}

/// Die **Fähigkeits-Tafel** (M17-2): welche Kennungen der tatsächlich gebaute
/// Ross-Treiber anzusteuern vermag. Bindung sagt, **wem** ein Gerät gehört
/// (Zuständigkeit nach Klasse); Fähigkeit sagt, ob die Umsetzung dieses
/// Treibers das konkrete Blech schon kann. Beide Fragen trennen ist der
/// Kern des Gerätetausch-Beweises: die `netz`-Bindung (02h/00h) trifft e1000
/// und virtio-net gleich, Ross' Netz-Treiber aber spricht e1000-Register —
/// virtio-net bleibt eine **benannte Absage**, kein Blindgriff.
///
/// Der Bestand ist ehrlich abgeleitet: jede Zeile nennt, was in QEMU oder auf
/// echtem Blech erwiesen fährt. Wächst ein Treiber (z. B. ein zweiter
/// Netzwerk-Code für virtio), wächst hier eine Zeile — nie umgekehrt.
#[must_use]
pub fn faehigkeits_tafel() -> Vec<TreiberKap> {
    vec![
        // NVMe ist klassengetrieben (MMIO, Progif 02h = PCI Memory Block);
        // Ross' Code fährt damit herstellerunabhängig.
        TreiberKap::nach_progif("nvme", 0x01, 0x08, 0x02),
        // SATA/AHCI ist klassengetrieben (MMIO, Progif 01h = AHCI); Ross'
        // Code aus `rossahci` fährt damit herstellerunabhängig (M18-1).
        // Der ICH9-IDE-Kopf (01h/01h/…) bindet nie als `ahci` — die
        // Kombination aus Bindungs- und Fähigkeits-Zeile hält ihn fern.
        TreiberKap::nach_progif("ahci", 0x01, 0x06, 0x01),
        // HD Audio likewise klassengetrieben (04h/03h/00h).
        TreiberKap::nach_progif("ton", 0x04, 0x03, 0x00),
        // Ross' Netz-Treiber spricht e1000-Register — dieser Chip ist
        // erwiesen. Andere 02h/00h-Geräte (virtio-net 1AF4:1000 …) binden
        // zwar als `netz`, bleiben aber ohne Treiber-Hand.
        TreiberKap::nach_ids("netz", 0x8086, 0x100E),
        // 82599ES (M22-1): Ross' zweiter Netz-Kern `rossnet::neun_zehn`
        // spricht ixgbe-Register (15 Goldproben am datenblatt-treuen Mock,
        // docs/41). Die Zeile steht erst mit lebendem Code — Dispatch in
        // `netz::besuche_netz`. Silizium-Abnahme per VFIO folgt (M22-2/3).
        TreiberKap::nach_ids("netz", 0x8086, 0x10FB),
        // Bildwerk-Ausgang: QEMU `secondary-vga`/`bochs-display` 1234:1111.
        TreiberKap::nach_ids("bildwerk", 0x1234, 0x1111),
        // USB: Ross' eigener xHCI-Treiber (M18-2, Crate `rossusb`) spricht
        // das xHCI-Raster — erwiesen ist Progif 30h (xHCI). UHCI/OHCI/EHCI
        // (00h/10h/20h) binden zwar als `usb`, bleiben aber ohne Treiber-
        // hand: benannte Absage, nie ein Blindgriff in ein fremdes Raster.
        TreiberKap::nach_progif("usb", 0x0c, 0x03, 0x30),
    ]
}

/// Kann der gebaute Code für `treiber` dieses Gerät antreiben? Nur Zeilen mit
/// demselben Treibernetnamen zählen; wie bei der Bindung gilt AND-Semantik.
#[must_use]
pub fn kann_treiben(treiber: &str, kopf: &Kopf) -> bool {
    faehigkeits_tafel()
        .iter()
        .any(|kap| kap.treiber == treiber && kap.passt(kopf))
}

/// ASCII-Name einer Klasse für Report und Seriellog (nie Umlaute, kein Deuten
/// über den Zahlenwert hinaus — Unkanntes trägt seine Zahl).
#[must_use]
pub fn klassen_wort(kopf: &Kopf) -> String {
    let name = match kopf.klasse() {
        Klassen::Wirtsbruecke => "Wirtsbruecke",
        Klassen::IsaBruecke => "ISA-Bruecke",
        Klassen::PciBruecke => "PCI-zu-PCI-Bruecke",
        Klassen::Ahci => "AHCI-Controller",
        Klassen::NVMe => "NVMe-Controller",
        Klassen::Ethernet => "Ethernet-Controller",
        Klassen::Vga => "VGA-Anzeige",
        Klassen::Sonderanzeige => "Sonderanzeige",
        Klassen::HdAudio => "HD-Audio",
        Klassen::Usb => match kopf.progif {
            0x00 => "USB UHCI",
            0x10 => "USB OHCI",
            0x20 => "USB EHCI",
            0x30 => "USB xHCI",
            0x80 => "USB 3.0",
            _ => "USB-Controller",
        },
        Klassen::Anders => return format!("Klasse {:06x}", kopf.tripel()),
    };
    name.to_string()
}

/// Kurze BAR-Zusammenfassung für eine Reportzeile (`speicher`/`io`, Basis, Größe).
/// Größe 0 heißt „nicht vermessen" und bleibt dann fort.
#[must_use]
pub fn bar_kurz(bar: &Bar) -> String {
    let typ = match bar.typ {
        BarTyp::EingangAusgabe => "io",
        BarTyp::Speicher { breit: true, .. } => "mem64",
        BarTyp::Speicher { .. } => "mem32",
    };
    if bar.groesse == 0 {
        format!("{} {:#x}", typ, bar.basis)
    } else {
        format!("{} {:#x}+{}", typ, bar.basis, bar.groesse)
    }
}

/// Ein Inventar-Stück: ein Gerät mit Ort, Kopf, BARs und Bindungsurteil.
#[derive(Clone, Debug)]
pub struct Karte {
    pub nummer: u32,
    pub ort: Ort,
    pub kopf: Kopf,
    pub bars: Vec<Bar>,
    pub treiber: Option<&'static str>,
    pub grund: Option<KarteGrund>,
}

impl Karte {
    /// Klassifizierter Name für Report und Diagnose.
    #[must_use]
    pub fn klassen_name(&self) -> String {
        klassen_wort(&self.kopf)
    }

    /// Eine Reportzeile: Ort, Kennungen, Klasse, Ergebnis, BARs.
    #[must_use]
    pub fn zeile(&self) -> String {
        let ergebnis = match (self.treiber, self.grund) {
            (Some(treiber), _) => format!("Treiber '{treiber}'"),
            (None, Some(KarteGrund::KeinTreiber)) => {
                format!("kein Treiber — Klasse {:06x}", self.kopf.tripel())
            }
            (None, None) => "kein Treiber — Grund fehlt".to_string(),
        };
        let grund_text = format!(
            "  {} {:04x}:{:04x} {:>18} — {}",
            self.ort.text(),
            self.kopf.hersteller,
            self.kopf.produkt,
            self.klassen_name(),
            ergebnis
        );
        let bars: Vec<String> = self.bars.iter().map(bar_kurz).collect();
        if bars.is_empty() {
            grund_text
        } else {
            format!("{} [{}]", grund_text, bars.join(", "))
        }
    }
}

/// Das Inventar: alle Karten in Aufnahmereihenfolge plus Zählern.
#[derive(Clone, Default, Debug)]
pub struct Inventar {
    karten: Vec<Karte>,
    naechste: u32,
}

impl Inventar {
    #[must_use]
    pub fn neu() -> Self {
        Inventar {
            karten: Vec::new(),
            naechste: 1,
        }
    }

    /// Anzahl aller Karten.
    #[must_use]
    pub fn zaehlen(&self) -> usize {
        self.karten.len()
    }

    /// Karten in Aufnahme-/Sortierreihenfolge (Report liest mit).
    #[must_use]
    pub fn karten(&self) -> &[Karte] {
        &self.karten
    }

    /// Die Karte an einem Ort — die **Bootzeit-Entscheidung**, die Treiber
    /// abfragen (M17-2): Bindung und Kopf hängen an ihr. `None` heißt:
    /// dieses Gerät hat die Aufnahme nicht gesehen.
    #[must_use]
    pub fn karte_am(&self, ort: Ort) -> Option<&Karte> {
        self.karten.iter().find(|k| k.ort == ort)
    }

    /// Nimmt ein gelesenes Gerät auf und **bindet es sofort** gegen die Tafel:
    /// jedes Stück trägt danach Treiber oder benannten Absage-Grund.
    pub fn aufnehme(
        &mut self,
        ort: Ort,
        kopf: Kopf,
        bars: Vec<Bar>,
        tafel: &[TreiberKap],
    ) -> &Karte {
        let treiber = binden(&kopf, tafel);
        let grund = if treiber.is_some() {
            None
        } else {
            Some(KarteGrund::KeinTreiber)
        };
        self.karten.push(Karte {
            nummer: self.naechste,
            ort,
            kopf,
            bars,
            treiber,
            grund,
        });
        self.naechste += 1;
        &self.karten[self.karten.len() - 1]
    }

    /// Sortiert Karten nach Bus-Reihenfolge (Bus, Gerät, Funktion) — der
    /// Bus-Walk liefert sie ohnehin so; der Test darf würfeln.
    pub fn sortiere(&mut self) {
        self.karten
            .sort_by_key(|k| (k.ort.bus, k.ort.geraet, k.ort.funktion));
    }

    /// Wie viele Geräte gebunden sind.
    #[must_use]
    pub fn gebundene(&self) -> usize {
        self.karten.iter().filter(|k| k.treiber.is_some()).count()
    }

    /// Bestand je Treiber in Erstbegegnungsreihenfolge: `(Treiber, Anzahl)`.
    #[must_use]
    pub fn bestand(&self) -> Vec<(&'static str, u32)> {
        let mut bestand: Vec<(&'static str, u32)> = Vec::new();
        for karte in &self.karten {
            let Some(treiber) = karte.treiber else {
                continue;
            };
            if let Some(eintrag) = bestand.iter_mut().find(|(t, _)| *t == treiber) {
                eintrag.1 += 1;
            } else {
                bestand.push((treiber, 1));
            }
        }
        bestand
    }

    /// Eine Zeile je Karte — der vollständige Report für Seriellog/Konsole.
    #[must_use]
    pub fn zeilen(&self) -> Vec<String> {
        self.karten.iter().map(Karte::zeile).collect()
    }

    /// Die Zusammenfassungszeile unter dem Report.
    #[must_use]
    pub fn zusammenfassung(&self) -> String {
        let bestand: Vec<String> = self
            .bestand()
            .iter()
            .map(|(treiber, anzahl)| format!("{treiber} {anzahl}"))
            .collect();
        if bestand.is_empty() {
            format!(
                "Inventar: {} Geraete, {} gebunden — ohne Bindung",
                self.zaehlen(),
                self.gebundene()
            )
        } else {
            format!(
                "Inventar: {} Geraete, {} gebunden — {}",
                self.zaehlen(),
                self.gebundene(),
                bestand.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod prüfe {
    use super::*;
    use crate::pci::BarTyp;

    fn kopf(hersteller: u16, produkt: u16, tripel: u32) -> Kopf {
        Kopf {
            hersteller,
            produkt,
            befehl: 0,
            status: 0,
            revision: 0,
            basisklasse: ((tripel >> 16) & 0xFF) as u8,
            unterklasse: ((tripel >> 8) & 0xFF) as u8,
            progif: (tripel & 0xFF) as u8,
            kopftyp: 0,
        }
    }

    fn ort(bus: u8, geraet: u8, funktion: u8) -> Ort {
        Ort {
            bus,
            geraet,
            funktion,
        }
    }

    fn bar(slot: u8, typ: BarTyp, basis: u64, groesse: u64) -> Bar {
        Bar {
            slot,
            typ,
            basis,
            groesse,
        }
    }

    #[test]
    fn id_zeile_gewinnt_wenn_sie_vor_der_klasse_steht() {
        let tafel = vec![
            TreiberKap::nach_ids("netz-e1000", 0x8086, 0x100E),
            TreiberKap::nach_unterklasse("netz", 0x02, 0x00),
        ];
        assert_eq!(
            binden(&kopf(0x8086, 0x100E, 0x020000), &tafel),
            Some("netz-e1000")
        );
        assert_eq!(
            binden(&kopf(0x1AF4, 0x1000, 0x020000), &tafel),
            Some("netz")
        );
        // Umgekehrt: ohne ID-Zeile erwischt die Klassenzeile beide.
        assert_eq!(
            binden(&kopf(0x8086, 0x100E, 0x020000), &tafel[1..]),
            Some("netz")
        );
    }

    #[test]
    fn tauschbeweis_dieselbe_zeile_fuer_beide_netze() {
        // M17-2-Kern: die Standard-Tafel bindet e1000 und virtio-net gleich.
        let tafel = treiber_tafel();
        let e1000 = binden(&kopf(0x8086, 0x100E, 0x020000), &tafel);
        let virtio = binden(&kopf(0x1AF4, 0x1000, 0x020000), &tafel);
        assert_eq!(e1000, Some("netz"));
        assert_eq!(
            virtio, e1000,
            "Gerätetausch: dieselbe Bindung, kein Sonderweg"
        );
    }

    #[test]
    fn tafel_reihenfolge_genau_vor_grob() {
        let tafel = treiber_tafel();
        assert_eq!(
            binden(&kopf(0x8086, 0x5845, 0x010802), &tafel),
            Some("nvme")
        );
        assert_eq!(
            binden(&kopf(0x8086, 0x2922, 0x010601), &tafel),
            Some("ahci")
        );
        assert_eq!(
            binden(&kopf(0x8086, 0x2926, 0x01018A), &tafel),
            Some("masse")
        );
        assert_eq!(binden(&kopf(0x8086, 0x2668, 0x040300), &tafel), Some("ton"));
        assert_eq!(binden(&kopf(0x8086, 0x293A, 0x0C0320), &tafel), Some("usb"));
        assert_eq!(
            binden(&kopf(0x8086, 0x29C0, 0x060000), &tafel),
            Some("bruecke")
        );
        assert_eq!(
            binden(&kopf(0x8086, 0x2918, 0x060100), &tafel),
            Some("bruecke")
        );
        assert_eq!(
            binden(&kopf(0x1234, 0x1112, 0x038000), &tafel),
            Some("bildwerk")
        );
    }

    #[test]
    fn vga_bleibt_ohne_bindung_und_nennt_seine_klasse() {
        // Der GOP-Kopf der Firmware wird nicht angefasst (M5-1-Lehre).
        let tafel = treiber_tafel();
        assert_eq!(binden(&kopf(0x1234, 0x1111, 0x030000), &tafel), None);
        let mut inventar = Inventar::neu();
        let karte = inventar.aufnehme(
            ort(0, 2, 0),
            kopf(0x1234, 0x1111, 0x030000),
            Vec::new(),
            &tafel,
        );
        assert_eq!(karte.treiber, None);
        assert_eq!(karte.grund, Some(KarteGrund::KeinTreiber));
        assert!(karte.zeile().contains("kein Treiber — Klasse 030000"));
    }

    #[test]
    fn klassen_wort_ist_ascii_und_kennt_usb_progifs() {
        assert_eq!(
            klassen_wort(&kopf(0x8086, 0x29C0, 0x060000)),
            "Wirtsbruecke"
        );
        assert_eq!(
            klassen_wort(&kopf(0x1234, 0x1112, 0x038000)),
            "Sonderanzeige"
        );
        for (progif, name) in [
            (0x00u8, "USB UHCI"),
            (0x10, "USB OHCI"),
            (0x20, "USB EHCI"),
            (0x30, "USB xHCI"),
        ] {
            let k = kopf(0x8086, 0x293A, 0x0C0300 | u32::from(progif));
            assert_eq!(klassen_wort(&k), name);
        }
        let fremd = kopf(0, 0, 0x0B1234);
        assert_eq!(klassen_wort(&fremd), "Klasse 0b1234");
    }

    #[test]
    fn erfindung_zaehlt_bindet_und_berichtet() {
        let tafel = treiber_tafel();
        let mut inventar = Inventar::neu();
        let stuecke = [
            (ort(0x00, 0x00, 0), kopf(0x8086, 0x29C0, 0x060000)), // Wirtsbruecke
            (ort(0x00, 0x02, 0), kopf(0x1234, 0x1111, 0x030000)), // VGA — Firmware
            (ort(0x00, 0x1F, 0), kopf(0x8086, 0x2918, 0x060100)), // ISA-Bruecke
            (ort(0x00, 0x1F, 2), kopf(0x8086, 0x2922, 0x010601)), // ich9-ahci
            (ort(0x00, 0x1B, 0), kopf(0x8086, 0x2668, 0x040300)), // intel-hda
            (ort(0x00, 0x1D, 7), kopf(0x8086, 0x293A, 0x0C0320)), // ich9-usb-ehci
            (ort(0x02, 0x00, 0), kopf(0x8086, 0x100E, 0x020000)), // e1000
            (ort(0x03, 0x00, 0), kopf(0x1234, 0x1112, 0x038000)), // secondary-vga
        ];
        for (o, k) in stuecke {
            inventar.aufnehme(o, k, Vec::new(), &tafel);
        }
        assert_eq!(inventar.zaehlen(), 8);
        assert_eq!(
            inventar.gebundene(),
            7,
            "nur der VGA-Kopf bleibt ungebunden"
        );
        assert_eq!(
            inventar.bestand()[0],
            ("bruecke", 2),
            "Erstbegegnung: Wirtsbruecke"
        );
        assert!(inventar.bestand().contains(&("netz", 1)));
        assert!(inventar.bestand().contains(&("bildwerk", 1)));
        let zeilen = inventar.zeilen();
        assert_eq!(zeilen.len(), 8);
        assert!(zeilen[6].contains("02:00.0 8086:100e"));
        assert!(zeilen[6].contains("Treiber 'netz'"));
        assert_eq!(
            inventar.zusammenfassung(),
            "Inventar: 8 Geraete, 7 gebunden — bruecke 2, ahci 1, ton 1, usb 1, netz 1, bildwerk 1"
        );
    }

    #[test]
    fn sortiere_stellt_bus_reihenfolge_her() {
        let tafel = treiber_tafel();
        let mut inventar = Inventar::neu();
        inventar.aufnehme(
            ort(0x02, 0x00, 0),
            kopf(0x8086, 0x100E, 0x020000),
            Vec::new(),
            &tafel,
        );
        inventar.aufnehme(
            ort(0x00, 0x1F, 2),
            kopf(0x8086, 0x2922, 0x010601),
            Vec::new(),
            &tafel,
        );
        inventar.aufnehme(
            ort(0x00, 0x00, 0),
            kopf(0x8086, 0x29C0, 0x060000),
            Vec::new(),
            &tafel,
        );
        inventar.sortiere();
        let orte: Vec<String> = inventar.karten().iter().map(|k| k.ort.text()).collect();
        assert_eq!(orte, vec!["00:00.0", "00:1f.2", "02:00.0"]);
    }

    #[test]
    fn bars_kurz_und_vollstaendig_in_der_zeile() {
        let tafel = treiber_tafel();
        let mut inventar = Inventar::neu();
        let bars = vec![
            bar(
                0,
                BarTyp::Speicher {
                    breit: false,
                    vorholbar: false,
                },
                0xE000_0000,
                512 << 20,
            ),
            bar(4, BarTyp::EingangAusgabe, 0xC000, 64),
        ];
        inventar.aufnehme(
            ort(0, 0x1F, 2),
            kopf(0x8086, 0x2922, 0x010601),
            bars,
            &tafel,
        );
        assert_eq!(
            inventar.zeilen()[0],
            "  00:1f.2 8086:2922    AHCI-Controller — Treiber 'ahci' [mem32 0xe0000000+536870912, io 0xc000+64]"
        );
    }

    #[test]
    fn unvermessene_bar_erscheint_ohne_plus() {
        // Groesse 0 (Ist-Wort ohne Vermessung) faehlt in der Klammer
        // kommentarlos — die Zeile erfindet keine Groesse.
        let tafel = treiber_tafel();
        let mut inventar = Inventar::neu();
        let bars = vec![crate::pci::bar_ist(0, 0xE000_0004).expect("BAR")];
        inventar.aufnehme(ort(0, 1, 0), kopf(0x1234, 0x1112, 0x038000), bars, &tafel);
        assert!(inventar.zeilen()[0].contains("[mem64 0xe0000000]"));
    }

    #[test]
    fn leeres_inventar_meldet_sich_ehrlich() {
        let inventar = Inventar::neu();
        assert!(inventar.zeilen().is_empty());
        assert_eq!(
            inventar.zusammenfassung(),
            "Inventar: 0 Geraete, 0 gebunden — ohne Bindung"
        );
    }

    #[test]
    fn tauschbeweis_bindung_und_faehigkeit_trennen_sich() {
        // M17-2-Kern: dieselbe Bindung trifft beide Netze, die Fähigkeit
        // unterscheidet — e1000 darf angefasst werden, virtio-net nicht.
        let tafel = treiber_tafel();
        let e1000 = kopf(0x8086, 0x100E, 0x020000);
        let virtio = kopf(0x1AF4, 0x1000, 0x020000);
        assert_eq!(binden(&e1000, &tafel), Some("netz"));
        assert_eq!(binden(&virtio, &tafel), Some("netz"));
        assert!(kann_treiben("netz", &e1000), "e1000 fährt Ross' Netz-Code");
        assert!(
            !kann_treiben("netz", &virtio),
            "Gerätetausch: virtio-net bindet, bleibt aber ohne Treiber-Hand"
        );
    }

    #[test]
    fn netz_faehigkeit_kennt_e1000_und_82599() {
        // M22-1: zwei Kerne, zwei benannte Chips. Der 82599ES fährt Ross'
        // zweiten Kern (`neun_zehn`) — Bindung wie beim e1000 nach Klasse,
        // Fähigkeit nach exakter Vendor:Device-Zeile. Andere ixgbe-Köpfe
        // (z. B. 82598: 8086:151D) bleiben ohne Zeile benannte Absage.
        assert!(
            kann_treiben("netz", &kopf(0x8086, 0x10FB, 0x020000)),
            "82599ES fährt Ross' zweiten Netz-Kern"
        );
        assert!(
            !kann_treiben("netz", &kopf(0x8086, 0x151D, 0x020000)),
            "fremder ixgbe-Kopf ohne eigene Zeile bleibt ohne Treiber-Hand"
        );
    }

    #[test]
    fn faehigkeit_nvme_und_ton_sind_klassengetrieben() {
        // NVMe/HDA herstellerunabhängig: fremde Vendor:Device, gleiche Klasse.
        assert!(kann_treiben("nvme", &kopf(0x144D, 0xA808, 0x010802)));
        assert!(kann_treiben("ton", &kopf(0x10DE, 0x0001, 0x040300)));
        // Falsche Klasse => keine Fähigkeit, trotz gleichen Namens.
        assert!(!kann_treiben("nvme", &kopf(0x144D, 0xA808, 0x010601)));
    }

    #[test]
    fn usb_faehigkeit_kennt_nur_xhci() {
        // M18-2: alle USB-Controller binden als `usb`, doch Ross' gebauter
        // Code ist ein xHCI-Code — nur Progif 30h fährt, der Rest bleibt
        // benannte Absage (OhneHand), nie ein Blindgriff ins OHCI/EHCI-Raster.
        let tafel = treiber_tafel();
        let xhci = kopf(0x1B36, 0x000D, 0x0C0330); // qemu-xhci (QEMU 10, 0Ch/03h/30h)
        let ehci = kopf(0x8086, 0x293A, 0x0C0320); // ich9-usb-ehci
        let uhci = kopf(0x8086, 0x7061, 0x0C0300); // ich9-usb-uhci
        assert_eq!(binden(&xhci, &tafel), Some("usb"));
        assert_eq!(binden(&ehci, &tafel), Some("usb"));
        assert_eq!(binden(&uhci, &tafel), Some("usb"));
        assert!(
            kann_treiben("usb", &xhci),
            "xHCI fährt Ross' eigenen Treiber"
        );
        assert!(!kann_treiben("usb", &ehci), "EHCI bleibt ohne Treiber-Hand");
        assert!(!kann_treiben("usb", &uhci), "UHCI bleibt ohne Treiber-Hand");
    }

    #[test]
    fn fremder_treibername_hat_keine_faehigkeit() {
        // Ein Treiber ohne eigene Fähigkeits-Zeile (z. B. bruecke/masse) kann
        // nichts antreiben — kann_treiben ist nie ein Blindgriff.
        assert!(!kann_treiben("bruecke", &kopf(0x8086, 0x29C0, 0x060000)));
        assert!(!kann_treiben("masse", &kopf(0x8086, 0x2926, 0x01018A)));
    }

    #[test]
    fn karte_am_liefert_die_bootzeit_entcheidung() {
        let tafel = treiber_tafel();
        let mut inventar = Inventar::neu();
        inventar.aufnehme(
            ort(0, 3, 0),
            kopf(0x8086, 0x100E, 0x020000),
            Vec::new(),
            &tafel,
        );
        let fund = inventar.karte_am(ort(0, 3, 0)).expect("Karte am Ort");
        assert_eq!(fund.treiber, Some("netz"));
        assert!(
            inventar.karte_am(ort(0, 9, 0)).is_none(),
            "fremder Ort bleibt leer"
        );
    }
}
