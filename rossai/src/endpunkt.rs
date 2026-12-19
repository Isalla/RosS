//! Der OpenAI-kompatible Endpunkt (M4-8, §22): `POST
//! /v1/chat/completions` → chat.completion-JSON. Dies ist dieselbe
//! Tür wie der Broker-Port — derselbe Vertrag, zwei Türen: der
//! Endpunkt gibt die Nutzerzeile an [`Dienst`](crate::dienst::Dienst)
//! weiter und antwortet in OpenAI-Sitte.
//!
//! **Antwort = Daten, nie Befehl** (§22): die Bitte wird ausschließlich
//! als Text getragen — niemals als Griffsatz gelesen; was der Dienst
//! zurückgibt, landet als Daten im JSON und trifft auf keine Ross-
//! Grammatik. Ross wählt das Modell selbst (die Auswahl des Lagers),
//! der Klient nennt seins nur zur Ehre.
//!
//! Die Wortstämme des Dienstes („antwort: ", „consent noetig:",
//! „nein: Quota" …) sind der gepinnte Vertrag zwischen Tür und
//! Dienst — die Goldproben pinnen jede Übersetzung einzeln.

use alloc::format;
use alloc::vec::Vec;

use rossnet::http::{Anfrage, Methode};

use crate::dienst::Dienst;
use crate::dienst::Redner;
use crate::json::{self, Wert};

/// Der Pfad, den dieser Endpunkt bedient.
pub const PFAD: &str = "/v1/chat/completions";

/// Der Endpunkt: zaehlt seine Volllaeufe fuer die Antworten-Kennung.
#[derive(Debug, Default)]
pub struct Endpunkt {
    zaehler: u64,
}

impl Endpunkt {
    pub fn neu() -> Endpunkt {
        Endpunkt::default()
    }

    /// Eine gelesene Anfrage beantworten: (Status, Grundwort, JSON-Leib).
    /// `wer` ist die Kennung des Gegenübers, die der Kernel stempelt
    /// (Peer-Adresse, Verbindungsnummer — was er zählt).
    pub fn behandele(
        &mut self,
        dienst: &mut Dienst,
        rot: &mut dyn Redner,
        zeit: u64,
        wer: u64,
        anfrage: &Anfrage,
    ) -> (u16, &'static str, Vec<u8>) {
        if anfrage.methode != Methode::Post {
            return fehle(
                405,
                "Method Not Allowed",
                "method_not_allowed",
                "dieser Endpunkt nimmt nur POST.",
            );
        }
        if anfrage.pfad != PFAD {
            return fehle(
                404,
                "Not Found",
                "pfad_unbekannt",
                &format!("nur {PFAD} wird hier bedient."),
            );
        }
        let Ok(wert) = json::lese(&anfrage.koerper) else {
            return fehle(
                400,
                "Bad Request",
                "ungueltiges_json",
                "der Leib ist kein lesbares JSON.",
            );
        };
        let Some(buero) = wert.feld() else {
            return fehle(
                400,
                "Bad Request",
                "ungueltiges_json",
                "der Leib ist kein Objekt.",
            );
        };
        // Das Feld `model` darf da sein — sein Wert waehlt nichts.
        if let Some(m) = buero.get("model") {
            if m.text().is_none() {
                return fehle(
                    400,
                    "Bad Request",
                    "ungueltiges_json",
                    "das Feld model soll Text sein.",
                );
            }
        }
        let Some(glieder) = buero.get("messages").and_then(Wert::liste) else {
            return fehle(
                400,
                "Bad Request",
                "fehlt_messages",
                "das Objekt braucht eine Liste messages.",
            );
        };
        // Die letzte Nutzerzeile mit Text zählt; frühere Teile ruhen.
        let Some(bitte) = glieder.iter().rev().find_map(|g| {
            let feld = g.feld()?;
            if feld.get("role").and_then(Wert::text) != Some("user") {
                return None;
            }
            feld.get("content").and_then(Wert::text)
        }) else {
            return fehle(
                400,
                "Bad Request",
                "fehlt_nutzerzeile",
                "keine Nutzerzeile mit Text in messages.",
            );
        };
        // Groessenordnung vor dem Aufbau: eine Bitte ueber der Dienstkappe
        // wurde sonst erst als 1-MiB-String in den Dienstoff gebaut, ehe
        // der Dienst sie abgewiesen haette (Gate-Fund F5).
        if bitte.len() > crate::dienst::BITTE_KAPPE {
            return fehle(
                400,
                "Bad Request",
                "bitte_zu_lang",
                "die Bitte uebersteht die Zeichenkappe des Dienstes.",
            );
        }

        // Uebung durch die Dienstpforte — zwei Griffe: Sitzung sichern,
        // dann bitten. Der Dienst haelt Wort: was er sagt, wird Daten.
        let sitz = format!("sitzung {wer}");
        dienst.sprich(rot, zeit, sitz.as_bytes());
        let wort = dienst.sprich(rot, zeit, format!("antrag {wer} {bitte}").as_bytes());
        if let Some(rede) = wort.strip_prefix("antwort: ") {
            let rede = rede.trim_end_matches('\n');
            self.zaehler = self.zaehler.wrapping_add(1);
            let modell = dienst.modell().unwrap_or("ross");
            let token = dienst.letzte_token().unwrap_or(0);
            let leib = format!(
                "{{\"id\":\"chatcmpl-ross-{zaehler}\",\"object\":\"chat.completion\",\"created\":{created},\"model\":{modell},\"choices\":[{{\"index\":0,\"message\":{{\"role\":\"assistant\",\"content\":{content}}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"completion_tokens\":{token},\"total_tokens\":{token}}}}}",
                zaehler = self.zaehler,
                created = zeit / 1000,
                modell = json::text_escaped(modell),
                content = json::text_escaped(rede),
            )
            .into_bytes();
            return (200, "OK", leib);
        }
        // Die Absagen des Dienstes — jede auf ihren HTTP-Platz, das Wort
        // unverändert.
        let rein = wort.trim_end_matches('\n');
        if rein.starts_with("consent noetig:") {
            return fehle(403, "Forbidden", "consent_required", rein);
        }
        if rein.starts_with("nein: Quota erreicht") {
            return fehle(429, "Too Many Requests", "quota_exceeded", rein);
        }
        if rein.starts_with("nein: kein Modell gewaehlt") {
            return fehle(404, "Not Found", "model_not_selected", rein);
        }
        if rein.starts_with("nein: Consent fuer") {
            return fehle(403, "Forbidden", "consent_denied", rein);
        }
        if rein.starts_with("nein: der Redner meldete") {
            return fehle(500, "Internal Server Error", "redner_meldete", rein);
        }
        fehle(400, "Bad Request", "dienst_wort", rein)
    }
}

/// Eine JSON-Absage als Antwort: {"error":{"message":...,"type":...}}.
fn fehle(
    status: u16,
    grund: &'static str,
    typ: &str,
    nachricht: &str,
) -> (u16, &'static str, Vec<u8>) {
    let leib = format!(
        "{{\"error\":{{\"message\":{meldung},\"type\":{typ}}}}}",
        meldung = json::text_escaped(nachricht),
        typ = json::text_escaped(typ),
    )
    .into_bytes();
    (status, grund, leib)
}
