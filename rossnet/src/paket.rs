//! Pakete der Netzwerkschicht (M3-4): Ethernet → IPv4 → UDP, rein und
//! **ohne Allokator** — gebaut und gelesen wird in festen Feldern.
//!
//! Ross' Regeln gelten auch hier:
//!
//! * Jede Zahl sitzt einmal richtig: Header-Layouts nach RFC 791/765/768,
//!   Pruefsumme nach RFC 1071 (Einer-Komplement-Summe; die Pruefung ist
//!   die Eigenschaft `pruefsumme(uiber das fertige Feld == 0`).
//! * Jede Ablehnung ist ein benannter [`PaketFehler`] — nie still, nie
//!   ein Panic. Laengen werden **gegeneinander** geprueft (Ethernet-Feld,
//!   IPv4-Gesamtllaenge, UDP-Laenge, Pufferende): ein Widerspruch in den
//!   Zahlen ist immer ein Grund, kein Raten.
//! * UDP-Pruefsumme 0 heisst nach RFC 768 "nicht berechnet" (nur IPv4) —
//!   der Leser laesst sie durch und sagt es im Feld `geprueft`.

/// Grosses Ethernet-Feld ohne FCS (Header, die der Treiber anhaengt).
pub const RAHMEN_MAX: usize = 1514;
/// Ether-Typ IPv4.
pub const ETHERTYP_IPV4: u16 = 0x0800;
/// IPv4-Protokollnummer UDP.
pub const PROTOKOLL_UDP: u8 = 17;
/// IPv4-Protokollnummer TCP.
pub const PROTOKOLL_TCP: u8 = 6;
/// Kurzer IPv4-Header: 20 Byte (IHL 5).
const IPV4_KOPF_B: usize = 20;
/// UDP-Header: 8 Byte.
const UDP_KOPF_B: usize = 8;
/// Ethernet-Kopf: 6 + 6 + 2.
const ET_KOPF_B: usize = 14;

/// Grund der Paket-Ablehnung — jeder nennt die Schicht, die widerspricht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaketFehler {
    /// Das Feld ist kuerzer als der angesagte Kopf.
    KopfZuKurz,
    /// Ether-Typ ist nicht IPv4.
    KeinIpv4(u16),
    /// Versionsnibble oder IHL passen nicht zu Ross' kurzem Header.
    KopfSatzFalsch,
    /// IPv4-Gesamtlaenge kuerzer als der Kopf oder quer zum Feld.
    LaengeWiderspruechlich,
    /// Header-Pruefsumme stimmt nicht (RFC 1071, Eigenschaftspruefung).
    Kopfpruefsumme,
    /// Protokoll ist nicht UDP.
    KeinUdp(u8),
    /// UDP-Laenge passt nicht zur IPv4-Gesamtlaenge.
    LaengeWiderspruchUdp,
    /// UDP-Pruefsumme berechnet, aber falsch (0 ist erlaubt und dann
    /// nicht geprueft — RFC 768).
    PruefsummeUdp,
    /// Nutzdaten durch den Ring zu lang — Leser-Schwelle (256er-Puffer).
    DatenZuLang,
    /// IPv4, aber kein TCP (die mitgebrachte Protokollnummer).
    KeinTcp(u8),
    /// TCP-Datensatz-Laenge (Data Offset) unter 20 Byte oder quer zum
    /// Segment — der Kopf ist nicht lesbar.
    KopfSatzTcp,
    /// TCP-Pruefsumme fehlt (0) oder stimmt nicht — bei TCP ist sie
    /// Pflicht (RFC 793), anders als bei UDP.
    PruefsummeTcp,
}

/// RFC 1071: Einer-Komplement-Summe ueber Bytes (Paare, Luecke am Ende
/// als Null-Byte). Die Pruefung eines fertigen Feldes ist die Eigenschaft
/// `pruefsumme(fertig) == 0`.
pub fn pruefsumme(b: &[u8]) -> u16 {
    let mut summe: u32 = 0;
    let mut i = 0usize;
    while i + 1 < b.len() {
        summe += u32::from(u16::from_be_bytes([b[i], b[i + 1]]));
        i += 2;
    }
    if i < b.len() {
        // ungerades letztes Byte: als hohes Byte einer Null-Fortsetzung.
        summe += u32::from(b[i]) << 8;
    }
    while summe >> 16 != 0 {
        summe = (summe & 0xffff) + (summe >> 16);
    }
    !(summe as u16)
}

/// Die vier Marken eines UDP-Datagramms (Adressen + Ports).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marke {
    /// Absender-IPv4.
    pub quell_ip: [u8; 4],
    /// Empfaenger-IPv4.
    pub ziel_ip: [u8; 4],
    /// Absender-Port.
    pub quell_port: u16,
    /// Empfaenger-Port.
    pub ziel_port: u16,
}

impl Marke {
    /// Rueckweg: Absender und Empfaenger vertauscht.
    pub fn umdrehen(&self) -> Self {
        Self {
            quell_ip: self.ziel_ip,
            ziel_ip: self.quell_ip,
            quell_port: self.ziel_port,
            ziel_port: self.quell_port,
        }
    }
}

/// UDP-Datagramm in einen Ethernet-Rahmen bauen. `None` bei uebergrosser
/// Last (1472 Byte Nutzdaten sind die IPv4-Grenze im normalen Rahmen).
pub fn udp_bauen(
    quell_mac: &[u8; 6],
    ziel_mac: &[u8; 6],
    marke: &Marke,
    daten: &[u8],
) -> Option<([u8; RAHMEN_MAX], usize)> {
    let gesamt = ET_KOPF_B + IPV4_KOPF_B + UDP_KOPF_B + daten.len();
    if gesamt > RAHMEN_MAX {
        return None;
    }
    let mut feld = [0u8; RAHMEN_MAX];
    feld[..6].copy_from_slice(ziel_mac);
    feld[6..12].copy_from_slice(quell_mac);
    feld[12..14].copy_from_slice(&ETHERTYP_IPV4.to_be_bytes());
    // — IPv4-Kopf (IHL 5, TOS 0, ID 0, Flags 0x40 = kein Fragment, TTL 64) —
    let ip = ET_KOPF_B;
    let laufe = (IPV4_KOPF_B + UDP_KOPF_B + daten.len()) as u16;
    feld[ip] = 0x45;
    feld[ip + 1] = 0;
    feld[ip + 2..ip + 4].copy_from_slice(&laufe.to_be_bytes());
    feld[ip + 4..ip + 6].copy_from_slice(&0u16.to_be_bytes()); // ID
    feld[ip + 6..ip + 8].copy_from_slice(&0x4000u16.to_be_bytes()); // Flags/Frag
    feld[ip + 8] = 64; // TTL
    feld[ip + 9] = PROTOKOLL_UDP;
    // Header-Pruefsumme erst nach dem Vollstandig-Setzen (Feld auf 0).
    feld[ip + 12..ip + 16].copy_from_slice(&marke.quell_ip);
    feld[ip + 16..ip + 20].copy_from_slice(&marke.ziel_ip);
    let klang = pruefsumme(&feld[ip..ip + IPV4_KOPF_B]);
    feld[ip + 10..ip + 12].copy_from_slice(&klang.to_be_bytes());
    // — UDP-Kopf —
    let u = ip + IPV4_KOPF_B;
    feld[u..u + 2].copy_from_slice(&marke.quell_port.to_be_bytes());
    feld[u + 2..u + 4].copy_from_slice(&marke.ziel_port.to_be_bytes());
    let ula = (UDP_KOPF_B + daten.len()) as u16;
    feld[u + 4..u + 6].copy_from_slice(&ula.to_be_bytes());
    feld[u + 8..u + 8 + daten.len()].copy_from_slice(daten);
    // Pruefsumme ueber Pseudo-Header + Kopf + Daten (RFC 768).
    let ende = u + 8 + daten.len();
    let udp_teil = ende - u; // 8 + daten.len()
    let mut ps = [0u8; RAHMEN_MAX];
    ps[0..4].copy_from_slice(&marke.quell_ip);
    ps[4..8].copy_from_slice(&marke.ziel_ip);
    ps[8] = 0;
    ps[9] = PROTOKOLL_UDP;
    let ue = (UDP_KOPF_B + daten.len()) as u16;
    ps[10..12].copy_from_slice(&ue.to_be_bytes());
    ps[12..12 + udp_teil].copy_from_slice(&feld[u..ende]);
    let klang = pruefsumme(&ps[..12 + udp_teil]);
    feld[u + 6..u + 8].copy_from_slice(&klang.to_be_bytes());
    // Polstern: das Feld ist nullinitialisiert — die Leer-Zeilen sind
    // schon da; nur die Laenge traegt bis Ethernet-Mindestlaenge.
    Some((feld, ende.max(60)))
}

/// Gelesenes UDP-Datagramm: Marken, Pruefsummen-Lage, geliehene Daten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Datagramm<'a> {
    /// MAC des Absenders (Ethernet).
    pub quell_mac: [u8; 6],
    /// Die vier Marken.
    pub marke: Marke,
    /// Nutzdaten (Leihgabe aus dem gerahmten Feld).
    pub daten: &'a [u8],
    /// UDP-Pruefsumme war berechnet und wurde geprueft (0 = Feld leer).
    pub geprueft: bool,
}

/// Rahmen lesen und gegen alle Laengen prüfen. Ein Widerspruch ist ein
/// benannter Fehler; ein korrektes Datagramm wird ausgepackt.
pub fn udp_lesen(feld: &[u8]) -> Result<Datagramm<'_>, PaketFehler> {
    if feld.len() < ET_KOPF_B + IPV4_KOPF_B + UDP_KOPF_B {
        return Err(PaketFehler::KopfZuKurz);
    }
    let typ = u16::from_be_bytes([feld[12], feld[13]]);
    if typ != ETHERTYP_IPV4 {
        return Err(PaketFehler::KeinIpv4(typ));
    }
    let ip = &feld[ET_KOPF_B..];
    if ip[0] >> 4 != 4 || (ip[0] & 0x0f) != 5 {
        return Err(PaketFehler::KopfSatzFalsch);
    }
    let gesamt = u16::from_be_bytes([ip[2], ip[3]]) as usize;
    // Obergrenze Rahmen: der Leser stapelt Pseudokoepfe in ein
    // RAHMEN_MAX-Feld — ein widerspruchsfreier, aber uebergrosser Kopf
    // (jenseits jedes Ethernet-Rahmens) ist ein benannter Widerspruch,
    // nie ein Abschneiden. Vor dem Kopieren geprueft, damit die
    // Pufferrechnung unterhalb immer traegt.
    if gesamt < IPV4_KOPF_B || gesamt > ip.len() || gesamt > RAHMEN_MAX - ET_KOPF_B {
        return Err(PaketFehler::LaengeWiderspruechlich);
    }
    if pruefsumme(&ip[..IPV4_KOPF_B]) != 0 {
        return Err(PaketFehler::Kopfpruefsumme);
    }
    if ip[9] != PROTOKOLL_UDP {
        return Err(PaketFehler::KeinUdp(ip[9]));
    }
    let u = &ip[IPV4_KOPF_B..gesamt];
    let ula = u16::from_be_bytes([u[4], u[5]]) as usize;
    if ula < UDP_KOPF_B || ula != gesamt - IPV4_KOPF_B {
        return Err(PaketFehler::LaengeWiderspruchUdp);
    }
    let daten = &u[UDP_KOPF_B..ula];
    let mut quell_mac = [0u8; 6];
    quell_mac.copy_from_slice(&feld[6..12]);
    let mut marke = Marke {
        quell_ip: [0; 4],
        ziel_ip: [0; 4],
        quell_port: u16::from_be_bytes([u[0], u[1]]),
        ziel_port: u16::from_be_bytes([u[2], u[3]]),
    };
    marke.quell_ip.copy_from_slice(&ip[12..16]);
    marke.ziel_ip.copy_from_slice(&ip[16..20]);
    let klang = u16::from_be_bytes([u[6], u[7]]);
    let geprueft = if klang == 0 {
        false // RFC 768: IPv4 darf die UDP-Pruefsumme null lassen.
    } else {
        let mut ps = [0u8; RAHMEN_MAX];
        ps[0..4].copy_from_slice(&marke.quell_ip);
        ps[4..8].copy_from_slice(&marke.ziel_ip);
        ps[8] = 0;
        ps[9] = PROTOKOLL_UDP;
        ps[10..12].copy_from_slice(&(ula as u16).to_be_bytes());
        ps[12..12 + ula].copy_from_slice(&u[..ula]);
        if pruefsumme(&ps[..12 + ula]) != 0 {
            return Err(PaketFehler::PruefsummeUdp);
        }
        true
    };
    Ok(Datagramm {
        quell_mac,
        marke,
        daten,
        geprueft,
    })
}

// — TCP (M3-4, Segment-Schicht) —
//
// Ross baut und liest TCP-Segmente als reine Logik; der Verbindungsaufbau
// (Handshake, Zustand, Fenster) wohnt spaeter darueber — hier gilt wie bei
// UDP: jede Zahl sitzt einmal richtig, jede Ablehnung ist benannt.

/// TCP-Kopf ohne Optionen: 20 Byte (Data Offset 5).
const TCP_KOPF_B: usize = 20;

/// Flag bit FIN — Connection close.
pub const FAHNE_FIN: u8 = 0x01;
/// Flag bit SYN — Verbindungsaufbau.
pub const FAHNE_SYN: u8 = 0x02;
/// Flag bit RST — Abbruch.
pub const FAHNE_RST: u8 = 0x04;
/// Flag bit PSH — Push to receiver.
pub const FAHNE_PSH: u8 = 0x08;
/// Flag bit ACK — Bestaetigung-Feld zaehlt.
pub const FAHNE_ACK: u8 = 0x10;

/// TCP-Segment in einen Ethernet-Rahmen bauen. Die Pruefsumme ist
/// Pflicht und wird immer berechnet (RFC 793). `None` bei uebergrosser
/// Last (1460 Byte Nutzdaten sind die Grenze im normalen Rahmen).
#[allow(clippy::too_many_arguments)]
pub fn tcp_bauen(
    quell_mac: &[u8; 6],
    ziel_mac: &[u8; 6],
    marke: &Marke,
    sequenz: u32,
    bestaetigung: u32,
    fahnen: u8,
    fenster: u16,
    daten: &[u8],
) -> Option<([u8; RAHMEN_MAX], usize)> {
    let gesamt = ET_KOPF_B + IPV4_KOPF_B + TCP_KOPF_B + daten.len();
    if gesamt > RAHMEN_MAX {
        return None;
    }
    let mut feld = [0u8; RAHMEN_MAX];
    feld[..6].copy_from_slice(ziel_mac);
    feld[6..12].copy_from_slice(quell_mac);
    feld[12..14].copy_from_slice(&ETHERTYP_IPV4.to_be_bytes());
    let ip = ET_KOPF_B;
    let laufe = (IPV4_KOPF_B + TCP_KOPF_B + daten.len()) as u16;
    feld[ip] = 0x45;
    feld[ip + 2..ip + 4].copy_from_slice(&laufe.to_be_bytes());
    feld[ip + 6..ip + 8].copy_from_slice(&0x4000u16.to_be_bytes()); // Flags: DF
    feld[ip + 8] = 64; // TTL
    feld[ip + 9] = PROTOKOLL_TCP;
    feld[ip + 12..ip + 16].copy_from_slice(&marke.quell_ip);
    feld[ip + 16..ip + 20].copy_from_slice(&marke.ziel_ip);
    let klang = pruefsumme(&feld[ip..ip + IPV4_KOPF_B]);
    feld[ip + 10..ip + 12].copy_from_slice(&klang.to_be_bytes());
    // — TCP-Kopf —
    let t = ip + IPV4_KOPF_B;
    feld[t..t + 2].copy_from_slice(&marke.quell_port.to_be_bytes());
    feld[t + 2..t + 4].copy_from_slice(&marke.ziel_port.to_be_bytes());
    feld[t + 4..t + 8].copy_from_slice(&sequenz.to_be_bytes());
    feld[t + 8..t + 12].copy_from_slice(&bestaetigung.to_be_bytes());
    feld[t + 12] = 0x50; // Data Offset 5 (20 Byte), reserviert null
    feld[t + 13] = fahnen;
    feld[t + 14..t + 16].copy_from_slice(&fenster.to_be_bytes());
    // Checksum und Urgent-Pointer: erst nach dem Vollstandig-Setzen.
    feld[t + 20..t + 20 + daten.len()].copy_from_slice(daten);
    let ende = t + TCP_KOPF_B + daten.len();
    let tcp_teil = ende - t;
    let mut ps = [0u8; RAHMEN_MAX];
    ps[0..4].copy_from_slice(&marke.quell_ip);
    ps[4..8].copy_from_slice(&marke.ziel_ip);
    ps[8] = 0;
    ps[9] = PROTOKOLL_TCP;
    let tla = tcp_teil as u16;
    ps[10..12].copy_from_slice(&tla.to_be_bytes());
    ps[12..12 + tcp_teil].copy_from_slice(&feld[t..ende]);
    let klang = pruefsumme(&ps[..12 + tcp_teil]);
    feld[t + 16..t + 18].copy_from_slice(&klang.to_be_bytes());
    Some((feld, ende.max(60)))
}

/// Gelesenes TCP-Segment: Marken, Zaeher, Fahnen, geliehene Daten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment<'a> {
    /// MAC des Absenders (Ethernet).
    pub quell_mac: [u8; 6],
    /// Die vier Marken.
    pub marke: Marke,
    /// Sequenznummer dieses Segments.
    pub sequenz: u32,
    /// Bestaetigung (nur mit ACK-Fahne bedeutsam).
    pub bestaetigung: u32,
    /// Fahnen-Bundel aus `FAHNE_*`.
    pub fahnen: u8,
    /// Fenstergroesse des Senders.
    pub fenster: u16,
    /// Nutzdaten (Leihgabe aus dem gerahmten Feld).
    pub daten: &'a [u8],
}

/// Rahmen lesen und als TCP-Segment auspacken. Wie beim UDP-Leser gilt:
/// Widersprueche zwischen den Laengen sind benannte Fehler; die
/// TCP-Pruefsumme ist Pflicht und ihr Fehlen (0) ebenfalls einer.
pub fn tcp_lesen(feld: &[u8]) -> Result<Segment<'_>, PaketFehler> {
    if feld.len() < ET_KOPF_B + IPV4_KOPF_B + TCP_KOPF_B {
        return Err(PaketFehler::KopfZuKurz);
    }
    let typ = u16::from_be_bytes([feld[12], feld[13]]);
    if typ != ETHERTYP_IPV4 {
        return Err(PaketFehler::KeinIpv4(typ));
    }
    let ip = &feld[ET_KOPF_B..];
    if ip[0] >> 4 != 4 || (ip[0] & 0x0f) != 5 {
        return Err(PaketFehler::KopfSatzFalsch);
    }
    let gesamt = u16::from_be_bytes([ip[2], ip[3]]) as usize;
    // Dieselbe Rahmen-Obergrenze wie im UDP-Leser (s. dort): der
    // Pseudokopf-Stapel braucht Platz im RAHMEN_MAX-Feld.
    if gesamt < IPV4_KOPF_B + TCP_KOPF_B || gesamt > ip.len() || gesamt > RAHMEN_MAX - ET_KOPF_B {
        return Err(PaketFehler::LaengeWiderspruechlich);
    }
    if pruefsumme(&ip[..IPV4_KOPF_B]) != 0 {
        return Err(PaketFehler::Kopfpruefsumme);
    }
    if ip[9] != PROTOKOLL_TCP {
        return Err(PaketFehler::KeinTcp(ip[9]));
    }
    let t = &ip[IPV4_KOPF_B..gesamt];
    let da = usize::from(t[12] >> 4) * 4;
    if da < TCP_KOPF_B || da > t.len() {
        return Err(PaketFehler::KopfSatzTcp);
    }
    let daten = &t[da..t.len()];
    let klang = u16::from_be_bytes([t[16], t[17]]);
    if klang == 0 {
        return Err(PaketFehler::PruefsummeTcp); // bei TCP ist sie Pflicht
    }
    let tla = t.len() as u16;
    let mut ps = [0u8; RAHMEN_MAX];
    let mut quell_ip = [0u8; 4];
    let mut ziel_ip = [0u8; 4];
    quell_ip.copy_from_slice(&ip[12..16]);
    ziel_ip.copy_from_slice(&ip[16..20]);
    ps[0..4].copy_from_slice(&quell_ip);
    ps[4..8].copy_from_slice(&ziel_ip);
    ps[8] = 0;
    ps[9] = PROTOKOLL_TCP;
    ps[10..12].copy_from_slice(&tla.to_be_bytes());
    ps[12..12 + usize::from(tla)].copy_from_slice(t);
    if pruefsumme(&ps[..12 + usize::from(tla)]) != 0 {
        return Err(PaketFehler::PruefsummeTcp);
    }
    let mut quell_mac = [0u8; 6];
    quell_mac.copy_from_slice(&feld[6..12]);
    let marke = Marke {
        quell_ip,
        ziel_ip,
        quell_port: u16::from_be_bytes([t[0], t[1]]),
        ziel_port: u16::from_be_bytes([t[2], t[3]]),
    };
    Ok(Segment {
        quell_mac,
        marke,
        sequenz: u32::from_be_bytes([t[4], t[5], t[6], t[7]]),
        bestaetigung: u32::from_be_bytes([t[8], t[9], t[10], t[11]]),
        fahnen: t[13],
        fenster: u16::from_be_bytes([t[14], t[15]]),
        daten,
    })
}
