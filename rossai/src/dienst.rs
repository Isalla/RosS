//! Der Port `ai.inference` (M4-7, §20/§22): Broker-Sitzung mit
//! Capability-Prüfung, Quota je Identität, Erststart-Consent und Widerruf.
//!
//! Der Broker (rossmod) prüft die Capability — ohne die Erlaubnis des
//! Docks kommt kein Byte bis hierher. Dieser Dienst prüft die **Sitte des
//! Gebrauchs**: eine offene, befristete Sitzung, ein gewähltes Modell, ein
//! freiwillig gegebenes Consent (welches Modell, nur lokal — §20) und die
//! Quota (Token je Minute je Kennung). Jede Antwort ist eine Zeile Text —
//! Erfolg nackten Wortlauts, jede Ablehnung mit `nein:` und Grund, nie
//! ein Schweigen und nie ein Panic.
//!
//! Die Uhr kennt der Dienst nicht: der Aufrufer reicht den Taktstand
//! (Millisekunden, Ticks — was der Kernel zählt) zu jedem Griff. In der
//! Wirtsmechanik nennt die Nachricht die Kennung des Bittstellers; der
//! echte Kernel stampst sie, sobald der Broker sie trägt (M2-Sitte:
//! Mechanik host-bar, Stempeln später).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Der Dienstname am Broker; die Capability ist sein erster Abschnitt (`ai`).
pub const DIENST: &str = "ai.inference";

/// Eine Minute in Takten des Aufrufers — die Quota führt in diesem Takt neu.
const MINEN_TAKT: u64 = 60_000;
/// Eine Sitzung gilt so lange; danach ruft der Dienst `sitzung` neu auf.
const SITZ_FRIST: u64 = 10 * MINEN_TAKT;
/// Nie mehr offene Sitzungen — und nie mehr Bücher in einer Minute — als
/// dieses; Kennungsschleifen_protofollieren den Dienst nicht zu.
const SITZ_KAPPE: usize = 64;
/// Nie mehr Consents verwaltet als dieses; Namen sind ohnehin gekappt.
const FREIGABE_KAPPE: usize = 32;
/// Eine Bitte ueber dieser Laenge erreicht den Redner nicht.
pub const BITTE_KAPPE: usize = 4096;
/// Groesstenmoeglicher Dienstoff: „antrag <wer> " + Bitekappe (mit Luft
/// fuer Ziffern und Leerlauf). Laengeres wird an der Tür abgewiesen, ehe
/// Zerteilen und Joinen einen 1-MiB-Wust erst aufblaehen — die Kappe
/// nach dem Aufbau waere eine halbe Wahrheit (Gate-Fund F5).
const STOFF_KAPPE: usize = BITTE_KAPPE + 64;
/// Modellnamen bleiben klein — der Consent-Vorrat waechst sonst mit Muell.
/// 255 ist die Laenge, die ein Btrfs-Verzeichniseintrag traegt: jeder
/// Name, den das Lager ueberhaupt führen kann, findet so sein Consent.
const NAME_KAPPE: usize = 255;

/// Warum eine Rede nicht wurde — das Wort des Redners, unveraendert
/// weitergereicht, damit der Bittsteller denselben Grund liest, den der
/// Vorwaertspfad sprach.
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct RedeFehler(pub String);

/// Der Redner: wer sonst ein Modell durch Vorwaertspfad und
/// Sammlerschleife dreht (M4-4/M4-5). Der Dienst kennt kein Modell und
/// keine Bytes — er ruft nur an, wenn Sitzung, Consent und Quota reden
/// liessen, und haelt den Redner zur Zählung an: so viele Token
/// hoechstens (`randen`) darf er wenden, so viele meldet er zurueck.
pub trait Redner {
    /// Erzeuge zu `bitte` eine Rede und melde Text samt Zählung der Token.
    fn rede(&mut self, wer: u64, bitte: &str, randen: usize)
        -> Result<(String, usize), RedeFehler>;
}

/// Der Dienst: Sitzungen, Consent-Vorrat, Quota-Bücher und ein Stand.
#[derive(Debug)]
pub struct Dienst {
    /// Token je Minute je Kennung; Null hält jeden Antrag.
    kappe: u64,
    /// Das gewählte Modell — nur ein Name; das Lager (rossmodell) trägt
    /// das Bild, der Dienst fragt nie nach Bytes.
    modell: Option<String>,
    /// Consent-Vorrat je Modellname: wahr = frei, kein Eintrag = Frage
    /// offen, falsch = abgelehnt. Widerruf löscht den Eintrag — die Frage
    /// steht wieder offen (§20: Erststart-Consent, jederzeit widerruflich).
    freigabe: BTreeMap<String, bool>,
    /// Offene Sitzungen: Kennung -> Taktstand ihrer Frist.
    sitzungen: BTreeMap<u64, u64>,
    /// Quota-Bücher: Kennung -> (Minute, verbrauchte Token).
    verbrauch: BTreeMap<u64, (u64, u64)>,
    /// Was die letzte Rede kostete: Some(n) nach jeder gelungenen Rede,
    /// None nach einer Fehlbitte des Redners oder vor der ersten Rede.
    letzte: Option<usize>,
}

impl Dienst {
    /// Ein Dienst mit der Quota `token_kappe` (Token je Minute je
    /// Kennung). Null trägt ihn wie eine Tür mit festem Riegel: jeder
    /// Antrag bleibt höflich abgewiesen.
    pub fn neu(token_kappe: u64) -> Dienst {
        Dienst {
            kappe: token_kappe,
            modell: None,
            freigabe: BTreeMap::new(),
            sitzungen: BTreeMap::new(),
            verbrauch: BTreeMap::new(),
            letzte: None,
        }
    }

    /// Der Blick aufs gewählte Modell (die Karte, §17, fragt hier).
    pub fn modell(&self) -> Option<&str> {
        self.modell.as_deref()
    }

    /// Was die letzte Rede an Token meldete; None vor dem ersten Erfolg
    /// und nach jeder fehlgeschlagenen (eine Fehlanzeige kostet nichts).
    pub fn letzte_token(&self) -> Option<usize> {
        self.letzte
    }

    /// Das gewählte Modell benennen (die Auswahl des Lagers); ein leerer
    /// Name löst es ab — wie kein Modell gewählt.
    pub fn modell_setzen(&mut self, name: &str) {
        self.modell = if name.is_empty() {
            None
        } else {
            Some(name.to_string())
        };
    }

    /// Der Blick in den Consent-Vorrat: Some(true) frei, Some(false)
    /// abgelehnt, None — die Frage steht offen (die Karte, §17, fragt hier).
    pub fn freigabe(&self, modell: &str) -> Option<bool> {
        self.freigabe.get(modell).copied()
    }

    /// Ist die Sitzung dieser Kennung offen? (Karte und Protokoll blicken
    /// hier; der Antrag prüft denselben Stand intern.)
    pub fn sitzung_offen(&self, wer: u64, zeit: u64) -> bool {
        self.sitzungen.get(&wer).is_some_and(|frist| *frist > zeit)
    }

    /// Einen Dienstoff beantworten: Bytes herein, eine Antwortzeile
    /// heraus. Unlesbares, Unbekanntes und Unbündiges antwortet — niemals
    /// panisch, niemals still.
    pub fn sprich(&mut self, rot: &mut dyn Redner, zeit: u64, stoff: &[u8]) -> String {
        let Ok(zeile) = core::str::from_utf8(stoff) else {
            return String::from(
                "nein: der Dienstoff ist kein lesbarer Text — die Hilfe nennt die Grammatik.\n",
            );
        };
        if stoff.len() > STOFF_KAPPE {
            return format!(
                "nein: der Dienstoff uebersteht {STOFF_KAPPE} Bytes — die Bitte bleibt unter {BITTE_KAPPE} Zeichen.\n"
            );
        }
        let felder: Vec<&str> = zeile.split_whitespace().collect();
        match felder.as_slice() {
            [] | ["hilfe"] => hilfe(),
            ["stand"] => self.stand(),
            ["sitzung", wer] => match wer.parse::<u64>() {
                Ok(kennung) => self.sitzung_offnen(kennung, zeit),
                Err(_) => kennung_fehlt(),
            },
            ["sitzung", wer, "ende"] => match wer.parse::<u64>() {
                Ok(kennung) => self.sitzung_enden(kennung),
                Err(_) => kennung_fehlt(),
            },
            ["antrag", rest @ ..] => self.antrag(rot, zeit, rest),
            ["consent", rest @ ..] => self.consent(rest),
            _ => String::from("nein: das ist kein Dienstoff — die Hilfe nennt die Grammatik.\n"),
        }
    }

    // ------------------------------------------------------------- Griffe

    fn sitzung_offnen(&mut self, wer: u64, zeit: u64) -> String {
        if !self.sitzungen.contains_key(&wer) {
            self.roesten(zeit);
            if self.sitzungen.len() >= SITZ_KAPPE {
                return String::from(
                    "nein: zu viele offene Sitzungen — der Dienst nimmt keine neue an.\n",
                );
            }
        }
        let frist = zeit.saturating_add(SITZ_FRIST);
        self.sitzungen.insert(wer, frist);
        format!("sitzung offen: {wer} — bis Takt {frist}.\n")
    }

    fn sitzung_enden(&mut self, wer: u64) -> String {
        match self.sitzungen.remove(&wer) {
            Some(_) => format!("sitzung geschlossen: {wer}.\n"),
            None => format!("nein: keine offene Sitzung fuer {wer}.\n"),
        }
    }

    fn antrag(&mut self, rot: &mut dyn Redner, zeit: u64, felder: &[&str]) -> String {
        let Some((Ok(wer), bitte)) = felder
            .split_first()
            .map(|(w, r)| (w.parse::<u64>(), r.join(" ")))
        else {
            return kennung_fehlt();
        };
        if !self.sitzung_offen(wer, zeit) {
            self.sitzungen.remove(&wer);
            return format!(
                "nein: keine offene Sitzung — erst `sitzung {wer}`, dann der Antrag.\n"
            );
        }
        if bitte.is_empty() {
            return String::from("nein: die Bitte fehlt — hinter der Kennung steht der Text.\n");
        }
        if bitte.len() > BITTE_KAPPE {
            return format!(
                "nein: die Bitte uebersteht {BITTE_KAPPE} Zeichen — die naechste bleibt knapper.\n"
            );
        }
        // Kein-Modell-Weg: höflich und nackten Grundes; der Redner ruft nie.
        let Some(modell) = self.modell.clone() else {
            return String::from(
                "nein: kein Modell gewaehlt — Ross traegt noch keines; die Auswahl entscheidet.\n",
            );
        };
        match self.freigabe.get(modell.as_str()) {
            // Erststart-Consent (§20): welches Modell, nur lokal.
            None => {
                return format!(
                    "consent noetig: Ross traegt {modell} — nur lokal, keine Netze, kein Versand. Antworte mit `consent {wer} ja {modell}` oder `consent {wer} nein {modell}`.\n"
                );
            }
            Some(false) => {
                return format!(
                    "nein: Consent fuer {modell} ist abgelehnt — `consent {wer} ja {modell}` erlaubt ihn spaeter doch.\n"
                );
            }
            Some(true) => {}
        }
        // Quota: Token je Minute je Kennung; die Uhr reicht der Aufrufer.
        let minute = zeit / MINEN_TAKT;
        let Some(buch) = self.buch_frisch(wer, minute) else {
            return String::from(
                "nein: zu viele Kennungen in dieser Minute — der Dienst ruht kurz.\n",
            );
        };
        if buch.1 >= self.kappe {
            return format!(
                "nein: Quota erreicht — {} Token je Minute fuer Kennung {wer}; die naechste Minute fuehrt neu.\n",
                self.kappe
            );
        }
        let randen = usize::try_from(self.kappe - buch.1).unwrap_or(usize::MAX);
        match rot.rede(wer, &bitte, randen) {
            Err(f) => {
                self.letzte = None;
                format!("nein: der Redner meldete — {}.\n", f.0)
            }
            Ok((text, token)) => {
                // Eine einzelne Rede darf ueber die Kappe hinauswachsen —
                // sie war genehmigt; dahinter stoppt die Quota.
                let buch = self.buecher_mut(wer, minute);
                buch.1 = buch.1.saturating_add(token as u64);
                self.letzte = Some(token);
                format!("antwort: {text}\n")
            }
        }
    }

    fn consent(&mut self, felder: &[&str]) -> String {
        let Some((Ok(wer), rest)) = felder.split_first().map(|(w, r)| (w.parse::<u64>(), r)) else {
            return kennung_fehlt();
        };
        let (tat, modell) = match rest {
            [tat, modell] => (*tat, *modell),
            _ => return tat_fehlt(),
        };
        if modell.is_empty() || modell.len() > NAME_KAPPE {
            return format!("nein: der Modellname braucht 1..{NAME_KAPPE} Zeichen.\n");
        }
        match tat {
            "ja" | "nein" => {
                if !self.freigabe.contains_key(modell) && self.freigabe.len() >= FREIGABE_KAPPE {
                    return String::from(
                        "nein: der Consent-Vorrat ist voll — widerruf zuerst ein altes Modell.\n",
                    );
                }
                let frei = tat == "ja";
                self.freigabe.insert(modell.to_string(), frei);
                if frei {
                    format!("consent frei: {modell} — freigegeben durch {wer}.\n")
                } else {
                    format!("consent verweigert: {modell} — abgelehnt durch {wer}.\n")
                }
            }
            "widerruf" => {
                self.freigabe.remove(modell);
                format!("consent widerrufen: {modell} — die Frage steht wieder offen.\n")
            }
            _ => tat_fehlt(),
        }
    }

    /// Die Stand-Zeile: Modell, Consent-Stand, Kappe, offene Sitzungen —
    /// Boot-Protokoll und Karte (M4-8) lesen genau diesen Satz.
    pub fn stand(&self) -> String {
        let modell = match &self.modell {
            Some(m) => format!("Modell {m}"),
            None => String::from("kein Modell gewaehlt"),
        };
        let frei = self.freigabe.values().filter(|f| **f).count();
        let ab = self.freigabe.values().filter(|f| !**f).count();
        format!(
            "dienst {DIENST}: {modell} — {frei} frei, {ab} abgelehnt, Quota {} Token/Minute, {} Sitzung(en) offen.\n",
            self.kappe,
            self.sitzungen.len()
        )
    }

    // ------------------------------------------------------------- Bücher

    /// Verfallene Sitzungen rösten (Frist abgelaufen), damit die
    /// Kennungslisten nicht mit toten Sitzen wachsen.
    fn roesten(&mut self, zeit: u64) {
        self.sitzungen.retain(|_, frist| *frist > zeit);
    }

    /// Das Buch dieser Kennung in der aktuellen Minute, frisch geführt,
    /// wenn die alte Minute noch drinsteht; None, wenn das Regal voll ist
    /// und die Kennung noch kein Buch hat.
    fn buch_frisch(&mut self, wer: u64, minute: u64) -> Option<(u64, u64)> {
        if let Some(b) = self.verbrauch.get_mut(&wer) {
            if b.0 != minute {
                *b = (minute, 0);
            }
            return Some(*b);
        }
        if self.verbrauch.len() >= SITZ_KAPPE {
            self.verbrauch.retain(|_k, b| b.0 == minute);
            if self.verbrauch.len() >= SITZ_KAPPE {
                return None;
            }
        }
        self.verbrauch.insert(wer, (minute, 0));
        Some((minute, 0))
    }

    fn buecher_mut(&mut self, wer: u64, minute: u64) -> &mut (u64, u64) {
        self.verbrauch
            .entry(wer)
            .and_modify(|b| {
                if b.0 != minute {
                    *b = (minute, 0);
                }
            })
            .or_insert((minute, 0))
    }
}

fn hilfe() -> String {
    String::from(
        "Dienstgriffe (ai.inference):\n  sitzung KENNING\n  sitzung KENNING ende\n  antrag KENNING TEXT...\n  consent KENNING ja MODELL\n  consent KENNING nein MODELL\n  consent KENNING widerruf MODELL\n  stand\n",
    )
}

fn kennung_fehlt() -> String {
    String::from("nein: die Kennung muss eine Zahl sein — die Hilfe nennt die Grammatik.\n")
}

fn tat_fehlt() -> String {
    String::from("nein: consent kennt ja, nein und widerruf — die Hilfe nennt die Grammatik.\n")
}
