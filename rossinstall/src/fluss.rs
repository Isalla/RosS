//! Der geführte Flow der Ersteinrichtung (M3-7b, §10).
//!
//! Fünf Schritte in fester Reihenfolge — **Disk → Admin → weitere
//! Nutzer → Zeit/Land → Ziel** — als reiner Zustandsautomat ohne
//! Geraeute: Der Kernel (oder ein Test) fuettert Antworten ein und
//! bekommt den naechsten Schritt zurueck. Warum fest: §10 verlangt
//! gefuehrt, nicht formlos; eine Antwort auf dem falschen Schritt ist
//! ein Fehlerfall, keine Neuinterpretation.
//!
//! Passwoerter leben nur im `Fluss`, bis `ausfuehren` sie in gehaerteter
//! Form ins Kontentop schreibt — danach sind die Klartextfelder geloescht.
//! Die Anschlagetafel (M3-7c) prueft spaeter gegen das Kontentop auf der
//! Scheibe, nie gegen diesen Speicher.

use alloc::string::String;
use alloc::vec::Vec;
use rossblk::{BlockDevice, Guid};
use rossmod::identity::Role;
use rossshell::sitzung::Ziel;

use crate::kdf;
use crate::nutzer::{Kontentop, NutzerFehler, KONTO_LBA_ABSTAND};
use crate::sha256::Sha256;
use crate::{installiere, Bericht, Fehler, ROSS_MINDEST_LBAS, STATE_ANFANG};

/// Der aktuelle Schritt des Flows — die Oberflaeche zeigt, was hier steht.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Schritt {
    /// Der Flow beginnt immer bei der Scheibe.
    #[default]
    Scheibe,
    Admin,
    Weitere,
    ZeitLand,
    Ziel,
    Fertig,
}

/// Eine angebotene Scheibe: Groesse und ob sie nach Betrieb aussieht
/// (GPT/Magiken prueft der Vorsteller, nicht der Flow).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheibeInfo {
    pub lbas: u64,
    pub betrieb: bool,
    pub name: String,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum FlussFehler {
    /// Antwort auf dem falschen Schritt — mit dem Schritt, der offen steht.
    FalscherSchritt(Schritt),
    /// Noch kein Scheibenangebot bekommen.
    KeinAngebot,
    /// Zu klein fuer das Ross-Layout.
    ScheibeUngeeignet,
    /// Traegt Betrieb — ohne ausdrueckliche Bestaetigung wird nicht gewaehlt.
    ScheibeUnfrei,
    /// Laenge 8..=64, ungleich dem Namen, und die Wiederholung traf nicht.
    KennwortSchwach,
    /// Name erfuellt die Kontop-Regeln nicht (weitergegeben).
    NameUngueltig,
    /// Derselbe Name ein zweites Mal — auch im Flow, nicht erst im Top.
    NameDoppelt,
    /// Zeitzone leer, zu lang, oder Zeichen ausserhalb `A-Za-z0-9/_+-`.
    ZeitzoneUngueltig,
    /// Land ist keine zweibuchstabige ISO-Kennung (gross).
    LandUngueltig,
}

/// Was `ausfuehren` meldet: die Zahlen der Installation und die
/// Entscheidungen, die der Kernel in Konfiguration und Bootpfad schreibt.
#[derive(Clone, Debug, PartialEq)]
pub struct Ausfuehrung {
    pub bericht: Bericht,
    pub kontos: usize,
    pub scheibe: usize,
    pub zeitzone: String,
    pub land: String,
    pub ziel: Ziel,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AusfuehrFehler {
    /// Der Flow ist noch nicht beim Ziel angekommen.
    NichtFertig(Schritt),
    /// Die Installation selbst (Layout/Bild/Scheibe).
    Installation(Fehler),
    /// Kontentop gebaut oder geschrieben — benannter Nutzerfehler.
    Nutzer(NutzerFehler),
    /// Ein Flow fuehrt genau einmal aus — auch ein fehlgeschlagener
    /// Ausfuehrungsversuch verbraucht ihn, damit niemand blind auf einer
    /// halb beschriebenen Scheibe weiterinstalliert.
    Ausgefuehrt,
}

/// Der geführte Flow.
///
/// Bewusst **nicht** `Clone` und mit eigenem `Debug`: der Flow hält
/// Klartext-Passwörter, bis `ausfuehren` sie härtet. Ein Klon oder ein
/// unbeachtetes `{:?}` in einem Protokoll wäre ein Leck. Beim Fallenlassen
/// werden die Klartexte überschrieben (`Drop`).
#[derive(Default)]
pub struct Fluss {
    schritt: Schritt,
    angebot: Vec<ScheibeInfo>,
    scheibe: Option<usize>,
    admin: Option<(String, String)>,
    weitere: Vec<(String, Role, String)>,
    zeitzone: String,
    land: String,
    ziel: Option<Ziel>,
    ausgefuehrt: bool,
}

impl core::fmt::Debug for Fluss {
    /// Gibt Struktur, nie Klartext: Passwoerter erscheinen nur als Punktzahl.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Fluss")
            .field("schritt", &self.schritt)
            .field("angebot", &self.angebot)
            .field("scheibe", &self.scheibe)
            .field("admin", &self.admin.as_ref().map(|(n, p)| (n, p.len())))
            .field(
                "weitere",
                &self
                    .weitere
                    .iter()
                    .map(|(n, r, p)| (n, r, p.len()))
                    .collect::<Vec<_>>(),
            )
            .field("zeitzone", &self.zeitzone)
            .field("land", &self.land)
            .field("ziel", &self.ziel)
            .field("ausgefuehrt", &self.ausgefuehrt)
            .finish()
    }
}

impl Drop for Fluss {
    /// Die Klartextfelder werden beim Fallenlassen mit Nullen ueberdeckt.
    /// Das ist keine Garantie gegen jeden Speicherschnaeppschuh — aber es
    /// ist deutlich mehr, als die Bytes einfach stehen zu lassen.
    fn drop(&mut self) {
        for (_, pw) in self.admin.iter_mut() {
            loesche_klartext(pw);
        }
        for (_, _, pw) in self.weitere.iter_mut() {
            loesche_klartext(pw);
        }
    }
}

fn loesche_klartext(s: &mut String) {
    // SAFETY: as_mut_vec schreibt nur ueber bereits reservierte Bytes des
    // String-Puffers und fuellt sie mit Nullen — UTF-8 bleibt guiltig.
    unsafe { s.as_mut_vec() }.fill(0);
    s.clear();
}

impl Fluss {
    pub fn neu() -> Fluss {
        Fluss::default()
    }

    pub fn schritt(&self) -> Schritt {
        self.schritt
    }

    pub fn ist_fertig(&self) -> bool {
        self.schritt == Schritt::Fertig
    }

    pub fn angebot(&self) -> &[ScheibeInfo] {
        &self.angebot
    }

    fn nur(&self, wanted: Schritt) -> Result<(), FlussFehler> {
        if self.schritt == wanted {
            Ok(())
        } else {
            Err(FlussFehler::FalscherSchritt(self.schritt))
        }
    }

    /// Das Angebot an den Flow — nur im Scheibenschritt gueltig.
    pub fn biete_scheiben(&mut self, angebot: Vec<ScheibeInfo>) -> Result<(), FlussFehler> {
        self.nur(Schritt::Scheibe)?;
        self.angebot = angebot;
        Ok(())
    }

    /// Scheibe waehlen. Traegt sie Betrieb, verlangt der Flow die
    /// ausdrueckliche Bestaetigung (das Ueberschreiben fremder Daten ist
    /// nie ein Nebenprodukt der Vorauswahl).
    pub fn waehle_scheibe(&mut self, index: usize, bestaetigung: bool) -> Result<(), FlussFehler> {
        self.nur(Schritt::Scheibe)?;
        let info = self.angebot.get(index).ok_or(FlussFehler::KeinAngebot)?;
        if info.lbas < ROSS_MINDEST_LBAS {
            return Err(FlussFehler::ScheibeUngeeignet);
        }
        if info.betrieb && !bestaetigung {
            return Err(FlussFehler::ScheibeUnfrei);
        }
        self.scheibe = Some(index);
        self.schritt = Schritt::Admin;
        Ok(())
    }

    /// Erster Mensch: Name + Passwort zweimal. Die Wiederholung ist
    /// Pflicht, weil es auf dieser Scheibe keinen Rueckfragekanal gibt.
    pub fn setze_admin(&mut self, name: &str, pw: &str, pw_wdh: &str) -> Result<(), FlussFehler> {
        self.nur(Schritt::Admin)?;
        kennwort_pruefen(name, pw)?;
        if pw != pw_wdh {
            return Err(FlussFehler::KennwortSchwach);
        }
        name_pruefen(name)?;
        self.admin = Some((String::from(name), String::from(pw)));
        self.schritt = Schritt::Weitere;
        Ok(())
    }

    /// Ein weiterer Nutzer (gleiche Regeln, Rolle nach Wahl).
    pub fn weiterer_nutzer(
        &mut self,
        name: &str,
        rolle: Role,
        pw: &str,
    ) -> Result<(), FlussFehler> {
        self.nur(Schritt::Weitere)?;
        kennwort_pruefen(name, pw)?;
        name_pruefen(name)?;
        if self.hat_namen(name) {
            return Err(FlussFehler::NameDoppelt);
        }
        self.weitere
            .push((String::from(name), rolle, String::from(pw)));
        Ok(())
    }

    fn hat_namen(&self, name: &str) -> bool {
        self.admin.as_ref().is_some_and(|(n, _)| n == name)
            || self.weitere.iter().any(|(n, _, _)| n == name)
    }

    /// Kein weiterer Nutzer — oder die Liste ist voll.
    pub fn weitere_fertig(&mut self) -> Result<(), FlussFehler> {
        self.nur(Schritt::Weitere)?;
        self.schritt = Schritt::ZeitLand;
        Ok(())
    }

    pub fn setze_zeitland(&mut self, zeitzone: &str, land: &str) -> Result<(), FlussFehler> {
        self.nur(Schritt::ZeitLand)?;
        if zeitzone.is_empty() || zeitzone.len() > 64 || !zeitzone.bytes().all(zone_zeichen) {
            return Err(FlussFehler::ZeitzoneUngueltig);
        }
        let lb = land.as_bytes();
        if lb.len() != 2 || !lb.iter().all(u8::is_ascii_uppercase) {
            return Err(FlussFehler::LandUngueltig);
        }
        self.zeitzone = String::from(zeitzone);
        self.land = String::from(land);
        self.schritt = Schritt::Ziel;
        Ok(())
    }

    /// Desktop (Standard) oder Headless (§18) — der Boot nimmt es an.
    pub fn setze_ziel(&mut self, ziel: Ziel) -> Result<(), FlussFehler> {
        self.nur(Schritt::Ziel)?;
        self.ziel = Some(ziel);
        self.schritt = Schritt::Fertig;
        Ok(())
    }

    /// Alles ausfuellen, das Layout auf die gewaehlte Scheibe schreiben
    /// und die Konten aufs Kontentop haerten. Die Klartexte sind danach
    /// weg — bei Erfolg wie bei Misserfolg. Ein Flow fuehrt genau einmal
    /// aus; wer nach einem Fehler weiterwill, muss neu fragen.
    pub fn ausfuehren(
        &mut self,
        dev: &mut dyn BlockDevice,
        scheiben_guid: Guid,
        system: &[u8],
        depot: Option<&[u8]>,
        salzquelle: &[u8],
    ) -> Result<Ausfuehrung, AusfuehrFehler> {
        if self.ausgefuehrt {
            return Err(AusfuehrFehler::Ausgefuehrt);
        }
        if self.schritt != Schritt::Fertig {
            return Err(AusfuehrFehler::NichtFertig(self.schritt));
        }
        // Ab hier gilt der Flow als verbraucht: die erste Scheibe ist
        // geschrieben oder die Scheibe hat widerlegt — beides laesst sich
        // nicht ungeschehen melden, also blindes Wiederholen ist verboten.
        self.ausgefuehrt = true;
        let ergebnis = self.schreiben(dev, scheiben_guid, system, depot, salzquelle);
        // Klartexte weg — der Flow ist kein Passwortschrank, auch nicht
        // auf dem Fehlerpfad: ein erneuter Versuch gehoert neu erfragt.
        self.admin = None;
        self.weitere.clear();
        ergebnis
    }

    fn schreiben(
        &self,
        dev: &mut dyn BlockDevice,
        scheiben_guid: Guid,
        system: &[u8],
        depot: Option<&[u8]>,
        salzquelle: &[u8],
    ) -> Result<Ausfuehrung, AusfuehrFehler> {
        let bericht =
            installiere(dev, scheiben_guid, system, depot).map_err(AusfuehrFehler::Installation)?;
        let scheibe = self.scheibe.unwrap_or(usize::MAX);

        let mut top = Kontentop::leer();
        let mut zahl = 0usize;
        if let Some((name, pw)) = &self.admin {
            top.fuege_hinzu(
                name,
                Role::Admin,
                &salz(salzquelle, zahl, 0, name),
                pw.as_bytes(),
                kdf::RUNDEN_DEFAULT,
            )
            .map_err(AusfuehrFehler::Nutzer)?;
            zahl += 1;
        }
        for (name, rolle, pw) in &self.weitere {
            top.fuege_hinzu(
                name,
                *rolle,
                &salz(salzquelle, zahl, 1, name),
                pw.as_bytes(),
                kdf::RUNDEN_DEFAULT,
            )
            .map_err(AusfuehrFehler::Nutzer)?;
            zahl += 1;
        }
        top.schreibe(dev, STATE_ANFANG + KONTO_LBA_ABSTAND)
            .map_err(AusfuehrFehler::Nutzer)?;

        Ok(Ausfuehrung {
            bericht,
            kontos: zahl,
            scheibe,
            zeitzone: self.zeitzone.clone(),
            land: self.land.clone(),
            ziel: self.ziel.unwrap_or(Ziel::Desktop),
        })
    }
}

fn name_pruefen(name: &str) -> Result<(), FlussFehler> {
    let b = name.as_bytes();
    if b.is_empty() || b.len() > crate::nutzer::NAME_B || !b.iter().all(|c| zeichen_ok(*c)) {
        return Err(FlussFehler::NameUngueltig);
    }
    Ok(())
}

fn zeichen_ok(c: u8) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-'
}

fn kennwort_pruefen(name: &str, pw: &str) -> Result<(), FlussFehler> {
    // Der Name ist kein Geheimnis — in beide Richtungen darf er nicht
    // das ganze Passwort ausmachen oder darin stehen.
    if !(8..=64).contains(&pw.len()) || pw == name || name.contains(pw) || pw.contains(name) {
        return Err(FlussFehler::KennwortSchwach);
    }
    Ok(())
}

fn zone_zeichen(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'/' | b'_' | b'+' | b'-')
}

/// Salz je Konto: aus der Salzquelle (Boot-Zeit, EFI-Zeitstempel — die
/// echte Quelle wachst mit dem CSPRNG), Index, Rolle und Name gemischt.
/// Deterministisch nachpruefbar, pro Konto verschieden.
fn salz(quelle: &[u8], index: usize, rolle: u8, name: &str) -> [u8; 16] {
    let mut s = Sha256::neu();
    s.schiebe(quelle);
    s.schiebe(&(index as u64).to_le_bytes());
    s.schiebe(&[rolle]);
    s.schiebe(name.as_bytes());
    let d = s.daumen();
    let mut out = [0u8; 16];
    out.copy_from_slice(&d[..16]);
    out
}
