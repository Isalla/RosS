//! Der TCP-Lausch (M4-8): die kleinste Server-Mechanik, die der
//! Endpunkt braucht — ein Lauscher, eine Verbindung, ehrliche Grenzen.
//!
//! Reine Logik über den Segmenten aus [`crate::paket`]: herein fällt ein
//! gelesenes [`Segment`], heraus fallen [`Rauschung`]en (Fahnen, Zähler,
//! Bytes), die der Kernel mit `tcp_bauen` auf den Draht hebt. Kein
//! Takt, kein Socket, kein Panic — was der Lauscher nicht versteht,
//! verschluckt er still oder antwortet benannt mit RST; er lügt nie
//! über Zähler oder Fenster.
//!
//! Die bewussten Minimalismen (Ehrlichkeit vor Vollständigkeit):
//! * eine Verbindung je Lauscher; Segmente fremder Absender verschluckt
//!   er still, ein SYN ins offene Zimmer beantwortet er mit RST.
//! * kein Aushandlungspuffer: Bestätigungen müssen exakt den Stand
//!   treffen; aussen vor angekommenes Gut wird verworfen und die Lücke
//!   mit Doppel-Bestäfigung gemeldet (die Quittung selbst ist der
//!   Wiederhol-Antrag — der Absender sendet nach Satz neu).
//! * kein TIME_WAIT und kein halbes Schließen: auf ein Gast-FIN
//!   antwortet er mit Bestätigung und eigenem FIN und lauscht sofort
//!   wieder — die angenommenen Bytes bleiben lesbar, nur die Verbindung
//!   ist vergessen; schließt Ross selbst (`schliessen`), wartet er nur
//!   die Quittung ab (`WarteEnde`).
//! * Speisefenster hart bei 16 KiB; volles Fenster meldet Fenster Null,
//!   und `fenster_melden` zeigt die Oeffnung an, sobald der Leser
//!   geraeumt hat.

use alloc::vec::Vec;

use crate::paket::{Marke, Segment, FAHNE_ACK, FAHNE_FIN, FAHNE_PSH, FAHNE_RST, FAHNE_SYN};

/// Nutzdaten je Rahmen: 1514 − 14 (Ethernet) − 20 (IPv4) − 20 (TCP).
pub const MSS: usize = 1460;
/// Nie mehr ungelesene Bytes im Eingang als dieses.
const EINGANG_KAPPE: usize = 16 * 1024;

/// Der Zustand des Lauschers (die RFC-793-Rolle, minimalistisch besetzt).
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Zustand {
    /// Niemand spricht; ein nacktes `SYN` ruft die Anmeldung.
    Lauschend,
    /// Anmeldung gemeldet (`SYN/ACK` draußen), der Gegenbeweis steht aus.
    Angemeldet,
    /// Verbindung steht; Bytes fließen in beide Richtungen.
    Offen,
    /// Ross hat geschlossen (`FIN` draußen); die Quittung steht aus.
    WarteEnde,
}

/// Eine Rauschung: alles, was `tcp_bauen` für einen Antwortrahmen braucht.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Rauschung {
    /// Marke Ross → Gegenüber.
    pub marke: Marke,
    /// MAC des Gegenübers (für den Zielrahmen).
    pub ziel_mac: [u8; 6],
    pub sequenz: u32,
    pub bestaetigung: u32,
    pub fahnen: u8,
    pub fenster: u16,
    pub daten: Vec<u8>,
}

/// Der Lauscher.
#[derive(Debug)]
pub struct Lausch {
    eigen_ip: [u8; 4],
    eigen_port: u16,
    /// Anfangsfolge Ross — der Kernel reicht einen Zeitwert; die
    /// Goldproben pinnen einen festen.
    anfangsfolge: u32,
    zustand: Zustand,
    /// Ross-Marke → Gegenüber und seine MAC, solange die Verbindung lebt.
    gegner: Option<(Marke, [u8; 6])>,
    rcv_nxt: u32,
    snd_nxt: u32,
    /// Eingangsstrom: ungelesene Bytes (Vektor mit Räumen).
    eingang: Vec<u8>,
    gelesen: usize,
    /// Fensterbreite der letzten Rauschung — damit `fenster_melden`
    /// nur Öffnungen zeigt, die der Draht noch nicht hörte.
    letztes_fenster: u16,
}

impl Lausch {
    /// Ein Lauscher auf eigener Adresse; `anfangsfolge` ist Ross'
    /// Anfangszähler (der Kernel nimmt die Uhr, der Test nimmt 7).
    pub fn neu(eigen_ip: [u8; 4], eigen_port: u16, anfangsfolge: u32) -> Lausch {
        Lausch {
            eigen_ip,
            eigen_port,
            anfangsfolge,
            zustand: Zustand::Lauschend,
            gegner: None,
            rcv_nxt: 0,
            snd_nxt: 0,
            eingang: Vec::new(),
            gelesen: 0,
            letztes_fenster: 0,
        }
    }

    pub fn zustand(&self) -> Zustand {
        self.zustand
    }

    /// Ein gelesenes Segment verarbeiten: Rauschungen für den Draht.
    pub fn verarbeite(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        match self.zustand {
            Zustand::Lauschend => self.lauschend(seg),
            Zustand::Angemeldet => self.angemeldet(seg),
            Zustand::Offen => self.offen(seg),
            Zustand::WarteEnde => self.warte_ende(seg),
        }
    }

    /// Ungelesene Strombytes abholen (so viel `ziel` fasst); gibt die
    /// Zahl zurück. Leert den Puffer, wenn alles gelesen ist.
    pub fn nimm(&mut self, ziel: &mut [u8]) -> usize {
        let frei = self.eingang.len() - self.gelesen;
        let n = core::cmp::min(frei, ziel.len());
        ziel[..n].copy_from_slice(&self.eingang[self.gelesen..self.gelesen + n]);
        self.gelesen += n;
        if self.gelesen == self.eingang.len() {
            self.eingang.clear();
            self.gelesen = 0;
        } else if self.gelesen >= 4096 {
            // Kompaktieren, damit der Leser das Gelesene nicht
            // hinter sich her trägt.
            self.eingang.drain(..self.gelesen);
            self.gelesen = 0;
        }
        n
    }

    /// Ross' Antwort: Bytes in MSS-Stücke teilen, als PSH/ACK
    /// berieseln. Nur im offenen Stand; sonst nichts.
    pub fn senden(&mut self, daten: &[u8]) -> Vec<Rauschung> {
        let mut rausch = Vec::new();
        if self.zustand != Zustand::Offen || daten.is_empty() {
            return rausch;
        }
        for brocken in daten.chunks(MSS) {
            let st = brocken.to_vec();
            if let Some(r) = self.rauschung(FAHNE_PSH | FAHNE_ACK, self.snd_nxt, &st) {
                self.snd_nxt = self.snd_nxt.wrapping_add(brocken.len() as u32);
                rausch.push(r);
            }
        }
        rausch
    }

    /// Ross schließt aktiv (nach der Antwort): `FIN/ACK`, dann
    /// `WarteEnde`. Ohne stehende Verbindung: nichts.
    pub fn schliessen(&mut self) -> Option<Rauschung> {
        if self.zustand != Zustand::Offen && self.zustand != Zustand::Angemeldet {
            return None;
        }
        let r = self.rauschung(FAHNE_FIN | FAHNE_ACK, self.snd_nxt, &[])?;
        self.snd_nxt = self.snd_nxt.wrapping_add(1);
        self.zustand = Zustand::WarteEnde;
        Some(r)
    }

    /// Hat der Leser geräumt und das Fenster ist über den letzten
    /// Wort hinausgewachsen: eine Öffnungs-Rauschung (nackter ACK).
    pub fn fenster_melden(&mut self) -> Option<Rauschung> {
        if self.zustand != Zustand::Offen || self.fenster() <= self.letztes_fenster {
            return None;
        }
        self.rauschung(FAHNE_ACK, self.snd_nxt, &[])
    }

    /// Verbindungsstand hart zurücksetzen (Kernel-Wächter nach Zeit
    /// ohne Leben, oder RST): vergisst alles, lauscht wieder.
    pub fn zuruecksetzen(&mut self) {
        self.verbindung_ende();
        self.eingang.clear();
        self.gelesen = 0;
    }

    /// Die Verbindung ist zu Ende, was aber angenommen wurde, bleibt
    /// lesbar (ein Gaest-FIN nach dem letzten Datenwort kostet die
    /// Bitte nicht mehr — der Leser darf sie noch holen).
    fn verbindung_ende(&mut self) {
        self.zustand = Zustand::Lauschend;
        self.gegner = None;
        self.rcv_nxt = 0;
        self.snd_nxt = 0;
        self.letztes_fenster = 0;
    }

    // --------------------------------------------------------------- Zustände

    fn lauschend(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        // Nur ein nacktes SYN an eigener Adresse ruft die Anmeldung —
        // auf alles andere antwortet der Lauscher still (kein
        // Reflektor für Müll).
        if seg.marke.ziel_port != self.eigen_port
            || seg.marke.ziel_ip != self.eigen_ip
            || seg.fahnen & FAHNE_SYN == 0
            || seg.fahnen & FAHNE_ACK != 0
        {
            return Vec::new();
        }
        self.gegner = Some((seg.marke.umdrehen(), seg.quell_mac));
        // Neue Verbindung, frischer Strom: Bytes des letzten Gastes
        // duerfen einem neuen Request nicht vor den Kopf gesetzt werden
        // (verbindung_ende haelt sie lesbar — hier sind sie verbraucht).
        self.eingang.clear();
        self.gelesen = 0;
        self.rcv_nxt = seg.sequenz.wrapping_add(1);
        self.snd_nxt = self.anfangsfolge;
        self.zustand = Zustand::Angemeldet;
        let r = self.rauschung(FAHNE_SYN | FAHNE_ACK, self.snd_nxt, &[]);
        self.snd_nxt = self.snd_nxt.wrapping_add(1);
        r.into_iter().collect()
    }

    fn angemeldet(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        if !self.von_gegner(seg) {
            return Vec::new();
        }
        if seg.fahnen & FAHNE_RST != 0 {
            self.zuruecksetzen();
            return Vec::new();
        }
        if seg.fahnen & FAHNE_SYN != 0 {
            // Wiederholtes SYN des angemeldeten Gastes: die Anmeldung
            // erneut melden (derselbe Zähler, kein zweiter Anfang).
            return self
                .rauschung(FAHNE_SYN | FAHNE_ACK, self.snd_nxt.wrapping_sub(1), &[])
                .into_iter()
                .collect();
        }
        if seg.fahnen & FAHNE_ACK != 0 && seg.bestaetigung == self.snd_nxt {
            self.zustand = Zustand::Offen;
            return self.daten_und_fin(seg);
        }
        Vec::new()
    }

    fn offen(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        if !self.von_gegner(seg) {
            return Vec::new();
        }
        if seg.fahnen & FAHNE_RST != 0 {
            self.zuruecksetzen();
            return Vec::new();
        }
        if seg.fahnen & FAHNE_SYN != 0 {
            // Ein SYN ins offene Zimmer: widersprüchlich — RST sagt es.
            return self
                .rauschung(FAHNE_RST, self.snd_nxt, &[])
                .into_iter()
                .collect();
        }
        self.daten_und_fin(seg)
    }

    fn warte_ende(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        if !self.von_gegner(seg) {
            return Vec::new();
        }
        if seg.fahnen & FAHNE_RST != 0 {
            self.zuruecksetzen();
            return Vec::new();
        }
        // Des Gaastes FIN nehmen wir an und quittieren es — die
        // Verbindung ist Geschichte, der Lauscher lauscht wieder.
        if seg.fahnen & FAHNE_FIN != 0 && seg.sequenz == self.rcv_nxt {
            self.rcv_nxt = self.rcv_nxt.wrapping_add(1);
            let r = self.rauschung(FAHNE_ACK, self.snd_nxt, &[]);
            self.zuruecksetzen();
            return r.into_iter().collect();
        }
        // Die Quittung aufs eigene FIN: dasselbe Ende.
        if seg.fahnen & FAHNE_ACK != 0 && seg.bestaetigung == self.snd_nxt {
            self.zuruecksetzen();
        }
        Vec::new()
    }

    // ---------------------------------------------------------------- Datenweg

    /// Bytes annehmen (was ins Fenster und auf den Stand passt),
    /// Doppel-Quittung bei Lücken, und auf `FIN`: Bestätigung plus
    /// eigenes FIN, zurück ans Lauschen. Ein nackter ACK auf dem
    /// nackten Stand bleibt unbeantwortet — er ist selbst Quittung.
    fn daten_und_fin(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        let mut rausch = Vec::new();
        let frei = self.freiraum();
        let am_stand = seg.sequenz == self.rcv_nxt;
        let annahme = if am_stand {
            core::cmp::min(seg.daten.len(), frei)
        } else {
            0
        };
        if annahme > 0 {
            self.eingang.extend_from_slice(&seg.daten[..annahme]);
            self.rcv_nxt = self.rcv_nxt.wrapping_add(annahme as u32);
        }
        // Verspätetes oder über das Fenster ragendes Gut liegt nicht
        // auf dem Stand — es ruht verworfen, die Quittung belegt die Lücke.
        let luckig = am_stand && seg.daten.len() <= frei;
        // Das FIN sitzt hinter den Daten dieses Segments.
        let fin_stelle = seg.sequenz.wrapping_add(seg.daten.len() as u32);
        let fin_faellig = seg.fahnen & FAHNE_FIN != 0 && am_stand && fin_stelle == self.rcv_nxt;
        if fin_faellig {
            self.rcv_nxt = self.rcv_nxt.wrapping_add(1);
            if let Some(r) = self.rauschung(FAHNE_FIN | FAHNE_ACK, self.snd_nxt, &[]) {
                self.snd_nxt = self.snd_nxt.wrapping_add(1);
                rausch.push(r);
            }
            self.verbindung_ende();
        } else if !seg.daten.is_empty() || !luckig {
            if let Some(r) = self.rauschung(FAHNE_ACK, self.snd_nxt, &[]) {
                rausch.push(r);
            }
        }
        rausch
    }

    // ---------------------------------------------------------------- intern

    fn von_gegner(&self, seg: &Segment<'_>) -> bool {
        match &self.gegner {
            Some((marke, _)) => {
                seg.marke.quell_ip == marke.ziel_ip
                    && seg.marke.quell_port == marke.ziel_port
                    && seg.marke.ziel_ip == marke.quell_ip
                    && seg.marke.ziel_port == marke.quell_port
            }
            None => false,
        }
    }

    fn freiraum(&self) -> usize {
        EINGANG_KAPPE - (self.eingang.len() - self.gelesen)
    }

    fn fenster(&self) -> u16 {
        u16::try_from(self.freiraum()).unwrap_or(u16::MAX)
    }

    /// Rauschung an die Gegner-Marke bauen; merkt sich die Fensterbreite
    /// für `fenster_melden`.
    fn rauschung(&mut self, fahnen: u8, sequenz: u32, daten: &[u8]) -> Option<Rauschung> {
        let (marke, mac) = self.gegner.as_ref()?;
        let fenster = self.fenster();
        self.letztes_fenster = fenster;
        Some(Rauschung {
            marke: *marke,
            ziel_mac: *mac,
            sequenz,
            bestaetigung: self.rcv_nxt,
            fahnen,
            fenster,
            daten: daten.to_vec(),
        })
    }
}
