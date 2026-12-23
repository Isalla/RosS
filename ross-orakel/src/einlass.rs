//! Der Einlass-Prüfer: sagt voraus, ob der Prozessor den Gast überhaupt
//! hineinlässt — ohne Boot, ohne Hypervisor, nach den Regeln des Handbuchs
//! (Band 3C, Anhang C: Check on VM-Entry).
//!
//! Ross schreibt den Gast-Zustand in ein VMCS und verlässt sich darauf,
//! dass die Feldordnung stimmt. Dieser Prüfer ist das Gegenstück: Er
//! nimmt denselben Zustand und prüft die Regeln, an denen ein echter
//! Einlass scheitern würde — CR0/TR/EFER-Bindung, kanonische Adressen,
//! Zugriffsbyte-Ordnung, Reservierte Bits. Jeder Fund nennt die Regel
//! beim Namen; die Nummern sind die der Einlassfehler-Liste, wo das
//! Handbuch sie vergibt, sonst Eigenamen des Prüfers.

use crate::gast::arrayvec::ArrayVec;

/// Der geprüfte Gast-Zustand — genau die Felder, die Regeln tragen.
#[derive(Clone, Copy, Debug, Default)]
pub struct GastZustand {
    /// CR0.
    pub cr0: u64,
    /// CR3 (nur geprüft, wenn CR0.PG=1).
    pub cr3: u64,
    /// CR4.
    pub cr4: u64,
    /// IA32_EFER.
    pub efer: u64,
    /// IA32_DEBUGCTL (nur geprüft, wenn die Entry-Steuerung ihn lädt).
    pub debugctl_ladt: bool,
    /// Gast-RIP.
    pub rip: u64,
    /// Gast-RSP.
    pub rsp: u64,
    /// Gast-RFLAGS.
    pub rflags: u64,
    /// IDTR-Grenze (Basis).
    pub idt_base: u64,
    /// GDTR-Grenze (Basis).
    pub gdt_base: u64,
    /// LDTR-Basis.
    pub ldtr_base: u64,
    /// TR-Basis.
    pub tr_base: u64,
    /// CS-Selektor.
    pub cs: u16,
    /// CS-Zugriffsbyte.
    pub cs_ar: u32,
    /// SS-Selektor.
    pub ss: u16,
    /// SS-Zugriffsbyte.
    pub ss_ar: u32,
    /// DS-Selektor.
    pub ds: u16,
    /// DS-Zugriffsbyte.
    pub ds_ar: u32,
    /// ES-Selektor.
    pub es: u16,
    /// ES-Zugriffsbyte.
    pub es_ar: u32,
    /// FS-Selektor.
    pub fs: u16,
    /// FS-Zugriffsbyte.
    pub fs_ar: u32,
    /// GS-Selektor.
    pub gs: u16,
    /// GS-Zugriffsbyte.
    pub gs_ar: u32,
    /// LDTR-Selektor.
    pub ldtr: u16,
    /// LDTR-Zugriffsbyte.
    pub ldtr_ar: u32,
    /// TR-Selektor.
    pub tr: u16,
    /// TR-Zugriffsbyte.
    pub tr_ar: u32,
    /// Activity State (0 aktiv … 3 Shut-down).
    pub aktivitaet: u32,
    /// Interruptibilitätszustand.
    pub unterbrechbarkeit: u32,
    /// Pin-basierte Steuerungen.
    pub pin: u32,
    /// Entry trägt PDPTR-Ladung.
    pub ladet_pdptr: bool,
    /// Die vier PDPTR.
    pub pdptr: [u64; 4],
}

impl GastZustand {
    /// `true`, wenn der Gast im 64-Bit-Modus (long mode active) steht.
    pub fn lma(&self) -> bool {
        self.efer & (1 << 10) != 0
    }
    /// `true`, wenn Paging an ist.
    pub fn pg(&self) -> bool {
        self.cr0 & (1 << 31) != 0
    }
}

/// Eine gefundene Verletzung: Regelname und kurze Erklärung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regel {
    /// CR0.PE muss 1 sein (Einlass in Protected Mode).
    Cr0PeFehlt,
    /// CR0.ET (Bit 4) muss 1 sein.
    Cr0EtFehlt,
    /// Paging an, aber CR4.PAE aus.
    Cr4PaeFehlt,
    /// EFER: reservierte Bits gesetzt.
    EferReserviert,
    /// EFER.LMA muss genau LME & PG sein.
    EferLmaFalsch,
    /// RIP nicht kanonisch.
    RipNichtKanonisch,
    /// RSP nicht kanonisch.
    RspNichtKanonisch,
    /// CR3 nicht kanonisch (bei aktivem Paging).
    Cr3NichtKanonisch,
    /// RFLAGS Bit 1 muss 1 sein.
    RflagsBit1,
    /// RFLAGS: obere reservierte Bits gesetzt.
    RflagsReserviert,
    /// IDTR/GDTR/LDTR/TR-Basis nicht kanonisch.
    TabellenBasisNichtKanonisch,
    /// CS darf nicht unbenutzbar sein.
    CsUnbenutzbar,
    /// CS-L (Bit 13): 64-Bit-Einlass verlangt es.
    CsLfehlt,
    /// CS.L gesetzt, aber CS.D nicht — im Long Mode muss D=0 sein.
    CsDfalsch,
    /// CS.DPL muss 0 sein im Long Mode.
    CsDplFalsch,
    /// CS-Typ kein Code (Bit 3 muss 1 sein).
    CsTypFalsch,
    /// Ein unbenutzbares Segment darf nur den Selektor 0 tragen.
    SelektorBeiUnbenutzbar {
        /// Welche Nummer das Register trägt (wie im VMCS-Feld).
        register: u8,
    },
    /// SS darf im Long Mode nicht unbenutzbar sein (RSP zählt darauf).
    SsUnbenutzbar,
    /// SS.DPL muss zu CS.DPL passen — im Long Mode beide 0.
    SsDplFalsch,
    /// TR muss vorhanden und ein gültiger TSS-Typ sein.
    TrFehlt,
    /// LDTR-Typ ungültig (0 oder 2 erlaubt).
    LdtrTypFalsch,
    /// Activity State außerhalb 0..3.
    AktivitaetUngueltig,
    /// Reservierte Bits im Unterbrechbarkeitszustand.
    UnterbrechbarkeitReserviert,
    /// STI- und MOV-SS-Blockierung zugleich.
    DoppelBlockierung,
    /// Pin-Steuerungen: Bit 1 muss 1 sein.
    PinBit1,
    /// Pin-Steuerungen: ExtINT (Bit 2) ist im Long Mode verboten.
    PinExtInt,
    /// PDPTR-Ladung an, aber eine PDPTR nicht kanonisch.
    PdptrNichtKanonisch,
    /// Debug-Control-Ladung an, aber DR7 trägt einen geblockten Modus?
    /// (Ross prüft nur, ob Debugctl geladen wird — gemerkt als Warnung.)
    DebugctlLadt,
}

impl Regel {
    /// Der kurze Wort für Protokolle.
    pub fn text(&self) -> &'static str {
        match self {
            Regel::Cr0PeFehlt => "CR0.PE fehlt",
            Regel::Cr0EtFehlt => "CR0.ET fehlt",
            Regel::Cr4PaeFehlt => "Paging an, CR4.PAE aus",
            Regel::EferReserviert => "EFER: reservierte Bits",
            Regel::EferLmaFalsch => "EFER.LMA passt nicht zu LME und PG",
            Regel::RipNichtKanonisch => "RIP nicht kanonisch",
            Regel::RspNichtKanonisch => "RSP nicht kanonisch",
            Regel::Cr3NichtKanonisch => "CR3 nicht kanonisch",
            Regel::RflagsBit1 => "RFLAGS Bit 1 muss 1 sein",
            Regel::RflagsReserviert => "RFLAGS: reservierte Bits",
            Regel::TabellenBasisNichtKanonisch => "Tabellenbasis nicht kanonisch",
            Regel::CsUnbenutzbar => "CS unbenutzbar",
            Regel::CsLfehlt => "CS.L fehlt im Long Mode",
            Regel::CsDfalsch => "CS.D muss 0 sein im Long Mode",
            Regel::CsDplFalsch => "CS.DPL muss 0 sein",
            Regel::CsTypFalsch => "CS-Typ kein Code",
            Regel::SelektorBeiUnbenutzbar { .. } => "unbenutzbares Segment mit Selektor",
            Regel::SsUnbenutzbar => "SS unbenutzbar",
            Regel::SsDplFalsch => "SS.DPL passt nicht",
            Regel::TrFehlt => "TR fehlt",
            Regel::LdtrTypFalsch => "LDTR-Typ ungueltig",
            Regel::AktivitaetUngueltig => "Activity State ungueltig",
            Regel::UnterbrechbarkeitReserviert => "Unterbrechbarkeit: reservierte Bits",
            Regel::DoppelBlockierung => "STI und MOV-SS zugleich",
            Regel::PinBit1 => "Pin-Steuerung Bit 1",
            Regel::PinExtInt => "ExtINT im Long Mode verboten",
            Regel::PdptrNichtKanonisch => "PDPTR nicht kanonisch",
            Regel::DebugctlLadt => "Debugctl geladen (merken)",
        }
    }
    /// Die maschinenlesbare Kennung — stabil über Versionen hinweg.
    pub fn kennung(&self) -> u16 {
        match self {
            Regel::Cr0PeFehlt => 1,
            Regel::Cr0EtFehlt => 2,
            Regel::Cr4PaeFehlt => 3,
            Regel::EferReserviert => 4,
            Regel::EferLmaFalsch => 5,
            Regel::RipNichtKanonisch => 6,
            Regel::RspNichtKanonisch => 7,
            Regel::Cr3NichtKanonisch => 8,
            Regel::RflagsBit1 => 9,
            Regel::RflagsReserviert => 10,
            Regel::TabellenBasisNichtKanonisch => 11,
            Regel::CsUnbenutzbar => 12,
            Regel::CsLfehlt => 13,
            Regel::CsDfalsch => 14,
            Regel::CsDplFalsch => 15,
            Regel::CsTypFalsch => 16,
            Regel::SelektorBeiUnbenutzbar { .. } => 17,
            Regel::SsUnbenutzbar => 18,
            Regel::SsDplFalsch => 19,
            Regel::TrFehlt => 20,
            Regel::LdtrTypFalsch => 21,
            Regel::AktivitaetUngueltig => 22,
            Regel::UnterbrechbarkeitReserviert => 23,
            Regel::DoppelBlockierung => 24,
            Regel::PinBit1 => 25,
            Regel::PinExtInt => 26,
            Regel::PdptrNichtKanonisch => 27,
            Regel::DebugctlLadt => 28,
        }
    }
}

/// Prüft den Gast-Zustand gegen die Einlassregeln.
///
/// Liefert die Liste aller gefundenen Verstöße (höchstens 32); eine
/// leere Liste heißt: der Prozessor lässt den Gast hinein.
pub fn pruefe(z: &GastZustand) -> ArrayVec<Regel, 32> {
    let mut funde = ArrayVec::neu();
    let mut fund = |r: Regel| funde.druecke(r);
    // CR0 — die Klasse selbst.
    if z.cr0 & 1 == 0 {
        fund(Regel::Cr0PeFehlt);
    }
    if z.cr0 & (1 << 4) == 0 {
        fund(Regel::Cr0EtFehlt);
    }
    if z.pg() && z.cr4 & (1 << 5) == 0 {
        fund(Regel::Cr4PaeFehlt);
    }
    // EFER: Bits 7:1 und Bit 9 sind reserviert (Bit 8 ist LME — erlaubt).
    if z.efer & 0x2FE != 0 {
        fund(Regel::EferReserviert);
    }
    let lme = z.efer & (1 << 8) != 0;
    let lma = z.efer & (1 << 10) != 0;
    if lma != (lme && z.pg()) {
        fund(Regel::EferLmaFalsch);
    }
    // Kanonische Adressen.
    if !crate::decoder::kanonisch(z.rip) {
        fund(Regel::RipNichtKanonisch);
    }
    if !crate::decoder::kanonisch(z.rsp) {
        fund(Regel::RspNichtKanonisch);
    }
    if z.pg() && !crate::decoder::kanonisch(z.cr3) {
        fund(Regel::Cr3NichtKanonisch);
    }
    // RFLAGS: Bit 1 ist immer 1; Bits 63:22? Ross prüft die oberen.
    if z.rflags & 2 == 0 {
        fund(Regel::RflagsBit1);
    }
    if z.rflags & 0xFFFF_FFFF_FF00_0000 != 0 {
        fund(Regel::RflagsReserviert);
    }
    // Tabellenbasen.
    for basis in [z.idt_base, z.gdt_base, z.ldtr_base, z.tr_base] {
        if !crate::decoder::kanonisch(basis) {
            fund(Regel::TabellenBasisNichtKanonisch);
            break;
        }
    }
    // CS.
    let cs_unbenutzbar = z.cs_ar & (1 << 16) != 0;
    if cs_unbenutzbar {
        fund(Regel::CsUnbenutzbar);
    }
    if z.cs & 3 != 0 {
        // RPL != 0 — im Long Mode unzulässig (DPL muss 0, RPL folgt ihm).
        fund(Regel::CsDplFalsch);
    }
    if lma {
        if z.cs_ar & (1 << 13) == 0 {
            fund(Regel::CsLfehlt);
        }
        if z.cs_ar & (1 << 14) != 0 {
            fund(Regel::CsDfalsch);
        }
        if (z.cs_ar >> 5) & 3 != 0 {
            fund(Regel::CsDplFalsch);
        }
    } else if z.cs_ar & (1 << 13) != 0 {
        fund(Regel::CsLfehlt);
    }
    if z.cs_ar & 8 == 0 {
        fund(Regel::CsTypFalsch);
    }
    // Unbenutzbare Segmente: nur Selektor 0 ist erlaubt.
    for (nr, sel, ar) in [
        (1u8, z.es, z.es_ar),
        (2, z.ss, z.ss_ar),
        (3, z.ds, z.ds_ar),
        (4, z.fs, z.fs_ar),
        (5, z.gs, z.gs_ar),
        (6, z.ldtr, z.ldtr_ar),
        (7, z.tr, z.tr_ar),
    ] {
        if ar & (1 << 16) != 0 && sel != 0 {
            fund(Regel::SelektorBeiUnbenutzbar { register: nr });
        }
    }
    // SS im Long Mode: vorhanden, DPL 0.
    if lma {
        if z.ss_ar & (1 << 16) != 0 {
            fund(Regel::SsUnbenutzbar);
        }
        if (z.ss_ar >> 5) & 3 != 0 {
            fund(Regel::SsDplFalsch);
        }
    }
    // TR: im Protected Mode muss ein echter TSS eingetragen sein.
    if z.tr_ar & (1 << 16) != 0 || z.tr_ar & 0xF < 9 {
        fund(Regel::TrFehlt);
    }
    // LDTR-Typ: 0 oder 2 erlaubt, wenn vorhanden.
    if z.ldtr_ar & (1 << 16) == 0 && !matches!(z.ldtr_ar & 0xF, 2) {
        fund(Regel::LdtrTypFalsch);
    }
    // Activity State und Unterbrechbarkeit.
    if z.aktivitaet > 3 {
        fund(Regel::AktivitaetUngueltig);
    }
    if z.unterbrechbarkeit & 0xFFF6 != 0 {
        fund(Regel::UnterbrechbarkeitReserviert);
    }
    if z.unterbrechbarkeit & (1 << 2) != 0 && z.unterbrechbarkeit & (1 << 4) != 0 {
        fund(Regel::DoppelBlockierung);
    }
    // Pin-Steuerungen: Bit 1 ist Pflicht, ExtINT im 64-Bit-Gast verboten.
    if z.pin & 2 == 0 {
        fund(Regel::PinBit1);
    }
    if z.pin & 4 != 0 && lma {
        fund(Regel::PinExtInt);
    }
    // PDPTR-Ladung.
    if z.ladet_pdptr {
        for p in z.pdptr {
            if !crate::decoder::kanonisch(p) {
                fund(Regel::PdptrNichtKanonisch);
                break;
            }
        }
    }
    if z.debugctl_ladt {
        fund(Regel::DebugctlLadt);
    }
    funde
}
