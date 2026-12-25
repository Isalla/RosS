//! Der Instruktions-Untersatz-Decoder (Ross-Orakel V1).
//!
//! Er kennt genau das, was ein Ross-Gast brauchen darf: die allgemeine
//! Ganzzahl-ISA (Bewegung, Logik, Sprünge, Stack, Schiebearbeit,
//! Systembefehle) — und er ist darin streng. Was er nicht kennt, ist
//! kein unbekannter Befehl, sondern ein Verstoß. Die drei Fallen, die
//! Ross in M6-2 das Leben schwermachten, sind seine Kernregeln:
//!
//! - `89 07` **ist** `mov [rdi], eax` (mod=00, rm=111 = RDI ohne
//!   Verdrängung) — aber mit REX.B wird daraus `[r15]`, und der Gast
//!   malt in ein anderes Register. Der echte `[r10]`-Zug heißt `41 89 12`.
//! - Die eigentliche disp32-Falle ist `mod=00, rm=101`: `89 05 <32B>`
//!   adressiert RIP plus Verdrängung, nicht `[rbp]` — und in rip-Formen
//!   ist ein disp8 ungleich 0 kein Versehen (`48 C7 46 60 …` schreibt
//!   `[rsi+0x60]`, `8D 05 …` ist ein Lesezug).
//! - Ein REX allein (bis ans Codeende) und `0F 3E`/`0F 3F` sind keine
//!   Befehle — die CPU hebt #UD(0).
//!
//! Der Decoder ist `core`-only: er läuft auf dem Wirt im Test und darf
//! später (M7) als Zweitbauer-Gegenstück im Kernel dieselbe Regel prüfen,
//! bevor Codestoff in den Gast-RIP darf.

/// Die längste gültige Instruktionsfolge: 15 Bytes.
pub const MAX_BEFEHLSBYTE: usize = 15;

/// Was ein Befehl tut — grob genug für Analyse, eng genug für Regelchecks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Semantik {
    /// Kein gültiger, erlaubter Befehl — der Gast wäre gestorben.
    Ungueltig(&'static str),
    /// Liest oder schreibt Speicher (Adresse aus Basis/Index/Disp).
    Speicher,
    /// Nur Register und Sofortwerte.
    NurRegister,
    /// Sprung relativ (Ziel = nächste Adresse + Verschiebung).
    Sprung,
    /// Bedingter Sprung relativ.
    SprungBedingt(&'static str),
    /// Aufruf relativ (Stackzugriff inklusive).
    Aufruf,
    /// Rücksprung.
    Rueckkehr,
    /// `hlt` — der Gast steht still.
    Halt,
    /// Ein Systemereignis (`syscall`, `int n`, `iret`).
    System(&'static str),
    /// `in`/`out` — Ein/Aus zum Gerät (M6-3): kein Speicherzugriff, der
    /// Wert aus `RAX` kommt vom Gerät und ist dem Analysierer unbekannt.
    /// `true` = Eingabe (`in`), `false` = Ausgabe (`out`).
    EinAus(bool),
    /// Sprung oder Aufruf über Speicher/Register — Ziel nicht bekannt.
    Indirekt(&'static str),
    /// Zeitstempel und Verwandtes — die Folge ist nicht vorhersagbar.
    Nichtdeterministisch,
}

/// Ein dekodierter Befehl: Länge, Felder, Bedeutung.
#[derive(Clone, Copy, Debug)]
pub struct Befehl {
    /// Gesamtlänge in Bytes (Präfixe inklusive).
    pub laenge: usize,
    /// REX-Präfix-Codierung (W=8, R=4, X=2, B=1); 0 ohne REX.
    pub rex: u8,
    /// Das Opcode-Byte (bei Zwei-Byte-Codes: das zweite Byte nach 0F).
    pub opcode: u8,
    /// `true`, wenn dem Opcode ein `0F` voranging.
    pub zweibyte: bool,
    /// ModRM-Byte, falls vorhanden.
    pub modrm: Option<u8>,
    /// SIB-Byte, falls vorhanden.
    pub sib: Option<u8>,
    /// Verdrängung in Bytes (vorzeichenbehaftet), falls vorhanden.
    pub disp: Option<i64>,
    /// Sofortwert in Bytes (vorzeichenbehaftet), falls vorhanden.
    pub sofort: Option<i64>,
    /// Die Reg-Nummer, felderweitert (0..15).
    pub reg: u8,
    /// Die Rm-/Basis-Nummer, felderweitert (0..15).
    pub rm: u8,
    /// Die Reg-Feld-Nummer *unerweitert* (die /0-../7-Gruppendeutung).
    pub gruppe: u8,
    /// Absolute Speicher operands-Adresse (moffs, M6-3b): gesetzt bei
    /// `67 A1/A3 <adr32>` — ein `mov` ohne ModRM, dessen Adresse das
    /// Immediate ist. Kein Feld vor ihr ist dann belegt.
    pub moffs: Option<u64>,
    /// Die Bedeutung in einer Zeile — der Kern der Diagnose.
    pub semantik: Semantik,
}

impl Befehl {
    /// `true`, wenn der ModRM-Teil eine Speicheradresse adressiert
    /// (also `mod != 3`), nicht bloß ein Register — oder wenn überhaupt
    /// ein absolutes moffs-Operand steht (M6-3b).
    pub fn ist_speicherzugriff(&self) -> bool {
        if self.moffs.is_some() {
            return true;
        }
        match self.modrm {
            Some(m) => (m >> 6) != 3,
            None => false,
        }
    }

    /// Reiner Lesezugriff? (bewegliches Laden, Prüfen — kein Speichern)
    pub fn ist_lesezugriff(&self) -> bool {
        !self.schreibt_speicher() && self.ist_speicherzugriff()
    }

    /// Schreibt der Befehl in den adressierten Speicher?
    pub fn schreibt_speicher(&self) -> bool {
        if !self.ist_speicherzugriff() {
            return false;
        }
        if self.zweibyte {
            // 0F-Bewegungen: movzx/movsx lesen nur, 0F A2/AD schreiben.
            return matches!(self.opcode, 0x88 | 0x89 | 0xA3 | 0xAB | 0xAD);
        }
        match self.opcode {
            // moffs (M6-3b): `67 A3` speichert eax ins Absolute, `67 A1`
            // liest daraus (die Byte-Formen A0/A2 kennt der Untersatz nicht).
            0xA0..=0xA3 => matches!(self.opcode, 0xA2 | 0xA3),
            // mov r/m, r | r/m, imm | pop r/m | xchg-Ältere | push liest nur
            0x88..=0x8B => {
                // 8A/8B laden in ein Register (r, r/m) — Lesen;
                // 88/89 schreiben in r/m.
                matches!(self.opcode, 0x88 | 0x89)
            }
            0xC6 | 0xC7 | 0x8F => true,
            // add/or/adc/sbb/and/sub/xor/cmp mit r/m-Ziel: alle bis cmp.
            0x00 | 0x01 | 0x08 | 0x09 | 0x10 | 0x11 | 0x18 | 0x19 | 0x20 | 0x21 | 0x28 | 0x29
            | 0x30 | 0x31 => true,
            0x38 | 0x39 => false, // cmp liest nur
            // Gruppen: F6/F7 mit Ziel r/m (test liest nur, idiv/not neg schreiben)
            0xF6 | 0xF7 => !matches!(self.gruppe & 7, 0 | 1),
            // FE/FF: inc/dec/push — push schreibt nicht in das Ziel.
            0xFE | 0xFF => !matches!(self.gruppe & 7, 6),
            // Schieben mit Ziel r/m.
            0xC0 | 0xC1 | 0xD0 | 0xD1 | 0xD2 | 0xD3 => true,
            _ => false,
        }
    }
}

/// Immediate-Arten pro Opcode.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Immart {
    Kein,
    /// Ein Byte.
    Zeichen,
    /// Satz (32 Bit, bei REX.W vorzeichenbehaftet nach 64Bit erweitert).
    Satz,
    /// Voller Satz: `mov r64, imm64` (REX.W + B8+rd) — acht Byte.
    Satz64,
    /// Verschiebung wie ein Satz, aber vorzeichenbehaftet.
    SprungSatz,
    /// Verschiebung wie ein Zeichen, aber vorzeichenbehaftet (kurze
    /// Sprünge: `0xF4` ist −12, nicht 244).
    SprungZeichen,
}

/// Die Ein-Byte-Tabelle: (Semantik, ModRM-Pflicht, Immediate-Art).
fn einbyte_tabelle(op: u8) -> (Semantik, bool, Immart) {
    use Immart::*;
    use Semantik::*;
    match op {
        0x00 | 0x08 | 0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38 => (Speicher, true, Kein),
        0x01 | 0x09 | 0x11 | 0x19 | 0x21 | 0x29 | 0x31 => (Speicher, true, Kein),
        0x39 => (Speicher, true, Kein),
        0x04 | 0x0C | 0x14 | 0x1C | 0x24 | 0x2C | 0x34 | 0x3C => (NurRegister, false, Zeichen),
        0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D | 0x35 | 0x3D => (NurRegister, false, Satz),
        0x50..=0x5F => (NurRegister, false, Kein),
        0x68 => (NurRegister, false, Satz),
        0x6A => (NurRegister, false, Zeichen),
        0x88..=0x8B => (Speicher, true, Kein),
        0xA0..=0xA3 => (Speicher, false, Satz),
        0xB0..=0xB7 => (NurRegister, false, Zeichen),
        0xB8..=0xBF => (NurRegister, false, Satz),
        0x84 | 0x85 => (Speicher, true, Kein),
        0xA8 => (NurRegister, false, Zeichen),
        0xA9 => (NurRegister, false, Satz),
        0x80 => (Speicher, true, Zeichen),
        0x81 => (Speicher, true, Satz),
        0x83 => (Speicher, true, Zeichen),
        0xC0 | 0xC1 => (Speicher, true, Zeichen),
        0xD0..=0xD3 => (Speicher, true, Kein),
        0xF6 => (Speicher, true, Kein),
        0xF7 => (Speicher, true, Kein),
        0xFE | 0xFF => (Speicher, true, Kein),
        0xC6 => (Speicher, true, Zeichen),
        0xC7 => (Speicher, true, Satz),
        0x8D => (Speicher, true, Kein),
        0x8F => (Speicher, true, Kein),
        0xE8 => (Aufruf, false, SprungSatz),
        0xE9 => (Sprung, false, SprungSatz),
        0xEB => (Sprung, false, SprungZeichen),
        0x70..=0x7F => (SprungBedingt("jcc"), false, SprungZeichen),
        0xE0..=0xE3 => (SprungBedingt("loop/jxz"), false, SprungZeichen),
        0xC3 => (Rueckkehr, false, Kein),
        0xC2 => (Rueckkehr, false, Satz),
        0x9C | 0x9D | 0xC9 => (NurRegister, false, Kein),
        0xCC => (System("int3"), false, Kein),
        0xCD => (System("int n"), false, Zeichen),
        0xCF => (System("iret"), false, Kein),
        // Ein/Aus zum Gerät (M6-3): die formschlanken Varianten mit
        // Immediate-Port (0xE4–0xE7) und mit DX (0xEC–0xEF). Die
        // String-Formen 0x6C–0x6F bleiben verboten — Ross hält REP nicht.
        0xE4 | 0xE5 => (EinAus(true), false, Zeichen),
        0xE6 | 0xE7 => (EinAus(false), false, Zeichen),
        0xEC | 0xED => (EinAus(true), false, Kein),
        0xEE | 0xEF => (EinAus(false), false, Kein),
        0xF4 => (Halt, false, Kein),
        0xF5 | 0xF8..=0xFD => (NurRegister, false, Kein),
        0x98 | 0x99 => (NurRegister, false, Kein),
        0x90..=0x97 | 0x9E | 0x9F => (NurRegister, false, Kein),
        0xD7 => (Speicher, false, Kein), // xlat m8: Basis ist RAX, kein ModRM
        // In 64-Bit ungültige Ein-Byte-Codes:
        0x06 | 0x07 | 0x0E | 0x0F | 0x16 | 0x17 | 0x1E | 0x27 | 0x2F | 0x37 | 0x3F | 0x60
        | 0x61 | 0x62 | 0xC4 | 0xC5 | 0xD6 | 0xCE => (Ungueltig("64-Bit-ungueltig"), false, Kein),
        _ => (Ungueltig("Ross-Untersatz unbekannt"), false, Kein),
    }
}

/// Die Zwei-Byte-Tabelle (`0F …`): (Semantik, ModRM-Pflicht, Immediate-Art).
fn zweibyte_tabelle(op: u8) -> (Semantik, bool, Immart) {
    use Immart::*;
    use Semantik::*;
    match op {
        0x80..=0x8F => (SprungBedingt("jcc weit"), false, SprungSatz),
        0x90..=0x9F => (NurRegister, true, Kein), // setcc r/m8
        0xB6 | 0xB7 | 0xBE | 0xBF => (Speicher, true, Kein),
        0xAF => (Speicher, true, Kein), // imul r, r/m
        0x05 => (System("syscall"), false, Kein),
        0x0B => (System("ud2"), false, Kein),
        0x06 | 0x08 | 0x09 | 0x30 | 0x77 | 0xA0 | 0xA1 | 0xA8 | 0xAA => (NurRegister, false, Kein),
        0xA2 => (NurRegister, false, Kein), // cpuid
        // Kontrollregister-Zugriff: Ring 0 — im Gast #GP(0), kein Speicher.
        0x20..=0x23 => (Ungueltig("Kontrollregister-Zugriff"), true, Kein),
        // SSE/Mmx gehören nicht zum Ross-Untersatz.
        0x10 | 0x11 | 0x28 | 0x29 | 0x6F | 0x7E | 0x7F | 0xEF => (
            Ungueltig("Vektor-/Fliesskoma-Befehl nicht erlaubt"),
            true,
            Kein,
        ),
        // Die ModRMlose 0F-Familie, die Ross als Nur-Register führt;
        // rdtsc (0F 31) ist nichtdeterministisch wie 32..=37.
        0x31..=0x37 => (Nichtdeterministisch, false, Kein),
        _ => {
            // Alles andere (BsF/BsR, Bswap, Cmovcc, Xadd, Pause …) behandelt
            // der Untersatz als Register-/Speicheroperation mit ModRM.
            (Speicher, true, Kein)
        }
    }
}

/// Dekodiert den ersten Befehl in `bytes`. `None` bei unvollständiger
/// Folge oder Opcode ohne Länge (dann ist auch die Folge selbst kaputt).
pub fn dekode(bytes: &[u8]) -> Option<Befehl> {
    let ende = core::cmp::min(bytes.len(), MAX_BEFEHLSBYTE + 8);
    let bytes = &bytes[..ende];
    let mut i = 0usize;
    let mut rex = 0u8;
    let mut zweibyte = false;
    // Das Adressgrößen-Präfix 0x67 (M6-3b): es macht das moffs-Operand
    // zur 32-Bit-Adresse — die einzige Form, die der Kernel auf dem
    // Geraetefenster beantwortet. Das Operandgroessen-Praefix 0x66
    // bleibt fremd: 16-Bit-Geraetezugriffe hat Ross nicht.
    let mut adr32 = false;
    loop {
        let b = *bytes.get(i)?;
        match b {
            0x40..=0x4F => {
                rex = b - 0x40;
                i += 1;
            }
            // Segment- und Zustandspräfixe, die Ross gelten lässt.
            0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0xF0 | 0xF2 | 0xF3 => {
                i += 1;
            }
            0x67 => {
                adr32 = true;
                i += 1;
            }
            0x0F => {
                zweibyte = true;
                i += 1;
                let zweites = *bytes.get(i)?;
                if zweites == 0x3E || zweites == 0x3F {
                    // Die Reservierten: 0F 3E / 0F 3F sind keine Befehle.
                    return Some(Befehl {
                        laenge: i + 1,
                        rex,
                        opcode: zweites,
                        zweibyte: true,
                        modrm: None,
                        sib: None,
                        disp: None,
                        sofort: None,
                        reg: 0,
                        rm: 0,
                        gruppe: 0,
                        moffs: None,
                        semantik: Semantik::Ungueltig("0F 3E/3F reserviert — nie gueltig"),
                    });
                }
                break;
            }
            _ => break,
        }
    }
    // Ein REX allein bis ans Ende ist kein Befehl (#UD): die Folge bricht.
    let opcode = *bytes.get(i)?;
    i += 1;
    let (grund_semantik, modrm_pflicht, immart) = if zweibyte {
        zweibyte_tabelle(opcode)
    } else {
        einbyte_tabelle(opcode)
    };
    // Ein REX allein bis ans Ende ist schon oben an der fehlenden
    // Opcode-Byte gescheitert — ein einzelner ungültiger Opcode hier
    // bleibt ein Befehl mit Länge 1 und seinem Ungültigkeitsgrund.
    let (mut modrm, mut sib, mut disp) = (None, None, None);
    let mut gruppe = 0;
    let mut reg = 0u8;
    let mut rm = 0u8;
    if modrm_pflicht {
        let m = *bytes.get(i)?;
        i += 1;
        modrm = Some(m);
        gruppe = (m >> 3) & 7;
        let modfeld = m >> 6;
        let rohf = m & 7;
        rm = rohf | if rex & 1 != 0 { 8 } else { 0 };
        reg = gruppe | if rex & 4 != 0 { 8 } else { 0 };
        if modfeld != 3 {
            // Eine Verdrängung ist nur da, wenn das ModRM sie kodiert —
            // mod=00 ohne rip-/SIB-Sonderfall heißt: gar keine.
            let sip_rip = if rohf == 4 {
                let s = *bytes.get(i)?;
                i += 1;
                sib = Some(s);
                modfeld == 0 && (s & 7) == 5
            } else {
                false
            };
            disp = match modfeld {
                0 if rohf == 5 || sip_rip => {
                    let mut v = [0u8; 4];
                    v.copy_from_slice(bytes.get(i..i + 4)?);
                    i += 4;
                    Some(i32::from_le_bytes(v) as i64) // rip-relativ oder absolut
                }
                0 => None,
                1 => {
                    let v = *bytes.get(i)? as i8;
                    i += 1;
                    Some(v as i64)
                }
                _ => {
                    let mut v = [0u8; 4];
                    v.copy_from_slice(bytes.get(i..i + 4)?);
                    i += 4;
                    Some(i32::from_le_bytes(v) as i64)
                }
            };
        }
    }
    // F6/F7: test trägt ein Immediate, die übrigen Gruppenformen keines
    // (not/neg/mul/div/mul/…/idiv sind reine Register-/Speicherzielformen).
    let immart = match (zweibyte, opcode) {
        (false, 0xF6) => Immart::Zeichen,
        (false, 0xF7) => Immart::Satz,
        (false, 0xD7) => Immart::Kein,
        // mov r64, imm64: die einzige Form, die einen vollen 64-Bit-Wert
        // lädt — acht Byte Immediate, ohne Vorzeichen Erweiterung.
        (false, 0xB8..=0xBF) if rex & 8 != 0 => Immart::Satz64,
        _ => immart,
    };
    // 0x8F /0 pop r/m trägt kein Immediate — bleibt Keiner (ModRM oben).
    let sofort = match immart {
        Immart::Kein => None,
        Immart::Zeichen => {
            let v = *bytes.get(i)? as i64;
            i += 1;
            Some(v)
        }
        Immart::Satz => {
            let mut v = [0u8; 4];
            v.copy_from_slice(bytes.get(i..i + 4)?);
            i += 4;
            if rex & 8 != 0 {
                Some(i32::from_le_bytes(v) as i64) // REX.W: vorzeichenbehaftet
            } else {
                Some(u32::from_le_bytes(v) as i64)
            }
        }
        Immart::Satz64 => {
            let mut v = [0u8; 8];
            v.copy_from_slice(bytes.get(i..i + 8)?);
            i += 8;
            Some(u64::from_le_bytes(v) as i64)
        }
        Immart::SprungSatz => {
            let mut v = [0u8; 4];
            v.copy_from_slice(bytes.get(i..i + 4)?);
            i += 4;
            Some(i32::from_le_bytes(v) as i64)
        }
        Immart::SprungZeichen => {
            let v = *bytes.get(i)?;
            i += 1;
            Some(v as i8 as i64)
        }
    };
    if i > MAX_BEFEHLSBYTE {
        return None;
    }
    // Gruppen-Ordnung: nicht jede /0-../7-Nummer hat einen Befehl — und
    // wo keiner steht, hebt die CPU #UD(0), auch wenn der Opcode lebt.
    let grund_semantik = match (zweibyte, opcode, gruppe) {
        (false, 0xC6 | 0xC7 | 0x8F, g) if g != 0 => {
            Semantik::Ungueltig("Gruppennummer ohne Befehl")
        }
        (false, 0xFE, g) if g > 1 => Semantik::Ungueltig("FE nur /0 und /1"),
        (false, 0xFF, 7) => Semantik::Ungueltig("FF /7 ohne Befehl"),
        _ => grund_semantik,
    };
    // moffs (M6-3b): `mov` zwischen Register und absolutem Speicher —
    // kein ModRM, die Adresse ist das Immediate selbst. Der Ross-
    // Untersatz kennt nur die Wortform mit 32-Bit-Adresse (`67 A1/A3`):
    // der Kernel beantwortet das Geraetefenster in 4-Byte-Woertern,
    // `movabs` ohne 0x67 und die Byteform haben dort kein Gegenstueck.
    let mut moffs = None;
    let grund_semantik = if !zweibyte && matches!(opcode, 0xA0..=0xA3) {
        if !adr32 {
            Semantik::Ungueltig("moffs nur in 32-Bit-Adressform (0x67) erlaubt")
        } else if matches!(opcode, 0xA0 | 0xA2) {
            Semantik::Ungueltig("moffs-Byteform kennt Ross nicht")
        } else {
            moffs = Some((sofort.unwrap_or(0) as u64) & 0xFFFF_FFFF);
            grund_semantik
        }
    } else if adr32 {
        // 0x67 vor einem Nicht-moffs-Befehl waere zwar echt (32-Bit-
        // Adressberechnung), aber der Ross-Untersatz traegt sie nicht —
        // verschwaiegen darf der Decoder sie nicht, denn seine Adresse
        // rechnet 64-Bit.
        Semantik::Ungueltig("0x67 traegt Ross nur vor moffs (A1/A3)")
    } else {
        grund_semantik
    };
    Some(Befehl {
        laenge: i,
        rex,
        opcode,
        zweibyte,
        modrm,
        sib,
        disp,
        sofort,
        reg,
        rm,
        gruppe,
        moffs,
        semantik: grund_semantik,
    })
}

/// Nur die Länge des ersten Befehls (für Scan-Schleifen).
pub fn laenge(bytes: &[u8]) -> Option<usize> {
    dekode(bytes).map(|b| b.laenge)
}

/// Eine Adresse ist kanonisch, wenn die oberen 16 Bit eine Kopie von
/// Bit 47 sind — jede andere Adresse hebt im Gast #GP(0).
pub fn kanonisch(adresse: u64) -> bool {
    let oberes = adresse >> 47;
    oberes == 0 || oberes == 0x1FFFF
}

/// Register-Nummern der 64-Bit-Hälfte (0=Rax … 15=R15).
#[allow(missing_docs)]
pub mod reg_nr {
    pub const RAX: u8 = 0;
    pub const RCX: u8 = 1;
    pub const RDX: u8 = 2;
    pub const RBX: u8 = 3;
    pub const RSP: u8 = 4;
    pub const RBP: u8 = 5;
    pub const RSI: u8 = 6;
    pub const RDI: u8 = 7;
    pub const R8: u8 = 8;
    pub const R9: u8 = 9;
    pub const R10: u8 = 10;
    pub const R11: u8 = 11;
    pub const R12: u8 = 12;
    pub const R13: u8 = 13;
    pub const R14: u8 = 14;
    pub const R15: u8 = 15;
}

/// Berechnet die Speicheradresse eines Zugriffs, soweit möglich.
/// `register(i)` liefert den Wert der Basis- oder Index-Nummer, `None`
/// bei unbekanntem Wert. RIP-relative Formen ergeben `None` (die Adresse
/// hängt vom Ort im Code ab und wird hier nicht verfolgt).
pub fn ziel_adresse(b: &Befehl, register: impl Fn(u8) -> Option<u64>) -> Option<u64> {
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
        // SIB-Form: Skala/Index/Basis.
        let s = b.sib?;
        let skala = 1u64 << (s >> 6);
        let index_nr = (s >> 3) & 7;
        let basis_nr = s & 7 | if b.rex & 1 != 0 { 8 } else { 0 };
        let index_w = if index_nr == 4 && b.rex & 2 == 0 {
            None // kein Index (rsp als Index gibt es nicht)
        } else {
            let idx = index_nr | if b.rex & 2 != 0 { 8 } else { 0 };
            Some(register(idx)?)
        };
        if modfeld == 0 && (s & 7) == 5 {
            // Nur disp32 als Adresse.
            return Some(disp);
        }
        let basis = register(basis_nr)?;
        let idxw = index_w.unwrap_or(0);
        return Some(
            basis
                .wrapping_add(disp)
                .wrapping_add(idxw.wrapping_mul(skala)),
        );
    }
    if modfeld == 0 && rohf == 5 {
        return None; // rip-relativ — hier nicht verfolgt
    }
    let basis = register(b.rm)?;
    Some(basis.wrapping_add(disp))
}
