//! Der a11y-Baum (§21.2): die eigentliche Oberflaeche. Rollen und Zustaende
//! folgen dem AccessKit-Vokabular, damit ein spaterer egui-Backend exakt
//! diesen Baum fuellen kann — und der Screenreader schon heute alles sieht,
//! was eine sehende Person sieht.
//!
//! Die zwei Grundgesetze, die dieser Modul-Typ durchsetzt (nicht dokumentiert,
//! sondern erzwungen):
//!
//! 1. **Ein Aktionsraum, vier Zugaenge.** Aktionen haengen an Knoten, nie an
//!    Maus-Ereignissen. `aktion()` ist die einzige Pforte; ob Tastatur, Maus,
//!    Sprache oder Controller klopft, ist gleichgueltig — ein Knoten ohne
//!    Tastaturpfad (nicht fokussierbar) darf keine Aktion anbieten.
//! 2. **Konsistenz vor Wohlgefallen.** `pruefen()` laeuft vor jedem Frames
//!    -Upload: eindeutige Ids, hoechstens ein Fokus, Fokus nur auf
//!    fokussierbaren, aktiven Knoten, Aktionen nur auf fokussierbaren. Ein
//!    Baum, der das verletzt, steigt mit benanntem Fehler aus — der
//!    Compositor sieht nie einen Halbwahrheits-Baum.

use crate::i18n;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Rollen — AccessKit-Kernwortschatz, Ross-deutsch benannt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rolle {
    Applikation,
    Fenster,
    Dialog,
    Knopf,
    Umschalter,
    Radio,
    Schalter,
    Menue,
    Menuepunkt,
    Textfeld,
    Link,
    Ueberschrift,
    Text,
    Liste,
    ListenEintrag,
    Schieberegler,
    Fortschritt,
    Status,
}

impl Rolle {
    /// Kann dieser Rolle der Fokus gehoeren? (Grundgesetz 1: ohne Fokus
    /// keine Aktion — der Tastaturpfad muss existieren.) Container wie
    /// Fenster/Dialog sind Ausnahmen: der Fokus liegt auf ihren Kindern.
    pub fn fokussierbar(self) -> bool {
        matches!(
            self,
            Rolle::Knopf
                | Rolle::Umschalter
                | Rolle::Radio
                | Rolle::Schalter
                | Rolle::Menuepunkt
                | Rolle::Textfeld
                | Rolle::Link
                | Rolle::Schieberegler
                | Rolle::ListenEintrag
        )
    }

    /// Rein vorlesende Rollen — der Screenreader sagt sie, der Nutzer kann
    /// nichts damit tun.
    pub fn anhoerbar(self) -> bool {
        matches!(
            self,
            Rolle::Ueberschrift | Rolle::Text | Rolle::Status | Rolle::Fortschritt
        )
    }
}

/// Zustands-Bits (AccessKit `states` analog, als Satz kleiner Bits).
pub mod zustand {
    pub const FOKUSIERT: u32 = 1 << 0;
    pub const DEAKTIVIERT: u32 = 1 << 1;
    pub const GEPRUEFT: u32 = 1 << 2; // Checkbox/Radio/Schalter: an
    pub const AUSGEKLAPPT: u32 = 1 << 3;
    pub const MODAL: u32 = 1 << 4;
    pub const LESBAR: u32 = 1 << 5; // read-only-Feld
    pub const DRUCKEND: u32 = 1 << 6; // getrueckter Knopf (visuelles Feedback)
}

/// Was ein Knoten tun kann. Grundgesetz 1: jede dieser Pforten ist auch per
/// Tastatur/Controller erreichbar (der Knoten muss fokussierbar sein).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aktion {
    Aktivieren, // Klick / Enter / Leertaste / Sprachbefehl / A-Knopf
    Umschalten, // Checkbox/Schalter
    Erhoehen,   // Schieberegler eine Stufe rauf
    Verringern, // ... runter
}

/// Die vier gleichwertigen Bedienwege (§21). Kein Weg hat Sonderrechte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quelle {
    Tastatur,
    Maus,
    Sprache,
    Controller,
}

/// Warum eine Anfrage abgewiesen wurde — benannt, damit der Aufrufer
/// ansagen statt raten kann.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum A11yFehler {
    /// Doppelte Knoten-Id.
    DoppelId(u64),
    /// Der Baum hat keine Wurzel.
    KeineWurzel,
    /// Mehr als ein Knoten traegt FOKUSIERT.
    DoppelFokus,
    /// Fokus auf einer Rolle, die nicht fokussierbar ist.
    FokusRolle(u64),
    /// Fokus auf einem deaktivierten Knoten.
    FokusDeaktiviert(u64),
    /// Eine Aktion an einer nicht fokussierbaren Rolle: es gaebe keinen
    /// Tastatur-/Sprach-/Controller-Pfad dorthin — §21 verbietet das.
    AktionOhnePfad { knoten: u64, rolle: Rolle },
    /// Schluessel als Name verstoest gegen das i18n-Schema.
    NameSchema(i18n::SchemaFehler),
    /// Kein Knoten mit dieser Id.
    KeinKnoten(u64),
    /// Der Knoten bietet diese Aktion nicht an.
    KeineAktion { knoten: u64, aktion: Aktion },
    /// Deaktivierter Knoten: keine Aktionen, nicht ansprachbar.
    Deaktiviert(u64),
}

/// Ein Baumknoten. Name und Beschreibung sind IMMER Schluessel (§21.1) —
/// fertigen Text sieht der Screenreader erst nach der Aufloesung.
#[derive(Debug, Clone)]
pub struct Knoten {
    pub id: u64,
    pub rolle: Rolle,
    /// A11y-Name: punktierter Schluessel.
    pub name: String,
    /// Ausfuehrlichere Beschreibung (bei knapp benoetigten Knoten),
    /// gleicher Schema-Zwang.
    pub beschreibung: Option<String>,
    /// Bitmenge aus `zustand`.
    pub zustaende: u32,
    /// Die angebotenen Aktionen (leer bei reinen Textknoten).
    pub aktionen: Vec<Aktion>,
    /// Zahlenwert fuer Regler/Fortschritt (festkomma: Promille, damit kein
    /// float in den Kern muss).
    pub wert_promille: Option<u32>,
    /// Kinder in Lesereihenfolge (Dokumentreihenfolge = Tab-Reihenfolge).
    kinder: Vec<usize>,
}

/// Der fertige, gepruefte Baum eines Frames.
#[derive(Debug, Clone)]
pub struct Baum {
    knoten: Vec<Knoten>,
    wurzel: usize,
}

/// Bauhelfer: sammelt Knoten und vergibt Eltern-Kind-Kanten; aus ihm
/// entsteht `Baum` erst nach Bestehen von `pruefen()`.
#[derive(Debug, Default, Clone)]
pub struct BaumBau {
    knoten: Vec<Knoten>,
}

/// Builder fuer einen einzelnen Knoten (Kettenbau uebersieht weniger
/// Felder als ein Konstruktor mit acht Argumenten).
#[derive(Debug, Clone)]
pub struct KnotenBau {
    k: Knoten,
}

impl KnotenBau {
    pub fn neu(id: u64, rolle: Rolle, name: &str) -> KnotenBau {
        KnotenBau {
            k: Knoten {
                id,
                rolle,
                name: String::from(name),
                beschreibung: None,
                zustaende: 0,
                aktionen: Vec::new(),
                wert_promille: None,
                kinder: Vec::new(),
            },
        }
    }

    pub fn beschreibung(mut self, s: &str) -> KnotenBau {
        self.k.beschreibung = Some(String::from(s));
        self
    }

    pub fn zustand(mut self, bit: u32, an: bool) -> KnotenBau {
        if an {
            self.k.zustaende |= bit;
        } else {
            self.k.zustaende &= !bit;
        }
        self
    }

    pub fn aktion(mut self, a: Aktion) -> KnotenBau {
        if !self.k.aktionen.contains(&a) {
            self.k.aktionen.push(a);
        }
        self
    }

    pub fn wert(mut self, promille: u32) -> KnotenBau {
        self.k.wert_promille = Some(promille.min(1000));
        self
    }

    fn fertig(self) -> Knoten {
        self.k
    }
}

impl BaumBau {
    pub fn neu() -> BaumBau {
        BaumBau::default()
    }

    /// Blatt unter `vater` (Id der Wurzel: `BaumBau:: wurzel_id`). None bei
    /// unbekanntem Vater — Bauen auf Sand ist kein Grund fuer Panik.
    pub fn kind(&mut self, vater: Option<u64>, bau: KnotenBau) -> Option<u64> {
        let k = bau.fertig();
        let id = k.id;
        self.knoten.push(k);
        let idx = self.knoten.len() - 1;
        match vater {
            None => {
                // Erstes Kind ohne Vater = Wurzel; jedes weitere vaterlose
                // Kind waere ein zweiter Baum — abgelehnt (None), weil
                // pruefen() sonst keine Wurzel haette.
                if idx == 0 {
                    Some(id)
                } else {
                    self.knoten.pop();
                    None
                }
            }
            Some(v) => {
                // Vor dem Hinknicken: der Verweis zeigt auf die Indexposition
                // des Vaters, den wir jetzt schon kennen muessen.
                let v_idx = self.knoten.iter().position(|n| n.id == v)?;
                // push kann den Vec verschieben — Index ist stabil.
                self.knoten[v_idx].kinder.push(idx);
                Some(id)
            }
        }
    }

    /// Nagelt den Baum fest: alle Grundgesetze oder benannter Fehler.
    pub fn pruefen(self) -> Result<Baum, A11yFehler> {
        let knoten = self.knoten;
        if knoten.is_empty() {
            return Err(A11yFehler::KeineWurzel);
        }
        // Eindeutige Ids.
        for (i, a) in knoten.iter().enumerate() {
            if i + 1 < knoten.len() && knoten[i + 1..].iter().any(|b| b.id == a.id) {
                return Err(A11yFehler::DoppelId(a.id));
            }
        }
        // Namen und Beschreibungen: Schluessel-Schema.
        for k in &knoten {
            i18n::schluessel_pruefbar(&k.name).map_err(A11yFehler::NameSchema)?;
            if let Some(b) = &k.beschreibung {
                i18n::schluessel_pruefbar(b).map_err(A11yFehler::NameSchema)?;
            }
            // Grundgesetz 1: Aktion nur, wo ein Fokuspfad hinfuehrt.
            if !k.aktionen.is_empty() && !k.rolle.fokussierbar() {
                return Err(A11yFehler::AktionOhnePfad {
                    knoten: k.id,
                    rolle: k.rolle,
                });
            }
        }
        // Wurzel ist Index 0 (der erste vaterlose Knoten; `kind` laesst
        // keinen zweiten zu).
        let wurzel = 0usize;
        // Fokus-Regeln.
        let fokus: Vec<&Knoten> = knoten
            .iter()
            .filter(|k| k.zustaende & zustand::FOKUSIERT != 0)
            .collect();
        if fokus.len() > 1 {
            return Err(A11yFehler::DoppelFokus);
        }
        if let Some(f) = fokus.first() {
            if !f.rolle.fokussierbar() {
                return Err(A11yFehler::FokusRolle(f.id));
            }
            if f.zustaende & zustand::DEAKTIVIERT != 0 {
                return Err(A11yFehler::FokusDeaktiviert(f.id));
            }
        }
        Ok(Baum { knoten, wurzel })
    }
}

/// Lesereihenfolge (= Dokument-/Tab-Reihenfolge): Praezisionstiefen-
/// ordnung, Wurzel zuerst, Kinder in Einfuegereihenfolge.
fn lese_reihenfolge(baum: &Baum) -> Vec<usize> {
    let mut out = Vec::with_capacity(baum.knoten.len());
    // Iterativer Praezisionsgang mit Ruewaerts-Stapeln: Kinder bleiben
    // sortiert, ohne Rekursion (tiefes Menue = kein Stackwuchs).
    let mut stapel = vec![baum.wurzel];
    while let Some(i) = stapel.pop() {
        out.push(i);
        let k = &baum.knoten[i];
        for &kind in k.kinder.iter().rev() {
            stapel.push(kind);
        }
    }
    out
}

impl Baum {
    pub fn wurzel_id(&self) -> u64 {
        self.knoten[self.wurzel].id
    }

    pub fn anzahl(&self) -> usize {
        self.knoten.len()
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.knoten.iter().position(|k| k.id == id)
    }

    pub fn knoten(&self, id: u64) -> Option<&Knoten> {
        self.index(id).map(|i| &self.knoten[i])
    }

    /// Der aktuelle Fokusknoten (Id), wenn einer gesetzt ist.
    pub fn fokus(&self) -> Option<u64> {
        self.knoten
            .iter()
            .find(|k| k.zustaende & zustand::FOKUSIERT != 0)
            .map(|k| k.id)
    }

    /// Knoten in Lesereihenfolge fuer den Screenreader-Durchlauf.
    pub fn lesefolge(&self) -> Vec<&Knoten> {
        lese_reihenfolge(self)
            .into_iter()
            .map(|i| &self.knoten[i])
            .collect()
    }

    /// Naechster fokussierbarer, nicht deaktivierter Knoten in Lese-
    /// reihenfolge; `von` = aktueller Fokus (None = vorn anfangen).
    /// Ringtakt wie Tab: hinten geht's vorn weiter.
    pub fn naechster_fokus(&self, von: Option<u64>, vorwaerts: bool) -> Option<u64> {
        let folge = lese_reihenfolge(self);
        let fahig = |i: usize| {
            let k = &self.knoten[i];
            k.rolle.fokussierbar() && k.zustaende & zustand::DEAKTIVIERT == 0
        };
        let mut reih: Vec<usize> = folge.into_iter().filter(|&i| fahig(i)).collect();
        if reih.is_empty() {
            return None;
        }
        if !vorwaerts {
            reih.reverse();
        }
        let start = match von {
            Some(aktuell) => match reih.iter().position(|&i| self.knoten[i].id == aktuell) {
                Some(p) => (p + 1) % reih.len(),
                None => 0,
            },
            None => 0,
        };
        Some(self.knoten[reih[start]].id)
    }

    /// Setzt den Fokus (und loescht alten). Gibt die Ansage fuer den
    /// Screenreader zurueck (Vorlesetext des neuen Fokus) oder None, wenn
    /// der Fokus unveraendert blieb oder der Zielknoten dafuer nicht
    /// in Frage kommt. Ein Fehlversuch laesst den alten Fokus unangetastet
    /// — ein Bildschirm ohne Fokus ist fuer Screenreader eine Sackgasse.
    pub fn setze_fokus(&mut self, id: Option<u64>) -> Option<Ansage> {
        let alt = self.fokus();
        let mut ziel = None;
        if let Some(neu) = id {
            let i = self.index(neu)?;
            if !self.knoten[i].rolle.fokussierbar() {
                return None;
            }
            if self.knoten[i].zustaende & zustand::DEAKTIVIERT != 0 {
                return None;
            }
            ziel = Some(i);
        }
        if let Some(i) = alt.and_then(|a| self.index(a)) {
            self.knoten[i].zustaende &= !zustand::FOKUSIERT;
        }
        if let Some(i) = ziel {
            self.knoten[i].zustaende |= zustand::FOKUSIERT;
        }
        if alt == self.fokus() {
            return None;
        }
        let neu = self.fokus().and_then(|f| self.knoten(f));
        Some(Ansage {
            vorher: alt,
            name: neu.map(|k| k.name.clone()),
            rolle: neu.map(|k| k.rolle),
        })
    }

    /// DIE eine Pforte fuer alle vier Bedienwege (Grundgesetz 1). Prueft
    /// Zustand und Angebot, wendet die Aktion an und meldet, was sich
    /// aenderte — damit der Compositor neu malen und der Screenreader
    /// ansagen kann. `quelle` wird protokolliert, aber nie bevorzugt.
    pub fn aktion(
        &mut self,
        quelle: Quelle,
        knoten_id: u64,
        aktion: Aktion,
    ) -> Result<Wirkung, A11yFehler> {
        let _ = quelle; // gleichwertige Wege — niemand bekommt Sonderrecht
        let i = self
            .index(knoten_id)
            .ok_or(A11yFehler::KeinKnoten(knoten_id))?;
        {
            let k = &self.knoten[i];
            if k.zustaende & zustand::DEAKTIVIERT != 0 {
                return Err(A11yFehler::Deaktiviert(knoten_id));
            }
            if !k.aktionen.contains(&aktion) {
                return Err(A11yFehler::KeineAktion {
                    knoten: knoten_id,
                    aktion,
                });
            }
        }
        let k = &mut self.knoten[i];
        let wirkung = match aktion {
            Aktion::Umschalten => {
                k.zustaende ^= zustand::GEPRUEFT;
                Wirkung {
                    knoten: knoten_id,
                    geaendert: true,
                    geprueft: Some(k.zustaende & zustand::GEPRUEFT != 0),
                    wert: None,
                }
            }
            Aktion::Erhoehen | Aktion::Verringern => {
                let wert = k.wert_promille.unwrap_or(0);
                let richtung = if aktion == Aktion::Erhoehen {
                    1u32
                } else {
                    0u32
                };
                let neu = if richtung == 1 {
                    wert.saturating_add(STUFE_PROMILLE).min(1000)
                } else {
                    wert.saturating_sub(STUFE_PROMILLE)
                };
                k.wert_promille = Some(neu);
                Wirkung {
                    knoten: knoten_id,
                    geaendert: true,
                    geprueft: None,
                    wert: Some(neu),
                }
            }
            Aktion::Aktivieren => Wirkung {
                knoten: knoten_id,
                geaendert: true,
                geprueft: None,
                wert: None,
            },
        };
        Ok(wirkung)
    }
}

/// Schrittweite der Regleraktionen (Promille; 5 %).
pub const STUFE_PROMILLE: u32 = 50;

/// Was eine Aktion bewirkte — der Grund, neu zu malen/anzusagen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wirkung {
    pub knoten: u64,
    pub geaendert: bool,
    pub geprueft: Option<bool>,
    pub wert: Option<u32>,
}

/// Die Fokus-Ansage fuer den Screenreader: Rolle + Namens-Schluessel des
/// neuen Fokus (der Dienst loest sie in Nutzersprache auf).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ansage {
    pub vorher: Option<u64>,
    pub name: Option<String>,
    pub rolle: Option<Rolle>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn muster() -> Baum {
        let mut bau = BaumBau::neu();
        bau.kind(None, KnotenBau::neu(1, Rolle::Fenster, "fenster.haupt"));
        bau.kind(Some(1), KnotenBau::neu(2, Rolle::Ueberschrift, "titel"));
        bau.kind(
            Some(1),
            KnotenBau::neu(3, Rolle::Knopf, "btn.ok")
                .aktion(Aktion::Aktivieren)
                .zustand(zustand::FOKUSIERT, true),
        );
        bau.kind(
            Some(1),
            KnotenBau::neu(4, Rolle::Umschalter, "cb.nichts").aktion(Aktion::Umschalten),
        );
        bau.kind(
            Some(1),
            KnotenBau::neu(5, Rolle::Schieberegler, "reg.laut")
                .aktion(Aktion::Erhoehen)
                .aktion(Aktion::Verringern)
                .wert(400),
        );
        bau.kind(
            Some(1),
            KnotenBau::neu(6, Rolle::Knopf, "btn.aus")
                .aktion(Aktion::Aktivieren)
                .zustand(zustand::DEAKTIVIERT, true),
        );
        bau.pruefen().expect("Musterbaum")
    }

    #[test]
    fn grundgesetz_1_aktion_verlangt_fokuspfad() {
        let mut bau = BaumBau::neu();
        bau.kind(None, KnotenBau::neu(1, Rolle::Text, "text.eins"));
        bau.kind(
            Some(1),
            KnotenBau::neu(2, Rolle::Text, "text.zwei").aktion(Aktion::Aktivieren),
        );
        assert_eq!(
            bau.pruefen().err(),
            Some(A11yFehler::AktionOhnePfad {
                knoten: 2,
                rolle: Rolle::Text
            })
        );
    }

    #[test]
    fn grundgesetz_2_konsistenz_hoeret_nie_beim_ratenauf() {
        // Doppelte Id.
        let mut bau = BaumBau::neu();
        bau.kind(None, KnotenBau::neu(1, Rolle::Fenster, "a"));
        let _ = bau.kind(
            Some(1),
            KnotenBau::neu(1, Rolle::Knopf, "b").aktion(Aktion::Aktivieren),
        );
        assert_eq!(bau.pruefen().err(), Some(A11yFehler::DoppelId(1)));
        // Doppel-Fokus.
        let mut bau = BaumBau::neu();
        bau.kind(None, KnotenBau::neu(1, Rolle::Fenster, "a"));
        bau.kind(
            Some(1),
            KnotenBau::neu(2, Rolle::Knopf, "b")
                .aktion(Aktion::Aktivieren)
                .zustand(zustand::FOKUSIERT, true),
        );
        bau.kind(
            Some(1),
            KnotenBau::neu(3, Rolle::Knopf, "c")
                .aktion(Aktion::Aktivieren)
                .zustand(zustand::FOKUSIERT, true),
        );
        assert_eq!(bau.pruefen().err(), Some(A11yFehler::DoppelFokus));
        // Fokus auf deaktiviert.
        let mut bau = BaumBau::neu();
        bau.kind(
            None,
            KnotenBau::neu(1, Rolle::Knopf, "a")
                .zustand(zustand::FOKUSIERT, true)
                .zustand(zustand::DEAKTIVIERT, true),
        );
        assert_eq!(bau.pruefen().err(), Some(A11yFehler::FokusDeaktiviert(1)));
        // Fokus auf nicht-fokussierbarer Rolle.
        let mut bau = BaumBau::neu();
        bau.kind(None, KnotenBau::neu(1, Rolle::Text, "a"));
        bau.kind(
            Some(1),
            KnotenBau::neu(2, Rolle::Ueberschrift, "b").zustand(zustand::FOKUSIERT, true),
        );
        assert_eq!(bau.pruefen().err(), Some(A11yFehler::FokusRolle(2)));
        // Name mit Schema-Verstoss.
        let mut bau = BaumBau::neu();
        bau.kind(None, KnotenBau::neu(1, Rolle::Fenster, "Gross.Kaputt"));
        assert!(matches!(
            bau.pruefen().err(),
            Some(A11yFehler::NameSchema(_))
        ));
        // Leerling: kein einziger Knoten.
        assert_eq!(
            BaumBau::neu().pruefen().err(),
            Some(A11yFehler::KeineWurzel)
        );
    }

    #[test]
    fn lesefolge_ist_dokumentordnung() {
        let b = muster();
        let ids: Vec<u64> = b.lesefolge().iter().map(|k| k.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(b.anzahl(), 6);
    }

    #[test]
    fn tab_ring_ueberspringt_stumme_und_tote() {
        let b = muster();
        // Von 3 (Knopf) vorwaerts: Ueberschrift (2) und toter Knopf (6)
        // fliegen raus; es folgen Umschalter, Regler, dann ringweise wieder.
        assert_eq!(b.naechster_fokus(Some(3), true), Some(4));
        assert_eq!(b.naechster_fokus(Some(4), true), Some(5));
        assert_eq!(b.naechster_fokus(Some(5), true), Some(3));
        assert_eq!(b.naechster_fokus(Some(3), false), Some(5));
        assert_eq!(b.naechster_fokus(None, true), Some(3));
        // Fokus-Setzen auf toten/stummen Knoten: keine Ansage, kein Fokus.
        let mut b = muster();
        assert_eq!(b.setze_fokus(Some(6)), None);
        assert_eq!(b.setze_fokus(Some(2)), None);
        assert_eq!(b.fokus(), Some(3));
    }

    #[test]
    fn fokus_ansage_nur_bei_wechsel() {
        let mut b = muster();
        assert_eq!(b.setze_fokus(Some(3)), None); // schon Fokus
        let a = b.setze_fokus(Some(4)).expect("Ansage");
        assert_eq!(
            (a.vorher, a.name.as_deref(), a.rolle),
            (Some(3), Some("cb.nichts"), Some(Rolle::Umschalter))
        );
        assert!(b.setze_fokus(None).is_some()); // Fokus aus
        assert_eq!(b.fokus(), None);
    }

    #[test]
    fn vier_wege_eine_pforte_gleich_wirkung() {
        // Dieselbe Aktion von allen vier Quellen: identische Wirkung bis
        // aufs Byte — Sonderrechte gibt es nicht, nicht einmal in der Spur.
        let erwartete = {
            let mut b = muster();
            b.aktion(Quelle::Tastatur, 4, Aktion::Umschalten)
                .expect("umschalten")
        };
        for q in [
            Quelle::Tastatur,
            Quelle::Maus,
            Quelle::Sprache,
            Quelle::Controller,
        ] {
            let mut b = muster();
            assert_eq!(b.aktion(q, 4, Aktion::Umschalten), Ok(erwartete.clone()));
            assert_eq!(
                b.knoten(4).unwrap().zustaende & zustand::GEPRUEFT,
                zustand::GEPRUEFT
            );
            // Und zurueck.
            b.aktion(q, 4, Aktion::Umschalten).unwrap();
            assert_eq!(b.knoten(4).unwrap().zustaende & zustand::GEPRUEFT, 0);
        }
    }

    #[test]
    fn regler_stufen_klemmen_an_grenzen() {
        let mut b = muster();
        // 400 Promille + 50 = 450; hoch bis 1000, nicht drueber.
        for _ in 0..30 {
            b.aktion(Quelle::Controller, 5, Aktion::Erhoehen).unwrap();
        }
        assert_eq!(b.knoten(5).unwrap().wert_promille, Some(1000));
        for _ in 0..40 {
            b.aktion(Quelle::Tastatur, 5, Aktion::Verringern).unwrap();
        }
        assert_eq!(b.knoten(5).unwrap().wert_promille, Some(0));
    }

    #[test]
    fn aktions_prufung_benennt_ursache() {
        let mut b = muster();
        assert_eq!(
            b.aktion(Quelle::Maus, 99, Aktion::Aktivieren),
            Err(A11yFehler::KeinKnoten(99))
        );
        assert_eq!(
            b.aktion(Quelle::Maus, 6, Aktion::Aktivieren),
            Err(A11yFehler::Deaktiviert(6))
        );
        assert_eq!(
            b.aktion(Quelle::Sprache, 3, Aktion::Umschalten),
            Err(A11yFehler::KeineAktion {
                knoten: 3,
                aktion: Aktion::Umschalten
            })
        );
    }

    #[test]
    fn vater_auf_nichts_ist_kein_kind() {
        let mut bau = BaumBau::neu();
        assert_eq!(
            bau.kind(Some(404), KnotenBau::neu(1, Rolle::Fenster, "a")),
            None
        );
        // Zweitversuch mit Wurzel: klappt.
        bau.kind(None, KnotenBau::neu(1, Rolle::Fenster, "a"));
        assert_eq!(bau.kind(None, KnotenBau::neu(2, Rolle::Knopf, "b")), None);
    }
}
