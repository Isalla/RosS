//! IPC/Ports (M1): Der Broker vermietet Adressen — Andocken läuft ausschließlich
//! über ihn, und er prüft bei JEDER Verbindung die Rechte aus `policy`
//! (§22: „Andocken ≠ Hochprivilegierung"). Module kennen nie direkte Adressen
//! anderer Module, nur eigene Ports.
//!
//! Dies ist die host-testbare Mechanik; der Kernel-Betrieb (echte Tasks,
//! Blocken/Aufwachen) kommt mit M2 — die Regeln und Grenzen sind hier final.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use rosslib::Class;

use crate::policy::AllowList;

/// Portnummer (vergeben vom Broker, nie vom Modul).
pub type Port = u64;

#[derive(PartialEq, Eq, Debug)]
pub enum IpcError {
    UnknownPort,
    /// Rechte fehlen — Begründung liegt im Broker-Protokoll (`last_denials`).
    Denied,
    /// Queue voll — der Sender muss warten oder verwerfen (Backpressure).
    Full,
    /// Modul ohne Eintrag im Broker (nie registriert / schon entfernt).
    UnknownModule,
}

/// Eine Identität im Broker: Klasse + Name + eigene Ports.
#[derive(Debug, Clone)]
pub struct Principal {
    pub id: u64,
    pub name: Vec<u8>, // Modulname aus dem Manifest
    pub class: Class,
}

/// Dienstename -> ein Port, der Nachrichten entgegennimmt.
struct Service {
    owner: u64,
    queue: Vec<Vec<u8>>,
}

/// Der Broker: Port-Vergabe, Rechteprüfung, begrenzte Warteschlangen.
#[derive(Default)]
pub struct Broker {
    principals: BTreeMap<u64, Principal>,
    /// Dienstname (z. B. b"audio.mix") -> Port.
    services: BTreeMap<Vec<u8>, Port>,
    ports: BTreeMap<Port, Service>,
    next_port: Port,
    next_id: u64,
    /// Letzte Verweigerungen — der Consent-Dialog (§17) zeigt genau diese.
    /// Gedeckelt: ein Modul darf den Broker nicht durch Refusalschleifen
    /// zuprotofollieren (Speicher-DoS); der Aelteste faellt zuerst.
    pub last_denials: Vec<Vec<u8>>,
}

const DENIALS_CAP: usize = 64;
/// Dienstenamen bleiben klein — der Broker-Index waechst sonst mit Muell.
const SERVICE_NAME_CAP: usize = 64;

/// Eine nachrichten-wartende Warteschlange darf nie unbegrenzt wachsen
/// (DoS über langsamen Consumer): harte Kappe pro Port.
const QUEUE_CAP: usize = 64;
/// Und nie unbegrenzt große Einzelstücke (Memory-Pool gehört dem Kernel).
const MSG_CAP: usize = 64 * 1024;

impl Broker {
    pub fn new() -> Broker {
        Broker {
            next_port: 1,
            ..Default::default()
        }
    }

    /// Modul anmelden (nach Signatur+Manifest-Check! — der Lifecycle stellt
    /// sicher, dass hier nur Verifiziertes ankommt).
    pub fn register(&mut self, name: &[u8], class: Class) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.principals.insert(
            id,
            Principal {
                id,
                name: name.to_vec(),
                class,
            },
        );
        id
    }

    pub fn unregister(&mut self, id: u64) {
        self.last_denials.clear();
        self.principals.remove(&id);
        let owned: Vec<Port> = self
            .ports
            .iter()
            .filter(|(_, s)| s.owner == id)
            .map(|(p, _)| *p)
            .collect();
        for p in owned {
            self.ports.remove(&p);
        }
        self.services.retain(|_, p| self.ports.contains_key(p));
    }

    fn push_denial(&mut self, cap: Vec<u8>) {
        if self.last_denials.len() == DENIALS_CAP {
            self.last_denials.remove(0);
        }
        self.last_denials.push(cap);
    }

    /// Modul bietet einen Dienst an (bekommt einen Port). Jeder darf
    /// anbieten — ob jemand andockt, entscheidet die Allowliste des Docks.
    pub fn offer(&mut self, who: u64, service: &[u8]) -> Result<Port, IpcError> {
        let _ = self.principal(who)?;
        if service.is_empty() || service.len() > SERVICE_NAME_CAP {
            return Err(IpcError::Denied);
        }
        if self.services.contains_key(service) {
            // ein Name, ein Port — Doppelangebot ist ein Fehler, kein Diebstahl
            return Err(IpcError::Denied);
        }
        let port = self.next_port;
        self.next_port += 1;
        self.services.insert(service.to_vec(), port);
        self.ports.insert(
            port,
            Service {
                owner: who,
                queue: Vec::new(),
            },
        );
        Ok(port)
    }

    /// Modul dockt an: Nur die capability-Regel entscheidet (§22). Der
    /// Dockende braucht die Capability DES Dienstes in seiner Allowliste.
    pub fn dock(&mut self, who: u64, service: &[u8], list: &AllowList) -> Result<Port, IpcError> {
        let class = self.principal(who)?.class; // Class ist Copy — Borrow endet hier
        let port = self
            .services
            .get(service)
            .copied()
            .ok_or(IpcError::UnknownPort)?;
        let base = service_base(service);
        if !list.allows(class, core::str::from_utf8(&base).unwrap_or("")) {
            self.push_denial(base.clone());
            return Err(IpcError::Denied);
        }
        Ok(port)
    }

    /// Nachricht an Port (nach dem Dock). Kopie, nie Leihgabe: der Empfänger
    /// sieht genau die Bytes, die der Sender gab — kein gemeinsame-Blick-Fehler.
    pub fn send(&mut self, to: Port, msg: &[u8]) -> Result<(), IpcError> {
        if msg.len() > MSG_CAP {
            return Err(IpcError::Full);
        }
        let s = self.ports.get_mut(&to).ok_or(IpcError::UnknownPort)?;
        if s.queue.len() == QUEUE_CAP {
            return Err(IpcError::Full);
        }
        s.queue.push(msg.to_vec());
        Ok(())
    }

    /// Nächste Nachricht abholen (FIFO).
    pub fn recv(&mut self, port: Port) -> Result<Vec<u8>, IpcError> {
        let s = self.ports.get_mut(&port).ok_or(IpcError::UnknownPort)?;
        if s.queue.is_empty() {
            return Err(IpcError::UnknownPort); // M2: ersetzt durch Blocken
        }
        Ok(s.queue.remove(0))
    }

    fn principal(&self, id: u64) -> Result<&Principal, IpcError> {
        self.principals.get(&id).ok_or(IpcError::UnknownModule)
    }
}

/// `audio.mix.42` -> capability `audio` (der erste Punkt-Abschnitt).
/// Docks fragen nach Capability, nicht nach Zieladresse.
fn service_base(service: &[u8]) -> Vec<u8> {
    match service.iter().position(|c| *c == b'.') {
        Some(i) => service[..i].to_vec(),
        None => service.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::broker_grant;

    fn liste() -> AllowList {
        AllowList::new()
            .allow(Class::Optional, &["display", "audio"])
            .allow(Class::System, &["display", "audio", "fs", "network"])
    }

    #[test]
    fn andocken_nur_mit_capability() {
        let mut b = Broker::new();
        let sys = b.register(b"audio.ross", Class::System);
        let spiel = b.register(b"game.raider", Class::Optional);
        let port = b.offer(sys, b"audio.mix").expect("offer");

        let p = b
            .dock(spiel, b"audio.mix", &liste())
            .expect("optional hat audio");
        b.send(p, b"tick").unwrap();
        assert_eq!(b.recv(p).unwrap(), b"tick".to_vec());
        assert_eq!(b.last_denials.len(), 0);
        let _ = port;
    }

    #[test]
    fn standard_klasse_darf_nicht_ueberall_an() {
        let mut b = Broker::new();
        let sys = b.register(b"fs.ross", Class::System);
        let app = b.register(b"note.app", Class::Standard); // keine Caps
        b.offer(sys, b"fs.root").unwrap();
        assert_eq!(b.dock(app, b"fs.root", &liste()), Err(IpcError::Denied));
        assert_eq!(b.last_denials.len(), 1); // protokolliert, nicht still
    }

    #[test]
    fn queue_und_nachrichten_groesse_haben_kappen() {
        let mut b = Broker::new();
        let sys = b.register(b"d.ross", Class::System);
        let p = b.offer(sys, b"display.draw").unwrap();
        for _ in 0..QUEUE_CAP {
            b.send(p, b"x").unwrap();
        }
        assert_eq!(b.send(p, b"x"), Err(IpcError::Full));
        assert_eq!(b.send(p, &vec![0u8; MSG_CAP + 1]), Err(IpcError::Full));
        // Consumer arbeitet ab, dann geht wieder was rein
        for _ in 0..4 {
            b.recv(p).unwrap();
        }
        b.send(p, b"x").unwrap();
    }

    #[test]
    fn todesfall_des_dienstes_raeumt_ports_und_namen() {
        let mut b = Broker::new();
        let sys = b.register(b"ki.ross", Class::System);
        let other = b.register(b"a.b", Class::Optional);
        b.offer(sys, b"ki.inference").unwrap();
        b.unregister(sys);
        assert_eq!(
            b.dock(other, b"ki.inference", &liste()),
            Err(IpcError::UnknownPort)
        );
        // Name wieder frei fuer Neu-Angebot
        let neu = b.register(b"ki.ross", Class::System);
        assert!(b.offer(neu, b"ki.inference").is_ok());
    }

    #[test]
    fn doppelangebot_und_unbekanntes_modul() {
        let mut b = Broker::new();
        let x = b.register(b"x.y", Class::Standard);
        b.offer(x, b"display.draw").unwrap();
        assert_eq!(b.offer(x, b"display.draw"), Err(IpcError::Denied));
        let geist = 999;
        assert_eq!(b.offer(geist, b"irgendwas"), Err(IpcError::UnknownModule));
    }

    #[test]
    fn verweigerungs_log_und_dienstenamen_haben_deckel() {
        let mut b = Broker::new();
        let sys = b.register(b"s", Class::System);
        let bose = b.register(b"b.o", Class::Standard); // keine Caps
        for i in 0..DENIALS_CAP + 10 {
            let name = alloc::format!("ki.{i}").into_bytes();
            b.offer(sys, &name).unwrap();
            assert_eq!(b.dock(bose, &name, &liste()), Err(IpcError::Denied));
        }
        assert_eq!(b.last_denials.len(), DENIALS_CAP); // Refusalschleife fuettert nicht unbegrenzt
        assert_eq!(
            b.offer(sys, &[b'x'; SERVICE_NAME_CAP + 1]),
            Err(IpcError::Denied)
        );
        assert_eq!(b.offer(sys, b""), Err(IpcError::Denied));
    }

    #[test]
    fn broker_und_policy_sind_dieselbe_regel() {
        // dock() uses genau die Allowliste, die broker_grant praegt:
        // was der Consent-Dialog verspricht, ist was der Broker tut.
        let l = liste();
        let g = broker_grant(Class::Optional, &["audio", "ki"], &l);
        assert_eq!(g.granted, alloc::vec!["audio".to_string()]);
        let mut b = Broker::new();
        let sys = b.register(b"s", Class::System);
        let spiel = b.register(b"g", Class::Optional);
        b.offer(sys, b"audio.mix").unwrap();
        b.offer(sys, b"ki.sage").unwrap();
        assert!(b.dock(spiel, b"audio.mix", &l).is_ok());
        assert_eq!(b.dock(spiel, b"ki.sage", &l), Err(IpcError::Denied));
    }
}
