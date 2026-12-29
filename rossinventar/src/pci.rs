//! Grenzgeprüfter Blick in den PCI-Konfigurationsraum (§13-Tor 2, docs/35).
//!
//! Das Crate sieht den Konfigraum **nur als Byte-Scheibe**, die die Kernel-Naht
//! (M17-1) über EFI-PciIo vorliest. Alles hier rechnet an dieser Scheibe:
//! Kopf-Felder, BAR-Plan und BAR-Deutung, Capability-Ketten. Geschrieben wird
//! nichts — die BAR-Vermessung (alle Einsen reinschreiben, Maske zurücklesen)
//! ist Sache der Naht; dieses Modul **deutet** das Wertepaar.
//!
//! Muster aus M6-Tor F5: jede Adressarithmetik `checked_*`, jede Schleife mit
//! äußerer Kappe, jeder Fremdwert nur über Grenzen — nie über Namen oder
//! Wahrscheinlichkeiten (§17).

use alloc::vec::Vec;

/// Länge des Standard-Kopfs eines Type-0-/Type-1-Configraums.
/// Die Kernel-Naht (M17-1) liest genau so viele Bytes pro Gerät.
pub const KOPF_LEN: usize = 64;
/// Äußerste Kappe der Capability-Kette (Spec: max. 48; wir kürzen früher).
const KETTEN_KAPPE: usize = 40;

// Verschiebungen im Standardkopf (alle Werte Little-Endian, PCI-Spec kap. 6).
const ORT_HERSTELLER: usize = 0x00;
const ORT_PRODUKT: usize = 0x02;
const ORT_BEFEHL: usize = 0x04;
const ORT_STATUS: usize = 0x06;
const ORT_REVISION: usize = 0x08;
/// Klassen-Code (Spec 4.1.5): Byte 09h = Prog IF, 0Ah = Sub-Class, 0Bh = Base-Class.
const ORT_PROGIF: usize = 0x09;
const ORT_UNTERKLASSE: usize = 0x0a;
const ORT_BASISKLASSE: usize = 0x0b;
const ORT_KOPFTYP: usize = 0x0e;
const ORT_BAR_ANFANG: usize = 0x10;
const ORT_KAP_ZEIGER: usize = 0x34;
/// Status-Bit „Capabilities-Liste vorhanden".
const STATUS_KAP_LISTE: u16 = 1 << 4;

/// Die im Inventar unterschiedenen Kopf-Eigenschaften eines Geräts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Klassen {
    /// 06h/00h — Wirtsbrücke (north bridge, q35: 8086:29c0).
    Wirtsbruecke,
    /// 06h/01h — ISA-Brücke (Südbrücken-Anhang).
    IsaBruecke,
    /// 06h/04h — PCI-zu-PCI-Brücke.
    PciBruecke,
    /// 01h/06h — AHCI-Controller (q35: ich9-ahci).
    Ahci,
    /// 01h/08h — NVMe-Controller.
    NVMe,
    /// 02h/00h — Ethernet-Controller (e1000, virtio-net).
    Ethernet,
    /// 03h/00h — VGA-Anzeige.
    Vga,
    /// 03h/80h — sonstige Anzeige (q35: secondary-vga).
    Sonderanzeige,
    /// 04h/03h — HD-Audio (intel-hda).
    HdAudio,
    /// 0Ch/03h — USB-Controller (UHCI/OHCI/EHCI/xHCI nach Progif).
    Usb,
    /// Unbekannt — die Karte trägt den rohen Klassenwert als Grund (S-3).
    Anders,
}

/// Kopf-Felder eines PCI-Geräts, gelesen aus der Scheibe; **kein** Vertrauen
/// in die Werte — leere Slots (`0000h`/`FFFFh`) sind hier schon aussortiert.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Kopf {
    pub hersteller: u16,
    pub produkt: u16,
    pub befehl: u16,
    pub status: u16,
    pub revision: u8,
    pub basisklasse: u8,
    pub unterklasse: u8,
    pub progif: u8,
    /// Bit 7: Mehrfunktion; Maske 0x7F: Kopf-Aufbau (0 = Endpunkt, 1 = Brücke).
    pub kopftyp: u8,
}

impl Kopf {
    /// Liest den Standardkopf aus der Scheibe. `None` bei zu kurzer Scheibe
    /// oder leerem Slot (Hersteller `0000h` oder `FFFFh` — die PCI-Spec
    /// verbietet beide als reale Kennungen).
    #[must_use]
    pub fn aus(scheibe: &[u8]) -> Option<Kopf> {
        if scheibe.len() < KOPF_LEN {
            return None;
        }
        let hersteller = kurz_wort(scheibe, ORT_HERSTELLER)?;
        if hersteller == 0x0000 || hersteller == 0xFFFF {
            return None;
        }
        Some(Kopf {
            hersteller,
            produkt: kurz_wort(scheibe, ORT_PRODUKT)?,
            befehl: kurz_wort(scheibe, ORT_BEFEHL)?,
            status: kurz_wort(scheibe, ORT_STATUS)?,
            revision: scheibe[ORT_REVISION],
            unterklasse: scheibe[ORT_UNTERKLASSE],
            basisklasse: scheibe[ORT_BASISKLASSE],
            progif: scheibe[ORT_PROGIF],
            kopftyp: scheibe[ORT_KOPFTYP],
        })
    }

    /// Das 24-Bit-Klassen-Tripel (Basis << 16 | Sub << 8 | Progif).
    #[must_use]
    pub fn tripel(&self) -> u32 {
        (u32::from(self.basisklasse) << 16)
            | (u32::from(self.unterklasse) << 8)
            | u32::from(self.progif)
    }

    /// Kopf-Aufbau ohne das Mehrfunktion-Bit (0 = Endpunkt, 1 = Brücke).
    #[must_use]
    pub fn aufbau(&self) -> u8 {
        self.kopftyp & 0x7f
    }

    #[must_use]
    pub fn mehrfunktion(&self) -> bool {
        self.kopftyp & 0x80 != 0
    }

    /// True, wenn die Capability-Kette laut Statuswort existieren kann.
    #[must_use]
    pub fn kap_liste(&self) -> bool {
        self.status & STATUS_KAP_LISTE != 0
    }

    /// Die erfundene Klasse — grobes Raster für Report und Bindung.
    #[must_use]
    pub fn klasse(&self) -> Klassen {
        match (self.basisklasse, self.unterklasse) {
            (0x06, 0x00) => Klassen::Wirtsbruecke,
            (0x06, 0x01) => Klassen::IsaBruecke,
            (0x06, 0x04) => Klassen::PciBruecke,
            (0x01, 0x06) => Klassen::Ahci,
            (0x01, 0x08) => Klassen::NVMe,
            (0x02, 0x00) => Klassen::Ethernet,
            (0x03, 0x00) => Klassen::Vga,
            (0x03, 0x80) => Klassen::Sonderanzeige,
            (0x04, 0x03) => Klassen::HdAudio,
            (0x0c, 0x03) => Klassen::Usb,
            _ => Klassen::Anders,
        }
    }
}

/// Typ eines BAR-Slots (PCI-Spec kap. 6.2.5.1: die Typ-Bits stecken im Ist-Wert).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarTyp {
    /// Memory-MAP: `breit` = 64-Bit-Slot (der Folgeslot gehört dazu),
    /// `vorholbar` = Prefetch.
    Speicher { breit: bool, vorholbar: bool },
    /// IO-Port-Raum.
    EingangAusgabe,
}

/// Ein vermessener BAR: Slot, Typ, Basis und Größe in Bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bar {
    pub slot: u8,
    pub typ: BarTyp,
    pub basis: u64,
    pub groesse: u64,
}

/// Typ-Bits des Ist-Worts (Bit 0: IO; Bits 1..2 Speicher-Typ; Bit 3: Prefetch).
#[must_use]
pub fn bar_typ(ist: u32) -> BarTyp {
    if ist & 1 != 0 {
        BarTyp::EingangAusgabe
    } else {
        BarTyp::Speicher {
            breit: (ist >> 1) & 3 == 0b10,
            vorholbar: ist & 8 != 0,
        }
    }
}

/// Konfigraum-Offset des BAR-Slots `nr` (0..=5).
#[must_use]
pub fn bar_ort(nr: u8) -> Option<usize> {
    (nr < 6).then(|| ORT_BAR_ANFANG + 4 * usize::from(nr))
}

/// Der Partner-Slot eines 64-Bit-Speicher-BARs: hat Slot `nr` das Breit-Bit,
/// gehört `nr + 1` zum Paar und darf nie einzeln geplant werden.
#[must_use]
pub fn bar_partner(nr: u8) -> Option<u8> {
    (nr < 5).then_some(nr + 1)
}

/// Deutet das Wertepaar einer BAR-Vermessung (Ist-Wort, zurückgelesene Maske)
/// in Basis und Größe. `None` bei unsinniger Maske — ein Slot, der auf die
/// Frage nach der Größe alles zurückgibt oder nichts, wird verworfen (S-3).
#[must_use]
pub fn bar_messen(ist: u32, rueck: u32) -> Option<Bar> {
    let typ = bar_typ(ist);
    let slot_basis = match typ {
        BarTyp::EingangAusgabe => u64::from(ist & !3),
        BarTyp::Speicher { .. } => u64::from(ist & !0xF),
    };
    let maske = match typ {
        BarTyp::EingangAusgabe => rueck & !3,
        BarTyp::Speicher { .. } => rueck & !0xF,
    };
    // Rueckgabe Null in allen Adress-Bits: nichts geantwortet — verwerfen.
    if maske == 0 {
        return None;
    }
    let groesse = u64::from((!maske).wrapping_add(1));
    Some(Bar {
        slot: 0,
        typ,
        basis: slot_basis,
        groesse,
    })
}

/// Deutet ein 64-Bit-BAR-Paar (unteres + oberes Wort von Ist und Maske).
#[must_use]
pub fn bar_messen_breit(
    ist_unten: u32,
    ist_oben: u32,
    rueck_unten: u32,
    rueck_oben: u32,
) -> Option<Bar> {
    let voll_rueck = (u64::from(rueck_oben) << 32) | u64::from(rueck_unten & !0xF);
    // Nichts geantwortet (alle Adress-Bits 0) — verwerfen; die Größe 2^64
    // wäre nicht darstellbar und ohnehin unsinnig.
    if voll_rueck == 0 {
        return None;
    }
    let basis = (u64::from(ist_oben) << 32) | u64::from(ist_unten & !0xF);
    let groesse = (!voll_rueck).wrapping_add(1);
    Some(Bar {
        slot: 0,
        typ: BarTyp::Speicher {
            breit: true,
            vorholbar: ist_unten & 8 != 0,
        },
        basis,
        groesse,
    })
}

/// Grund, warum ein BAR-Plan nicht erstellt werden konnte (S-3: benannt).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlanGrund {
    /// Scheibe kürzer als der Standardkopf.
    ScheibeZuKurz,
    /// Kopf-Aufbau != 0 (Endpunkt) — Brücken planscht die Naht separat.
    KopfAufbauFremd,
}

/// Deutet den **Ist-Wort** eines BAR-Slots ohne Vermessung (Bestandsmeldung):
/// Typ und Basis aus dem Konfigurationswort, Größe 0 heißt „nicht vermessen".
pub fn bar_ist(slot: u8, ist: u32) -> Option<Bar> {
    if ist == 0 {
        return None;
    }
    let typ = bar_typ(ist);
    let basis = match typ {
        BarTyp::EingangAusgabe => u64::from(ist & !3),
        BarTyp::Speicher { .. } => u64::from(ist & !0xF),
    };
    Some(Bar {
        slot,
        typ,
        basis,
        groesse: 0,
    })
}

/// Plant die belegten BAR-Slots eines Type-0-Kopfs: leer gelassene Slots
/// (`Ist-Wort == 0`) fehlen, 64-Bit-Paare belegen nur den Unter-Slot.
pub fn bar_plan(scheibe: &[u8], kopf: &Kopf) -> Result<Vec<u8>, PlanGrund> {
    if scheibe.len() < KOPF_LEN {
        return Err(PlanGrund::ScheibeZuKurz);
    }
    if kopf.aufbau() != 0 {
        return Err(PlanGrund::KopfAufbauFremd);
    }
    let mut plan = Vec::new();
    let mut slot = 0u8;
    while slot < 6 {
        let ort = bar_ort(slot).expect("Slot-Grenze oben geprueft");
        let ist = lang_wort(scheibe, ort).unwrap_or(0);
        if ist != 0 {
            plan.push(slot);
            if matches!(bar_typ(ist), BarTyp::Speicher { breit: true, .. }) {
                // Der Partner-Slot gehört zum Paar und nie allein.
                slot += 1;
            }
        }
        slot += 1;
    }
    Ok(plan)
}

/// Ein Eintrag der Capability-Kette: Ort im Konfigraum und Kennung.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Kap {
    pub ort: u8,
    pub kennung: u8,
}

/// Geht die Capability-Kette ab — mit gültig-Bit-Pflicht, Adressgrenzen
/// (0x40..Scheibenende), gerundeten Zeigern und äußeren Kappe (§13-Tor 2).
/// Eine kaputte Kette bricht schweigend ab; der Bestand bis dahin ist echt.
#[must_use]
pub fn kaps(scheibe: &[u8], kopf: &Kopf) -> Vec<Kap> {
    let mut liste = Vec::new();
    if !kopf.kap_liste() || scheibe.len() <= ORT_KAP_ZEIGER {
        return liste;
    }
    let mut ort = scheibe[ORT_KAP_ZEIGER] & 0xFC;
    for _ in 0..KETTEN_KAPPE {
        // Ein Kopf braucht Kennung (ort) + Zeiger (ort+1), und alles liegt
        // jenseits des Standardkopfs.
        let ende = match usize::from(ort).checked_add(1) {
            Some(e) if usize::from(ort) >= 0x40 && e < scheibe.len() => e,
            _ => break,
        };
        let kennung = scheibe[usize::from(ort)];
        if kennung == 0 {
            break;
        }
        liste.push(Kap { ort, kennung });
        let weiter = scheibe[ende] & 0xFC;
        if weiter == 0 || weiter == ort {
            break;
        }
        ort = weiter;
    }
    liste
}

/// Kleiner grenzgeprüfter Little-Endian-Leser für 2 Byte.
fn kurz_wort(scheibe: &[u8], ort: usize) -> Option<u16> {
    let ende = ort.checked_add(2)?;
    let felder = scheibe.get(ort..ende)?;
    Some(u16::from_le_bytes([felder[0], felder[1]]))
}

/// Liest ein 4-Byte-Feld (Little-Endian) — grenzgeprüft.
#[must_use]
pub fn lang_wort(scheibe: &[u8], ort: usize) -> Option<u32> {
    let ende = ort.checked_add(4)?;
    let felder = scheibe.get(ort..ende)?;
    Some(u32::from_le_bytes([
        felder[0], felder[1], felder[2], felder[3],
    ]))
}

#[cfg(test)]
mod prüfe {
    use super::*;
    use alloc::vec;

    /// Baut einen 64-Byte-Standardkopf: Kennungen, Klasse als 24-Bit-Tripel,
    /// Kopf-Aufbau und Status nach Wunsch; Rest Null.
    fn kopf_scheibe(hersteller: u16, produkt: u16, tripel: u32, aufbau: u8) -> [u8; 64] {
        let mut ka = [0u8; 64];
        ka[0..2].copy_from_slice(&hersteller.to_le_bytes());
        ka[2..4].copy_from_slice(&produkt.to_le_bytes());
        ka[8] = 0x01; // Revision
        ka[9] = (tripel & 0xFF) as u8; // Prog IF
        ka[10] = ((tripel >> 8) & 0xFF) as u8; // Unterklasse
        ka[11] = ((tripel >> 16) & 0xFF) as u8; // Basisklasse
        ka[0x0E] = aufbau;
        ka
    }

    #[test]
    fn leere_slots_sind_keine_geraete() {
        for hersteller in [0x0000u16, 0xFFFF] {
            let scheibe = kopf_scheibe(hersteller, 0x1234, 0x020000, 0);
            assert_eq!(
                Kopf::aus(&scheibe),
                None,
                "Slot {hersteller:04x} muss leer sein"
            );
        }
    }

    #[test]
    fn zu_kurze_scheibe_ist_kein_kopf() {
        let scheibe = [0u8; 32];
        assert_eq!(Kopf::aus(&scheibe), None);
    }

    #[test]
    fn kopf_liest_e1000_und_mehrfunktion() {
        let mut scheibe = kopf_scheibe(0x8086, 0x100E, 0x020000, 0);
        scheibe[0x06] = 0x10; // Status: Kap-Liste
        let kopf = Kopf::aus(&scheibe).expect("echter Kopf");
        assert_eq!((kopf.hersteller, kopf.produkt), (0x8086, 0x100E));
        assert_eq!(kopf.tripel(), 0x020000);
        assert_eq!(kopf.klasse(), Klassen::Ethernet);
        assert!(kopf.kap_liste());
        assert!(!kopf.mehrfunktion());
        scheibe[0x0E] = 0x81; // Brueckenkopf, Mehrfunktion
        let bruecke = Kopf::aus(&scheibe).expect("Brueckenkopf");
        assert_eq!(bruecke.aufbau(), 1);
        assert!(bruecke.mehrfunktion());
    }

    #[test]
    fn klassen_raster_kennt_die_q35_koepfe() {
        let faelle: [(u32, Klassen); 9] = [
            (0x060000, Klassen::Wirtsbruecke),
            (0x060100, Klassen::IsaBruecke),
            (0x060400, Klassen::PciBruecke),
            (0x010601, Klassen::Ahci),
            (0x010802, Klassen::NVMe),
            (0x030000, Klassen::Vga),
            (0x038000, Klassen::Sonderanzeige),
            (0x040300, Klassen::HdAudio),
            (0x0C0320, Klassen::Usb),
        ];
        for (tripel, erwartet) in faelle {
            let scheibe = kopf_scheibe(0x1234, 0x1111, tripel, 0);
            let kopf = Kopf::aus(&scheibe).unwrap();
            assert_eq!(kopf.klasse(), erwartet, "Tripel {tripel:06x}");
        }
        let fremd = Kopf::aus(&kopf_scheibe(0x1234, 1, 0x0B1234, 0)).unwrap();
        assert_eq!(fremd.klasse(), Klassen::Anders);
    }

    #[test]
    fn bar_typ_liesst_die_typ_bits() {
        assert_eq!(
            bar_typ(0xE0000000),
            BarTyp::Speicher {
                breit: false,
                vorholbar: false
            }
        );
        assert_eq!(
            bar_typ(0xE0000008),
            BarTyp::Speicher {
                breit: false,
                vorholbar: true
            }
        );
        assert_eq!(
            bar_typ(0x10000004),
            BarTyp::Speicher {
                breit: true,
                vorholbar: false
            }
        );
        assert_eq!(
            bar_typ(0x1000000C),
            BarTyp::Speicher {
                breit: true,
                vorholbar: true
            }
        );
        assert_eq!(bar_typ(0x0000C001), BarTyp::EingangAusgabe);
    }

    #[test]
    fn bar_messen_deutet_32_bit_speicher() {
        // 512 MiB BAR bei 0xE000_0000: Maske laesst Bits 29..31 stehen.
        let bar = bar_messen(0xE0000008, 0xE0000008).expect("BAR");
        assert_eq!(bar.basis, 0xE0000000);
        assert_eq!(bar.groesse, 512 * 1024 * 1024);
        assert_eq!(
            bar.typ,
            BarTyp::Speicher {
                breit: false,
                vorholbar: true
            }
        );
    }

    #[test]
    fn bar_messen_deutet_io_port() {
        // 64 Byte IO-Raum: Bits 6..31 implementiert.
        let bar = bar_messen(0x0000C001, 0xFFFFFFC1).expect("IO-BAR");
        assert_eq!(bar.basis, 0xC000);
        assert_eq!(bar.groesse, 64);
        assert_eq!(bar.typ, BarTyp::EingangAusgabe);
    }

    #[test]
    fn bar_messen_verwirft_stumme_slots() {
        assert_eq!(bar_messen(0xE0000000, 0x00000000), None);
        assert_eq!(bar_messen_breit(0x00000004, 0x00000001, 0, 0), None);
    }

    #[test]
    fn bar_messen_breit_zaehlt_64_bit_paare() {
        // 16 MiB bei 0x1_0800_0000: Maske unten 0xFF00_000C, oben alles 1.
        let bar =
            bar_messen_breit(0x0800000C, 0x00000001, 0xFF00000C, 0xFFFFFFFF).expect("Breit-BAR");
        assert_eq!(bar.basis, 0x1_0800_0000);
        assert_eq!(bar.groesse, 16 * 1024 * 1024);
        assert_eq!(
            bar.typ,
            BarTyp::Speicher {
                breit: true,
                vorholbar: true
            }
        );
    }

    #[test]
    fn bar_ist_meldet_zuweisung_ohne_groesse() {
        // Die Naht (M17-1) meldet ungemessene BARs mit Ist-Wort: Typ und
        // Basis aus dem Konfigurationswort, Groesse 0 = "nicht vermessen".
        let bar = bar_ist(0, 0xE000_0008).expect("BAR");
        assert_eq!(bar.basis, 0xE000_0000);
        assert_eq!(bar.groesse, 0);
        assert!(matches!(
            bar.typ,
            BarTyp::Speicher {
                breit: false,
                vorholbar: true
            }
        ));
        assert_eq!(bar_ist(0, 0), None);
        assert_eq!(bar_ist(0, 0x0000_C001).unwrap().typ, BarTyp::EingangAusgabe);
    }

    #[test]
    fn bar_plan_ueberspringt_den_partner_slot() {
        let mut scheibe = kopf_scheibe(0x1AF4, 0x1041, 0x020000, 0);
        scheibe[0x10..0x14].copy_from_slice(&0xE0000000u32.to_le_bytes()); // mem32
        scheibe[0x14..0x18].copy_from_slice(&0x10000004u32.to_le_bytes()); // mem64 unten
        scheibe[0x18..0x1C].copy_from_slice(&0x00000001u32.to_le_bytes()); // mem64 oben (Paar!)
                                                                           // Slot 3 leer (0), Slot 4 IO.
        scheibe[0x20..0x24].copy_from_slice(&0x0000C001u32.to_le_bytes());
        let kopf = Kopf::aus(&scheibe).unwrap();
        let plan = bar_plan(&scheibe, &kopf).expect("Plan");
        assert_eq!(plan, vec![0, 1, 4], "Partner-Slot 2 und Leer-Slots fehlen");
    }

    #[test]
    fn bar_plan_sagt_nein_zu_brueckenkopf_und_knappheit() {
        let bruecke = kopf_scheibe(0x8086, 0x29C0, 0x060400, 1);
        let kopf = Kopf::aus(&bruecke).unwrap();
        assert_eq!(bar_plan(&bruecke, &kopf), Err(PlanGrund::KopfAufbauFremd));
        let kurz = [0u8; 16];
        assert_eq!(bar_plan(&kurz, &kopf), Err(PlanGrund::ScheibeZuKurz));
    }

    fn kap_scheibe(kette: &[(u8, u8, u8)]) -> [u8; 256] {
        // Kette: (Ort, Kennung, naechster Zeiger).
        let mut scheibe = [0u8; 256];
        scheibe[..2].copy_from_slice(&0x1234u16.to_le_bytes()); // damit der Slot nicht leer heißt
        scheibe[0x06] = 0x10; // Status: Kap-Liste da
        if let Some((erster, _, _)) = kette.first() {
            scheibe[0x34] = *erster;
        }
        for (ort, kennung, weiter) in kette {
            let anfang = usize::from(*ort);
            scheibe[anfang] = *kennung;
            scheibe[anfang + 1] = *weiter;
        }
        scheibe
    }

    #[test]
    fn kaps_geht_die_kette_bis_zum_ende() {
        let scheibe = kap_scheibe(&[(0x40, 1, 0x48), (0x48, 5, 0x80), (0x80, 0x11, 0)]);
        let kopf = Kopf::aus(&scheibe).unwrap();
        let liste = kaps(&scheibe, &kopf);
        assert_eq!(
            liste,
            vec![
                Kap {
                    ort: 0x40,
                    kennung: 1
                },
                Kap {
                    ort: 0x48,
                    kennung: 5
                },
                Kap {
                    ort: 0x80,
                    kennung: 0x11
                },
            ]
        );
    }

    #[test]
    fn kaps_ohne_statusbit_bleibt_die_kette_zu() {
        let scheibe = kap_scheibe(&[(0x40, 1, 0x48), (0x48, 5, 0)]);
        let mut kopf = Kopf::aus(&scheibe).unwrap();
        kopf.status = 0; // Kap-Liste laut Statuswort: keine
        assert!(kaps(&scheibe, &kopf).is_empty());
    }

    #[test]
    fn kaps_kappt_selbstbezug_und_ausser_grenze() {
        // Selbstbezug: ein Eintrag, dann Ende — keine Endlosschleife.
        let scheibe = kap_scheibe(&[(0x40, 1, 0x40)]);
        let kopf = Kopf::aus(&scheibe).unwrap();
        assert_eq!(kaps(&scheibe, &kopf).len(), 1);
        // Zeiger ins Niemandsland (ueber die Scheibe hinaus): nichts gefunden.
        let mut scheibe = [0u8; 64];
        scheibe[..2].copy_from_slice(&0x1234u16.to_le_bytes());
        scheibe[0x06] = 0x10;
        scheibe[0x34] = 0xF8; // 0xF8+1 liegt jenseits von 64
        let kopf = Kopf::aus(&scheibe).unwrap();
        assert!(kaps(&scheibe, &kopf).is_empty());
        // Zeiger in den Standardkopf selbst (0x04): unzulaessig, abgebrochen.
        let mut scheibe = [0u8; 128];
        scheibe[..2].copy_from_slice(&0x1234u16.to_le_bytes());
        scheibe[0x06] = 0x10;
        scheibe[0x34] = 0x04;
        let kopf = Kopf::aus(&scheibe).unwrap();
        assert!(kaps(&scheibe, &kopf).is_empty());
    }

    #[test]
    fn kaps_aeussere_kappe_begrenzt_die_kette() {
        // 48 wohlgeformte Eintraege: die Kappe (40) schneidet ab, nie ausser.
        let mut scheibe = [0u8; 256];
        scheibe[..2].copy_from_slice(&0x1234u16.to_le_bytes());
        scheibe[0x06] = 0x10;
        scheibe[0x34] = 0x40;
        for i in 0..48usize {
            let ort = 0x40 + 4 * i;
            scheibe[ort] = 0x09;
            scheibe[ort + 1] = if i == 47 { 0 } else { (0x44 + 4 * i) as u8 };
        }
        let kopf = Kopf::aus(&scheibe).unwrap();
        assert_eq!(kaps(&scheibe, &kopf).len(), KETTEN_KAPPE);
    }

    #[test]
    fn lang_wort_ist_grenzgeprueft() {
        let scheibe = [1u8, 2, 3, 4, 5];
        assert_eq!(lang_wort(&scheibe, 0), Some(0x0403_0201));
        assert_eq!(lang_wort(&scheibe, 2), None);
        assert_eq!(lang_wort(&scheibe, usize::MAX - 1), None);
    }
}
