//! Die malbare Fläche: linearer RGBA-Pufferspeicher mit abgeschnittenen
//! Griffen. Jedes Setzen außerhalb des Randes wird beschnitten, nicht
//! umgeleitet und nie ein Panic — ein Fenster, das über den Rand wächst,
//! verliert Pixel, nicht das System.
//!
//! Die Fläche kennt keine Fenster und keine Schrift; sie kennt nur Rechtecke,
//! Ränder und Glyphen. Der Fensterstapel ([`crate::stapel`]) baut darauf.

use alloc::vec;
use alloc::vec::Vec;

/// Ein Pixel: RGBA, Alpha 255 = undurchsichtig.
pub type Farbe = [u8; 4];

/// Undurchsichtiges Blau-Schwarz — Ross' Grundton.
pub const DUNKEL: Farbe = [16, 16, 24, 255];
/// Fensterkörper-Grau.
pub const KOERPER: Farbe = [42, 42, 56, 255];
/// Titelbandschiefer.
pub const TITEL: Farbe = [24, 24, 36, 255];
/// Fokus-Ring: Ross-Gold.
pub const FOKUS: Farbe = [224, 176, 48, 255];
/// Einfassungs-Grau ohne Fokus.
pub const RAND: Farbe = [96, 96, 112, 255];
/// Textweiß.
pub const TEXT: Farbe = [232, 232, 240, 255];

/// Eine rechteckige Fläche mit `breite × höhe` Pixeln (RGBA, Zeile für Zeile).
pub struct Flaeche {
    breite: u32,
    höhe: u32,
    pixel: Vec<u8>,
}

impl Flaeche {
    /// Fläche in Grundfarbe; Breite/Höhe 0 ist erlaubt (nichts malbar).
    pub fn neu(breite: u32, höhe: u32, grund: Farbe) -> Self {
        let n = (breite as usize)
            .saturating_mul(höhe as usize)
            .saturating_mul(4);
        let mut pixel = vec![0u8; n];
        for p in pixel.as_chunks_mut::<4>().0 {
            p.copy_from_slice(&grund);
        }
        Self {
            breite,
            höhe,
            pixel,
        }
    }

    pub fn breite(&self) -> u32 {
        self.breite
    }

    pub fn höhe(&self) -> u32 {
        self.höhe
    }

    /// Pixel lesen; außerhalb der Fläche gibt es kein Pixel → `None`.
    /// Die Rechnung läuft in `usize` (64 Bit), damit große Flächen nicht
    /// in `u32`-Rundläufer verfallen; ein Puffer, der gegen `pixel.len()`
    /// geprüft bleibt, schneidet zusätzlich alles Abgeschnittene ab.
    pub fn pixel(&self, x: u32, y: u32) -> Option<Farbe> {
        let i = self.index(x, y)?;
        Some([
            self.pixel[i],
            self.pixel[i + 1],
            self.pixel[i + 2],
            self.pixel[i + 3],
        ])
    }

    /// Pixel setzen; außerhalb abgeschnitten (ohne Panic, ohne Umleitung).
    pub fn setze(&mut self, x: u32, y: u32, farbe: Farbe) {
        let Some(i) = self.index(x, y) else {
            return;
        };
        self.pixel[i..i + 4].copy_from_slice(&farbe);
    }

    /// Zeilenmajor-Index oder `None` (außerhalb / über dem Pufferende).
    fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.breite || y >= self.höhe {
            return None;
        }
        let z = y as usize * self.breite as usize + x as usize;
        let i = z.checked_mul(4)?;
        if i.checked_add(4)? > self.pixel.len() {
            return None;
        }
        Some(i)
    }

    /// Gefülltes Rechteck (Oberkante links = `x,y`; Schnitt mit der Fläche).
    pub fn rechteck(&mut self, x: u32, y: u32, breite: u32, höhe: u32, farbe: Farbe) {
        for zy in y..y.saturating_add(höhe).min(self.höhe) {
            for zx in x..x.saturating_add(breite).min(self.breite) {
                self.setze(zx, zy, farbe);
            }
        }
    }

    /// 1-Pixel-Rand um ein Rechteck (Linienstärke 1).
    pub fn rand(&mut self, x: u32, y: u32, breite: u32, höhe: u32, farbe: Farbe) {
        if breite == 0 || höhe == 0 {
            return;
        }
        // Obere und untere Zeile.
        for zx in x..x.saturating_add(breite).min(self.breite) {
            if y < self.höhe {
                self.setze(zx, y, farbe);
            }
            let unten = y.saturating_add(höhe - 1);
            if unten < self.höhe {
                self.setze(zx, unten, farbe);
            }
        }
        // Linke und rechte Spalte (Ecken überspringen — schon gemalt).
        for zy in y.saturating_add(1)..y.saturating_add(höhe - 1).min(self.höhe) {
            if x < self.breite {
                self.setze(x, zy, farbe);
            }
            let rechts = x.saturating_add(breite - 1);
            if rechts < self.breite {
                self.setze(rechts, zy, farbe);
            }
        }
    }

    /// Text malen: linksbündig bei `x,y`, ein Zeichen pro Zelle
    /// ([`crate::font::ZELLE_BREITE`] breit, [`crate::font::ZELLE_HOEHE`]
    /// hoch). Zeilenumbrüche rücken nach `x` zurück und eine Zeile tiefer.
    /// Unbekannte Zeichen werden zu [`crate::font::ERSETZUNG`] — sichtbar,
    /// nie still.
    pub fn text(&mut self, x: u32, y: u32, t: &str, farbe: Farbe) {
        let (mut cx, mut cy) = (x, y);
        for c in t.chars() {
            if c == '\n' {
                cx = x;
                cy = cy.saturating_add(crate::font::ZELLE_HOEHE as u32);
                continue;
            }
            let zeilen = crate::font::glyph(c).unwrap_or(crate::font::ERSETZUNG);
            for (ry, zeile) in zeilen.iter().enumerate() {
                for rx in 0..crate::font::GLYPH_BREITE {
                    if zeile & (1 << (4 - rx)) != 0 {
                        // saturating: ein Text, der über den Rand läuft,
                        // verliert Pixel — nie die Fläche.
                        self.setze(
                            cx.saturating_add(rx as u32),
                            cy.saturating_add(ry as u32),
                            farbe,
                        );
                    }
                }
            }
            cx = cx.saturating_add(crate::font::ZELLE_BREITE as u32);
        }
    }

    /// Breite eines Textes in Pixeln (ohne zu malen) — für Layout.
    pub fn text_breite(t: &str) -> u32 {
        let zeilen = t.split('\n');
        let max = zeilen.map(|z| z.chars().count()).max().unwrap_or(0);
        (max * crate::font::ZELLE_BREITE) as u32
    }

    /// Text mit HiDPI-Verstaerkung (M5-3): jedes Glyph-Pixel wird ein
    /// `skala`×`skala`-Block, Zellen ruecken um das `skala`-fache.
    /// Stufe 0 zaehlt als 1 — nichts zu malen ist keine Stufe.
    /// Ausserhalb wird wie immer abgeschnitten, nie umgeleitet.
    pub fn text_geskaliert(&mut self, x: u32, y: u32, t: &str, farbe: Farbe, skala: u32) {
        let s = skala.max(1);
        let (mut cx, mut cy) = (x, y);
        for c in t.chars() {
            if c == '\n' {
                cx = x;
                cy = cy.saturating_add((crate::font::ZELLE_HOEHE * s as usize) as u32);
                continue;
            }
            let zeilen = crate::font::glyph(c).unwrap_or(crate::font::ERSETZUNG);
            for (ry, zeile) in zeilen.iter().enumerate() {
                for rx in 0..crate::font::GLYPH_BREITE {
                    if zeile & (1 << (4 - rx)) != 0 {
                        self.rechteck(
                            cx.saturating_add((rx * s as usize) as u32),
                            cy.saturating_add((ry * s as usize) as u32),
                            s,
                            s,
                            farbe,
                        );
                    }
                }
            }
            cx = cx.saturating_add((crate::font::ZELLE_BREITE * s as usize) as u32);
        }
    }
}
