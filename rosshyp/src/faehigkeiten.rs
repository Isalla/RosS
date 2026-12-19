//! Capability-Deutung (M6-1): was dieser Rechner als Hypervisor darf.
//!
//! VMX legt seine Erlaubnis in Modell-spezifische Register. Der Crate sieht
//! nur die **Werte** (der Kernel liest sie mit `rdmsr`) und deutet sie —
//! jeder Widerspruch wird ein benannter Absageschein, nie eine Vermutung.

/// Die siebzehn MSR-Werte, die der Kern deutet (Nummern aus dem
/// Sourcespiegel `msr-index.h`/SDM: 0x3A, 0x480..0x490).
#[derive(Debug, Clone, Copy, Default)]
pub struct MsrSatz {
    /// 0x3A IA32_FEATURE_CONTROL — Sperre und VMX-Beistift.
    pub merkmale: u64,
    /// 0x480 IA32_VMX_BASIC — Kopf, Revisionskennung, VMCS-Größe, Speicher-Typ.
    pub grund: u64,
    /// 0x481 Nadel (Pin-based), alte Form.
    pub anker_nadel: u64,
    /// 0x482 Trieb (Primary Proc-based), alte Form.
    pub anker_trieb: u64,
    /// 0x483 Ausgang (VM-exit), alte Form.
    pub anker_ause: u64,
    /// 0x484 Eingang (VM-entry), alte Form.
    pub anker_ein: u64,
    /// 0x485 IA32_VMX_MISC — Preemption-Takt, Kr0/Kr4-Ziele, MSR-Budget.
    pub sonstiges: u64,
    /// 0x486 CR0 fixed0: diese Bits MUSS der Gast setzen.
    pub kr0_fixed0: u64,
    /// 0x487 CR0 fixed1: nur diese Bits DUERFEN eins sein.
    pub kr0_fixed1: u64,
    /// 0x488 CR4 fixed0.
    pub kr4_fixed0: u64,
    /// 0x489 CR4 fixed1.
    pub kr4_fixed1: u64,
    /// 0x48A VMCS-Aufzaehlung (Max-Indizes je Feldbreite).
    pub aufzaehlung: u64,
    /// 0x48B Secondary Proc-based.
    pub trieb_zweitens: u64,
    /// 0x48C EPT-/VPID-Kappe.
    pub ept_vpid: u64,
    /// 0x48D Nadel, echte Form.
    pub echt_nadel: u64,
    /// 0x48E Trieb, echte Form.
    pub echt_trieb: u64,
    /// 0x48F Ausgang, echte Form.
    pub echt_ause: u64,
    /// 0x490 Eingang, echte Form.
    pub echt_ein: u64,
}

/// Jeder Absageschein nennt seinen Grund.
#[derive(Debug, PartialEq, Eq)]
pub enum Grund {
    /// `IA32_VMX_BASIC` Bit 31 soll Null sein — trägt es Eins, deutet der
    /// Kopf auf etwas anderes als VMX.
    KopfBitGesetzt,
    /// VMCS-Größe (Bits 44:32) ist Null — das Gerät lügt.
    GroesseNull,
    /// `FEATURE_CONTROL` nicht gesperrt (Bit 0 fehlt): wer jetzt VMXON ruft,
    /// ruft einen gültigen MSR-Schreibzug auf ein verriegelbares Feld —
    /// Ross sperrt erst und bootet neu, wenn er will.
    NichtGesperrt,
    /// Sperre da, aber VMX außerhalb SMX nicht beigelegt (Bit 2 fehlt).
    KeinVmxBit,
    /// EPT fehlt (Kappteile für Page-Walk 4 oder 2-MiB-Seiten) — ohne EPT
    /// bleibt Ross der Gast-Speicher-Vertrag verwehrt.
    EptFehlt,
    /// WB-Speicher-Typ für EPT nicht gemeldet — ohne ihn ist die
    /// Identitäts-Tafel nicht bau-, sondern Ratespiel.
    EptWbFehlt,
}

/// Die gedeutete Ausstattung — der Kern sagt sie, der Kernel folgt ihr.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Faehigkeiten {
    /// VMCS-Revisionskennung (Basic Bits 30:0) — muss im VMXON-Bereich und
    /// im VMCS an Byte 0 stehen.
    pub vmcs_kennung: u32,
    /// VMCS-Größe in Bytes (Basic Bits 44:32).
    pub vmcs_groesse: u32,
    /// Basic Bit 48: nur 32-Bit-physikalische Bereiche.
    pub nur32: bool,
    /// Basic Bit 55: die echten Steuer-MSRs (0x48D..0x490) sind da.
    pub echte_steurungen: bool,
    /// Basic Bits 53:50: Speicher-Typ für VMXON/VMCS.
    pub speichertyp: u8,
    /// MISC Bits 4:0: Takt des Preemption-Timers.
    pub preempt_takt: u8,
    /// Kappteile der EPT-Kappe.
    pub ept_geh4: bool,
    pub ept_wb: bool,
    pub ept_uc: bool,
    pub ept_2mib: bool,
    pub ept_1gib: bool,
    /// CR0/CR4-Masken für den Gast (Bits, die fest 1 bzw. fest 0 sind).
    pub kr0_muss1: u64,
    pub kr0_darf1: u64,
    pub kr4_muss1: u64,
    pub kr4_darf1: u64,
}

/// Bit-Prüfer: steht Bit `n` in `wert`?
fn bit(wert: u64, n: u32) -> bool {
    (wert >> n) & 1 == 1
}

/// Trägt Basic Bit 55 die echte Form der Steuer-MSRs (0x48D..0x490)?
pub fn echte_form(m: &MsrSatz) -> bool {
    bit(m.grund, 55)
}

impl Faehigkeiten {
    /// Deutelet den MSR-Satz. `EptFehlt`/`EptWbFehlt` sind Endstationen für
    /// den Ross-Gast (die Identitäts-Tafel braucht beides); alles andere
    /// wird ehrlich weitergereicht.
    pub fn deute(m: &MsrSatz) -> Result<Faehigkeiten, Grund> {
        if bit(m.grund, 31) {
            return Err(Grund::KopfBitGesetzt);
        }
        let groesse = ((m.grund >> 32) & 0x1FFF) as u32;
        if groesse == 0 {
            return Err(Grund::GroesseNull);
        }
        if !bit(m.merkmale, 0) {
            return Err(Grund::NichtGesperrt);
        }
        if !bit(m.merkmale, 2) {
            return Err(Grund::KeinVmxBit);
        }
        let f = Faehigkeiten {
            vmcs_kennung: (m.grund & 0x7FFF_FFFF) as u32,
            vmcs_groesse: groesse,
            nur32: bit(m.grund, 48),
            echte_steurungen: bit(m.grund, 55),
            speichertyp: ((m.grund >> 50) & 0xF) as u8,
            preempt_takt: (m.sonstiges & 0x1F) as u8,
            ept_geh4: bit(m.ept_vpid, 6),
            ept_wb: bit(m.ept_vpid, 14),
            ept_uc: bit(m.ept_vpid, 8),
            ept_2mib: bit(m.ept_vpid, 16),
            ept_1gib: bit(m.ept_vpid, 17),
            kr0_muss1: m.kr0_fixed0,
            kr0_darf1: m.kr0_fixed1,
            kr4_muss1: m.kr4_fixed0,
            kr4_darf1: m.kr4_fixed1,
        };
        if !f.ept_geh4 || !f.ept_2mib {
            return Err(Grund::EptFehlt);
        }
        if !f.ept_wb {
            return Err(Grund::EptWbFehlt);
        }
        Ok(f)
    }

    /// Passt ein geplanter CR0-Wert in die Zwänge?
    pub fn kr0_erlaubt(&self, wert: u64) -> bool {
        (wert & self.kr0_muss1 == self.kr0_muss1) && (wert & !self.kr0_darf1 == 0)
    }

    /// Passt ein geplanter CR4-Wert in die Zwänge?
    pub fn kr4_erlaubt(&self, wert: u64) -> bool {
        (wert & self.kr4_muss1 == self.kr4_muss1) && (wert & !self.kr4_darf1 == 0)
    }
}
