//! Verb-Kodierung und Codec-Konstanten — die Sprache auf dem HDA-Halm.
//!
//! Ein CORB-Eintrag traegt ein 32-Bit-Wort:
//! `cad[31:28] | indirekt(27)=0 | nid[26:20] | verb+payload[19:0]`.
//! Die Unterteilung des Unterwortes ist TUECKISCH und sitzt so in QEMU
//! (`hda_audio_command`) wie in FreeBSD (`HDA_CMD`-Makros):
//!
//! - **12/8-Format** fuer Verben mit gesetzten Bits 10:8 (der Test
//!   `(wort & 0x70000) == 0x70000`): Verb = Bits 19:8 voll, Payload nur
//!   Bits 7:0. Beispiel: `GET_PARAMETER 0xF00`, `SET_POWER_STATE 0x705`.
//! - **4/16-Format** sonst: nur die oberen 4 Bit des Verbfeldes zaehlen,
//!   der Rest gehoert dem 16-Bit-Payload. Beispiel:
//!   `SET_STREAM_FORMAT 0x200` (Payload = ganzes Formatwort),
//!   `SET_AMP_GAIN_MUTE 0x300`.
//!
//! [`wort`]waehlt das Format anhand derselben Maske — Treiber und Mock
//! teilen damit zwangslaeufig jede Semantik (docs/07-Lektion).

/// Bauwort: Kadenz (Codec-Adresse), NID, 12-Bit-Verb, 16-Bit-Payload.
/// Fuer 12/8-Verben muss `payload <= 0xff` sein; fuer 4/16-Verben muss
/// das Verb-Untere Byte null sein (sonst verschluckt es Payload-Bits).
#[must_use]
pub const fn wort(cad: u8, nid: u8, verb: u16, payload: u16) -> u32 {
    let k = ((cad & 0xf) as u32) << 28;
    let n = ((nid & 0x7f) as u32) << 20;
    let v = ((verb as u32) & 0xfff) << 8;
    let p = (payload as u32) & 0xffff;
    k | n | v | p
}

/// Ist dieses Verb ein 12/8-Kandidat? (QEMU-Maske, auf das Wort gelegt.)
#[must_use]
pub const fn ist_zwoelf_acht(verb: u16) -> bool {
    verb & 0x700 == 0x700
}

/// Kehrt [`wort`] exakt so zurueck, wie QEMU (`hda_send_command`) und
/// FreeBSD (`HDA_CMD_*`-Makro-Kopf) es aufdraeseln. Nur fuer Goldtests.
#[must_use]
pub const fn zerlege(w: u32) -> (u8, u8, u16, u16) {
    let kad = ((w >> 28) & 0xf) as u8;
    let nid = ((w >> 20) & 0x7f) as u8;
    let unter = w & 0xfffff;
    let (verb, payload) = if unter & 0x70000 == 0x70000 {
        // 12/8: unter[19:8] = Verb, unter[7:0] = Payload
        (((unter >> 8) & 0xfff) as u16, (unter & 0xff) as u16)
    } else {
        // 4/16: unter[19:8] nur obere Nibble, [15:0] = Payload
        (((unter >> 8) & 0xf00) as u16, (unter & 0xffff) as u16)
    };
    (kad, nid, verb, payload)
}

// ——— Verben (12 Bit) ———
/// Parameter lesen: Payload = Parameter-Kennung. (QEMU: 0x0f00.)
pub const VB_PARAMETER: u16 = 0xf00;
/// Stream-Format am Widget setzen — 4/16, Payload = ganzes Formatwort.
pub const VB_SET_FORMAT: u16 = 0x200;
/// Amp Gain/Mute — 4/16 (unbenutzt bis M3, der Vollstaendigkeit wegen).
pub const VB_SET_AMP: u16 = 0x300;
/// Power-Status setzen (D0..D3 in Payload-Unteren 2 Bit).
pub const VB_SET_POWER: u16 = 0x705;
/// Konvektion: Stream-Tag << 4 | Kanal.
pub const VB_SET_CONV: u16 = 0x706;
/// Nadel-Schalttafel (Pin Widget Control).
pub const VB_SET_PIN_CTL: u16 = 0x707;
/// Konvektion lesen (Antwort: Tag << 4 | Kanal).
pub const VB_GET_CONV: u16 = 0xf06;
/// Nadel-Schalttafel lesen.
pub const VB_GET_PIN_CTL: u16 = 0xf07;
/// Default-Konfiguration der Nadel lesen (Gerätetyp, Farbe, Verbindung).
pub const VB_GET_CONFIG: u16 = 0xf1c;

// ——— Parameter-Kennungen (GET_PARAMETER) ———
pub const PAR_VENDOR: u8 = 0x00;
pub const PAR_SUBSYSTEM: u8 = 0x01;
pub const PAR_REVISION: u8 = 0x02;
pub const PAR_NODE_COUNT: u8 = 0x04;
pub const PAR_FUNCTION_TYPE: u8 = 0x05;
pub const PAR_FG_CAP: u8 = 0x08;
pub const PAR_WIDGET_CAP: u8 = 0x09;
pub const PAR_PCM: u8 = 0x0a;
pub const PAR_STREAM: u8 = 0x0b;
pub const PAR_PIN_CAP: u8 = 0x0c;
pub const PAR_CONNLIST_LEN: u8 = 0x0e;

// ——— Funktions-Typen (Antwort auf PAR_FUNCTION_TYPE) ———
/// QEMU/Linux-Aeltere-Zahl fuer die Audio-Funktion.
pub const FUNK_AUDIO_QEMU: u32 = 0x01;
/// Intel-Spec-Feld: Typ 0x08 in Bits 31:24.
pub const FUNK_AUDIO_SPEC: u32 = 0x08 << 24;

// ——— Widget-Typen (Antwort PAR_WIDGET_CAP, Bits 23:20) ———
pub const WID_SHIFT: u32 = 20;
pub const WID_AUD_OUT: u32 = 0x0;
pub const WID_AUD_IN: u32 = 0x1;
pub const WID_AUD_MIX: u32 = 0x2;
pub const WID_AUD_SEL: u32 = 0x3;
pub const WID_PIN: u32 = 0x4;
pub const WID_POWER: u32 = 0x5;
pub const WID_VOLKNOB: u32 = 0x6;
pub const WID_BEEP: u32 = 0x7;
pub const WID_VENDOR: u32 = 0xf;

// ——— Pin-Schalttafel ———
/// Ausgabeverstaerker der Nadel einschalten (AC_PINCTL_OUT_EN).
pub const PINCTL_OUT_EN: u16 = 1 << 6;
/// Eingangsschalttafel (fuer spaetere Aufnahme).
pub const PINCTL_IN_EN: u16 = 1 << 5;

// ——— CONFIG_DEFAULT-Felder ———
pub const KONFIG_PORT_MASKE: u32 = 0x3 << 30;
pub const KONFIG_GERAET_MASKE: u32 = 0xf << 20;
pub const KONFIG_GERAET_SHIFT: u32 = 20;
pub const KONFIG_FARBE_MASKE: u32 = 0xf << 12;
pub const KONFIG_FARBE_SHIFT: u32 = 12;

// ——— Formatwort (QEMU-/Linux-Auslegung, dreifach verifiziert) ———
/// Das Layout: Bits 0..3 = Kanalanzahl-1, Bits 6:4 = Breite,
/// Bits 13:11 = Vielfaches, Bit 14 = Grundtakt 44.1 kHz (sonst 48 kHz),
/// Bit 15 = Nicht-PCM. QEMU-Quellen: `AC_FMT_CHAN/BITS/MULT/BASE_*`.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Format {
    /// Abtaestraten-Grundlage: wahr = 44.1-kHz-Familie.
    pub grund_44k: bool,
    /// Breite-Code: 0=8, 1=16, 2=20, 3=24, 4=32 Bit.
    pub breite_code: u8,
    /// Kanale 1..15.
    pub kanale: u8,
}

impl Format {
    /// Das 16-Bit-Wort, das Controller-Register UND Widget-Verb sehen.
    #[must_use]
    pub const fn wort(self) -> u16 {
        let b = (self.breite_code as u16 & 0x7) << 4;
        let k = (self.kanale as u16 & 0xf).wrapping_sub(1) & 0xf;
        let g = if self.grund_44k { 1 << 14 } else { 0 };
        b | k | g
    }
}

/// Ross' Standard: 48 kHz, 16 Bit, Stereor === 0x0011.
#[must_use]
pub const fn standard_format() -> Format {
    Format {
        grund_44k: false,
        breite_code: 1,
        kanale: 2,
    }
}
