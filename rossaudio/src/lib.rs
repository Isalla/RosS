//! Ross-Audio-Kern (M2): der Mischer, auf den alle Ton-Clients andocken —
//! Musikspieler, Spiele, Browser-Gast (virtio-sound, M6), Sprachausgabe (§21).
//!
//! Grundregeln:
//! - **Andocken ≠ Hochprivilegierung (§22):** einen Stream bekommt nur, wessen
//!   Klasse die Capability `audio` in der Allowliste hat — dieselbe Liste, die
//!   der Broker (§16) fuer Ports benutzt.
//! - **Ganzzahl-Mischung mit Sättigung:** kein Float, kein stiller Überlauf.
//! - **Latenzpfad:** Echtezeit-Clients (Spiel, Telefonie) bekommen einen
//!   groesseren reservierten Puffer; ihr Ring *verwirft nie* — ist er voll,
//!   meldet er volllauf zurueck. Geteilte Clients (Browser-Hintergrund)
//!   verlieren dafuer alte Samples: Frische vor Vollstaendigkeit.
//! - **Underrun ist sichtbar:** jeder fehlende Sample zaehlt mit — daraus
//!   entscheidet der Daemon spaeter uber Puffergroessen (Selbsttuning).
//!
//! Der Geraetetreiber (HDA/USB-Codec) dockt spaeter unten an `pull()` an;
//! die Mechanik hier ist host-testbar und treiberfrei.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use rosslib::Class;
use rossmod::policy::AllowList;

/// Capability-Name, unter dem der Audiodienst im Broker steht (§22).
pub const AUDIO_CAP: &str = "audio";

/// Obergrenze für die Zahl gleichzeitig gedockter Ströme. Ohne Kappe wäre
/// `dock` ein unbegrenzter Allokationshebel (ein Strom = ein Ring von
/// `buf_frames` Samples): wer oft genug andockt, frisst den Speicher des
/// Dienstes, und die Mischsumme in `pull` wächst über das Messbare hinaus.
/// 32 ist großzügig über dem, was Ross als Clients kennt (Dienst, Spiel,
/// Gast, Browser, Sprachausgabe), und hält die Summenrechnung klein.
pub const STREAMS_KAPPE: usize = 32;

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Latency {
    /// Spiel/Telefonie: kleiner reservierter Ring, kein Sample-Verlust.
    Realtime,
    /// Medienwiedergabe, Browser: groesserer Puffer, alte Samples duerfen
    /// fallen (Frische vor Vollstaendigkeit).
    Buffered,
}

#[derive(PartialEq, Eq, Debug)]
pub enum AudioError {
    /// Capability fehlt — Begruendung liegt im Broker-Protokoll.
    Denied,
    /// Realtime-Ring voll: der Client muss selbst pacing halten. Dieselbe
    /// Antwort bedeutet beim Andocken: der Mischer ist bis zur Stromkappe
    /// (`STREAMS_KAPPE`) gefüllt — nachreichen, wenn einer geht.
    Full,
    UnknownStream,
    /// Der Client hat den Strom geschlossen (`close`): kein Nachschub mehr.
    Closed,
}

/// Ein andockender Ton-Client.
#[derive(Debug)]
pub struct Stream {
    pub id: u32,
    pub latency: Latency,
    /// Festkomma-Gain in Tausendsteln (1000 = 1,0; groesser erlaubt fuer
    /// Verstarkung, die Saettigung nutzt).
    pub gain_permille: u16,
    buf: Vec<i16>,
    /// Schreibposition (Client), Leseposition (Mischer) — Ring ohne Alloz.
    wpos: usize,
    rpos: usize,
    filled: usize,
    /// Vom Client geschlossen (Stream-Ende): letzte Samples laufen noch
    /// aus, aber Leeraufnahme zaehlt nicht mehr als Underrun.
    eos: bool,
    pub underruns: u32,
    pub dropped_frames: u64,
}

impl Stream {
    fn capacity(&self) -> usize {
        self.buf.len()
    }
}

/// Der Mischer: N Streams -> ein Stereokanal-Paar (Mono-Mitschnitt hier;
/// Kanalgitter ist M3-Kosmetik, die Regeln sind kanalunabhaengig).
pub struct Mixer {
    streams: Vec<Stream>,
    next_id: u32,
    master_permille: u16,
    rt_frames: usize,
    buf_frames: usize,
    /// Groesstes Stueck, das ein Client auf einmal einspeisen darf.
    submit_cap: usize,
}

/// Richtwerte: 48 kHz — Realtime-Puffer = 4 Perioden a 128 Frames (~11 ms),
/// gepuffert = 8192 Frames (~170 ms). Der Geraetetreiber holt pro Periode ab.
pub const RT_FRAMES: usize = 512;
pub const BUFFERED_FRAMES: usize = 8192;
pub const SUBMIT_CAP: usize = 4096;

impl Mixer {
    pub fn new() -> Mixer {
        Mixer {
            streams: Vec::new(),
            next_id: 1,
            master_permille: 1000,
            rt_frames: RT_FRAMES,
            buf_frames: BUFFERED_FRAMES,
            submit_cap: SUBMIT_CAP,
        }
    }

    /// Andocken — die §22-Regel als Code: ohne `audio` in der Allowliste der
    /// Klasse gibt es keinen Stream, auch nicht „zum Testen".
    pub fn dock(
        &mut self,
        class: Class,
        list: &AllowList,
        latency: Latency,
    ) -> Result<u32, AudioError> {
        if !list.allows(class, AUDIO_CAP) {
            return Err(AudioError::Denied);
        }
        if self.streams.len() >= STREAMS_KAPPE {
            // Kapazitaets-Pruefung NACH der Rechte-Pruefung: ein Client ohne
            // `audio` soll „verweigert" hoeren, nicht „voll" — sonst verraet
            // die Antwort ihm den Fuellstand des Dienstes.
            return Err(AudioError::Full);
        }
        let cap = match latency {
            Latency::Realtime => self.rt_frames,
            Latency::Buffered => self.buf_frames,
        };
        let id = self.next_id;
        self.next_id += 1;
        self.streams.push(Stream {
            id,
            latency,
            gain_permille: 1000,
            buf: vec![0; cap],
            wpos: 0,
            rpos: 0,
            filled: 0,
            eos: false,
            underruns: 0,
            dropped_frames: 0,
        });
        Ok(id)
    }

    pub fn undock(&mut self, id: u32) {
        self.streams.retain(|s| s.id != id);
    }

    /// Strom-Ende: der Client sendet nie wieder Samples. Die letzten
    /// Samples im Ring laufen noch aus; danach liefert der Stream Stille,
    /// die NICHT als Underrun zaehlt — „fertig" ist nicht „zu langsam".
    /// (Lehre Beweislauf M7-4: ein erschöpfter Gast-Stream zaehlte 58 112
    /// Underruns aus reiner Nachlauf-Stille.)
    pub fn close(&mut self, id: u32) -> bool {
        match self.stream_mut(id) {
            Ok(s) => {
                s.eos = true;
                true
            }
            Err(_) => false,
        }
    }

    pub fn set_gain(&mut self, id: u32, permille: u16) -> Result<(), AudioError> {
        let s = self.stream_mut(id)?;
        s.gain_permille = permille;
        Ok(())
    }

    pub fn set_master(&mut self, permille: u16) {
        self.master_permille = permille;
    }

    /// Client speist Samples ein. Realtime: volllauf ist ein Fehler (der
    /// Client muss pacing halten) — kein stiller Verlust. Gepuffert: es
    /// fallen die aeltesten Samples (Frische vor Vollstaendigkeit).
    pub fn submit(&mut self, id: u32, data: &[i16]) -> Result<(), AudioError> {
        if data.is_empty() || data.len() > self.submit_cap {
            return Err(AudioError::Full); // Groessenwahn ist kein Inhalt
        }
        let s = self.stream_mut(id)?;
        if s.eos {
            return Err(AudioError::Closed); // geschlossen heisst geschlossen
        }
        let cap = s.capacity();
        if data.len() > cap {
            return Err(AudioError::Full);
        }
        match s.latency {
            Latency::Realtime => {
                if s.filled + data.len() > cap {
                    return Err(AudioError::Full);
                }
            }
            Latency::Buffered => {
                let overflow = (s.filled + data.len()).saturating_sub(cap);
                if overflow > 0 {
                    // aelteste Samples aufgeben
                    let skip = overflow.min(s.filled);
                    s.rpos = (s.rpos + skip) % cap;
                    s.filled -= skip;
                    s.dropped_frames += skip as u64;
                }
                if s.filled + data.len() > cap {
                    return Err(AudioError::Full); // data laenger als ganzer Ring
                }
            }
        }
        for &x in data {
            s.buf[s.wpos] = x;
            s.wpos = (s.wpos + 1) % cap;
            s.filled += 1;
        }
        Ok(())
    }

    /// Mischt genau `out.len()` Frames — der Geraetetreiber-Aufruf.
    /// Fehlende Samples werden zu Stille und zaehlen als Underrun.
    pub fn pull(&mut self, out: &mut [i16]) {
        for frame in out.iter_mut() {
            let mut acc: i32 = 0;
            for s in self.streams.iter_mut() {
                let cap = s.capacity();
                let sample = if s.filled == 0 {
                    if !s.eos {
                        s.underruns += 1;
                    }
                    0i16
                } else {
                    let x = s.buf[s.rpos];
                    s.rpos = (s.rpos + 1) % cap;
                    s.filled -= 1;
                    x
                };
                acc = acc.saturating_add(
                    (sample as i32 * s.gain_permille as i32 / 1000).clamp(-32768, 32767),
                );
            }
            // Master-Gain ebenfalls sattiert: das Kopfversprechen des Crates
            // ist „Ganzzahl-Mischung mit Sättigung, kein stiller Überlauf" —
            // eine Summe, die über i32 hinaus wüchse, wickelte sich sonst
            // lautlos zurück und machte aus Lärm Stille (Tor M7, Fund F2).
            acc = acc.saturating_mul(i32::from(self.master_permille)) / 1000;
            *frame = acc.clamp(-32768, 32767) as i16;
        }
    }

    /// Gesamtzahl unterveroeffentlichter Frames ueber alle Streams — der
    /// Daemon nutzt das als Steuerungsgrundlage fuer Puffergroessen.
    pub fn total_underruns(&self) -> u32 {
        self.streams.iter().map(|s| s.underruns).sum()
    }

    fn stream_mut(&mut self, id: u32) -> Result<&mut Stream, AudioError> {
        self.streams
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or(AudioError::UnknownStream)
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn liste() -> AllowList {
        AllowList::new()
            .allow(Class::Optional, &["audio"])
            .allow(Class::System, &["audio", "display"])
    }

    #[test]
    fn andocken_ohne_capability_verweigert() {
        let mut m = Mixer::new();
        assert_eq!(
            m.dock(Class::Standard, &liste(), Latency::Realtime),
            Err(AudioError::Denied)
        );
        assert_eq!(
            m.dock(Class::Core, &liste(), Latency::Realtime),
            Err(AudioError::Denied)
        );
        assert!(m.dock(Class::Optional, &liste(), Latency::Realtime).is_ok());
    }

    #[test]
    fn mischung_saettigt_statt_ueberzulaufen() {
        let mut m = Mixer::new();
        let a = m.dock(Class::System, &liste(), Latency::Buffered).unwrap();
        let b = m.dock(Class::System, &liste(), Latency::Buffered).unwrap();
        let laut = [30_000i16, -30_000, 32_767, -32_768];
        m.submit(a, &laut).unwrap();
        m.submit(b, &laut).unwrap();
        let mut out = [0i16; 4];
        m.pull(&mut out);
        assert_eq!(out[0], 32_767); // 60000 klemmt, wrappt nicht
        assert_eq!(out[1], -32_768); // Unterlauf ebenso
        assert_eq!(out[2], 32_767);
        assert_eq!(out[3], -32_768);
    }

    #[test]
    fn gain_und_master_in_festkomma() {
        let mut m = Mixer::new();
        let a = m.dock(Class::System, &liste(), Latency::Buffered).unwrap();
        m.set_gain(a, 500).unwrap(); // halbe Lautstaerke
        m.submit(a, &[10_000, -10_000, 0, 1000]).unwrap();
        let mut out = [0i16; 4];
        m.pull(&mut out);
        assert_eq!(out, [5000, -5000, 0, 500]);
        m.set_master(250); // Viertel drauf
        m.submit(a, &[8000, 0, 0, 0]).unwrap();
        let mut out2 = [0i16; 1];
        m.pull(&mut out2);
        assert_eq!(out2[0], 1000); // 8000 * 0.5 * 0.25
    }

    #[test]
    fn stromkape_grenzt_andock_hebel_und_summe_sattiert() {
        // Tor M7, Fund F2: dock war ein unbegrenzter Allokationshebel, und
        // die Mischsumme wickelte sich ueber i32-Grenzen lautlos zurueck.
        let mut m = Mixer::new();
        let mut ids = Vec::new();
        for _ in 0..STREAMS_KAPPE {
            ids.push(m.dock(Class::System, &liste(), Latency::Realtime).unwrap());
        }
        // Kappe erreicht: weiterer Strom abgewiesen, Platz bleibt unveraendert.
        assert_eq!(
            m.dock(Class::System, &liste(), Latency::Realtime),
            Err(AudioError::Full)
        );
        // Rechte-Pruefung steht VOR der Kappe: ohne `audio` bleibt die
        // Antwort „Denied", auch wenn der Mischer voll ist.
        let taub = AllowList::new();
        assert_eq!(
            m.dock(Class::Optional, &taub, Latency::Realtime),
            Err(AudioError::Denied)
        );
        // Volle Kappe, alle auf Maximum: die Summe darf nicht umschlagen,
        // sondern klemmt bei Vollaussteuerung.
        for id in &ids {
            m.submit(*id, &[32_767]).unwrap();
        }
        let mut out = [0i16; 1];
        m.pull(&mut out);
        assert_eq!(out[0], 32_767);
        // Master-Gain uebersteuert: ebenfalls sattiert, nie ein Vorzeichenflug.
        m.set_master(65_535);
        m.submit(ids[0], &[32_767]).unwrap();
        m.pull(&mut out);
        assert!(out[0] > 0);
    }

    #[test]
    fn strom_ende_laueft_aus_ohne_underrun_flut() {
        // Beweislauf M7-4: ein erschöpfter Client (Fertig, nicht zu langsam)
        // durfte die Underrun-Zahl nicht um Zehntausende hochtreiben.
        let mut m = Mixer::new();
        let a = m.dock(Class::System, &liste(), Latency::Buffered).unwrap();
        m.submit(a, &[7, 8, 9]).unwrap();
        assert!(m.close(a)); // Stream-Ende erklaeren
        let mut out = [0i16; 6];
        m.pull(&mut out);
        assert_eq!(out, [7, 8, 9, 0, 0, 0]); // Rest laeuft aus, dann Stille
        assert_eq!(m.total_underruns(), 0); // Nachlauf-Stille ist kein Fehler
                                            // Nach close nimmt der Mischer nichts mehr an diesem Stream an.
        assert_eq!(m.submit(a, &[1]), Err(AudioError::Closed));
    }

    #[test]
    fn close_kennt_unbekannten_stream_nicht() {
        let mut m = Mixer::new();
        assert!(!m.close(999));
    }

    #[test]
    fn underrun_zaehlt_hoertbar_statt_zu_rauschen() {
        let mut m = Mixer::new();
        let a = m.dock(Class::System, &liste(), Latency::Buffered).unwrap();
        m.submit(a, &[123]).unwrap();
        let mut out = [7i16; 3];
        m.pull(&mut out);
        assert_eq!(out, [123, 0, 0]); // Luecken werden Stille, kein Muell
        assert_eq!(m.total_underruns(), 2);
    }

    #[test]
    fn realtime_verliert_nichts_gepuffert_verliert_altes() {
        let mut m = Mixer::new();
        let rt = m.dock(Class::System, &liste(), Latency::Realtime).unwrap();
        let buf = m.dock(Class::System, &liste(), Latency::Buffered).unwrap();
        // Realtime-Ring (512): gefuellt bis an die Kante, dann meldet er
        // volllauf zurueck — der Client muss pacing halten, nichts faellt still.
        m.submit(rt, &[1; 500]).unwrap();
        assert_eq!(m.submit(rt, &[2; 50]), Err(AudioError::Full));
        m.submit(rt, &[3; 12]).unwrap(); // fuellt exakt auf 512
        assert_eq!(m.submit(rt, &[4; 1]), Err(AudioError::Full));
        // gepuffert: 8192-Ring mit 3 x 4000 — aeltestes fällt, Zähler steigt
        let big = [3i16; 4000];
        m.submit(buf, &big).unwrap();
        m.submit(buf, &big).unwrap();
        m.submit(buf, &big).unwrap(); // 12000 - 8192 = 3808 alte fallen
        let mut out = [0i16; 8192];
        m.pull(&mut out);
        // out[0] mischt Realtime (aeltester Sample = 1) + gepuffert (aeltester
        // nach Uberlauf = 3): Frische vor Vollstaendigkeit beim gepufferten.
        assert_eq!(out[0], 1 + 3);
    }

    #[test]
    fn undock_raeumt_auf_und_unbekannte_streams_stoeren_nicht() {
        let mut m = Mixer::new();
        let a = m.dock(Class::System, &liste(), Latency::Buffered).unwrap();
        m.submit(a, &[9, 9]).unwrap();
        m.undock(a);
        assert_eq!(m.submit(a, &[1]), Err(AudioError::UnknownStream));
        assert_eq!(m.set_gain(a, 10), Err(AudioError::UnknownStream));
        let mut out = [5i16; 2];
        m.pull(&mut out); // kein Stream mehr: nur Stille, kein Panic
        assert_eq!(out, [0, 0]);
    }

    #[test]
    fn submit_groessenwahn_abgelehnt() {
        let mut m = Mixer::new();
        let a = m.dock(Class::System, &liste(), Latency::Buffered).unwrap();
        assert_eq!(m.submit(a, &[]), Err(AudioError::Full));
        assert_eq!(
            m.submit(a, &vec![0i16; SUBMIT_CAP + 1]),
            Err(AudioError::Full)
        );
    }
}
