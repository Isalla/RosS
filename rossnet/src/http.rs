//! HTTP/1.1 als Leser und Schreiber (M4-8): die Drahtmechanik des
//! OpenAI-Endpunkts — reine Logik, kein Socket, kein Takt. Der Leser
//! frisst, was der TCP-Pfad stickweise bringt, und meldet ehrlich,
//! ob er noch wartet (`BrauchtMehr`), fertig ist (`Fertig`) oder der
//! Stoff widersprüchlich war (`Misslungen` — benannt, nie ein Panic).
//!
//! Ross ist hier Minimalist mit Kanten: nur `GET`/`POST`, Kopf und Leib
//! sind hart gekappt, `Transfer-Encoding` (Chunked) wird benannt
//! abgelehnt, und ein Leib ohne deklarierte Länge gilt als leer.
//! Ueber die deklarierte Laenge hinaus hinausgeschobene Bytes (Pipeline)
//! ignoriert der Leser — die Antwort traegt `Connection: close`.

use alloc::string::String;
use alloc::vec::Vec;
use core::str;

/// Der Kopf (Anfragezeile und Header) ueber dieser Laenge ist kein Kopf.
pub const KOPF_KAPPE: usize = 8 * 1024;
/// Ein Leib ueber dieser Laenge erreicht den Endpunkt nicht (1 MiB).
pub const KOERPER_KAPPE: usize = 1024 * 1024;
/// Nie mehr Kopfzeilen als dieses — Zaehl-DoS zu.
pub const KOPF_ZEILEN_KAPPE: usize = 64;

/// Die zwei Methoden, die Ross kennt.
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Methode {
    Get,
    Post,
}

/// Eine gelesene Anfrage: Methode, Pfad und Leib (Kopie, nie Leihgabe —
/// der Stoff darf ueber dem Antworten veraendert werden).
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Anfrage {
    pub methode: Methode,
    pub pfad: String,
    pub koerper: Vec<u8>,
}

/// Der Stand des Lesers.
#[derive(PartialEq, Eq, Debug)]
pub enum Schritt {
    /// Der Kopf ist noch nicht ganz (oder sein Leib noch nicht) — mehr
    /// Stoff fuehren, denselben Stand erneut fuettern.
    BrauchtMehr,
    /// Eine vollstaendige Anfrage; Bytes hinter dem Leib sind ignoriert.
    Fertig(Anfrage),
    /// Widerspruechlicher oder uebergrosser Stoff — das Wort sagt, was.
    Misslungen(String),
}

/// Einen Stromstueck-Stand lesen: immer die bisherigen Bytes fuettern,
/// der Leser entscheidet neu. Er prueft hart, bevor er gross kopiert.
pub fn lese(stoff: &[u8]) -> Schritt {
    let Some((kopf_ende, trenner)) = kopf_ende(stoff) else {
        // Noch kein Kopf-Ende — aber wachse nicht unbegrenzt mit.
        return if stoff.len() >= KOPF_KAPPE {
            kopf_zu_gross()
        } else {
            Schritt::BrauchtMehr
        };
    };
    if kopf_ende > KOPF_KAPPE {
        return kopf_zu_gross();
    }
    let kopf = &stoff[..kopf_ende];
    let (methode, pfad) = match anfragezeile(kopf) {
        Ok(v) => v,
        Err(w) => return Schritt::Misslungen(w),
    };
    let laenge = match kopfzeilen(kopf) {
        Ok(v) => v,
        Err(w) => return Schritt::Misslungen(w),
    };
    if laenge > KOERPER_KAPPE {
        return Schritt::Misslungen(String::from(
            "der Leib ueberschreitet die Kappe von 1048576 Bytes.",
        ));
    }
    let rest = &stoff[kopf_ende + trenner..];
    if rest.len() < laenge {
        return Schritt::BrauchtMehr;
    }
    Schritt::Fertig(Anfrage {
        methode,
        pfad,
        koerper: rest[..laenge].to_vec(),
    })
}

/// Eine Antwort schreiben: Status, Typ, Leib — immer `Connection: close`,
/// denn der Endpunkt traegt keine dauernde Verbindung.
pub fn antwort(status: u16, grund: &str, typ: &str, koerper: &[u8]) -> Vec<u8> {
    let mut feld = alloc::format!(
        "HTTP/1.1 {status} {grund}\r\nContent-Type: {typ}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        koerper.len()
    )
    .into_bytes();
    feld.extend_from_slice(koerper);
    feld
}

// ------------------------------------------------------------------ Klägerseite
//
// Die M6-4-Kehrseite: Ross bittet (die Cloud) und liest Antworten. Auch
// hier gilt Ross' Art: nur GET/POST, harte Kappen, `Transfer-Encoding`
// wird benannt abgelehnt, und ein Leib ohne deklarierte Länge gilt als
// leer — wer mehr will, muss Content-Length sagen (der eigene Server
// tut es immer).

/// Eine gelesene Antwort: Status, Grundtext und Leib (Kopie, nie
/// Leihgabe — der Strom darf unter ihr weiterwachsen).
#[derive(PartialEq, Eq, Debug, Clone)]
pub struct Antwort {
    pub status: u16,
    pub grund: String,
    pub koerper: Vec<u8>,
}

/// Der Stand des Antwort-Lesers.
#[derive(PartialEq, Eq, Debug)]
pub enum Antwortschritt {
    /// Der Kopf ist noch nicht ganz (oder sein Leib noch nicht).
    BrauchtMehr,
    /// Eine vollständige Antwort; Bytes hinter dem Leib sind ignoriert.
    Fertig(Antwort),
    /// Widersprüchlicher oder übergrosser Stoff — das Wort sagt, was.
    Misslungen(String),
}

/// Eine Anfrage bauen: Methode, Host-Kennung, Pfad. Immer
/// `Connection: close` — Ross haelt keine dauernde Verbindung.
pub fn anfrage(methode: Methode, host: &str, pfad: &str) -> Vec<u8> {
    let m = match methode {
        Methode::Get => "GET",
        Methode::Post => "POST",
    };
    alloc::format!(
        "{m} {pfad} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: ross\r\nConnection: close\r\n\r\n"
    )
    .into_bytes()
}

/// Einen Antwortstrom lesen: immer die bisherigen Bytes fuettern, der
/// Leser entscheidet neu. Er prueft hart, bevor er gross kopiert.
pub fn lese_antwort(stoff: &[u8]) -> Antwortschritt {
    let Some((kopf_ende, trenner)) = kopf_ende(stoff) else {
        return if stoff.len() >= KOPF_KAPPE {
            kopf_zu_gross_antwort()
        } else {
            Antwortschritt::BrauchtMehr
        };
    };
    if kopf_ende > KOPF_KAPPE {
        return kopf_zu_gross_antwort();
    }
    let kopf = &stoff[..kopf_ende];
    let (status, grund) = match statuszeile(kopf) {
        Ok(v) => v,
        Err(w) => return Antwortschritt::Misslungen(w),
    };
    let laenge = match kopfzeilen(kopf) {
        Ok(v) => v,
        Err(w) => return Antwortschritt::Misslungen(w),
    };
    if laenge > KOERPER_KAPPE {
        return Antwortschritt::Misslungen(String::from(
            "der Leib ueberschreitet die Kappe von 1048576 Bytes.",
        ));
    }
    let rest = &stoff[kopf_ende + trenner..];
    if rest.len() < laenge {
        return Antwortschritt::BrauchtMehr;
    }
    Antwortschritt::Fertig(Antwort {
        status,
        grund,
        koerper: rest[..laenge].to_vec(),
    })
}

/// Die Kopf-Ende finden: CRLFCRLF oder LFLF (Milde dem Leser, Haerte dem
/// Inhalt). Liefert (Abstand, Trennerlaenge).
fn kopf_ende(stoff: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i + 1 < stoff.len() {
        if i + 3 < stoff.len()
            && stoff[i] == b'\r'
            && stoff[i + 1] == b'\n'
            && stoff[i + 2] == b'\r'
            && stoff[i + 3] == b'\n'
        {
            return Some((i, 4));
        }
        if stoff[i] == b'\n' && stoff[i + 1] == b'\n' {
            return Some((i, 2));
        }
        i += 1;
    }
    None
}

fn kopf_zu_gross() -> Schritt {
    Schritt::Misslungen(alloc::format!(
        "der Kopf ueberschreitet die Kappe von {KOPF_KAPPE} Bytes."
    ))
}

fn kopf_zu_gross_antwort() -> Antwortschritt {
    Antwortschritt::Misslungen(alloc::format!(
        "der Kopf ueberschreitet die Kappe von {KOPF_KAPPE} Bytes."
    ))
}

/// Statuszeile lesen: `HTTP/1.x STATUS GRUND` (der Grund darf Leerlauf
/// tragen — er wird als Rest der Zeile genommen, nie zerteilt).
fn statuszeile(kopf: &[u8]) -> Result<(u16, String), String> {
    let erste = kopf
        .split(|b| *b == b'\n')
        .next()
        .and_then(|z| str::from_utf8(streiche_cr(z)).ok())
        .ok_or_else(|| String::from("die Statuszeile ist kein lesbarer Text."))?;
    let felder: Vec<&str> = erste.splitn(3, ' ').collect();
    if felder.len() < 2 || !felder[0].starts_with("HTTP/1.") {
        return Err(String::from(
            "die Statuszeile braucht Version und Status (HTTP/1.x).",
        ));
    }
    let status = felder[1]
        .parse::<u16>()
        .map_err(|_| String::from("der Status ist keine Zahl."))?;
    if !(100..=999).contains(&status) {
        return Err(alloc::format!(
            "der Status {status} ist ausserhalb 100..999."
        ));
    }
    Ok((
        status,
        felder.get(2).map(|g| String::from(*g)).unwrap_or_default(),
    ))
}

/// Ein Zeilenende ohne Pflicht: das optionale CR vor dem LF streichen.
fn streiche_cr(z: &[u8]) -> &[u8] {
    if z.last() == Some(&b'\r') {
        &z[..z.len() - 1]
    } else {
        z
    }
}

/// Anfragezeile lesen: `METHODE PFAD VERSION`.
fn anfragezeile(kopf: &[u8]) -> Result<(Methode, String), String> {
    let erste = kopf
        .split(|b| *b == b'\n')
        .next()
        .and_then(|z| str::from_utf8(streiche_cr(z)).ok())
        .ok_or_else(|| String::from("der Kopf ist kein lesbarer Text."))?;
    let felder: Vec<&str> = erste.split(' ').filter(|f| !f.is_empty()).collect();
    if felder.len() != 3 {
        return Err(String::from(
            "die Anfragezeile braucht Methode, Pfad und Version.",
        ));
    }
    let methode = match felder[0] {
        "GET" => Methode::Get,
        "POST" => Methode::Post,
        andere => {
            return Err(alloc::format!(
                "die Methode {andere} ist Ross unbekannt — nur GET und POST."
            ))
        }
    };
    if !felder[2].starts_with("HTTP/1.") {
        return Err(alloc::format!(
            "die Version {} ist Ross fremd — nur HTTP/1.x.",
            felder[2]
        ));
    }
    let pfad = felder[1];
    let sauber = pfad.starts_with('/')
        && pfad
            .bytes()
            .all(|b| !b.is_ascii_whitespace() && !b.is_ascii_control() && b != 0x7f);
    if !sauber {
        return Err(String::from("der Pfad ist sauber nicht zu lesen."));
    }
    Ok((methode, String::from(pfad)))
}

/// Header lesen: nur `Content-Length` (wiederholbar, wenn einmautig)
/// und die Absage an `Transfer-Encoding`. Gibt die Leiblaenge zurueck
/// (ohne Deklaration: Null).
fn kopfzeilen(kopf: &[u8]) -> Result<usize, String> {
    let zeilen = kopf.split(|b| *b == b'\n');
    let mut laenge: Option<usize> = None;
    let mut gez = 0usize;
    for (n, roh) in zeilen.enumerate() {
        let roh = streiche_cr(roh);
        if n == 0 {
            continue; // die Anfragezeile las den anderen.
        }
        if roh.is_empty() {
            return Err(String::from(
                "eine leere Kopfzeile gehoert nicht in den Kopf.",
            ));
        }
        gez += 1;
        if gez > KOPF_ZEILEN_KAPPE {
            return Err(alloc::format!(
                "der Kopf traegt mehr als {KOPF_ZEILEN_KAPPE} Zeilen."
            ));
        }
        let Some((name, wert)) = str::from_utf8(roh).ok().and_then(|z| z.split_once(':')) else {
            return Err(String::from(
                "eine Kopfzeile spaltet sich nicht an einem Doppelpunkt.",
            ));
        };
        // Kein Leerlauf um den Doppelpunkt: RFC 9110 verbietet ihn dort,
        // und ein Nachschlagen mit trim() machte aus `Content-Length : 5`
        // eine Leiblaenge, die ein strenges Frontend nicht saehe — die
        // Schleichpfad-Klasse (Gate-Fund F6). Lieber hart ablehnen.
        if name.is_empty() || name.trim() != name {
            return Err(String::from("ein Headername traegt Leerlauf — so nicht."));
        }
        let name = ascii_klein(name);
        let wert = wert.trim();
        if name == "transfer-encoding" {
            return Err(String::from(
                "Transportkodierung (Chunked) unterstuetzt Ross nicht — Content-Length bitte.",
            ));
        }
        if name == "content-length" {
            let n = wert
                .parse::<usize>()
                .map_err(|_| String::from("die Laenge ist keine Zahl."))?;
            if let Some(alt) = laenge {
                if alt != n {
                    return Err(String::from("zwei Content-Length sagen zwei Dinge."));
                }
            }
            laenge = Some(n);
        }
    }
    Ok(laenge.unwrap_or(0))
}

fn ascii_klein(t: &str) -> String {
    t.bytes().map(|b| b.to_ascii_lowercase() as char).collect()
}
