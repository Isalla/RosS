//! HID-Boot-Bericht → Tastatur-Ereignis, rein und ohne Gerätebezug.
//!
//! Der Boot-Protokoll-Bericht einer HID-Tastatur ist immer 8 Byte:
//! `[modifier, reserviert, usage0..usage5]`. Die Usage-Codes sind
//! USB-HID-Usage-Tisch 10 (Keyboard/Keypad); gemessen am QEMU-Gerät
//! `hw/usb/hid.c` (`hid_keycode2usage`-Tabelle) und dem Standard.
//! Diese Zuordnung ist Nachschlagen, nicht Raten: jeder Code, der
//! nicht sicher bekannt ist, wird zu `None` (kein Zeichen) — §17.

/// Länge eines Boot-Protokoll-Berichts in Byte.
pub const BERICHT_B: usize = 8;

/// Modifier-Bits im ersten Berichtsbyte.
pub mod modifier {
    pub const LSTRG: u8 = 1 << 0;
    pub const LVERSCHOBEN: u8 = 1 << 1;
    pub const LALTERNATIVE: u8 = 1 << 2;
    pub const LMETA: u8 = 1 << 3;
    pub const RSTRG: u8 = 1 << 4;
    pub const RVERSCHOBEN: u8 = 1 << 5;
    pub const RALTERNATIVE: u8 = 1 << 6;
    pub const RMETA: u8 = 1 << 7;
    /// Eine Taste zählt als gedrückt, wenn die linke ODER rechte Variante
    /// des Modifikators aktiv ist.
    pub fn verschoben(werte: u8) -> bool {
        werte & (LVERSCHOBEN | RVERSCHOBEN) != 0
    }
    pub fn steuerung(werte: u8) -> bool {
        werte & (LSTRG | RSTRG) != 0
    }
}

/// Pseudo-Usages für Modifikator-Änderungen (HID-Reservation 0xE0..0xE7,
/// Bitindex + 0xE0 — dieselbe Reihenfolge wie die Modifier-Bits).
pub const MODIFIER_USAGE_BASIS: u8 = 0xE0;

/// Ein einzelner Umschlag: eine Taste (oder ein Modifikator) wurde
/// gedrückt oder losgelassen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taste {
    /// HID-Usage-Code der Taste (Modifikatoren: `MODIFIER_USAGE_BASIS`+Bit).
    pub benutzung: u8,
    /// Stabiler Name für die Protokollzeile.
    pub name: &'static str,
    /// Druckleiten: ASCII-Byte dieses Drucks (unter den Modifiern DES
    /// Berichts); Loslassen und unbekannte Tasten: `None`.
    pub zeichen: Option<u8>,
    /// `true` = Druckflanke, `false` = Loslassflanke.
    pub drueckt: bool,
}

impl Taste {
    /// Der Text für die Konsole: nur druckende Druckflanken.
    pub fn text(&self) -> Option<char> {
        match (self.zeichen, self.drueckt) {
            (Some(z), true) => Some(z as char),
            _ => None,
        }
    }
}

/// Die Änderungen eines Berichts gegenüber dem gemerkten Vorzustand —
/// feste Obergrenze 12 (6 Druck- + 6 Loslass-Usages), ohne Allozieren.
#[derive(Debug, Clone, Copy)]
pub struct Bericht {
    pub eintraege: [Taste; 12],
    pub anzahl: u8,
}

impl Bericht {
    pub(crate) fn leer() -> Self {
        Bericht {
            eintraege: [Taste {
                benutzung: 0,
                name: "",
                zeichen: None,
                drueckt: false,
            }; 12],
            anzahl: 0,
        }
    }
    fn anfuegen(&mut self, taste: Taste) {
        if (self.anzahl as usize) < self.eintraege.len() {
            self.eintraege[self.anzahl as usize] = taste;
            self.anzahl += 1;
        }
    }
}

/// Der gemerkte Zustand zweier Berichte — damit `flanke` die Differenz
/// bilden kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Zustand {
    pub modifier: u8,
    pub benutzungen: [u8; 6],
}

impl Zustand {
    /// Neuer Zustand aus einem 8-Byte-Boot-Bericht.
    pub fn aus_bericht(bericht: &[u8; BERICHT_B]) -> Self {
        let mut benutzungen = [0u8; 6];
        benutzungen.copy_from_slice(&bericht[2..8]);
        Zustand {
            modifier: bericht[0],
            benutzungen,
        }
    }
}

/// Diff zwischen Vor- und Nachzustand: erst alle Druckflanken, dann alle
/// Loslassflanken, zuletzt die Modifier-Flanken.
pub fn flanke(vorher: &Zustand, jetzt: &Zustand) -> Bericht {
    let mut b = Bericht::leer();
    // Druck: in jetzt, nicht in vorher.
    for u in jetzt.benutzungen.iter().copied() {
        if u != 0 && vorher.benutzungen.iter().position(|&v| v == u).is_none() {
            b.anfuegen(Taste {
                benutzung: u,
                name: name_fuer(u),
                zeichen: zeichen_fuer(
                    u,
                    modifier::verschoben(jetzt.modifier),
                    modifier::steuerung(jetzt.modifier),
                ),
                drueckt: true,
            });
        }
    }
    // Loslass: in vorher, nicht in jetzt.
    for u in vorher.benutzungen.iter().copied() {
        if u != 0 && jetzt.benutzungen.iter().position(|&v| v == u).is_none() {
            b.anfuegen(Taste {
                benutzung: u,
                name: name_fuer(u),
                zeichen: None,
                drueckt: false,
            });
        }
    }
    // Modifier-Flanken (Pseudo-Usage je Bit).
    let wechsel = vorher.modifier ^ jetzt.modifier;
    for bit in 0..8u8 {
        if wechsel & (1 << bit) != 0 {
            let u = MODIFIER_USAGE_BASIS + bit;
            b.anfuegen(Taste {
                benutzung: u,
                name: name_fuer(u),
                zeichen: None,
                drueckt: jetzt.modifier & (1 << bit) != 0,
            });
        }
    }
    b
}

/// Reines Nachschlagen: Usage + Modifier → ASCII, sonst `None`.
/// US-Layout; Strg auf Buchstaben/Zeichen → Steuerbyte (Maske 0x1f),
/// wie es die existing Ross-Eingabe (i8042/ConIn) liefert.
pub fn zeichen_fuer(benutzung: u8, verschoben: bool, steuerung: bool) -> Option<u8> {
    let basis = match benutzung {
        // 0x04..=0x1D = a..z
        0x04..=0x1D => b'a' + (benutzung - 0x04),
        // 0x1E..=0x27 = 1..0
        0x1E..=0x27 => b'1' + (benutzung - 0x1E),
        0x28 => b'\r', // Enter
        0x29 => 0x1b,  // Escape
        0x2a => 0x08,  // Backspace
        0x2b => b'\t', // Tabulator
        0x2c => b' ',  // Leertaste
        0x2d => b'-',
        0x2e => b'=',
        0x2f => b'[',
        0x30 => b']',
        0x31 => b'\\',
        0x33 => b';',
        0x34 => b'\'',
        0x35 => b'`',
        0x36 => b',',
        0x37 => b'.',
        0x38 => b'/',
        0x64 => b'<', // ISO-Neu-/Taste — unverschoben nur als '<' führbar
        _ => return None,
    };
    let gezeichnet = if verschoben {
        match benutzung {
            0x04..=0x1D => basis - 32, // Großbuchstaben
            0x1E => b'!',
            0x1F => b'@',
            0x20 => b'#',
            0x21 => b'$',
            0x22 => b'%',
            0x23 => b'^',
            0x24 => b'&',
            0x25 => b'*',
            0x26 => b'(',
            0x27 => b')',
            0x2d => b'_',
            0x2e => b'+',
            0x2f => b'{',
            0x30 => b'}',
            0x31 => b'|',
            0x33 => b':',
            0x34 => b'"',
            0x35 => b'~',
            0x36 => b'<',
            0x37 => b'>',
            0x38 => b'?',
            _ => basis,
        }
    } else {
        basis
    };
    if steuerung {
        // Strg liefert nur für Buchstaben und eine handvolle Klassiker ein
        // eindeutiges Steuerbyte; alles andere bleibt None (kein Raten).
        return match gezeichnet {
            b'@'..=b'_' | b'a'..=b'z' => Some(gezeichnet & 0x1f),
            _ => None,
        };
    }
    Some(gezeichnet)
}

/// Stabiler deutscher Kurzname für die Protokollzeile; unbekannt →
/// `usage-unbekannt` (benannt, nicht verschwiegen).
pub fn name_fuer(benutzung: u8) -> &'static str {
    match benutzung {
        0x04..=0x1D => {
            const BUCHSTABEN: [&str; 26] = [
                "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p",
                "q", "r", "s", "t", "u", "v", "w", "x", "y", "z",
            ];
            BUCHSTABEN[(benutzung - 0x04) as usize]
        }
        0x1E => "eins",
        0x1F => "zwei",
        0x20 => "drei",
        0x21 => "vier",
        0x22 => "fuenf",
        0x23 => "sechs",
        0x24 => "sieben",
        0x25 => "acht",
        0x26 => "neun",
        0x27 => "null",
        0x28 => "enter",
        0x29 => "escape",
        0x2a => "backspace",
        0x2b => "tabulator",
        0x2c => "leertaste",
        0x2d => "bindestrich",
        0x2e => "gleich",
        0x2f => "eckig-auf",
        0x30 => "eckig-zu",
        0x31 => "backslash",
        0x32 => "raute",
        0x33 => "semikolon",
        0x34 => "apostroph",
        0x35 => "grave",
        0x36 => "komma",
        0x37 => "punkt",
        0x38 => "slash",
        0x4a => "pos1",
        0x4b => "ende",
        0x4c => "bild-rauf",
        0x4d => "bild-runter",
        0x4f => "pfeil-rechts",
        0x50 => "pfeil-links",
        0x51 => "pfeil-runter",
        0x52 => "pfeil-rauf",
        0x64 => "iso-strich",
        0xE0 => "strg",
        0xE1 => "verschoben",
        0xE2 => "alternative",
        0xE3 => "meta",
        0xE4 => "strg-rechts",
        0xE5 => "verschoben-rechts",
        0xE6 => "alternative-rechts",
        0xE7 => "meta-rechts",
        _ => "usage-unbekannt",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn druck_und_lossassung_des_selben_codes() {
        // Ein Tastenwechsel 'a'(0x04)→'b'(0x05) auf gleicher Stelle liefert
        // zwei Ereignisse: Loslass a, Druck b.
        let vorher = Zustand {
            modifier: 0,
            benutzungen: [0x04, 0, 0, 0, 0, 0],
        };
        let jetzt = Zustand {
            modifier: 0,
            benutzungen: [0x05, 0, 0, 0, 0, 0],
        };
        let b = flanke(&vorher, &jetzt);
        assert_eq!(b.anzahl, 2);
        let druck = b.eintraege.iter().find(|t| t.drueckt).unwrap();
        assert_eq!(druck.benutzung, 0x05);
        assert_eq!(druck.zeichen, Some(b'b'));
        let loss = b.eintraege.iter().find(|t| !t.drueckt).unwrap();
        assert_eq!(loss.benutzung, 0x04);
    }

    #[test]
    fn modifikator_aendert_zeichen() {
        assert_eq!(zeichen_fuer(0x04, true, false), Some(b'A'));
        assert_eq!(zeichen_fuer(0x04, false, false), Some(b'a'));
        assert_eq!(zeichen_fuer(0x04, false, true), Some(0x01)); // Strg-a
        assert_eq!(zeichen_fuer(0x1E, true, false), Some(b'!'));
    }

    #[test]
    fn modifier_flanke_erscheint() {
        let vorher = Zustand {
            modifier: 0,
            benutzungen: [0; 6],
        };
        let jetzt = Zustand {
            modifier: modifier::LVERSCHOBEN,
            benutzungen: [0; 6],
        };
        let b = flanke(&vorher, &jetzt);
        assert_eq!(b.anzahl, 1);
        assert!(b.eintraege[0].drueckt);
        assert_eq!(b.eintraege[0].benutzung, MODIFIER_USAGE_BASIS + 1);
    }

    #[test]
    fn unbekannter_usage_ohne_zeichen() {
        let vorher = Zustand::default();
        let jetzt = Zustand {
            modifier: 0,
            benutzungen: [0xf0, 0, 0, 0, 0, 0],
        };
        let b = flanke(&vorher, &jetzt);
        assert_eq!(b.anzahl, 1);
        assert_eq!(b.eintraege[0].zeichen, None);
        assert_eq!(b.eintraege[0].name, "usage-unbekannt");
    }
}
