//! Goldproben des Ports `ai.inference` (M4-7): die Broker-Regeln als
//! Proben — Antrag durch den echten Broker, Sitte (Sitzung, Grammatik),
//! Consent-Kette mit Widerruf, Quota-Stopp und der Kein-Modell-Weg, der
//! höflich verweigert. Der Redner ist eine Stimme aus dem Test: er zählt
//! Anrufe (der Dienst darf ohne Erlaubnis nie anrufen) und meldet seine
//! Token zur Quota.

use rossai::dienst::{Dienst, RedeFehler, Redner, DIENST};
use rosslib::Class;
use rossmod::ipc::{Broker, IpcError};
use rossmod::policy::AllowList;

// --------------------------------------------------------------- Der Redner

/// Stand-in-Redner: jede Bitte wird_echot, ein Zeichen ein Token; er
/// führt Buch, wie oft der Dienst ihn rief und welche Randen er nannte.
#[derive(Default)]
struct Echo {
    anrufe: usize,
    letzte_randen: usize,
}

impl Redner for Echo {
    fn rede(
        &mut self,
        wer: u64,
        bitte: &str,
        randen: usize,
    ) -> Result<(String, usize), RedeFehler> {
        self.anrufe += 1;
        let token = bitte.chars().count();
        // Ehrenwort: hochstens so viele Token wie die Randen lassen.
        let token = core::cmp::min(token, randen.max(1));
        self.letzte_randen = randen;
        Ok((format!("echo[{wer}]: {bitte}"), token))
    }
}

/// Ein Redner, der immer ablehnt — sein Wort muss unveraendert ankommen.
struct Verweigerer;

impl Redner for Verweigerer {
    fn rede(
        &mut self,
        _wer: u64,
        _bitte: &str,
        _randen: usize,
    ) -> Result<(String, usize), RedeFehler> {
        Err(RedeFehler(String::from("Der Schlauch ist voll")))
    }
}

fn sprech(dienst: &mut Dienst, rot: &mut dyn Redner, zeit: u64, zeile: &str) -> String {
    dienst.sprich(rot, zeit, zeile.as_bytes())
}

/// Dienst im genehmen Stand: Modell `mini` gewaehlt, Consent frei,
/// Sitzung fuer Kennung `1` offen — alles, was vor der Rede fehlt, ist
/// dann geuebt, wenn ein Test es nicht selbst prueft.
fn genehm(dienst: &mut Dienst, rot: &mut dyn Redner, kappe: u64, zeit: u64) {
    *dienst = Dienst::neu(kappe);
    dienst.modell_setzen("mini");
    let ant = sprech(dienst, rot, zeit, "consent 1 ja mini");
    assert!(ant.starts_with("consent frei:"), "{ant}");
    let ant = sprech(dienst, rot, zeit, "sitzung 1");
    assert!(ant.starts_with("sitzung offen:"), "{ant}");
}

// ------------------------------------------------------- Antrag durch den Broker

/// Der Weg, den der Kernel geht: Modul bietet `ai.inference` an, ein Dock
/// mit `ai`-Erlaubnis sendet Bytes in die Warteschlange, der Dienst
/// entleert sie — und die Antworten laufen ueber einen echten Antwort-Port
/// zurueck. Wort fuer Wort gepinnt.
#[test]
fn antrag_durch_den_echten_broker() {
    let mut broker = Broker::new();
    let ki = broker.register(b"ki", Class::System);
    let port = broker
        .offer(ki, DIENST.as_bytes())
        .expect("ai.inference anbieten");
    let bitt = broker.register(b"shell", Class::Standard);
    let erlaubnis = AllowList::new().allow(Class::Standard, &["ai"]);
    let sitz = broker
        .dock(bitt, DIENST.as_bytes(), &erlaubnis)
        .expect("Dock mit ai-Erlaubnis");
    assert_eq!(sitz, port, "ein Name, ein Port");

    broker
        .send(sitz, format!("sitzung {bitt}").as_bytes())
        .unwrap();
    broker
        .send(sitz, format!("antrag {bitt} hallo welt").as_bytes())
        .unwrap();

    let mut dienst = Dienst::neu(300);
    dienst.modell_setzen("mini");
    let ant = dienst.sprich(
        &mut Echo::default(),
        1_000,
        format!("consent {bitt} ja mini").as_bytes(),
    );
    assert!(ant.starts_with("consent frei:"), "{ant}");

    let mut antworten = Vec::new();
    let mut rot = Echo::default();
    while let Ok(stoff) = broker.recv(port) {
        antworten.push(dienst.sprich(&mut rot, 1_000, &stoff));
    }
    assert_eq!(antworten.len(), 2);
    assert_eq!(
        antworten[0],
        format!("sitzung offen: {bitt} — bis Takt 601000.\n")
    );
    assert_eq!(antworten[1], format!("antwort: echo[{bitt}]: hallo welt\n"));

    // Rueckweg durch eine echte Warteschlange: der Kunde bietet seinen
    // Antwort-Port an, der Dienst legt die Zeilen hinein.
    let rueck = broker.offer(bitt, b"ki.antwort").expect("Antwort-Port");
    for a in &antworten {
        broker.send(rueck, a.as_bytes()).unwrap();
    }
    assert_eq!(broker.recv(rueck).unwrap(), antworten[0].as_bytes());
    assert_eq!(broker.recv(rueck).unwrap(), antworten[1].as_bytes());
}

/// §22 „Andocken ≠ Hochprivilegierung": ohne die `ai`-Capability im
/// Allowlist des Docks kommt kein Byte durch — und der Broker schreibt
/// den Grund in sein Protokoll (`last_denials`).
#[test]
fn ohne_sitte_wird_der_dock_verweigert() {
    let mut broker = Broker::new();
    let ki = broker.register(b"ki", Class::System);
    broker.offer(ki, DIENST.as_bytes()).unwrap();
    let bitt = broker.register(b"spiel", Class::Optional);
    let ohne_ai = AllowList::new().allow(Class::Optional, &["display", "audio"]);
    assert_eq!(
        broker.dock(bitt, DIENST.as_bytes(), &ohne_ai),
        Err(IpcError::Denied)
    );
    assert!(
        broker.last_denials.iter().any(|d| d == b"ai"),
        "die Verweigerung steht im Broker-Protokoll: {:?}",
        broker.last_denials
    );
    // Mit Erlaubnis geht derselbe Dock.
    let mit_ai = AllowList::new().allow(Class::Optional, &["ai"]);
    assert!(broker.dock(bitt, DIENST.as_bytes(), &mit_ai).is_ok());
}

// ------------------------------------------------------------------- Sitte

/// Ohne offene Sitzung ruft der Redner nie; die Frist ist hart.
#[test]
fn sitzung_pflicht_und_frist() {
    let mut rot = Echo::default();
    let mut dienst = Dienst::neu(300);
    dienst.modell_setzen("mini");
    sprech(&mut dienst, &mut rot, 0, "consent 1 ja mini");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo"),
        "nein: keine offene Sitzung — erst `sitzung 1`, dann der Antrag.\n"
    );
    assert_eq!(rot.anrufe, 0, "ohne Sitzung ruft der Dienst nie");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "sitzung 1"),
        "sitzung offen: 1 — bis Takt 600000.\n"
    );
    assert!(dienst.sitzung_offen(1, 599_999));
    assert!(
        !dienst.sitzung_offen(1, 600_000),
        "die Frist gilt bis, nicht ab"
    );
    assert_eq!(
        sprech(&mut dienst, &mut rot, 600_000, "antrag 1 hallo"),
        "nein: keine offene Sitzung — erst `sitzung 1`, dann der Antrag.\n"
    );
    // Und sie laesst sich willentlich schliessen.
    sprech(&mut dienst, &mut rot, 700_000, "sitzung 1");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 700_000, "sitzung 1 ende"),
        "sitzung geschlossen: 1.\n"
    );
    assert_eq!(
        sprech(&mut dienst, &mut rot, 700_000, "sitzung 1 ende"),
        "nein: keine offene Sitzung fuer 1.\n"
    );
}

/// Unbekanntes, Leeres und Unlesbares antwortet — nie Panik, nie Schweigen.
#[test]
fn grammatik_ist_immer_sichtbar() {
    let mut rot = Echo::default();
    let mut dienst = Dienst::neu(300);
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "schnickschnack"),
        "nein: das ist kein Dienstoff — die Hilfe nennt die Grammatik.\n"
    );
    assert!(dienst.sprich(&mut rot, 0, b"").starts_with("Dienstgriffe"));
    assert!(dienst
        .sprich(&mut rot, 0, b"hilfe")
        .contains("antrag KENNING TEXT"));
    assert!(dienst
        .sprich(&mut rot, 0, b"hilfe")
        .contains("consent KENNING widerruf MODELL"));
    // Kein lesbarer Text — benannt, nicht verschluckt.
    assert_eq!(
        dienst.sprich(&mut rot, 0, &[0xff, 0xfe, 0x00]),
        "nein: der Dienstoff ist kein lesbarer Text — die Hilfe nennt die Grammatik.\n"
    );
    // Kennung keine Zahl.
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag abc hallo"),
        "nein: die Kennung muss eine Zahl sein — die Hilfe nennt die Grammatik.\n"
    );
    // Bitte ueber der Laenge — der Redner ruft nie.
    sprech(&mut dienst, &mut rot, 0, "sitzung 1");
    dienst.modell_setzen("mini");
    sprech(&mut dienst, &mut rot, 0, "consent 1 ja mini");
    let lang = format!("antrag 1 {}", "x".repeat(4097));
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, &lang),
        "nein: die Bitte uebersteht 4096 Zeichen — die naechste bleibt knapper.\n"
    );
    assert_eq!(rot.anrufe, 0);
    // Modellname ueber der Btrfs-Laelnge — benannt, nicht halb getraegt.
    assert_eq!(
        sprech(
            &mut dienst,
            &mut rot,
            0,
            &format!("consent 1 ja {}", "m".repeat(256))
        ),
        "nein: der Modellname braucht 1..255 Zeichen.\n"
    );
}

// ------------------------------------------------------------------ Consent

/// Erststart-Consent (§20): die erste Bitte fragt, der Redner ruft nicht;
/// erst das Ja laesst ihn sprechen.
#[test]
fn erstantrag_fragt_den_consent() {
    let mut rot = Echo::default();
    let mut dienst = Dienst::neu(300);
    dienst.modell_setzen("mini");
    sprech(&mut dienst, &mut rot, 0, "sitzung 1");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo"),
        "consent noetig: Ross traegt mini — nur lokal, keine Netze, kein Versand. \
         Antworte mit `consent 1 ja mini` oder `consent 1 nein mini`.\n"
    );
    assert_eq!(rot.anrufe, 0, "ohne Consent ruft der Dienst den Redner nie");
    assert_eq!(dienst.freigabe("mini"), None, "die Frage steht noch offen");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "consent 1 ja mini"),
        "consent frei: mini — freigegeben durch 1.\n"
    );
    assert_eq!(dienst.freigabe("mini"), Some(true));
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo"),
        "antwort: echo[1]: hallo\n"
    );
}

/// Widerruf: die Frage steht wieder offen — Redner still, bis neu gefragt.
#[test]
fn widerruf_oeffnet_die_frage_wieder() {
    let mut rot = Echo::default();
    let mut dienst = Dienst::neu(300);
    genehm(&mut dienst, &mut rot, 300, 0);
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag 1 hi"),
        "antwort: echo[1]: hi\n"
    );
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "consent 1 widerruf mini"),
        "consent widerrufen: mini — die Frage steht wieder offen.\n"
    );
    assert_eq!(dienst.freigabe("mini"), None);
    let vorher = rot.anrufe;
    assert!(sprech(&mut dienst, &mut rot, 0, "antrag 1 hi").starts_with("consent noetig:"));
    assert_eq!(rot.anrufe, vorher, "nach dem Widerruf ruft der Dienst nie");
}

/// Abgelehnter Consent verweigert höflich — ein spaeteres Ja erlaubt doch.
#[test]
fn abgelehnter_consent_ist_kein_fuer_allemal() {
    let mut rot = Echo::default();
    let mut dienst = Dienst::neu(300);
    dienst.modell_setzen("mini");
    sprech(&mut dienst, &mut rot, 0, "sitzung 1");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "consent 1 nein mini"),
        "consent verweigert: mini — abgelehnt durch 1.\n"
    );
    assert_eq!(dienst.freigabe("mini"), Some(false));
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo"),
        "nein: Consent fuer mini ist abgelehnt — `consent 1 ja mini` erlaubt ihn spaeter doch.\n"
    );
    assert_eq!(rot.anrufe, 0);
    // Die Umkehr steht jedem offen — Widerruf ist keine Einbahn.
    sprech(&mut dienst, &mut rot, 0, "consent 1 ja mini");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo"),
        "antwort: echo[1]: hallo\n"
    );
    // Consent-Tat unbekannt — benannt, nicht geraten.
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "consent 1 vielleicht mini"),
        "nein: consent kennt ja, nein und widerruf — die Hilfe nennt die Grammatik.\n"
    );
}

// -------------------------------------------------------------- Kein Modell

/// Der Kein-Modell-Weg (Abnahme): höflich, nackten Grundes, ohne Rede.
#[test]
fn kein_modell_verweigert_hoeflich() {
    let mut rot = Echo::default();
    let mut dienst = Dienst::neu(300);
    sprech(&mut dienst, &mut rot, 0, "sitzung 1");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo"),
        "nein: kein Modell gewaehlt — Ross traegt noch keines; die Auswahl entscheidet.\n"
    );
    assert_eq!(rot.anrufe, 0);
    // Consent auf einen Namen ohne gewaehltes Bild veraendert nichts:
    sprech(&mut dienst, &mut rot, 0, "consent 1 ja mini");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo"),
        "nein: kein Modell gewaehlt — Ross traegt noch keines; die Auswahl entscheidet.\n"
    );
    // Und das Abloesen des Modells stellt denselben Stand her.
    dienst.modell_setzen("mini");
    assert!(sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo").starts_with("antwort:"));
    dienst.modell_setzen("");
    assert_eq!(
        sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo"),
        "nein: kein Modell gewaehlt — Ross traegt noch keines; die Auswahl entscheidet.\n"
    );
}

// -------------------------------------------------------------------- Quota

/// Quota-Stopp: Kappe erreicht — die Minute fuehrt neu; die Randen sagen
/// dem Redner, was bleibt.
#[test]
fn quota_stoppt_und_die_minute_fuehrt_neu() {
    let mut rot = Echo::default();
    let mut dienst = Dienst::neu(5);
    genehm(&mut dienst, &mut rot, 5, 0);
    // „hallo" = 5 Zeichen = 5 Token: die ganze Kappe auf einmal.
    assert_eq!(
        sprech(&mut dienst, &mut rot, 1, "antrag 1 hallo"),
        "antwort: echo[1]: hallo\n"
    );
    assert_eq!(rot.letzte_randen, 5);
    // Dieselbe Minute — Stop, der Redner ruft nicht mehr an.
    let vorher = rot.anrufe;
    assert_eq!(
        sprech(&mut dienst, &mut rot, 2, "antrag 1 hi"),
        "nein: Quota erreicht — 5 Token je Minute fuer Kennung 1; die naechste Minute fuehrt neu.\n"
    );
    assert_eq!(rot.anrufe, vorher);
    // Die naechste Minute fuehrt neu.
    assert_eq!(
        sprech(&mut dienst, &mut rot, 60_000, "antrag 1 hi"),
        "antwort: echo[1]: hi\n"
    );
    assert_eq!(rot.letzte_randen, 5, "das Buch fuehrt neu");
}

/// Quota zaehlt je Kennung — ein Dritter verhungert nicht am Vollen eines Ersten.
#[test]
fn quota_zaehlt_pro_kennung() {
    let mut rot = Echo::default();
    let mut dienst = Dienst::neu(5);
    genehm(&mut dienst, &mut rot, 5, 0);
    sprech(&mut dienst, &mut rot, 0, "sitzung 2");
    assert!(sprech(&mut dienst, &mut rot, 1, "antrag 1 hallo").starts_with("antwort:"));
    assert!(sprech(&mut dienst, &mut rot, 2, "antrag 2 tschues").starts_with("antwort:"));
    // Beide Buecher voll — beide Stops, je mit ihrer Kennung im Wort.
    assert!(sprech(&mut dienst, &mut rot, 3, "antrag 1 x").contains("fuer Kennung 1"));
    assert!(sprech(&mut dienst, &mut rot, 4, "antrag 2 x").contains("fuer Kennung 2"));
}

/// Eine Rede ueber die Randen hinaus (sie war genehmigt) verschiebt den
/// Stop nicht — saturierende Buecher, kein Ueberlauf.
#[test]
fn ueberlauf_saettigt_statt_zu_rollen() {
    let mut rot = Grossredner;
    let mut dienst = Dienst::neu(5);
    genehm(&mut dienst, &mut rot, 5, 0);
    // Der Redner meldet u64::MAX Token ueber die Kappe hinaus.
    assert!(sprech(&mut dienst, &mut rot, 0, "antrag 1 los").starts_with("antwort:"));
    assert!(sprech(&mut dienst, &mut rot, 1, "antrag 1 los").starts_with("nein: Quota erreicht"));
}

/// Ein Redner, der ueber die Randen hinaus meldet — der Dienst muss
/// saturieren, nicht rollen.
struct Grossredner;

impl Redner for Grossredner {
    fn rede(
        &mut self,
        wer: u64,
        _bitte: &str,
        _randen: usize,
    ) -> Result<(String, usize), RedeFehler> {
        Ok((format!("gross[{wer}]"), usize::MAX))
    }
}

/// Das Wort des Redners kommt unveraendert an — und eine fehlgeschlagene
/// Rede kostet keine Quota.
#[test]
fn rednerwort_und_fehlanzeige() {
    let mut rot = Verweigerer;
    let mut dienst = Dienst::neu(300);
    genehm(&mut dienst, &mut rot, 300, 0);
    for _ in 0..3 {
        assert_eq!(
            sprech(&mut dienst, &mut rot, 0, "antrag 1 hallo"),
            "nein: der Redner meldete — Der Schlauch ist voll.\n"
        );
    }
    // Drei Fehlschlaege, null Token verbraucht: ein Erfolg danach geht.
    let mut gut = Echo::default();
    assert!(dienst
        .sprich(&mut gut, 0, b"antrag 1 doch")
        .starts_with("antwort:"));
}

// -------------------------------------------------------------------- Stand

/// Die Stand-Zeile nennt Modell, Consents und Kappe — das Boot-Protokoll
/// und spaetter die Karte lesen genau diesen Satz.
#[test]
fn stand_nennt_den_dienststand() {
    let mut rot = Echo::default();
    let mut dienst = Dienst::neu(300);
    assert!(dienst
        .stand()
        .starts_with("dienst ai.inference: kein Modell gewaehlt"));
    genehm(&mut dienst, &mut rot, 300, 0);
    sprech(&mut dienst, &mut rot, 0, "consent 1 nein andres");
    let stand = dienst.stand();
    assert!(stand.contains("Modell mini"), "{stand}");
    assert!(stand.contains("1 frei"), "{stand}");
    assert!(stand.contains("1 abgelehnt"), "{stand}");
    assert!(stand.contains("Quota 300 Token/Minute"), "{stand}");
    assert!(stand.contains("1 Sitzung(en) offen"), "{stand}");
}

/// Gate-Fund F5: Ein uebergrosser Dienstoff wurde erst zerlegt und
/// gejoint, ehe die Bitekappe griff — jetzt haelt die Stoffkappe an der
/// Tuer, der Redner ruft nie.
#[test]
fn uebergrosser_dienstoff_wird_an_der_tuer_gehalten() {
    let mut dienst = Dienst::neu(1000);
    let mut rot = Echo::default();
    let stoff = format!("antrag 1 {}", "x".repeat(4200));
    let wort = sprech(&mut dienst, &mut rot, 0, &stoff);
    assert!(
        wort.starts_with("nein: der Dienstoff uebersteht 4160"),
        "{wort}"
    );
    assert_eq!(rot.anrufe, 0, "ein unmoeglicher Dienstoff spricht nicht");
}
