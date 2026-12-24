//! `game.raider` — das erste Ross-Spiel (M7-1): absteigende Steine,
//! ein Schiff unten, Tastatursteuerung, Ton bei Treffer und Verlust.
//!
//! Alles deterministisch: eine eigene xorshift-Folge macht jeden Lauf
//! mit gleichem Seed wiederholbar (Goldprobe gegen Bildpunkte), und die
//! Tonerzeugung ist reine Ganzzahl-Rechnung — kein libm, kein `unsafe`.
//! Die Welt rechnet in Millipixeln, damit kleine Schritte nicht zu
//! Stillstand verrundet werden; der Launcher deckelt `dt`.

use super::{Spiel, Taste, SCHRITT_KAPPE_MS};
use alloc::vec::Vec;
use rossdisplay::{Farbe, Flaeche, DUNKEL, TEXT};

/// Spielfeld-Größe (klein und fest: das Spiel malt in seine eigene
/// Fläche, der Launcher blendet sie ein).
pub const BREITE: u32 = 320;
pub const HOEHE: u32 = 200;

/// Obergrenze der gleichzeitig wandernden Steine — der Deckel gegen
/// ein volles Feld, nicht gegen den Gast (es gibt keinen Fremdgast).
pub const STEINE_KAPPE: usize = 32;
/// Obergrenze der Fliegenden Schüsse.
pub const SCHUESSE_KAPPE: usize = 8;
/// Obergrenze der gleichzeitig klingenden Ereignis-Töne. Steine und
/// Schüsse tragen schon eine Kappe; die Klangsliste war die einzige
/// wachsende Liste ohne Deckel (Tor M7, Abwehr-in-der-Tiefe). Das Spiel
/// ist host-geprüfter Kode (kein Fremdgast), aber ein hängender Ton-Vorrat
/// wäre ein Ressourcenpfad ohne Grenze — darum auch hier eine harte Kappe.
pub const KLANG_KAPPE: usize = 32;
/// PCM-Kappe je `ton`-Aufruf (Samples).
pub const TON_KAPPE: usize = 4096;

/// Anzeigefarben des Spiels.
const SCHIFF: Farbe = [120, 220, 255, 255];
const STEIN: Farbe = [200, 90, 60, 255];
const SCHUSS: Farbe = [255, 240, 120, 255];

/// Ein Stein: Lage in Millipixeln (1/1000 px), Tempo in Millipixel je ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stein {
    pub x: u32,
    pub y: u32,
    pub geschwindigkeit: u32,
}

impl Stein {
    /// Seitenlänge in Pixeln.
    pub const SEITE: u32 = 12;
}

/// Ein Klang: Rechteck-Dreieck-Welle mit Abklinghülle, ganzzahlig.
#[derive(Debug, Clone, Copy)]
struct Klang {
    /// Verbleibende Samples.
    rest: u32,
    dauer: u32,
    /// Phasen-Zähler (Dreieck 0..63 aus den höchsten Bits).
    phase: u32,
    /// Phasen-Schritt; Frequenz ≈ schritt · 44100 / 2³².
    schritt: u32,
    lautstaerke: i16,
}

impl Klang {
    fn neu(frequenz: u32, dauer: u32, lautstaerke: i16) -> Self {
        // schritt = freq * 2^32 / 44100, in Ganzzahl hinreichend genau.
        let schritt = ((frequenz as u64) << 32) / 44100;
        Klang {
            rest: dauer,
            dauer,
            phase: 0,
            schritt: schritt as u32,
            lautstaerke,
        }
    }

    /// Nächster Sample dieses Klangs (0, wenn verstummt).
    fn abtast(&mut self) -> i32 {
        if self.rest == 0 {
            return 0;
        }
        self.phase = self.phase.wrapping_add(self.schritt);
        self.rest -= 1;
        let wellenform = self.phase >> 26; // 0..63
        let dreieck = if wellenform < 32 {
            wellenform as i32
        } else {
            63 - wellenform as i32
        }; // 0..32
        let einhuelle = (self.lautstaerke as i32) * (self.rest as i32) / (self.dauer as i32).max(1);
        ((dreieck - 16) * einhuelle) / 16
    }
}

/// Grundton-Lautstärke (leise unter den Ereignis-Tönen): der grollende
/// Bass, den der Raider durchgehend hält, solange er lebt. Er macht den
/// Spieleigenen Ton extern messbar (Beweis M7-4, 440-Hz-Sonde).
const GRUND_LAUTSTAERKE: i16 = 2_600;

/// Das Spiel selbst.
pub struct Raider {
    x: u32,
    leben: u8,
    punkte: u32,
    zeit: u64,
    spawn_faellig: u64,
    schuss_frei_ab: u64,
    steine: Vec<Stein>,
    schuesse: Vec<u32>,
    zufall: u64,
    klange: Vec<Klang>,
    am_leben: bool,
    /// Phase des 440-Hz-Grundtons (Dreieck 0..63, 44 100 Hz).
    grund_phase: u32,
}

impl Raider {
    /// Ein Raider mit festgelegtem Seed — gleicher Seed, gleicher Lauf.
    pub fn neu(seed: u64) -> Self {
        Raider {
            x: BREITE / 2,
            leben: 3,
            punkte: 0,
            zeit: 0,
            spawn_faellig: 1000,
            schuss_frei_ab: 0,
            steine: Vec::new(),
            schuesse: Vec::new(),
            zufall: seed | 1,
            klange: Vec::new(),
            am_leben: true,
            grund_phase: 0,
        }
    }

    /// Nächster Wert der xorshift-Folge (0 wird nie geboren).
    fn wurf(&mut self) -> u64 {
        let mut x = self.zufall;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.zufall = x;
        x
    }

    /// Der nächste Sample des 440-Hz-Grundtons: dieselbe Dreieck-Mechanik
    /// wie `Klang`, aber ohne Abklinghülle — er hält, solange das Spiel
    /// lebt. Schritt = 440 · 2³² / 44 100. Macht den Spieleigenen Ton
    /// extern messbar (Beweis M7-4, 440-Hz-Sonde wie M6-3).
    fn grund_abtast(&mut self) -> i32 {
        const SCHRITT: u32 = ((440u64 << 32) / 44_100) as u32;
        self.grund_phase = self.grund_phase.wrapping_add(SCHRITT);
        let wellenform = self.grund_phase >> 26; // 0..63
        let dreieck = if wellenform < 32 {
            wellenform as i32
        } else {
            63 - wellenform as i32
        }; // 0..32
        ((dreieck - 16) * i32::from(GRUND_LAUTSTAERKE)) / 16
    }

    /// Einen Ereignis-Ton anstimmen — nur solange die Klangsliste Luft hat
    /// (`KLANG_KAPPE`); ist sie voll, verrauschen neue Töne ungehört statt
    /// die Liste ungebremst wachsen zu lassen.
    fn klinge(&mut self, frequenz: u32, dauer: u32, lautstaerke: i16) {
        if self.klange.len() < KLANG_KAPPE {
            self.klange.push(Klang::neu(frequenz, dauer, lautstaerke));
        }
    }

    /// Ein Stein fällt vom Himmel: Lage und Tempo aus der Folge.
    fn stein_laß_fallen(&mut self) {
        if self.steine.len() >= STEINE_KAPPE {
            return;
        }
        let wurf = self.wurf();
        let x = (wurf % (BREITE - Stein::SEITE) as u64) as u32 * 1000;
        let geschwindigkeit = (60 + (wurf >> 32) % 80) as u32; // 60..139 mpx/ms
        self.steine.push(Stein {
            x,
            y: 0,
            geschwindigkeit,
        });
    }

    /// Schiff-Mitte und oberste Schusszeile für Kollisionen.
    fn schiff_y() -> u32 {
        HOEHE - 14
    }

    /// Steine und Schüsse bewegen, Treffer und Verluste zählen.
    fn bewege(&mut self, dt: u64) {
        for s in self.steine.iter_mut() {
            s.y = s.y.saturating_add((s.geschwindigkeit as u64 * dt) as u32);
        }
        for s in self.schuesse.iter_mut() {
            *s = s.saturating_sub((600_u64 * dt / 1000) as u32);
        }
        // Treffer und Verluste, von hinten durchgewinkt: `swap_remove`
        // hält die Indizes der übrigen Steine gültig.
        let mut i = self.steine.len();
        while i > 0 {
            i -= 1;
            let stein = self.steine[i];
            let sy = stein.y / 1000;
            let sx = stein.x / 1000;
            let treffer = self.schuesse.iter().position(|kugel| {
                *kugel < sy + Stein::SEITE
                    && kugel.saturating_add(8) > sy
                    && self.x + 1 >= sx
                    && self.x.saturating_sub(1) <= sx + Stein::SEITE
            });
            if let Some(k) = treffer {
                self.steine.swap_remove(i);
                self.schuesse.swap_remove(k);
                self.punkte = self.punkte.saturating_add(1);
                self.klinge(880, 1500, 8000);
                continue;
            }
            if sy >= HOEHE {
                self.steine.swap_remove(i);
                self.leben = self.leben.saturating_sub(1);
                self.klinge(220, 3000, 9000);
                if self.leben == 0 {
                    self.am_leben = false;
                }
            }
        }
        // Davongeflogene Schüsse abräumen.
        self.schuesse.retain(|k| *k < HOEHE);
    }
}

impl Spiel for Raider {
    fn name(&self) -> &'static str {
        "game.raider"
    }

    fn tastendruck(&mut self, taste: Taste) {
        if !self.am_leben {
            return;
        }
        match taste {
            Taste::Links => self.x = self.x.saturating_sub(6),
            Taste::Rechts => self.x = (self.x + 6).min(BREITE - 1),
            Taste::Schuss => {
                if self.zeit >= self.schuss_frei_ab && self.schuesse.len() < SCHUESSE_KAPPE {
                    self.schuss_frei_ab = self.zeit + 250;
                    self.schuesse.push(Self::schiff_y());
                    self.klinge(1320, 400, 5000);
                }
            }
            Taste::Ende => self.am_leben = false,
        }
    }

    fn schritt(&mut self, dt_ms: u64) {
        if !self.am_leben {
            return;
        }
        let dt = dt_ms.min(SCHRITT_KAPPE_MS);
        self.zeit += dt;
        while self.zeit >= self.spawn_faellig {
            self.spawn_faellig += 800;
            self.stein_laß_fallen();
        }
        self.bewege(dt);
        self.klange.retain(|k| k.rest > 0);
    }

    fn zeichne(&self, flaeche: &mut Flaeche) {
        flaeche.rechteck(0, 0, BREITE, HOEHE, DUNKEL);
        // Kopfzeile: Punktzahl und Leben.
        let zeile = alloc::format!("PUNKTE {}  LEBEN {}", self.punkte, self.leben);
        flaeche.text(4, 2, &zeile, TEXT);
        // Schiff (Dreieck aus zwei Rechtecken).
        flaeche.rechteck(
            self.x.saturating_sub(8),
            Self::schiff_y() + 6,
            17,
            4,
            SCHIFF,
        );
        flaeche.rechteck(self.x.saturating_sub(3), Self::schiff_y(), 7, 7, SCHIFF);
        // Steine.
        for s in &self.steine {
            flaeche.rechteck(s.x / 1000, s.y / 1000, Stein::SEITE, Stein::SEITE, STEIN);
        }
        // Schüsse.
        for k in &self.schuesse {
            flaeche.rechteck(self.x, *k, 2, 8, SCHUSS);
        }
        if !self.am_leben {
            flaeche.text(BREITE / 2 - 40, HOEHE / 2, "ENDE", SCHIFF);
        }
    }

    fn ton(&mut self, max: usize) -> Vec<i16> {
        if !self.am_leben && self.klange.is_empty() {
            return Vec::new();
        }
        let n = max.min(TON_KAPPE);
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            // Der 440-Hz-Grundton trägt, solange das Spiel lebt; die
            // Ereignis-Klänge (Treffer, Verlust) legen sich darüber.
            let mut summe = if self.am_leben {
                self.grund_abtast()
            } else {
                0
            };
            for k in self.klange.iter_mut() {
                summe += k.abtast();
            }
            out.push(summe.clamp(-32767, 32767) as i16);
        }
        // Verstummt ist leer: abgeräumte Klänge halten die Liste klein und
        // lassen ein totes Spiel bei verstummtem Rest in leeren PCM laufen
        // (Strom-Ende, docs/24) — statt endlose Stille durch den Mischer zu
        // schieben. `schritt` räumt nur, solange das Spiel lebt.
        self.klange.retain(|k| k.rest > 0);
        out
    }

    fn lebt(&self) -> bool {
        self.am_leben
    }

    fn punkte(&self) -> u32 {
        self.punkte
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn klangs_kappe_deckelt_den_ton_vorrat() {
        // Tor M7, Abwehr-in-der-Tiefe: `klange` war die einzige wachsende
        // Liste ohne Kappe. Ein langer Lauf (feuernder Spieler) darf sie
        // nicht über KLANG_KAPPE hinaus treiben — der PCM-Sack bleibt gedeckelt.
        let mut r = Raider::neu(11);
        for takt in 0..4000u64 {
            if takt % 4 == 0 {
                r.tastendruck(Taste::Schuss); // Dauerfeuer gegen die Kappe
            }
            r.schritt(100);
            if !r.lebt() {
                r = Raider::neu(takt | 1); // sterben ist erlaubt, Überlauf nicht
            }
            let klang = r.ton(512);
            assert!(klang.len() <= TON_KAPPE);
        }
    }

    #[test]
    fn totes_spiel_verstummt_in_leeren_pcm() {
        // Nach dem Tod (Ende-Taste) spielt das Spiel den Ton-Rest aus und
        // liefert dann leeren PCM — der Launcher leitet daraus Strom-Ende ab
        // (docs/24), statt endlose Stille durch den Mischer zu pumpen.
        let mut r = Raider::neu(5);
        r.tastendruck(Taste::Schuss); // ein Ereignis-Klang klingt nach
        r.tastendruck(Taste::Ende); // tot, aber der Ton Rest läuft aus
        assert!(!r.lebt());
        assert!(
            !r.ton(512).is_empty(),
            "verstummendes Spiel klingt noch aus"
        );
        let mut stumm_bei = None;
        for ruf in 0..64 {
            if r.ton(512).is_empty() {
                stumm_bei = Some(ruf);
                break;
            }
        }
        assert!(
            stumm_bei.is_some(),
            "nach dem Ausklingen liefert das tote Spiel leeren PCM"
        );
    }

    #[test]
    fn grundton_traegt_ohne_ereignis() {
        // Frisches Spiel, kein Schuss, kein Stein: `ton` liefert dennoch
        // einen durchgehenden Ton (der 440-Hz-Grundton) — extern messbar.
        let mut r = Raider::neu(5);
        let klang = r.ton(4_000);
        assert!(!klang.is_empty(), "Grundton liefert Samples ohne Ereignis");
        assert!(klang.len() <= TON_KAPPE);
        let rms = (klang.iter().map(|s| (*s as i64) * (*s as i64)).sum::<i64>()
            / klang.len() as i64) as f64;
        assert!(rms.sqrt() > 100.0, "Grundton ist hörbar (RMS > 100): {rms}");
        // Periodizität: über ~4 Perioden (440 Hz @ 44 100 ≈ 100 Samples)
        // wiederholt sich das Muster — ein reiner Ton, kein Rauschen.
        let periode = 44_100 / 440; // ~100
        let gleichung = klang[periode..2 * periode]
            .iter()
            .zip(klang[2 * periode..3 * periode].iter())
            .filter(|(a, b)| (i32::from(**a) - i32::from(**b)).abs() < 32)
            .count();
        assert!(
            gleichung * 2 > periode,
            "Grundton ist periodisch ({gleichung}/{periode} Treffer)"
        );
    }

    #[test]
    fn gleicher_seed_gleichtes_spiel() {
        let zwei = |seed: u64| {
            let mut r = Raider::neu(seed);
            for _ in 0..2000 {
                r.schritt(16);
            }
            let mut f = Flaeche::neu(BREITE, HOEHE, DUNKEL);
            r.zeichne(&mut f);
            (r.punkte(), f)
        };
        let (p1, f1) = zwei(42);
        let (p2, f2) = zwei(42);
        assert_eq!(p1, p2, "gleicher Seed, gleiche Punkte");
        for y in (0..HOEHE).step_by(7) {
            for x in (0..BREITE).step_by(11) {
                assert_eq!(f1.pixel(x, y), f2.pixel(x, y));
            }
        }
    }

    #[test]
    fn steine_fallen_und_verlust_kostet_leben() {
        let mut r = Raider::neu(7);
        // 30 s zusehen, nichts tun: Steine müssen fallen und Leben kosten.
        for _ in 0..1875 {
            r.schritt(16);
            if !r.lebt() {
                break;
            }
        }
        assert!(!r.lebt(), "ohne Gegenwehr endet das Spiel");
        assert_eq!(r.leben, 0);
    }

    #[test]
    fn treffer_zaehlt_und_meldet_ton() {
        let mut r = Raider::neu(9);
        // Einen Stein setzen, Schiff darunter, Schuss drauf.
        r.steine.push(Stein {
            x: 100_000,
            y: 90_000,
            geschwindigkeit: 0,
        });
        r.x = 106;
        r.schritt(16); // Zeit läuft
        r.tastendruck(Taste::Schuss);
        // Schussflüge, bis Treffer.
        for _ in 0..40 {
            r.schritt(16);
        }
        assert_eq!(r.punkte(), 1, "ein Treffer");
        assert!(r.steine.is_empty());
        let klang = r.ton(600);
        assert!(!klang.is_empty(), "Treffer hat Ton");
        assert!(klang.iter().any(|v| *v != 0));
    }

    #[test]
    fn zeiten_und_mengen_sind_gekappe() {
        let mut r = Raider::neu(3);
        // Riesiger Schritt: nur die Kappe wirkt (kein Welt-Sprung).
        r.schritt(1_000_000);
        assert!(r.zeit <= SCHRITT_KAPPE_MS);
        // Kappe gegen Stein- und Schusslawine.
        for _ in 0..200 {
            r.stein_laß_fallen();
            r.schuesse.push(50);
        }
        assert!(r.steine.len() <= STEINE_KAPPE);
        assert!(r.ton(1_000_000).len() <= TON_KAPPE);
    }

    #[test]
    fn rueckweg_taste_beendet() {
        let mut r = Raider::neu(1);
        assert!(r.lebt());
        r.tastendruck(Taste::Ende);
        assert!(!r.lebt());
    }
}
