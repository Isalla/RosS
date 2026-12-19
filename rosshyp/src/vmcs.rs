//! VMCS-Füllplan (M6-1): was der Kernel in welchen Schlitz schreibt.
//!
//! Das Innere eines VMCS ist **geheim** — die Software darf nur VMCLEAR
//! rufen und Felder per VMWRITE/VMREAD (Feldkodierung aus Anhang B des
//! SDM) anfassen. Ross legt darum keinen Byte-Plan an, sondern einen
//! **Füllplan**: Liste von (Kodierung, Wert), dazu die zwei doppelten
//! Wörter, die der Prozessor selbst verwaltet (Kennung, Abbruch).
//!
//! Die Kodierungen sind dem Sourcespiegel `vmx.h` entnommen (`enum
//! vmcs_field`, Zeilen 216 ff., master, Stand 19.12.2026); die Werte der
//! Zugriffsbytes folgen der Konvention flacher 64-Bit-Segmente (CS mit L,
//! Daten ohne, TR/LDTR unbenutzbar).

/// Ein Feld: Kodierung (wie VMWRITE sie will) und Name fürs Protokoll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feld {
    pub kodierung: u32,
    pub name: &'static str,
}

/// Doppelwort 0 (Kennung) und 1 (Abbruch) verwaltet der Prozessor —
/// mehr weiß Ross über die Bytes nicht, und mehr braucht er nicht.
pub const VMCS_KOPF_WOERTER: usize = 2;
/// VMCLEAR und VMXON verlangen seitengereine Bereiche; die Kopf-Wörter
/// stehen an den ersten acht Bytes.
pub const VMCS_BAUSTEINLEERE: usize = 8;

/// Das Kennungs-Wort aus Basic Bits 30:0 — Bit 31 ist der Schatten-VMCS
/// -Schalter, den Ross nie setzt.
pub fn kopf_wort(vmcs_kennung: u32) -> u32 {
    vmcs_kennung & 0x7FFF_FFFF
}

/// Zugriffsbytes (Access Rights) für flache Segmente.
pub mod zugriff {
    /// Code, ausführbar, Typ 0xB, DPL 0, G, **L** (64-Bit-Modus).
    pub const CS: u32 = 0xA09B;
    /// Daten, schreibbar, Typ 0x3, DPL 0, G.
    pub const DATEN: u32 = 0xC093;
    /// Unbenutzbar (Bit 16) — TR/LDTR ohne Task.
    pub const UNBENUTZBAR: u32 = 0x10000;
}

/// Die Felder, die Ross schreibt oder liest (Namen = Sourcespiegel).
#[rustfmt::skip]
pub const FELDER: &[Feld] = &[
    // 16-Bit-Steuerung
    Feld { kodierung: 0x0000_0000, name: "VPID" },
    // 16-Bit-Gast (Selector)
    Feld { kodierung: 0x0000_0800, name: "GAST_ES" },
    Feld { kodierung: 0x0000_0802, name: "GAST_CS" },
    Feld { kodierung: 0x0000_0804, name: "GAST_SS" },
    Feld { kodierung: 0x0000_0806, name: "GAST_DS" },
    Feld { kodierung: 0x0000_0808, name: "GAST_FS" },
    Feld { kodierung: 0x0000_080a, name: "GAST_GS" },
    Feld { kodierung: 0x0000_080c, name: "GAST_LDTR" },
    Feld { kodierung: 0x0000_080e, name: "GAST_TR" },
    // 16-Bit-Wirt (Selector)
    Feld { kodierung: 0x0000_0c00, name: "WIRT_ES" },
    Feld { kodierung: 0x0000_0c02, name: "WIRT_CS" },
    Feld { kodierung: 0x0000_0c04, name: "WIRT_SS" },
    Feld { kodierung: 0x0000_0c06, name: "WIRT_DS" },
    Feld { kodierung: 0x0000_0c08, name: "WIRT_FS" },
    Feld { kodierung: 0x0000_0c0a, name: "WIRT_GS" },
    Feld { kodierung: 0x0000_0c0c, name: "WIRT_TR" },
    // 64-Bit-Steuerung
    Feld { kodierung: 0x0000_2000, name: "IO_BITMAP_A" },
    Feld { kodierung: 0x0000_2002, name: "IO_BITMAP_B" },
    Feld { kodierung: 0x0000_2004, name: "MSR_BITMAP" },
    Feld { kodierung: 0x0000_2012, name: "VIRT_APIC" },
    Feld { kodierung: 0x0000_201a, name: "EPT_POINTER" },
    Feld { kodierung: 0x0000_2800, name: "VMCS_LINK" },
    Feld { kodierung: 0x0000_2806, name: "GAST_EFER" },
    Feld { kodierung: 0x0000_280a, name: "GAST_PDPTR0" },
    Feld { kodierung: 0x0000_2c00, name: "WIRT_PAT" },
    Feld { kodierung: 0x0000_2c02, name: "WIRT_EFER" },
    Feld { kodierung: 0x0000_2c04, name: "WIRT_PERF" },
    // 64-Bit-Ablesen
    Feld { kodierung: 0x0000_2400, name: "GAST_PHYSIK" },
    // 32-Bit-Steuerung
    Feld { kodierung: 0x0000_4000, name: "NADEL_STEUER" },
    Feld { kodierung: 0x0000_4002, name: "TRIEB_STEUER" },
    Feld { kodierung: 0x0000_4004, name: "AUSNAHME_BILD" },
    Feld { kodierung: 0x0000_400a, name: "KR3_ZAEHLER" },
    Feld { kodierung: 0x0000_400c, name: "AUSE_STEUER" },
    Feld { kodierung: 0x0000_4012, name: "EIN_STEUER" },
    Feld { kodierung: 0x0000_4016, name: "EIN_UNTERBRECHUNG" },
    Feld { kodierung: 0x0000_401a, name: "EIN_BEFEHLESLAENGE" },
    Feld { kodierung: 0x0000_401e, name: "TRIEB_ZWEIT" },
    // 32-Bit-Ablesen
    Feld { kodierung: 0x0000_4400, name: "BEFEHLS_FEHLER" },
    Feld { kodierung: 0x0000_4402, name: "AUSE_GRUND" },
    Feld { kodierung: 0x0000_4404, name: "AUSE_UNTERBRECHUNG" },
    Feld { kodierung: 0x0000_440c, name: "AUSE_BEFEHLESLAENGE" },
    // 32-Bit-Gast
    Feld { kodierung: 0x0000_4800, name: "GAST_ES_LIMIT" },
    Feld { kodierung: 0x0000_4802, name: "GAST_CS_LIMIT" },
    Feld { kodierung: 0x0000_4804, name: "GAST_SS_LIMIT" },
    Feld { kodierung: 0x0000_4806, name: "GAST_DS_LIMIT" },
    Feld { kodierung: 0x0000_4808, name: "GAST_FS_LIMIT" },
    Feld { kodierung: 0x0000_480a, name: "GAST_GS_LIMIT" },
    Feld { kodierung: 0x0000_480c, name: "GAST_LDTR_LIMIT" },
    Feld { kodierung: 0x0000_480e, name: "GAST_TR_LIMIT" },
    Feld { kodierung: 0x0000_4810, name: "GAST_GDTR_LIMIT" },
    Feld { kodierung: 0x0000_4812, name: "GAST_IDTR_LIMIT" },
    Feld { kodierung: 0x0000_4814, name: "GAST_ES_AR" },
    Feld { kodierung: 0x0000_4816, name: "GAST_CS_AR" },
    Feld { kodierung: 0x0000_4818, name: "GAST_SS_AR" },
    Feld { kodierung: 0x0000_481a, name: "GAST_DS_AR" },
    Feld { kodierung: 0x0000_481c, name: "GAST_FS_AR" },
    Feld { kodierung: 0x0000_481e, name: "GAST_GS_AR" },
    Feld { kodierung: 0x0000_4820, name: "GAST_LDTR_AR" },
    Feld { kodierung: 0x0000_4822, name: "GAST_TR_AR" },
    Feld { kodierung: 0x0000_4824, name: "GAST_BLOCKIERUNG" },
    Feld { kodierung: 0x0000_4826, name: "GAST_TAETIGKEIT" },
    Feld { kodierung: 0x0000_482a, name: "GAST_SYSENTER_CS" },
    Feld { kodierung: 0x0000_482e, name: "PREEMPTION_TAKT" },
    // 32-Bit-Wirt
    Feld { kodierung: 0x0000_4c00, name: "WIRT_SYSENTER_CS" },
    // Steuerung Maske/Schatten
    Feld { kodierung: 0x0000_6000, name: "KR0_MASKE" },
    Feld { kodierung: 0x0000_6002, name: "KR4_MASKE" },
    Feld { kodierung: 0x0000_6004, name: "KR0_SCHATTEN" },
    Feld { kodierung: 0x0000_6006, name: "KR4_SCHATTEN" },
    // Natürliche Gäste
    Feld { kodierung: 0x0000_6400, name: "AUSE_MELDEZETTEL" },
    Feld { kodierung: 0x0000_640a, name: "GAST_LINEARE" },
    // Natürliche Gast-Zustände
    Feld { kodierung: 0x0000_6800, name: "GAST_KR0" },
    Feld { kodierung: 0x0000_6802, name: "GAST_KR3" },
    Feld { kodierung: 0x0000_6804, name: "GAST_KR4" },
    Feld { kodierung: 0x0000_6806, name: "GAST_ES_BASIS" },
    Feld { kodierung: 0x0000_6808, name: "GAST_CS_BASIS" },
    Feld { kodierung: 0x0000_680a, name: "GAST_SS_BASIS" },
    Feld { kodierung: 0x0000_680c, name: "GAST_DS_BASIS" },
    Feld { kodierung: 0x0000_680e, name: "GAST_FS_BASIS" },
    Feld { kodierung: 0x0000_6810, name: "GAST_GS_BASIS" },
    Feld { kodierung: 0x0000_6812, name: "GAST_LDTR_BASIS" },
    Feld { kodierung: 0x0000_6814, name: "GAST_TR_BASIS" },
    Feld { kodierung: 0x0000_6816, name: "GAST_GDTR_BASIS" },
    Feld { kodierung: 0x0000_6818, name: "GAST_IDTR_BASIS" },
    Feld { kodierung: 0x0000_681c, name: "GAST_STACK" },
    Feld { kodierung: 0x0000_681e, name: "GAST_ANWEISUNG" },
    Feld { kodierung: 0x0000_6820, name: "GAST_STATUS" },
    Feld { kodierung: 0x0000_6824, name: "GAST_SYSENTER_STACK" },
    Feld { kodierung: 0x0000_6826, name: "GAST_SYSENTER_ANW" },
    // Natürliche Wirt-Zustände
    Feld { kodierung: 0x0000_6c00, name: "WIRT_KR0" },
    Feld { kodierung: 0x0000_6c02, name: "WIRT_KR3" },
    Feld { kodierung: 0x0000_6c04, name: "WIRT_KR4" },
    Feld { kodierung: 0x0000_6c06, name: "WIRT_FS_BASIS" },
    Feld { kodierung: 0x0000_6c08, name: "WIRT_GS_BASIS" },
    Feld { kodierung: 0x0000_6c0a, name: "WIRT_TR_BASIS" },
    Feld { kodierung: 0x0000_6c0c, name: "WIRT_GDTR_BASIS" },
    Feld { kodierung: 0x0000_6c0e, name: "WIRT_IDTR_BASIS" },
    Feld { kodierung: 0x0000_6c10, name: "WIRT_SYSENTER_STACK" },
    Feld { kodierung: 0x0000_6c12, name: "WIRT_SYSENTER_ANW" },
    Feld { kodierung: 0x0000_6c14, name: "WIRT_STACK" },
    Feld { kodierung: 0x0000_6c16, name: "WIRT_ANWEISUNG" },
];

/// Der Name einer Kodierung — ` "?"` für Unbekanntes.
pub fn feld_name(kodierung: u32) -> &'static str {
    match FELDER.iter().find(|f| f.kodierung == kodierung) {
        Some(f) => f.name,
        None => "?",
    }
}

/// Obergrenze der Füllung — 96 Schlitze sind mehr, als Ross braucht.
pub const PLAN_MAX: usize = 96;

/// Der Füllplan: (Kodierung, Wert), in Schreibreihenfolge.
#[derive(Debug, Clone)]
pub struct Plan {
    schlitze: [(u32, u64); PLAN_MAX],
    anzahl: usize,
}

/// Vorprüfung des geplanten VM-Eintrags: findet jeden Verstoß gegen die
/// Eintritts-Prüfliste, bevor der Prozessor es mit VMfail tut.
#[derive(Debug, PartialEq, Eq)]
pub enum EingangsGrund {
    /// Ein Pflichtfeld fehlt im Plan.
    FeldFehlt(&'static str),
    /// IA-32e-Bit (Entry Bit 9) fehlt in der Entry-Steuerung.
    KeinIa32e,
    /// Gast-CR4 trägt nicht VMXE (Bit 13) — VM-entry wäre illegal.
    GastK4OhneVmx,
    /// Gast-CR0 trägt nicht PE und ET (Bits 0 und 4).
    GastK0Falsch,
    /// RFLAGS Bit 1 muss gesetzt sein.
    StatusBitFehlt,
    /// EPT-Zeiger fehlt oder trägt keinen Speicher-Typ/Page-Walk.
    EptZeigerFalsch,
}

impl Plan {
    pub const fn neu() -> Plan {
        Plan {
            schlitze: [(0, 0); PLAN_MAX],
            anzahl: 0,
        }
    }

    /// Feld schreiben (überschreibt den früheren Wert, wenn vorhanden).
    pub fn schreibe(&mut self, kodierung: u32, wert: u64) -> bool {
        for (k, v) in self.schlitze[..self.anzahl].iter_mut() {
            if *k == kodierung {
                *v = wert;
                return true;
            }
        }
        if self.anzahl >= PLAN_MAX {
            return false;
        }
        self.schlitze[self.anzahl] = (kodierung, wert);
        self.anzahl += 1;
        true
    }

    pub fn eintraege(&self) -> &[(u32, u64)] {
        &self.schlitze[..self.anzahl]
    }

    pub fn wert(&self, kodierung: u32) -> Option<u64> {
        self.schlitze[..self.anzahl]
            .iter()
            .find(|(k, _)| *k == kodierung)
            .map(|(_, v)| *v)
    }

    /// Die Einrittspflichten des Ross-Gastes (IA-32e mit EPT).
    pub fn pruefe_eingang(&self) -> Result<(), EingangsGrund> {
        for pflicht in [
            vmcs_feld::NADEL_STEUER,
            vmcs_feld::TRIEB_STEUER,
            vmcs_feld::AUSE_STEUER,
            vmcs_feld::EIN_STEUER,
            vmcs_feld::EPT_POINTER,
            vmcs_feld::GAST_KR0,
            vmcs_feld::GAST_KR4,
            vmcs_feld::GAST_STATUS,
            vmcs_feld::GAST_ANWEISUNG,
            vmcs_feld::GAST_STACK,
            vmcs_feld::GAST_CS,
            vmcs_feld::GAST_SS,
            vmcs_feld::WIRT_RIP,
            vmcs_feld::WIRT_STACK,
        ] {
            if self.wert(pflicht).is_none() {
                return Err(EingangsGrund::FeldFehlt(feld_name(pflicht)));
            }
        }
        let ein = self.wert(vmcs_feld::EIN_STEUER).unwrap_or(0) as u32;
        if ein & (1 << 9) == 0 {
            return Err(EingangsGrund::KeinIa32e);
        }
        let k4 = self.wert(vmcs_feld::GAST_KR4).unwrap_or(0);
        if k4 & (1 << 13) == 0 {
            return Err(EingangsGrund::GastK4OhneVmx);
        }
        let k0 = self.wert(vmcs_feld::GAST_KR0).unwrap_or(0);
        if k0 & 0x11 != 0x11 {
            return Err(EingangsGrund::GastK0Falsch);
        }
        let rflags = self.wert(vmcs_feld::GAST_STATUS).unwrap_or(0);
        if rflags & (1u64 << 1) == 0 {
            return Err(EingangsGrund::StatusBitFehlt);
        }
        let eptp = self.wert(vmcs_feld::EPT_POINTER).unwrap_or(0);
        if eptp & 0b111 == 0 || (eptp >> 3) & 0b111 == 0 {
            return Err(EingangsGrund::EptZeigerFalsch);
        }
        Ok(())
    }
}

/// Kurznamen der Pflichtfelder als Konstanten (Kodierungen aus `FELDER`).
pub mod vmcs_feld {
    pub const VPID: u32 = 0x0000_0000;
    pub const IO_BITMAP_A: u32 = 0x0000_2000;
    pub const IO_BITMAP_B: u32 = 0x0000_2002;
    pub const MSR_BITMAP: u32 = 0x0000_2004;
    pub const EPT_POINTER: u32 = 0x0000_201a;
    pub const VMCS_LINK: u32 = 0x0000_2800;
    pub const GAST_EFER: u32 = 0x0000_2806;
    pub const WIRT_PAT: u32 = 0x0000_2c00;
    pub const WIRT_EFER: u32 = 0x0000_2c02;
    pub const WIRT_PERF: u32 = 0x0000_2c04;
    pub const NADEL_STEUER: u32 = 0x0000_4000;
    pub const TRIEB_STEUER: u32 = 0x0000_4002;
    pub const AUSNAHME_BILD: u32 = 0x0000_4004;
    pub const KR3_ZAEHLER: u32 = 0x0000_400a;
    pub const AUSE_STEUER: u32 = 0x0000_400c;
    pub const EIN_STEUER: u32 = 0x0000_4012;
    pub const EIN_UNTERBRECHUNG: u32 = 0x0000_4016;
    pub const TRIEB_ZWEIT: u32 = 0x0000_401e;
    pub const AUSE_GRUND: u32 = 0x0000_4402;
    pub const PREEMPTION_TAKT: u32 = 0x0000_482e;
    pub const GAST_KR0: u32 = 0x0000_6800;
    pub const GAST_KR3: u32 = 0x0000_6802;
    pub const GAST_KR4: u32 = 0x0000_6804;
    pub const GAST_STACK: u32 = 0x0000_681c;
    pub const GAST_ANWEISUNG: u32 = 0x0000_681e;
    pub const GAST_STATUS: u32 = 0x0000_6820;
    pub const WIRT_KR0: u32 = 0x0000_6c00;
    pub const WIRT_KR3: u32 = 0x0000_6c02;
    pub const WIRT_KR4: u32 = 0x0000_6c04;
    pub const WIRT_STACK: u32 = 0x0000_6c14;
    pub const WIRT_RIP: u32 = 0x0000_6c16;
    pub const GAST_CS: u32 = 0x0000_0802;
    pub const GAST_SS: u32 = 0x0000_0804;
}
