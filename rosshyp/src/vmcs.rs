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
    /// Unbenutzbar (Bit 16) — nur fuer den LDTR erlaubt. Der GAST-TR
    /// darf es NOT sein: KVMs `tr_valid` (vmx.c) verlangt im
    /// geschuetzten Modus einen echten TSS, sonst Einlassfehler 33.
    pub const UNBENUTZBAR: u32 = 0x10000;
    /// Vorhandener Task-Register: P (Bit 7), Typ 0xB (busy TSS, von
    /// KVM und CPU im 64-Bit-Modus akzeptiert), DPL 0. Der Eintrag
    /// muss nicht im Gast-GDT stehen — der Prozessor lade den TR bei
    /// VM-entry allein aus dem VMCS.
    pub const TSS: u32 = 0x8B;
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
    Feld { kodierung: 0x0000_2006, name: "AUSE_MSR_RUECK_ORT" },
    Feld { kodierung: 0x0000_2008, name: "AUSE_MSR_LADE_ORT" },
    Feld { kodierung: 0x0000_200a, name: "EIN_MSR_LADE_ORT" },
    Feld { kodierung: 0x0000_2012, name: "VIRT_APIC" },
    Feld { kodierung: 0x0000_201a, name: "EPT_POINTER" },
    Feld { kodierung: 0x0000_2800, name: "VMCS_LINK" },
    Feld { kodierung: 0x0000_2802, name: "GAST_DEBUGCTL" },
    Feld { kodierung: 0x0000_2804, name: "GAST_PAT" },
    Feld { kodierung: 0x0000_2806, name: "GAST_EFER" },
    Feld { kodierung: 0x0000_280a, name: "GAST_PDPTR0" },
    Feld { kodierung: 0x0000_280c, name: "GAST_PDPTR1" },
    Feld { kodierung: 0x0000_280e, name: "GAST_PDPTR2" },
    Feld { kodierung: 0x0000_2810, name: "GAST_PDPTR3" },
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
    Feld { kodierung: 0x0000_400e, name: "AUSE_MSR_RUECK_ZAEHLER" },
    Feld { kodierung: 0x0000_4010, name: "AUSE_MSR_LADE_ZAEHLER" },
    Feld { kodierung: 0x0000_4012, name: "EIN_STEUER" },
    Feld { kodierung: 0x0000_4014, name: "EIN_MSR_LADE_ZAEHLER" },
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
    // Natürliche Ausstiegs- und Gast-Felder
    Feld { kodierung: 0x0000_6400, name: "AUSE_QUALIFIK" },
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
    Feld { kodierung: 0x0000_681a, name: "GAST_DR7" },
    Feld { kodierung: 0x0000_681c, name: "GAST_STACK" },
    Feld { kodierung: 0x0000_681e, name: "GAST_ANWEISUNG" },
    Feld { kodierung: 0x0000_6820, name: "GAST_RFLAGS" },
    Feld { kodierung: 0x0000_6822, name: "GAST_ANHANGENDE_AUSNAHMEN" },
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

/// Obergrenze der Füllung — 128 Schlitze sind mehr, als Ross braucht
/// (der aktuelle Füllplan trägt 101 Einträge).
pub const PLAN_MAX: usize = 128;

/// Der Füllplan: (Kodierung, Wert), in Schreibreihenfolge.
#[derive(Debug, Clone)]
pub struct Plan {
    schlitze: [(u32, u64); PLAN_MAX],
    anzahl: usize,
    /// Setzt sich, wenn eine Schreibung wegen Plan-Überlauf verworfen
    /// wurde. Die Vorprüfung meldet es als `PlanZuGross` — kein Feld
    /// darf verschwinden, ohne dass der Einlass sich benennt (M6-5).
    ueberlauf: bool,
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
    /// Gast-CR4 trägt nicht PAE (Bit 5, 0x20) — Pflicht im IA-32e-Modus.
    GastK4OhnePae,
    /// Gast-CR0 trägt nicht PE und ET (Bits 0 und 4).
    GastK0Falsch,
    /// RFLAGS Bit 1 muss gesetzt sein.
    StatusBitFehlt,
    /// Der Gast-TR ist kein brauchbarer Task-Register — KVMs
    /// `tr_valid` verlangt: nicht unbenutzbar, Present, Typ 3 oder 11,
    /// TI-Bit (Selektor Bit 2) klar. Sonst synthetisiert KVM den
    /// Einlassfehler Grund 33 mit Folge 0.
    GastTrKeinTss,
    /// Der Wirt-TR fehlt oder taugt nicht: KVMs
    /// `nested_vmx_check_host_state` verwirft Selektor 0 (und jedes
    /// RPL-/TI-Bit) mit demselben synthetischen Einlassfehler 33,
    /// Folge 0 — auch wenn die UEFI-Firmware den TR nie lädt.
    WirtTrFehlend,
    /// EPT-Zeiger fehlt oder trägt keinen Speicher-Typ/Page-Walk.
    EptZeigerFalsch,
    /// Die Sekundärsteuerung trägt Bits, aber Bit 31 der ersten Hand
    /// (`CPU_BASED_ACTIVATE_SECONDARY_CONTROLS`) fehlt: der Wirt liest die
    /// zweite Hand dann gar nicht — EPT und UG wären Blindgänger und der
    /// Einlass endete als „ungültiger Gastzustand" (Grund 33, Folge 0).
    ZweitOhneAktivierung,
    /// In IA-32e verwirft die Hardware jeden Gast mit GDTR- oder
    /// IDTR-Schranke 0xFFFF (SDM 26.3.1.1) — ein Grund 33 ohne Folge,
    /// den keine Wirtsprüfung meldet, weil nur der Prozessor ihn kennt.
    TafelSchrankeReserviert,
    /// Der Gast-TSS mit Schranke 0xFFFFFFFF: Messung M6-1b(3) — die
    /// Hardware verwirft den Einlass in vmcs02 still (Grund 33, Folge
    /// 0), und keine Wirtsprüfung kennt sie. Die Gegenprobe der
    /// Abtast-Matrix traf genau und nur die TR-Schranke; die sieben
    /// anderen Segmenteschranken waren bei 0xFFFFFFFF harmlos.
    TrGrenzeReserviert,
    /// Kein CR0-Wert erfüllt die Rastung und den Gast-Wunsch zugleich.
    GastK0Unmoeglich,
    /// Kein CR4-Wert erfüllt die Rastung und den Gast-Wunsch zugleich.
    GastK4Unmoeglich,
    /// Der Füllplan hätte `PLAN_MAX` Schlitze überragt — Schreibungen
    /// wurden verworfen, der Einlass ist unvollständig (M6-5).
    PlanZuGross,
    /// Die zweite Bitmap-Seite (`io_bitmapa + 4096`) überragt den
    /// Zahlenrahmen — die Allokation liegt am Ende des Adressraums.
    BitmapRahmen,
}

impl Plan {
    pub const fn neu() -> Plan {
        Plan {
            schlitze: [(0, 0); PLAN_MAX],
            anzahl: 0,
            ueberlauf: false,
        }
    }

    /// Feld schreiben (überschreibt den früheren Wert, wenn vorhanden).
    /// Bei Überlauf wird die Schreibung verworfen und der Merker gesetzt.
    pub fn schreibe(&mut self, kodierung: u32, wert: u64) -> bool {
        for (k, v) in self.schlitze[..self.anzahl].iter_mut() {
            if *k == kodierung {
                *v = wert;
                return true;
            }
        }
        if self.anzahl >= PLAN_MAX {
            self.ueberlauf = true;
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
        if self.ueberlauf {
            return Err(EingangsGrund::PlanZuGross);
        }
        for pflicht in [
            vmcs_feld::NADEL_STEUER,
            vmcs_feld::TRIEB_STEUER,
            vmcs_feld::AUSE_STEUER,
            vmcs_feld::EIN_STEUER,
            vmcs_feld::EPT_POINTER,
            vmcs_feld::GAST_KR0,
            vmcs_feld::GAST_KR4,
            vmcs_feld::GAST_RFLAGS,
            vmcs_feld::GAST_ANWEISUNG,
            vmcs_feld::GAST_STACK,
            vmcs_feld::GAST_CS,
            vmcs_feld::GAST_SS,
            vmcs_feld::GAST_TR,
            vmcs_feld::GAST_TR_AR,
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
        // Wer eine zweite Hand schreibt, muss sie auch scharf geschaltet
        // haben — sonst liest der Wirt die Sekundärsteuerung nicht.
        let trieb = self.wert(vmcs_feld::TRIEB_STEUER).unwrap_or(0) as u32;
        let zweit = self.wert(vmcs_feld::TRIEB_ZWEIT).unwrap_or(0) as u32;
        if zweit != 0 && trieb & (1 << 31) == 0 {
            return Err(EingangsGrund::ZweitOhneAktivierung);
        }
        // IA-32e-Gast mit Tafelschranke 0xFFFF: der Prozessor verwirft
        // den Einlass still (Grund 33, Folge 0) — keine Wirtsprüfung.
        if self.wert(vmcs_feld::GAST_GDTR_LIMIT).unwrap_or(0) as u32 == 0xFFFF
            || self.wert(vmcs_feld::GAST_IDTR_LIMIT).unwrap_or(0) as u32 == 0xFFFF
        {
            return Err(EingangsGrund::TafelSchrankeReserviert);
        }
        // Gast-TSS mit Schranke 0xFFFFFFFF: Messung M6-1b(3) — nur diese
        // eine Schranke verwirft der Prozessor beim Einlass (Grund 33,
        // Folge 0); die Gegenprobe der Abtast-Matrix schloss die sieben
        // anderen Segmenteschranken aus.
        if self.wert(vmcs_feld::GAST_TR_LIMIT).unwrap_or(0) as u32 == 0xFFFF_FFFF {
            return Err(EingangsGrund::TrGrenzeReserviert);
        }
        let k4 = self.wert(vmcs_feld::GAST_KR4).unwrap_or(0);
        if k4 & (1 << 13) == 0 {
            return Err(EingangsGrund::GastK4OhneVmx);
        }
        if k4 & (1 << 5) == 0 {
            return Err(EingangsGrund::GastK4OhnePae);
        }
        let k0 = self.wert(vmcs_feld::GAST_KR0).unwrap_or(0);
        if k0 & 0x11 != 0x11 {
            return Err(EingangsGrund::GastK0Falsch);
        }
        let rflags = self.wert(vmcs_feld::GAST_RFLAGS).unwrap_or(0);
        if rflags & (1u64 << 1) == 0 {
            return Err(EingangsGrund::StatusBitFehlt);
        }
        let eptp = self.wert(vmcs_feld::EPT_POINTER).unwrap_or(0);
        if eptp & 0b111 == 0 || (eptp >> 3) & 0b111 == 0 {
            return Err(EingangsGrund::EptZeigerFalsch);
        }
        // Der Gast-TR ist der einzige Segment-Check, der auch auf der
        // Restricted-Bahn bleibt (vmx.c `tr_valid`): nicht unbenutzbar,
        // Present, Typ 3 oder 11, kein TI-Trick im Selektor. Mit
        // unbeschränktem Gast (UG, zählt erst mit Bit 31) überspringt KVM
        // die Prüfung — der Plan verlangt sie trotzdem, damit der Gast
        // auf beiden Bahntypen gültig ist. LDTR/FS/GS duerfen unbenutzbar
        // bleiben.
        let tr_sel = self.wert(vmcs_feld::GAST_TR).unwrap_or(0);
        let tr_ar = self.wert(vmcs_feld::GAST_TR_AR).unwrap_or(0);
        let tr_typ = (tr_ar as u32) & 0xF;
        if tr_ar & u64::from(zugriff::UNBENUTZBAR) != 0
            || tr_ar & 0x80 == 0
            || (tr_typ != 3 && tr_typ != 11)
            || tr_sel & 4 != 0
        {
            return Err(EingangsGrund::GastTrKeinTss);
        }
        // Der Wirt-TR ist dasselbe Pflichtfeld von oben her: KVM prüft
        // in `nested_vmx_check_host_state` Selektor != 0 und RPL/TI klar,
        // noch ehe der Gast-Zustand dran ist. Der Füllplan weicht auf den
        // Code-Selector aus, wenn die Firmware den TR nie lud.
        let wirt_tr = self.wert(vmcs_feld::WIRT_TR).unwrap_or(0);
        if wirt_tr == 0 || wirt_tr & 7 != 0 {
            return Err(EingangsGrund::WirtTrFehlend);
        }
        // Wer MSRs lädt, muss sie auch dabeihaben — die Steuerbits
        // bestimmen, welche naturalen Felder Pflicht sind (Einlass:
        // Pat = Bit 14, Efer = Bit 15; Auslass: Pat = 19, Efer = 21).
        if ein & (1 << 14) != 0 && self.wert(vmcs_feld::GAST_PAT).is_none() {
            return Err(EingangsGrund::FeldFehlt(feld_name(vmcs_feld::GAST_PAT)));
        }
        if ein & (1 << 15) != 0 && self.wert(vmcs_feld::GAST_EFER).is_none() {
            return Err(EingangsGrund::FeldFehlt(feld_name(vmcs_feld::GAST_EFER)));
        }
        let ause = self.wert(vmcs_feld::AUSE_STEUER).unwrap_or(0) as u32;
        if ause & (1 << 19) != 0 && self.wert(vmcs_feld::WIRT_PAT).is_none() {
            return Err(EingangsGrund::FeldFehlt(feld_name(vmcs_feld::WIRT_PAT)));
        }
        if ause & (1 << 21) != 0 && self.wert(vmcs_feld::WIRT_EFER).is_none() {
            return Err(EingangsGrund::FeldFehlt(feld_name(vmcs_feld::WIRT_EFER)));
        }
        Ok(())
    }
}

/// Kurznamen der Pflichtfelder als Konstanten (Kodierungen aus `FELDER`).
pub mod vmcs_feld {
    pub const VPID: u32 = 0x0000_0000;
    // 16-Bit-Gast-Selector
    pub const GAST_ES: u32 = 0x0000_0800;
    pub const GAST_DS: u32 = 0x0000_0806;
    pub const GAST_FS: u32 = 0x0000_0808;
    pub const GAST_GS: u32 = 0x0000_080a;
    pub const GAST_LDTR: u32 = 0x0000_080c;
    pub const GAST_TR: u32 = 0x0000_080e;
    // 16-Bit-Wirt-Selector
    pub const WIRT_ES: u32 = 0x0000_0c00;
    pub const WIRT_CS: u32 = 0x0000_0c02;
    pub const WIRT_SS: u32 = 0x0000_0c04;
    pub const WIRT_DS: u32 = 0x0000_0c06;
    pub const WIRT_FS: u32 = 0x0000_0c08;
    pub const WIRT_GS: u32 = 0x0000_0c0a;
    /// Der Task-Register des Wirtes: 0x0C0C. Der 16-Bit-Wirt-Bereich
    /// (ES 0C00, CS 0C02, SS 0C04, DS 0C06, FS 0C08, GS 0C0A) endet
    /// beim TR — ein Wirt-LDTR gibt es nicht. Nur der Gast-Bereich
    /// (0x08xx) führt LDTR 080C und TR 080E. Die Endung 0x0C0E ist
    /// reserviert; VMWRITE darauf verwirft KVM still.
    pub const WIRT_TR: u32 = 0x0000_0c0c;
    pub const IO_BITMAP_A: u32 = 0x0000_2000;
    pub const IO_BITMAP_B: u32 = 0x0000_2002;
    pub const MSR_BITMAP: u32 = 0x0000_2004;
    pub const AUSE_MSR_RUECK_ORT: u32 = 0x0000_2006;
    pub const AUSE_MSR_LADE_ORT: u32 = 0x0000_2008;
    pub const EIN_MSR_LADE_ORT: u32 = 0x0000_200a;
    pub const EPT_POINTER: u32 = 0x0000_201a;
    pub const VMCS_LINK: u32 = 0x0000_2800;
    pub const GAST_DEBUGCTL: u32 = 0x0000_2802;
    pub const GAST_PAT: u32 = 0x0000_2804;
    pub const GAST_EFER: u32 = 0x0000_2806;
    pub const GAST_PDPTR0: u32 = 0x0000_280a;
    pub const GAST_PDPTR1: u32 = 0x0000_280c;
    pub const GAST_PDPTR2: u32 = 0x0000_280e;
    pub const GAST_PDPTR3: u32 = 0x0000_2810;
    pub const WIRT_PAT: u32 = 0x0000_2c00;
    pub const WIRT_EFER: u32 = 0x0000_2c02;
    pub const WIRT_PERF: u32 = 0x0000_2c04;
    pub const NADEL_STEUER: u32 = 0x0000_4000;
    pub const TRIEB_STEUER: u32 = 0x0000_4002;
    pub const AUSNAHME_BILD: u32 = 0x0000_4004;
    pub const KR3_ZAEHLER: u32 = 0x0000_400a;
    pub const AUSE_STEUER: u32 = 0x0000_400c;
    pub const AUSE_MSR_RUECK_ZAEHLER: u32 = 0x0000_400e;
    pub const AUSE_MSR_LADE_ZAEHLER: u32 = 0x0000_4010;
    pub const EIN_STEUER: u32 = 0x0000_4012;
    pub const EIN_MSR_LADE_ZAEHLER: u32 = 0x0000_4014;
    pub const EIN_UNTERBRECHUNG: u32 = 0x0000_4016;
    pub const EIN_BEFEHLESLAENGE: u32 = 0x0000_401a;
    pub const TRIEB_ZWEIT: u32 = 0x0000_401e;
    pub const BEFEHLS_FEHLER: u32 = 0x0000_4400;
    pub const AUSE_GRUND: u32 = 0x0000_4402;
    /// Unterbrechungs-Info des Ausstiegs: bei Grund 0 traegt es den
    /// Ausnahmavektor (gueltig-Bit 31, Typ 10..11).
    pub const AUSE_UNTERBRECHUNG: u32 = 0x0000_4404;
    /// zugehoeriger Fehlercode (z. B. #PF-Grund: Bit 0 P, Bit 1 W).
    pub const AUSE_UNTERBR_FEHLER: u32 = 0x0000_4406;
    /// IDT-Vectoring-Info: ungleich Null, wenn der Ausstiegsgrund
    /// waehrend der Auslieferung eines anderen Events eintraf.
    pub const AUSE_IDT_INFO: u32 = 0x0000_4408;
    pub const AUSE_QUALIFIK: u32 = 0x0000_6400;
    /// Exit-GAST-PHYSIK — die bei EPT-Verletzung (Grund 48) und
    /// EPT-Fehlanpassung (Grund 49) ausgelöste Gast-Adresse; der
    /// MMIO-Zweig des Halters liest sie (M6-3b, docs/22 §M6-3).
    pub const GAST_PHYSIK: u32 = 0x0000_2400;
    /// Länge des ausgeloesten Befehls (M6-3 PIO): nur bei manchen
    /// Ausstiegsgruenden gueltig — bei Grund 30 immer (2, 3 oder 7 Byte
    /// fuer `in/out` mit Immediate- oder DX-Port).
    pub const AUSE_BEFEHLESLAENGE: u32 = 0x0000_440c;
    // 32-Bit-Gast: Limits, Zugriffsbytes, Blockierung, Takt
    pub const GAST_ES_LIMIT: u32 = 0x0000_4800;
    pub const GAST_CS_LIMIT: u32 = 0x0000_4802;
    pub const GAST_SS_LIMIT: u32 = 0x0000_4804;
    pub const GAST_DS_LIMIT: u32 = 0x0000_4806;
    pub const GAST_FS_LIMIT: u32 = 0x0000_4808;
    pub const GAST_GS_LIMIT: u32 = 0x0000_480a;
    pub const GAST_LDTR_LIMIT: u32 = 0x0000_480c;
    pub const GAST_TR_LIMIT: u32 = 0x0000_480e;
    pub const GAST_GDTR_LIMIT: u32 = 0x0000_4810;
    pub const GAST_IDTR_LIMIT: u32 = 0x0000_4812;
    pub const GAST_ES_AR: u32 = 0x0000_4814;
    pub const GAST_CS_AR: u32 = 0x0000_4816;
    pub const GAST_SS_AR: u32 = 0x0000_4818;
    pub const GAST_DS_AR: u32 = 0x0000_481a;
    pub const GAST_FS_AR: u32 = 0x0000_481c;
    pub const GAST_GS_AR: u32 = 0x0000_481e;
    pub const GAST_LDTR_AR: u32 = 0x0000_4820;
    pub const GAST_TR_AR: u32 = 0x0000_4822;
    pub const GAST_BLOCKIERUNG: u32 = 0x0000_4824;
    pub const GAST_TAETIGKEIT: u32 = 0x0000_4826;
    pub const GAST_SYSENTER_CS: u32 = 0x0000_482a;
    pub const PREEMPTION_TAKT: u32 = 0x0000_482e;
    pub const WIRT_SYSENTER_CS: u32 = 0x0000_4c00;
    // Maske/Schatten
    pub const KR0_MASKE: u32 = 0x0000_6000;
    pub const KR4_MASKE: u32 = 0x0000_6002;
    pub const KR0_SCHATTEN: u32 = 0x0000_6004;
    pub const KR4_SCHATTEN: u32 = 0x0000_6006;
    // Natürliche Gast-Zustände
    pub const GAST_KR0: u32 = 0x0000_6800;
    pub const GAST_KR3: u32 = 0x0000_6802;
    pub const GAST_KR4: u32 = 0x0000_6804;
    pub const GAST_ES_BASIS: u32 = 0x0000_6806;
    pub const GAST_CS_BASIS: u32 = 0x0000_6808;
    pub const GAST_SS_BASIS: u32 = 0x0000_680a;
    pub const GAST_DS_BASIS: u32 = 0x0000_680c;
    pub const GAST_FS_BASIS: u32 = 0x0000_680e;
    pub const GAST_GS_BASIS: u32 = 0x0000_6810;
    pub const GAST_LDTR_BASIS: u32 = 0x0000_6812;
    pub const GAST_TR_BASIS: u32 = 0x0000_6814;
    pub const GAST_GDTR_BASIS: u32 = 0x0000_6816;
    pub const GAST_IDTR_BASIS: u32 = 0x0000_6818;
    pub const GAST_DR7: u32 = 0x0000_681a;
    pub const GAST_STACK: u32 = 0x0000_681c;
    pub const GAST_ANWEISUNG: u32 = 0x0000_681e;
    pub const GAST_RFLAGS: u32 = 0x0000_6820;
    pub const GAST_ANHANGENDE_AUSNAHMEN: u32 = 0x0000_6822;
    pub const GAST_SYSENTER_STACK: u32 = 0x0000_6824;
    pub const GAST_SYSENTER_ANW: u32 = 0x0000_6826;
    // Natürliche Wirt-Zustände
    pub const WIRT_KR0: u32 = 0x0000_6c00;
    pub const WIRT_KR3: u32 = 0x0000_6c02;
    pub const WIRT_KR4: u32 = 0x0000_6c04;
    pub const WIRT_FS_BASIS: u32 = 0x0000_6c06;
    pub const WIRT_GS_BASIS: u32 = 0x0000_6c08;
    pub const WIRT_TR_BASIS: u32 = 0x0000_6c0a;
    pub const WIRT_GDTR_BASIS: u32 = 0x0000_6c0c;
    pub const WIRT_IDTR_BASIS: u32 = 0x0000_6c0e;
    pub const WIRT_SYSENTER_STACK: u32 = 0x0000_6c10;
    pub const WIRT_SYSENTER_ANW: u32 = 0x0000_6c12;
    pub const WIRT_STACK: u32 = 0x0000_6c14;
    pub const WIRT_RIP: u32 = 0x0000_6c16;
    pub const GAST_CS: u32 = 0x0000_0802;
    pub const GAST_SS: u32 = 0x0000_0804;
}

/// Der Anlass-Zustand des Ross-Demo-Gastes — alle Zahlen, die der Kernel
/// beim Start beisteuert (physische Lagen aus seiner Allokation, echte
/// Wirtszustände aus `mov`/`rdmsr`).
#[derive(Debug, Clone, Copy)]
pub struct Betrieb {
    /// Die fünf Steuerungen aus `SteuerSaetze::demo`.
    pub saetze: crate::steuerungen::SteuerSaetze,
    /// EPT-Zeiger (`Ept::zeiger`).
    pub eptp: u64,
    /// M6-3: die IO-Bitmap A — zwei Null-Seiten (B liegt auf A + 4096),
    /// damit jedes `in`/`out` des Gasts zum Ausstieg Grund 30 wird und
    /// Ross' Tongeraet es selbst beantwortet (docs/22 §M6-3).
    pub io_bitmapa: u64,
    /// Gast-CR3 (`GastTafel::zeiger`), Eintritts-RIP und Stackspitze.
    pub gast_kr3: u64,
    pub gast_rip: u64,
    pub gast_stack_spitze: u64,
    /// Gast-PAT (der Eingang lädt es — Pflichtbit). Das Gast-EFER setzt
    /// Ross selbst: LME und LMA sind für den IA-32e-Einritt Pflicht.
    pub gast_pat: u64,
    /// Ausnahme-Bitmap: diese Fehler erzeugen einen VMX-Ausstieg
    /// (Grund 0) mit Vektor im Ausstiegsfeld, statt im Gast still
    /// einen Triple Fault zu bauen. 0 = Gast-Eintrag.
    pub ausnahme_bild: u64,
    /// Wirt: Kr0/Kr3/Kr4 und die vom Ausgang geladenen MSRs.
    pub wirt_kr0: u64,
    pub wirt_kr3: u64,
    pub wirt_kr4: u64,
    pub wirt_pat: u64,
    pub wirt_efer: u64,
    /// Wirt-Selector (echte Werte im Augenblick des VMLAUNCH).
    pub wirt_cs: u16,
    pub wirt_ss: u16,
    pub wirt_ds: u16,
    pub wirt_es: u16,
    pub wirt_fs: u16,
    pub wirt_gs: u16,
    pub wirt_tr: u16,
    /// Wirt-Basiszeiger (FS/GS aus den MSRs — der Kernel braucht keine,
    /// aber ehrlich ist billiger als ratsam).
    pub wirt_fs_basis: u64,
    pub wirt_gs_basis: u64,
    /// Wirt-GDTR/-IDTR-Basis: der Ausgang laedt sie wieder (SDM 22.2.4) —
    /// NULL hiess: der erste Takt nach dem Lauf traefeMuell statt die
    /// Interrupt-Tabelle.
    pub wirt_gdtr_basis: u64,
    pub wirt_idtr_basis: u64,
    /// Rücksprung: Trampolin-Adresse und Wirt-Stackspitze.
    pub wirt_rip: u64,
    pub wirt_stack_spitze: u64,
    /// Vorbelegung des Preemption-Timers (32 Bit).
    pub preemption_wert: u32,
}

/// Gast-CR0-Wunsch: PE, ET, NE, WP, PG — der schlanke Langmode-Kern.
const GAST_KR0_WUNSCH: u64 = (1 << 0) | (1 << 4) | (1 << 5) | (1 << 16) | (1 << 31);
/// Gast-CR4-Wunsch: PAE (**Bit 5, 0x20** — Pflicht im IA-32e-Modus,
/// SDM 26.3.1.1) und OSFXSR (Bit 9). VMXE (Bit 13) kommt als
/// Rastungspflicht dazu. Die CR4-Tafel: Bit 3 = DE, Bit 4 = PSE,
/// Bit 5 = PAE, Bit 17 = PCIDE — wer PAE bei Bit 3 sucht, setzt
/// versehentlich DE und kassiert KVMs Einlassfehler 33 (Folge 0).
const GAST_KR4_WUNSCH: u64 = (1 << 5) | (1 << 9);
/// Gast-EFER: LME (Bit 8) und LMA (Bit 10) — lange Mode an und aktiv.
/// NX bleibt aus (Bit 11): der Demo-Gast braucht kein Execute-Verbot.
const GAST_EFER_WERT: u64 = (1 << 8) | (1 << 10);
/// Der Selector-Satz des flachen Gastes.
const SELEKTOR_CODE: u64 = 0x08;
const SELEKTOR_DATEN: u64 = 0x10;
/// GDT-Schlitz 5 fuer den Gast-TR — Inhalt ist gleichgueltig (der
/// Prozessor ladt den TR aus dem VMCS), nur der Wert muss Satz sein:
/// Selektor != 0 und TI-Bit (Bit 2) klar.
const SELEKTOR_TR: u64 = 0x28;

/// Der Füllplan für den Demo-Gast: jede Kodierung, die der Kernel per
/// VMWRITE in das VMCS legen muss — Gast-CR0/CR4 computes sich aus den
/// festgelegten Rastungen der Fähigkeitstafel.
pub fn fuellplan(
    b: &Betrieb,
    f: &crate::faehigkeiten::Faehigkeiten,
) -> Result<Plan, EingangsGrund> {
    let gast_kr0 = f.kr0_muss1 | GAST_KR0_WUNSCH;
    if !f.kr0_erlaubt(gast_kr0) {
        return Err(EingangsGrund::GastK0Unmoeglich);
    }
    let gast_kr4 = f.kr4_muss1 | GAST_KR4_WUNSCH;
    if !f.kr4_erlaubt(gast_kr4) {
        return Err(EingangsGrund::GastK4Unmoeglich);
    }
    let mut p = Plan::neu();
    // Steuerung.
    p.schreibe(vmcs_feld::NADEL_STEUER, b.saetze.nadel as u64);
    p.schreibe(vmcs_feld::TRIEB_STEUER, b.saetze.trieb as u64);
    p.schreibe(vmcs_feld::TRIEB_ZWEIT, b.saetze.trieb_zweitens as u64);
    p.schreibe(vmcs_feld::AUSE_STEUER, b.saetze.ause as u64);
    p.schreibe(vmcs_feld::EIN_STEUER, b.saetze.ein as u64);
    p.schreibe(vmcs_feld::AUSNAHME_BILD, b.ausnahme_bild);
    p.schreibe(vmcs_feld::KR3_ZAEHLER, 0);
    // Nach dem VMCLEAR ist jedes Feld ungesetzt — auch die Zaehler und
    // Orte der MSR-Rampen. Die Einlasspruefung liest die Zaehler immer
    // (sie duerfen die Kappe nicht uebersteigen), also hinein: Null.
    p.schreibe(vmcs_feld::AUSE_MSR_RUECK_ZAEHLER, 0);
    p.schreibe(vmcs_feld::AUSE_MSR_LADE_ZAEHLER, 0);
    p.schreibe(vmcs_feld::EIN_MSR_LADE_ZAEHLER, 0);
    p.schreibe(vmcs_feld::AUSE_MSR_RUECK_ORT, 0);
    p.schreibe(vmcs_feld::AUSE_MSR_LADE_ORT, 0);
    p.schreibe(vmcs_feld::EIN_MSR_LADE_ORT, 0);
    p.schreibe(vmcs_feld::EIN_UNTERBRECHUNG, 0);
    p.schreibe(vmcs_feld::EIN_BEFEHLESLAENGE, 0);
    p.schreibe(vmcs_feld::PREEMPTION_TAKT, b.preemption_wert as u64);
    // 64-Bit-Steuerung.
    p.schreibe(vmcs_feld::EPT_POINTER, b.eptp);
    // M6-3: beide Bitmap-Seiten sind null — ueberwachte Ports sind alle
    // Ports. Ohne gesetztes TRIEB-Bit ignoriert der Prozessor die Felder.
    p.schreibe(vmcs_feld::IO_BITMAP_A, b.io_bitmapa);
    let io_bitmap_b = b
        .io_bitmapa
        .checked_add(4096)
        .ok_or(EingangsGrund::BitmapRahmen)?;
    p.schreibe(vmcs_feld::IO_BITMAP_B, io_bitmap_b);
    p.schreibe(vmcs_feld::VMCS_LINK, u64::MAX);
    p.schreibe(vmcs_feld::GAST_PAT, b.gast_pat);
    p.schreibe(vmcs_feld::GAST_EFER, GAST_EFER_WERT);
    // Die Entry-Steuerung traegt Bit 0 (Debug-Steuerungen laden) — die
    // Einlasspruefung liest das Gast-Feld. Nicht dem VMCLEAR-Zustand
    // ueberlassen: ausdruecklich Null.
    p.schreibe(vmcs_feld::GAST_DEBUGCTL, 0);
    // Die GAST-PDPTR-Felder: KVMs `prepare_vmcs02_rare` (nested.c) kopiert
    // sie bei aktiviertem EPT unbedingt aus vmcs12 in vmcs02 — ein Feld,
    // das L1 nie schreibt, bliebe hart-VMCLEAR-hart 0xFFFF…FF und landete
    // so im echten Einlass. 0 ist immer gueltig: Bit 0 (Anwesend) = 0
    // hebt die Pruefung der Einzelbits auf. Messung M6-1b(3): die PDPTR
    // waren NICHT der Gifttraeger (Grund 33 blieb bei 0), aber das Feld
    // gehoert trotzdem gefuehrt — Hygiene wie DEBUGCTL und SYSENTER.
    p.schreibe(vmcs_feld::GAST_PDPTR0, 0);
    p.schreibe(vmcs_feld::GAST_PDPTR1, 0);
    p.schreibe(vmcs_feld::GAST_PDPTR2, 0);
    p.schreibe(vmcs_feld::GAST_PDPTR3, 0);
    p.schreibe(vmcs_feld::WIRT_PAT, b.wirt_pat);
    p.schreibe(vmcs_feld::WIRT_EFER, b.wirt_efer);
    p.schreibe(vmcs_feld::WIRT_PERF, 0);
    // Maske und Schatten — Rohe Durchleitung (die Schattensteuerung ist aus).
    p.schreibe(vmcs_feld::KR0_MASKE, 0);
    p.schreibe(vmcs_feld::KR4_MASKE, 0);
    p.schreibe(vmcs_feld::KR0_SCHATTEN, 0);
    p.schreibe(vmcs_feld::KR4_SCHATTEN, 0);
    // Gast — Selektoren, Limits, Zugriffsbytes, Basen.
    let selektoren = [
        (vmcs_feld::GAST_ES, SELEKTOR_DATEN),
        (vmcs_feld::GAST_CS, SELEKTOR_CODE),
        (vmcs_feld::GAST_SS, SELEKTOR_DATEN),
        (vmcs_feld::GAST_DS, SELEKTOR_DATEN),
        (vmcs_feld::GAST_FS, SELEKTOR_DATEN),
        (vmcs_feld::GAST_GS, SELEKTOR_DATEN),
        (vmcs_feld::GAST_LDTR, 0),
        (vmcs_feld::GAST_TR, SELEKTOR_TR),
    ];
    for (kod, wert) in selektoren {
        p.schreibe(kod, wert);
    }
    let grenze = [
        vmcs_feld::GAST_ES_LIMIT,
        vmcs_feld::GAST_CS_LIMIT,
        vmcs_feld::GAST_SS_LIMIT,
        vmcs_feld::GAST_DS_LIMIT,
        vmcs_feld::GAST_FS_LIMIT,
        vmcs_feld::GAST_GS_LIMIT,
        vmcs_feld::GAST_LDTR_LIMIT,
        vmcs_feld::GAST_TR_LIMIT,
    ];
    for kod in grenze {
        p.schreibe(kod, 0xFFFF);
    }
    // Die Gast-Segment-Schranken: 0xFFFF statt 0xFFFFFFFF. Messung
    // M6-1b(3) (Gegenprobe der Abtast-Matrix unter KVM): die TR-Schranke
    // 0xFFFFFFFF verwirft die Hardware beim echten Einlass in vmcs02
    // still (Grund 0x21, Folge 0 — keine Wirtsprüfung meldet sie); mit
    // 0xFFFF gelang der Anlauf und der Herzschlag wuchs (Beweis 1). Die
    // Gegenprobe einzeln auf 0xFFFFFFFF gesetzter Schranken traf genau
    // und nur die TR-Schranke. Der Herzschlag-Gast ist reiner
    // 64-Bit-Modus: dort wertet die Hardware die Schranken gar nicht
    // aus, 0xFFFF genuegt vollstaendig.
    // Die Deskriptortafel-Schranken: 0xFFFF ist in IA-32e der reservierte
    // Wert — die HARDWARE verwirft beim Einlass einen Gast, dessen GDTR-
    // oder IDTR-Schranke 0xFFFF ist (SDM 26.3.1.1), und KVM kopiert die
    // vmcs12-Werte unbedingt in vmcs02 (nested.c `prepare_vmcs02_rare`).
    // Lehre aus M6-1b(3): die Platzhalter 0xFFFF kosteten vier Anläufe,
    // weil KVMs eigene Prüfung (`nested_vmx_check_guest_state`) diesen
    // Wert nicht kennt — nur der Prozessor. Der Herzschlag-Gast stellt
    // keine Interrupts zu, 0 + Basis 0 genuegt bis zum echten IDT-Aufbau.
    p.schreibe(vmcs_feld::GAST_GDTR_LIMIT, 0);
    p.schreibe(vmcs_feld::GAST_IDTR_LIMIT, 0);
    let zugriffe = [
        (vmcs_feld::GAST_ES_AR, zugriff::DATEN),
        (vmcs_feld::GAST_CS_AR, zugriff::CS),
        (vmcs_feld::GAST_SS_AR, zugriff::DATEN),
        (vmcs_feld::GAST_DS_AR, zugriff::DATEN),
        (vmcs_feld::GAST_FS_AR, zugriff::DATEN),
        (vmcs_feld::GAST_GS_AR, zugriff::DATEN),
        (vmcs_feld::GAST_LDTR_AR, zugriff::UNBENUTZBAR),
        (vmcs_feld::GAST_TR_AR, zugriff::TSS),
    ];
    for (kod, wert) in zugriffe {
        p.schreibe(kod, wert as u64);
    }
    let basen = [
        vmcs_feld::GAST_ES_BASIS,
        vmcs_feld::GAST_CS_BASIS,
        vmcs_feld::GAST_SS_BASIS,
        vmcs_feld::GAST_DS_BASIS,
        vmcs_feld::GAST_FS_BASIS,
        vmcs_feld::GAST_GS_BASIS,
        vmcs_feld::GAST_LDTR_BASIS,
        vmcs_feld::GAST_TR_BASIS,
        vmcs_feld::GAST_GDTR_BASIS,
        vmcs_feld::GAST_IDTR_BASIS,
    ];
    for kod in basen {
        p.schreibe(kod, 0);
    }
    p.schreibe(vmcs_feld::GAST_KR0, gast_kr0);
    p.schreibe(vmcs_feld::GAST_KR3, b.gast_kr3);
    p.schreibe(vmcs_feld::GAST_KR4, gast_kr4);
    p.schreibe(vmcs_feld::GAST_STACK, b.gast_stack_spitze);
    p.schreibe(vmcs_feld::GAST_ANWEISUNG, b.gast_rip);
    p.schreibe(vmcs_feld::GAST_RFLAGS, 2);
    // DR7 und die anhaengenden Ausnahmen schreibt KVM genauso vor:
    // 0x400 (die historische Ruhe-Rastung) und keine.
    p.schreibe(vmcs_feld::GAST_DR7, 0x400);
    p.schreibe(vmcs_feld::GAST_ANHANGENDE_AUSNAHMEN, 0);
    p.schreibe(vmcs_feld::GAST_BLOCKIERUNG, 0);
    p.schreibe(vmcs_feld::GAST_TAETIGKEIT, 0);
    p.schreibe(vmcs_feld::GAST_SYSENTER_CS, 0);
    p.schreibe(vmcs_feld::GAST_SYSENTER_STACK, 0);
    p.schreibe(vmcs_feld::GAST_SYSENTER_ANW, 0);
    // Wirt — echte Zustände, der Rücksprung ins Trampolin.
    p.schreibe(vmcs_feld::WIRT_ES, b.wirt_es as u64);
    p.schreibe(vmcs_feld::WIRT_CS, b.wirt_cs as u64);
    p.schreibe(vmcs_feld::WIRT_SS, b.wirt_ss as u64);
    p.schreibe(vmcs_feld::WIRT_DS, b.wirt_ds as u64);
    p.schreibe(vmcs_feld::WIRT_FS, b.wirt_fs as u64);
    p.schreibe(vmcs_feld::WIRT_GS, b.wirt_gs as u64);
    // Der Wirt-TR darf nicht NULL sein — die Einlasspruefung (SDM
    // 26.2.3.2) und KVMs verschachtelte Pruefung verlangen es, und UEFI-
    // Firmware laedt den Task-Register nie. Ist der echte Wert null, gilt
    // der Code-Selector: KVM deutet ihn beim verschachtelten Ausgang als
    // virtuelles Busy-TSS (Typ 0xB, Grenze 0x67) — die Zahl erreicht nie
    // echte Hardware, sie muss nur die Pruefung bestehen.
    let wirt_tr = if b.wirt_tr == 0 { b.wirt_cs } else { b.wirt_tr };
    p.schreibe(vmcs_feld::WIRT_TR, wirt_tr as u64);
    p.schreibe(vmcs_feld::WIRT_KR0, b.wirt_kr0);
    p.schreibe(vmcs_feld::WIRT_KR3, b.wirt_kr3);
    p.schreibe(vmcs_feld::WIRT_KR4, b.wirt_kr4);
    p.schreibe(vmcs_feld::WIRT_FS_BASIS, b.wirt_fs_basis);
    p.schreibe(vmcs_feld::WIRT_GS_BASIS, b.wirt_gs_basis);
    p.schreibe(vmcs_feld::WIRT_TR_BASIS, 0);
    p.schreibe(vmcs_feld::WIRT_GDTR_BASIS, b.wirt_gdtr_basis);
    p.schreibe(vmcs_feld::WIRT_IDTR_BASIS, b.wirt_idtr_basis);
    p.schreibe(vmcs_feld::WIRT_SYSENTER_CS, 0);
    p.schreibe(vmcs_feld::WIRT_SYSENTER_STACK, 0);
    p.schreibe(vmcs_feld::WIRT_SYSENTER_ANW, 0);
    p.schreibe(vmcs_feld::WIRT_STACK, b.wirt_stack_spitze);
    p.schreibe(vmcs_feld::WIRT_RIP, b.wirt_rip);
    Ok(p)
}
