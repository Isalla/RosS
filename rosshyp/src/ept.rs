//! Extended Page Tables (M6-1): die Gast-Speicher-Landkarte.
//!
//! Ross mappt den Gast-Speicher **identisch** (Gast-Physik = Wirt-Physik)
//! in Stufen von 2 MiB — groß genug für den Beweispfad, klein genug für
//! ehrliche Grenzen. RAM-Seiten tragen WB und Recht(e); die Fenster für
//! Postkasten und Bildstreifen tragen UC **ohne** Ausführung — der Gast
//! malt in Speicher, er springt nicht hinein.
//!
//! Die Tafel liegt als flaches Bild vor (PML4, dann die PDPT-Seiten und
//! je genutztem 1-GiB-Rahmen eine PD-Seite), damit der Kernel sie auf einen
//! Schwung in seitengereine Blätter schreiben kann und der Host jede
//! Stufe nachprüfen kann. Ein PML4-Eintrag deckt 512 GiB ab; ein PDPT-Eintrag
//! deckt einen GiB-Rahmen ab, dessen PD-Seite 512 Einträge zu je 2 MiB trägt.

extern crate alloc;
use alloc::vec;
use alloc::vec::Vec;

/// Größe einer Tafelseite.
pub const SEITE: usize = 4096;
/// 2 MiB — die Stufe der Identität.
pub const STUFE: u64 = 2 * 1024 * 1024;

/// Eintrags-Bits (Sourcespiegel `vmx.h`/SDM Vol 3C).
pub mod eintrag {
    pub const LESEN: u64 = 1;
    pub const SCHREIBEN: u64 = 2;
    pub const AUSFUEHREN: u64 = 4;
    /// Speicher-Typ-Bits (5:3): Write Back.
    pub const WB: u64 = 6 << 3;
    /// Ignore-PAT (Bit 6) — bei UC Pflicht.
    pub const IPAT: u64 = 1 << 6;
    /// Riesige Seite (Bit 7) — nur in der PD-Stufe.
    pub const RIESEN: u64 = 1 << 7;
    pub const RWX: u64 = 7;
}

/// Ein UC-Fenster (2 MiB) ohne Ausführung: Postkasten, Bildstreifen.
/// Fenster dürfen auch inmitten des RAM liegen — ihr UC-Recht **überlagert**
/// das WB-Recht der RAM-Stufe (der Wirt liest den Postkasten nur, wenn er
/// nicht im Cache versickert).
pub const FENSTER: u64 = eintrag::LESEN | eintrag::SCHREIBEN | eintrag::IPAT | eintrag::RIESEN;
/// RAM: WB, lesend, schreibend, ausführend.
pub const RAM: u64 = eintrag::WB | eintrag::RWX | eintrag::RIESEN;

#[derive(Debug, PartialEq, Eq)]
pub enum EptGrund {
    /// Basis nicht seitengerein.
    BasisFalsch,
    /// Die RAM-Obergrenze ist Null oder liegt nicht auf einer 2-MiB-Stufe.
    RamStufeFalsch,
    /// Die Raum-Obergrenze liegt unter der RAM-Obergrenze oder nicht auf
    /// einer Stufe.
    RaumStufeFalsch,
    /// Ein Fenster liegt nicht auf einer Stufe, fehlt im Raum oder steht
    /// auf Seite Null.
    FensterFalsch,
    /// Die Tafel würde den Rahmen sprengen (Deckel: 1024 Seiten — je
    /// 1-GiB-Rahmen eine PD-Seite, dazu PML4 und die PDPT-Seiten).
    ZuViel,
    /// Gast-Physik oder Basis überragen den 48-Bit-Rahmen.
    PhysikRahmen,
}

/// Die gebaute Tafel: flaches Bild aus `seitenanzahl` Seiten zu je 512
/// Einträgen; Seite 0 ist die PML4.
#[derive(Debug, Clone)]
pub struct Ept {
    pub bild: Vec<u64>,
    pub seitenanzahl: usize,
    /// Zahl der belegten 1-GiB-Rahmen; sie bestimmt den Rückleseweg.
    pub rahmen_anzahl: usize,
}

/// Zahl der 1-GiB-Rahmen, die bis `bis` (ausschließlich) gebraucht werden.
fn rahmen_bis(bis: u64) -> usize {
    ((bis + (1u64 << 30) - 1) >> 30) as usize
}

impl Ept {
    /// Baue die Identitäts-Tafel: RAM `[0, ram_bis)` als WB, der Rest des
    /// Raums `[ram_bis, raum_bis)` als UC (Firmware-Code liegt im RAM,
    /// Bildstreifen und Gerätefenster wohnen darüber — der Wirt braucht
    /// beides in der Root), dazu UC-Fenster, die das RAM-Recht überlagern.
    /// `basis` ist die künftige physische Lage der Bildseiten (seitengerein).
    ///
    /// M6-3 `umlenkung`: `Some((phys, seiten))` legt die Gast-Seiten
    /// `[0, seiten·4 KiB)` NICHT auf sich selbst, sondern versetzt auf
    /// `phys` — das Gast-Blatt wohnt frei vergeben, der Blob aber spricht
    /// seine Ringe mit absoluten Adressen von Null an (docs/22 §M6-3).
    /// Die Null-Stufe wird dafür in 4-KiB-Einträgen gespiegelt (WB, RWX),
    /// der Rest der Stufe bleibt Identität. `None` = reines M6-2b-Verhalten.
    ///
    /// M6-3b `loch`: `Some(anfang)` laesst die 2-MiB-Stufe bei `anfang`
    /// (2 MiB-gerade, ueber dem RAM) ganz unbelegt — kein Eintrag, kein
    /// Recht. Wer sie anfasst, steigt mit Grund 48 aus: so wird das
    /// Geraetefenster des Tonmoduls (docs/22 §M6-3) zur MMIO-Falle, ohne
    /// dass Ross je ein Stueck echten Blech dahinter abbildet.
    pub fn baue(
        basis: u64,
        ram_bis: u64,
        raum_bis: u64,
        fenster: &[u64],
        umlenkung: Option<(u64, usize)>,
        loch: Option<u64>,
    ) -> Result<Ept, EptGrund> {
        if !basis.is_multiple_of(SEITE as u64) {
            return Err(EptGrund::BasisFalsch);
        }
        if ram_bis == 0 || !ram_bis.is_multiple_of(STUFE) {
            return Err(EptGrund::RamStufeFalsch);
        }
        if raum_bis < ram_bis || !raum_bis.is_multiple_of(STUFE) || raum_bis > 1u64 << 48 {
            return Err(EptGrund::RaumStufeFalsch);
        }
        if basis >= 1u64 << 48 {
            return Err(EptGrund::PhysikRahmen);
        }
        if let Some((phys, seiten)) = umlenkung {
            if !phys.is_multiple_of(SEITE as u64)
                || seiten == 0
                || seiten > 512
                || phys >= 1u64 << 48
            {
                // Nur die Null-Stufe ist umlenkbar — die einzige Stufe,
                // die der Blob mit absoluten Zeilen je braucht (docs/22).
                return Err(EptGrund::FensterFalsch);
            }
        }
        if let Some(anfang) = loch {
            if !anfang.is_multiple_of(STUFE) || anfang < ram_bis || anfang >= raum_bis {
                // Das Loch sitzt in der UC-Stufe ueber dem RAM; ein Fenster
                // oder gar RAM darf es nicht verdecken koennen.
                return Err(EptGrund::FensterFalsch);
            }
        }

        let mut rahmen_anzahl = rahmen_bis(raum_bis.max(ram_bis));
        for &ab in fenster {
            if !ab.is_multiple_of(STUFE) || ab == 0 || ab >= raum_bis {
                return Err(EptGrund::FensterFalsch);
            }
            rahmen_anzahl = rahmen_anzahl.max((ab >> 30) as usize + 1);
        }
        // PML4 + eine PDPT-Seite je 512 GiB + eine PD-Seite je GiB-Rahmen
        // + eine PT-Seite für die Null-Stufe bei Umlenkung (M6-3).
        let pdpt_seiten = rahmen_anzahl.div_ceil(512);
        let seiten = 1 + pdpt_seiten + rahmen_anzahl + usize::from(umlenkung.is_some());
        if seiten > 1024 {
            return Err(EptGrund::ZuViel);
        }

        let mut bild = vec![0u64; seiten * 512];
        let pdpt_seite = |p: usize| basis + (1 + p) as u64 * SEITE as u64;
        let pd_seite = |r: usize| basis + (1 + pdpt_seiten + r) as u64 * SEITE as u64;
        let pt_seite = basis + (1 + pdpt_seiten + rahmen_anzahl) as u64 * SEITE as u64;

        // PML4: ein Eintrag je 512-GiB-Bereich, nicht je GiB-Rahmen.
        for (p, eintrag) in bild[..pdpt_seiten].iter_mut().enumerate() {
            *eintrag = pdpt_seite(p) | eintrag::RWX;
        }
        // PDPT: 512 Einträge je Seite; jeder zeigt auf die PD des eigenen
        // 1-GiB-Rahmens (512 × 2 MiB).
        for r in 0..rahmen_anzahl {
            let p = r / 512;
            let slot = r % 512;
            bild[(1 + p) * 512 + slot] = pd_seite(r) | eintrag::RWX;
        }
        // PD: erst der Raum als UC, dann das RAM als WB darüber, zuletzt
        // die Fenster als UC über allem — wer zuletzt legt, bestimmt das
        // Speicher-Recht der Stufe. Das Loch (M6-3b) bleibt unbelegt:
        // keine Stufe, die antwortet, also jede Berührung ein Ausstieg.
        let loch_stufe = loch.map(|anfang| anfang / STUFE);
        for stufe in 0..(raum_bis / STUFE) {
            if Some(stufe) == loch_stufe {
                continue;
            }
            lege(bild.as_mut_slice(), pdpt_seiten, stufe * STUFE, FENSTER);
        }
        for stufe in 0..(ram_bis / STUFE) {
            lege(bild.as_mut_slice(), pdpt_seiten, stufe * STUFE, RAM);
        }
        for &ab in fenster {
            if Some(ab / STUFE) == loch_stufe {
                // Ein Fenster, das ins Loch will, wuerde die Falle
                // zupflastern — unvereinbar.
                return Err(EptGrund::FensterFalsch);
            }
            lege(bild.as_mut_slice(), pdpt_seiten, ab, FENSTER);
        }
        if let Some((phys, seiten)) = umlenkung {
            // Null-Stufe in 4-KiB-Einträgen: die ersten `seiten` Gast-Seiten
            // wohnen versetzt auf `phys`, der Rest der Stufe bleibt eigene
            // Adresse — alles WB wie das RAM umher. Der PD-Eintrag 0 des
            // Rahmens 0 verliert sein RIESEN-Bit und zeigt auf die PT.
            let pd_index = (1 + pdpt_seiten) * 512;
            bild[pd_index] = pt_seite | eintrag::RWX;
            let pt_anfang = (1 + pdpt_seiten + rahmen_anzahl) * 512;
            for s in 0..512usize {
                let stoff = if s < seiten {
                    phys + (s as u64) * SEITE as u64
                } else {
                    (s as u64) * SEITE as u64
                };
                bild[pt_anfang + s] = stoff | eintrag::WB | eintrag::RWX;
            }
        }
        Ok(Ept {
            bild,
            seitenanzahl: seiten,
            rahmen_anzahl,
        })
    }

    /// Der EPT-Pointer fürs VMCS: PML4-Basis | WB (Bits 2:0 = 6) |
    /// Page-Walk 4 (Bits 5:3 = 3) — zusammen `basis | 0x1E`. Er ist eine
    /// reine Zahl; `self` braucht er nicht, aber die Form hält den Kern.
    pub fn zeiger(basis: u64) -> u64 {
        basis | 0x1E
    }

    /// Rücklesepfad: der PD-Eintrag für eine gast-physische Adresse
    /// (`None`, wenn die Stelle außerhalb der Tafel oder ungenutzt ist).
    pub fn stufe_fuer(&self, phys: u64) -> Option<u64> {
        let r = (phys >> 30) as usize;
        if r >= self.rahmen_anzahl {
            return None;
        }
        let eintrag = self.pd_eintrag(phys);
        if eintrag == 0 {
            None
        } else {
            Some(eintrag)
        }
    }

    /// Der rohe PD-Eintrag (0 = ungenutzt). Bei Umlenkung (M6-3) traegt
    /// Eintrag 0 keinen RIESEN-Vermerk, sondern eine PT-Seite.
    pub fn pd_eintrag(&self, phys: u64) -> u64 {
        let pdpt_seiten = self.rahmen_anzahl.div_ceil(512);
        let r = (phys >> 30) as usize;
        let slot = ((phys >> 21) & 511) as usize;
        self.bild[(1 + pdpt_seiten + r) * 512 + slot]
    }
}

/// Schreibe einen PD-Eintrag für eine Stufenadresse.
fn lege(bild: &mut [u64], pdpt_seiten: usize, phys: u64, flags: u64) {
    let r = (phys >> 30) as usize;
    let slot = ((phys >> 21) & 511) as usize;
    bild[(1 + pdpt_seiten + r) * 512 + slot] = phys | flags;
}
