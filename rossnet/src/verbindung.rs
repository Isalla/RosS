//! TCP als Kläger (M6-4): die aktive Seite — Ross verbindet sich
//! **nach draußen**, zu einem Server (die Cloud, §docs/22 M6-4). Der
//! [`Lausch`](crate::lausch) kennt nur die Hörerseite; dieser Baum kennt
//! nur die Klägerseite. Zusammen sind sie der Stapel.
//!
//! Wieder reine Logik über den Segmenten aus [`crate::paket`]: herein
//! fällt ein gelesenes [`Segment`], heraus fallen [`Rauschung`]en, die
//! der Kernel mit `tcp_bauen` auf den Draht hebt. Kein Takt, kein
//! Socket, kein Panic — was der Kläger nicht versteht, verschluckt er
//! still; er lügt nie über Zähler oder Fenster.
//!
//! Die bewussten Minimalismen (Spiegel zum Lauscher, Ehrlichkeit vor
//! Vollständigkeit):
//! * eine Verbindung je Kläger, und die Gegenmarke steht von Anfang an
//!   fest (der Kernel weiss Ziel-IP, -Port und MAC aus ARP); Segmente
//!   fremder Absender verschluckt er still.
//! * kein Slow-Start, kein Retransmissions-Takt: Bestätigungen müssen
//!   exakt den Stand treffen; das Fenster des Gegners wird von jeder
//!   treffenden Quittung neu abgelesen. Verlorene Rahmen kosten den
//!   Kernel-Wächter (Zeitbudget), keinen Erfindungsgeist.
//! * kein TIME_WAIT: auf das FIN des Servers antwortet Ross mit
//!   Bestätigung und eigenem FIN und ist fertig (`Zu`), wenn sein FIN
//!   quittiert wird; die angenommenen Bytes bleiben lesbar.
//! * Speisefenster hart bei 16 KiB; volles Fenster meldet Fenster Null,
//!   und [`Verbindung::fenster_melden`] zeigt die Öffnung an, sobald der
//!   Leser geräumt hat.

use alloc::vec::Vec;

use crate::lausch::{Rauschung, MSS};
use crate::paket::{Marke, Segment, FAHNE_ACK, FAHNE_FIN, FAHNE_PSH, FAHNE_RST, FAHNE_SYN};

/// Nie mehr ungelesene Bytes im Eingang als dieses.
const EINGANG_KAPPE: usize = 16 * 1024;

/// Der Stand des Klägers (die RFC-793-Rolle, minimalistisch besetzt).
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Stand {
    /// Nicht verbunden; `oeffne` schickt das SYN.
    Geschlossen,
    /// SYN draußen; die Antwort des Servers (SYN/ACK) steht aus.
    SynGewartet,
    /// Verbindung steht; Bytes fließen in beide Richtungen.
    Offen,
    /// Ross hat geschlossen (`FIN` draußen); die Quittung steht aus.
    WarteEnde,
    /// Die Verbindung ist zu Ende (geordnet oder durch RST).
    Zu,
}

/// Der Kläger.
#[derive(Debug)]
pub struct Verbindung {
    eigen_ip: [u8; 4],
    eigen_port: u16,
    gegner_ip: [u8; 4],
    gegner_port: u16,
    /// MAC des Gegners (oder des Gateways, der für ihn spricht).
    ziel_mac: [u8; 6],
    /// Ross' Anfangsfolge — der Kernel reicht einen Zeitwert; die
    /// Goldproben pinnen einen festen.
    anfangsfolge: u32,
    stand: Stand,
    rcv_nxt: u32,
    snd_nxt: u32,
    /// Fensterbreite des Gegners, von der letzten treffenden Quittung.
    gegner_fenster: u16,
    /// Eingangsstrom: ungelesene Bytes (Vektor mit Räumen).
    eingang: Vec<u8>,
    gelesen: usize,
    /// Fensterbreite der letzten Rauschung — damit `fenster_melden`
    /// nur Öffnungen zeigt, die der Draht noch nicht hörte.
    letztes_fenster: u16,
}

impl Verbindung {
    /// Ein Kläger mit feststehender Gegenmarke. `anfangsfolge` ist Ross'
    /// Anfangszähler (der Kernel nimmt die Uhr, der Test nimmt 7).
    pub fn neu(
        eigen_ip: [u8; 4],
        eigen_port: u16,
        gegner_ip: [u8; 4],
        gegner_port: u16,
        ziel_mac: [u8; 6],
        anfangsfolge: u32,
    ) -> Verbindung {
        Verbindung {
            eigen_ip,
            eigen_port,
            gegner_ip,
            gegner_port,
            ziel_mac,
            anfangsfolge,
            stand: Stand::Geschlossen,
            rcv_nxt: 0,
            snd_nxt: 0,
            gegner_fenster: 0,
            eingang: Vec::new(),
            gelesen: 0,
            letztes_fenster: 0,
        }
    }

    pub fn stand(&self) -> Stand {
        self.stand
    }

    /// Die Gegenmarke Ross ← Gegner, wiehere der Kläger sie erwartet.
    pub fn marke(&self) -> Marke {
        Marke {
            quell_ip: self.gegner_ip,
            ziel_ip: self.eigen_ip,
            quell_port: self.gegner_port,
            ziel_port: self.eigen_port,
        }
    }

    /// Aktive Öffnung: das SYN hinaus, `SynGewartet`. Aus jedem anderen
    /// Stand als `Geschlossen` kommt nichts — wer offen steht, klopft
    /// nicht noch einmal an.
    pub fn oeffne(&mut self) -> Option<Rauschung> {
        if self.stand != Stand::Geschlossen {
            return None;
        }
        let r = self.rauschung(FAHNE_SYN, self.anfangsfolge, &[])?;
        self.snd_nxt = self.anfangsfolge.wrapping_add(1);
        self.stand = Stand::SynGewartet;
        Some(r)
    }

    /// Ein gelesenes Segment verarbeiten: Rauschungen für den Draht.
    pub fn verarbeite(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        if !self.von_gegner(seg) {
            return Vec::new();
        }
        if seg.fahnen & FAHNE_RST != 0 {
            // Der Abbruch ist endgültig; was angenommen wurde, bleibt
            // lesbar, der Rest der Verbindung ist vergessen.
            self.stand = Stand::Zu;
            return Vec::new();
        }
        match self.stand {
            Stand::Geschlossen | Stand::Zu => Vec::new(),
            Stand::SynGewartet => self.syn_gewartet(seg),
            Stand::Offen => self.offen(seg),
            Stand::WarteEnde => self.warte_ende(seg),
        }
    }

    /// Ross' Anfrage hinaus: MSS-Stücke als PSH/ACK. Nur im offenen Stand
    /// und nur, solange des Gegners Fenster Platz verspricht — sonst
    /// nichts (der Wächter des Kernels löst die Verbindung, nicht der
    /// Stapel, wenn der Gegner nicht mehr abholt).
    pub fn senden(&mut self, daten: &[u8]) -> Vec<Rauschung> {
        let mut rausch = Vec::new();
        if self.stand != Stand::Offen || daten.is_empty() || self.gegner_fenster == 0 {
            return rausch;
        }
        for brocken in daten.chunks(MSS) {
            if usize::from(self.gegner_fenster) < brocken.len() {
                break; // der Rest wartet auf die nächste Quittung
            }
            self.gegner_fenster = self.gegner_fenster.saturating_sub(brocken.len() as u16);
            let st = brocken.to_vec();
            if let Some(r) = self.rauschung(FAHNE_PSH | FAHNE_ACK, self.snd_nxt, &st) {
                self.snd_nxt = self.snd_nxt.wrapping_add(brocken.len() as u32);
                rausch.push(r);
            }
        }
        rausch
    }

    /// Ross schließt aktiv (Abbruch oder Ende): `FIN/ACK`, dann
    /// `WarteEnde`. Ohne stehende Verbindung: nichts.
    pub fn schliessen(&mut self) -> Option<Rauschung> {
        if self.stand != Stand::Offen && self.stand != Stand::SynGewartet {
            return None;
        }
        let r = self.rauschung(FAHNE_FIN | FAHNE_ACK, self.snd_nxt, &[])?;
        self.snd_nxt = self.snd_nxt.wrapping_add(1);
        self.stand = Stand::WarteEnde;
        Some(r)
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
            self.eingang.drain(..self.gelesen);
            self.gelesen = 0;
        }
        n
    }

    /// Hat der Leser geräumt und das Fenster ist über den letzten
    /// Wort hinausgewachsen: eine Öffnungs-Rauschung (nackter ACK).
    pub fn fenster_melden(&mut self) -> Option<Rauschung> {
        if self.stand != Stand::Offen || self.fenster() <= self.letztes_fenster {
            return None;
        }
        self.rauschung(FAHNE_ACK, self.snd_nxt, &[])
    }

    // --------------------------------------------------------------- Zustände

    fn syn_gewartet(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        // Nur die erbetene Antwort zählt: SYN gesetzt, ACK gesetzt, und
        // die Bestätigung trifft genau Ross' SYN. Alles andere
        // verschluckt der Kläger still — Raterei kostet nur Müll.
        if seg.fahnen & FAHNE_SYN == 0
            || seg.fahnen & FAHNE_ACK == 0
            || seg.bestaetigung != self.snd_nxt
        {
            return Vec::new();
        }
        self.rcv_nxt = seg.sequenz.wrapping_add(1);
        self.gegner_fenster = seg.fenster;
        self.stand = Stand::Offen;
        self.rauschung(FAHNE_ACK, self.snd_nxt, &[])
            .into_iter()
            .collect()
    }

    fn offen(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        // Eine treffende Quittung öffnet des Gegners Fenster neu.
        if seg.fahnen & FAHNE_ACK != 0 && seg.bestaetigung == self.snd_nxt {
            self.gegner_fenster = seg.fenster;
        }
        self.daten_und_fin(seg)
    }

    fn warte_ende(&mut self, seg: &Segment<'_>) -> Vec<Rauschung> {
        // Die Quittung aufs eigene FIN — oder des Gegners FIN (sein Ende
        // war schon genommen, dies ist nur der Wiederhol): beides macht
        // die Verbindung zu. Angenommene Bytes bleiben lesbar.
        if seg.fahnen & FAHNE_FIN != 0 {
            self.stand = Stand::Zu;
            return self
                .rauschung(FAHNE_ACK, self.snd_nxt, &[])
                .into_iter()
                .collect();
        }
        if seg.fahnen & FAHNE_ACK != 0 && seg.bestaetigung == self.snd_nxt {
            self.stand = Stand::Zu;
        }
        Vec::new()
    }

    // ---------------------------------------------------------------- Datenweg

    /// Bytes annehmen (was ins Fenster und auf den Stand passt),
    /// Doppel-Quittung bei Lücken, und auf `FIN`: Bestätigung plus
    /// eigenes FIN, hinüber nach `WarteEnde`. Ein nackter ACK auf dem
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
            self.stand = Stand::WarteEnde;
        } else if !seg.daten.is_empty() || !luckig {
            if let Some(r) = self.rauschung(FAHNE_ACK, self.snd_nxt, &[]) {
                rausch.push(r);
            }
        }
        rausch
    }

    // ---------------------------------------------------------------- intern

    fn von_gegner(&self, seg: &Segment<'_>) -> bool {
        seg.marke.quell_ip == self.gegner_ip
            && seg.marke.quell_port == self.gegner_port
            && seg.marke.ziel_ip == self.eigen_ip
            && seg.marke.ziel_port == self.eigen_port
    }

    fn freiraum(&self) -> usize {
        EINGANG_KAPPE - (self.eingang.len() - self.gelesen)
    }

    fn fenster(&self) -> u16 {
        u16::try_from(self.freiraum()).unwrap_or(u16::MAX)
    }

    /// Rauschung an die Gegenmarke bauen; merkt sich die Fensterbreite
    /// für `fenster_melden`. Die Bestaetigung traegt immer den
    /// Empfangszaehler — Ross quittiert, was er hat.
    fn rauschung(&mut self, fahnen: u8, sequenz: u32, daten: &[u8]) -> Option<Rauschung> {
        let fenster = self.fenster();
        self.letztes_fenster = fenster;
        Some(Rauschung {
            marke: Marke {
                quell_ip: self.eigen_ip,
                ziel_ip: self.gegner_ip,
                quell_port: self.eigen_port,
                ziel_port: self.gegner_port,
            },
            ziel_mac: self.ziel_mac,
            sequenz,
            bestaetigung: self.rcv_nxt,
            fahnen,
            fenster,
            daten: daten.to_vec(),
        })
    }
}
