//! Der Postkasten (M6-1): der einzige Vertrag zwischen Gast und Ross.
//!
//! Der Gast schreibt in sein UC-Fenster, Ross liest mit — keine Interrupts,
//! keine Treiber, kein Ring. Eine Nachricht ist ein Satz fester 64-Bit-
//! Schlitze; das erste Wort ist die Zauberzahl, das zweite die Nummer.
//! So erkennt Ross jede Botschaft, auch wenn der Gast mitten im Schreiben
//! stehenblieb: halbe Nachrichten haben nie beide Wörter.

/// Zauberwort-Version 1: `ROSH` — Little Endian.
pub const ZAUBER: u64 = 0x4853_4F52;
/// Zauberwort-Version 2 (falls Ross je umnummeriert).
pub const ZAUBER_VERSION: u8 = 1;

/// Die Schlitze eines Briefs (Wortnummern im Fenster).
pub mod schacht {
    /// 0: Zauberzahl — wer hier nichts reinschreibt, schreibt nichts.
    pub const ZAUBER: usize = 0;
    /// 1: Art der Nachricht.
    pub const ART: usize = 1;
    /// 2: Erstes Feld.
    pub const FELD1: usize = 2;
    /// 3: Zweites Feld.
    pub const FELD2: usize = 3;
    /// 4: Herzschlag-Zähler.
    pub const TAKT: usize = 4;
    /// 5: Gast-Bild — der Wirt legt vor dem Einlass die GPA des
    /// Bild-Fensters ab; der Gast liest sie als einzige Kunde davon,
    /// wohin er malt (§22 M6-2, §23 V7: nur Fenster, die Ross zeigt).
    pub const GASTBILD: usize = 5;
    /// 6: Ton-Kennung — der Gast legt hier `vendor | device << 16` aus
    /// dem PCI-Kopf ab, wie er es über `0xCF8/0xCFC` selbst las (M6-3).
    pub const TON_KENNUNG: usize = 6;
    /// 7: Steuerqueue — das gepackte benutzte Wort der controlq:
    /// Bit 0..15 `used.idx`, 16..47 `id`, 48..63 niedriges `len`.
    pub const TON_CTRL: usize = 7;
    /// 8: Tonqueue — dieselbe Packung für die txq.
    pub const TON_TX: usize = 8;
    /// 9: Steuer-Antwort — `code | status << 32` aus dem Antwortspeicher.
    pub const TON_ANTWORT: usize = 9;
    /// 10: Geräte-Status-Rücklesung nach `FEATURES_OK`.
    pub const TON_STATUS: usize = 10;
}

/// Das Gast-Bild (M6-2): 640×512 px in 32 Bit BGRA — 1,25 MiB, Platz
/// auf einer freien RAM-Stufe, die der Wirt vor dem Einlass nennt.
pub const BILD_BREITE: usize = 640;
/// Zeilen des Gast-Bilds.
pub const BILD_HOEHE: usize = 512;
/// Bytes je Pixel (BGRA).
pub const BILD_BYTE_PRO_PX: usize = 4;
/// Das ganze Bild in Bytes (unter einer 2-MiB-Stufe).
pub const BILD_GROESSE: usize = BILD_BREITE * BILD_HOEHE * BILD_BYTE_PRO_PX;
/// Acht Querstreifen à 64 Zeilen — dasselbe Muster malt der Zweitbau.
pub const BILD_STREIFEN: usize = 8;
/// Zeilen je Streifen.
pub const BILD_ZEILEN_PRO_STREIFEN: usize = BILD_HOEHE / BILD_STREIFEN;
/// Die Streifen-Farben als BGRA-Worte (Bytefolge B, G, R, A im Speicher).
/// Der Zweitbau (`scripts/mkguest.py`) bettet genau diese Werte ein; der
/// Wirt prüft die letzten 32 Byte des Bilds und die gemalten Pixel dagegen.
pub const PALETTE: [u32; BILD_STREIFEN] = [
    0xFF00_00FF, // Blau
    0xFF00_FF00, // Grün
    0xFFFF_0000, // Rot
    0xFFFF_FF00, // Gelb
    0xFF00_FFFF, // Cyan
    0xFFFF_00FF, // Magenta
    0xFFFF_FFFF, // Weiß
    0xFF00_0000, // Schwarz (Alpha unterscheidet es vom leeren Speicher)
];

/// Die Botschaften des Ross-Demo-Gastes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum Art {
    /// Ich bin am Leben (Herzschlag); Feld1 = Takt.
    Herz = 1,
    /// Der Gast ruft Ross an (VMCALL-Fang); Feld1 = Grund.
    Ruf = 2,
    /// Der Gast will aus (HLT-Fang).
    Aus = 3,
    /// Exit ohne Botschaft (der Kern vermerkt Grund und Meldung im Protokoll).
    Fremdes = 4,
}

/// Grund-Codes für `Art::Ruf` (Feld1).
pub mod grund {
    /// Der Gast hat eine unbekannte Instruktion versucht.
    pub const UNBEKANNT: u64 = 1;
    /// Der Gast wollte I/O — Ross hat nichts versprochen.
    pub const IO: u64 = 2;
}

/// Ein gelesener Brief — vollständig oder verworfen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brief {
    /// Ein gültiger Brief.
    Nachricht {
        art: Art,
        feld1: u64,
        feld2: u64,
        takt: u64,
    },
    /// Kein Brief: Zauber fehlt oder Fenster leer.
    Leere,
}

/// Der Postkasten: ein Fenster aus `N` u64-Schlitzen.
#[derive(Debug, Clone)]
pub struct Postkasten {
    schlitze: [u64; POST_SCHLITZE],
}

/// Schlitze eines Postkastens (96 Byte — gut kleiner als eine Seite).
/// Sechs für den Briefverkehr (M6-1), einer fürs Gast-Bild (M6-2),
/// fünf für die Ton-Belege des Gastes (M6-3).
pub const POST_SCHLITZE: usize = 11;

impl Default for Postkasten {
    fn default() -> Self {
        Self::neu()
    }
}

impl Postkasten {
    pub const fn neu() -> Self {
        Postkasten {
            schlitze: [0; POST_SCHLITZE],
        }
    }

    /// Der Gast legt einen Brief nieder (Reihenfolge egal — der Leser
    /// verlangt beide Schlüsselwörter).
    pub fn lege(&mut self, art: Art, feld1: u64, feld2: u64, takt: u64) {
        self.schlitze[schacht::ZAUBER] = ZAUBER;
        self.schlitze[schacht::ART] = art as u64;
        self.schlitze[schacht::FELD1] = feld1;
        self.schlitze[schacht::FELD2] = feld2;
        self.schlitze[schacht::TAKT] = takt;
    }

    /// Ross hebt den Brief auf: nur Zauber + Art zählen; unbekannte Art
    /// wird `Fremdes`, damit der Loop nie stehenbleibt.
    pub fn hebe(&self) -> Brief {
        if self.schlitze[schacht::ZAUBER] != ZAUBER {
            return Brief::Leere;
        }
        let art = match self.schlitze[schacht::ART] {
            1 => Art::Herz,
            2 => Art::Ruf,
            3 => Art::Aus,
            _ => Art::Fremdes,
        };
        Brief::Nachricht {
            art,
            feld1: self.schlitze[schacht::FELD1],
            feld2: self.schlitze[schacht::FELD2],
            takt: self.schlitze[schacht::TAKT],
        }
    }

    /// Der Gast leert seinen Kasten (nach beantworteter Nachricht).
    pub fn leere(&mut self) {
        self.schlitze = [0; POST_SCHLITZE];
    }

    /// Rohschacht für den Kernel (Schreib- und Lesespiegel des Fensters).
    pub fn schacht(&self, i: usize) -> u64 {
        self.schlitze.get(i).copied().unwrap_or(0)
    }

    /// Gastseite: schreibe einen Rohschacht (nur für den Spiegel).
    pub fn setze_schacht(&mut self, i: usize, wert: u64) {
        if let Some(ort) = self.schlitze.get_mut(i) {
            *ort = wert;
        }
    }
}

/// Der Kern übersetzt VM-Exit-Gründe in Botschaften — die Nummerntafel
/// steht im Sourcespiegel `vmx-uapi.h` (EXIT_REASON_*).
pub fn art_aus_exit_grund(grund: u32) -> Art {
    match grund {
        12 => Art::Aus,  // HLT
        18 => Art::Ruf,  // VMCALL
        52 => Art::Herz, // Preemption-Timer-Tick = Lebenszeichen
        _ => Art::Fremdes,
    }
}
