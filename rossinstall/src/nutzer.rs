//! Nutzer-Kontentop (M3-7, §6): die Person-Konten des installierten
//! Systems — Name, Rolle, Salt, Rundenzahl, Haertungs-Hash.
//!
//! Der Datensatz liegt auf der **State-Partition** (schreibbarer Bereich;
//! die Wurzeln sind read-only, §8) direkt hinter dem Boot-Zustand, eine
//! LBA an `state.first_lba + KONTO_LBA_ABSTAND`. Alles in allem ein
//! einzelner, in sich gepruefter Block: Magie, Fassung, feste
//! Aufzeichnungsfolge, CRC32 — ein halber Schreibvorgang kann kein Konto
//! ergeben, weil die Pruefung am CRC und am Null-Reservat scheitert.

use crate::kdf;
use rossblk::{BlockDevice, BlockError};
use rossmod::identity::Role;

/// Kennung des Blocks — ein frisches (alles Null) Medium zeigt sie nicht.
pub const MAGIE: [u8; 4] = *b"NUTZ";
pub const FASSUNG: u8 = 1;

/// hoechstens fuenf Personen-Konten: 8 B Kopf + 5·78 B + 4 B CRC = 402 B
/// in einer 512-B-LBA; der Rest ist Null-Reservat und muss Null bleiben.
pub const MAX_KONTEN: usize = 5;
pub const REKORD_B: usize = 78;
pub const DATENSATZ_B: usize = 8 + MAX_KONTEN * REKORD_B + 4;
pub const NAME_B: usize = 24;

/// Der Boot-Zustand belegt LBA 0 der State-Partition; die Konten wohnen
/// auf dem naechsten — dieselbe Partition, keine Ueberschneidung.
pub const KONTO_LBA_ABSTAND: u64 = 1;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum NutzerFehler {
    /// Name leer, zu lang, oder Zeichen ausserhalb `a-z 0-9 _ -`.
    NameUngueltig,
    /// Nach fuenf Konten ist das Kontentop voll (§6 kennt mehr nicht).
    KontenVoll,
    /// Name schon vergeben — zwei Konten desselben Namens waere Raterei.
    NameVorhanden,
    /// Runden unter der Untergrenze (Downgrade) oder Salt/Hash leer.
    HaertungSchwach,
    /// Magie/Fassung/CRC/Reservat passen nicht — Datenmuell oder
    /// halber Schreibvorgang.
    Datensatz,
    /// Geraet konnte die LBA nicht lesen/schreiben.
    Io,
    /// Geraet hat eine andere Blocklaenge als 512.
    Blockgroesse,
}

/// Ein Konto, so wie es auf der Platte steht (ohne Klartext, natuerlich).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Konto {
    pub name: heapless::String<NAME_B>,
    pub rolle: Role,
    pub salt: [u8; 16],
    pub runden: u32,
    pub hash: [u8; 32],
}

// Der Vollstaendigkeit halber ohne Fremd-Crate: ein kleiner ASCII-Name.
// (Ein Eigenbau-Kurzspeicher — `alloc::string::String` taete es auch,
//  der Name bleibt hier aber bewusst ein feldlanges Wort.)
mod heapless {
    #[derive(Clone, PartialEq, Eq, Debug)]
    pub struct String<const N: usize> {
        daten: [u8; N],
        laenge: usize,
    }

    impl<const N: usize> String<N> {
        pub fn neu() -> Self {
            String {
                daten: [0u8; N],
                laenge: 0,
            }
        }
        pub fn als_str(&self) -> &str {
            // Nur ASCII gespeichert (`setze` prueft), daher gelingt die
            // Umwandlung stets; der Rest ist Sicherheitsanker, keine Regel.
            core::str::from_utf8(&self.daten[..self.laenge]).unwrap_or("")
        }
        pub fn setze(&mut self, s: &str) -> Result<(), super::NutzerFehler> {
            let b = s.as_bytes();
            if b.is_empty() || b.len() > N || !b.iter().all(|c| zeichen_ok(*c)) {
                return Err(super::NutzerFehler::NameUngueltig);
            }
            self.daten[..b.len()].copy_from_slice(b);
            self.daten[b.len()..].fill(0);
            self.laenge = b.len();
            Ok(())
        }
        pub fn laenge(&self) -> usize {
            self.laenge
        }
        pub fn bytes(&self) -> &[u8] {
            &self.daten[..self.laenge]
        }
        pub fn aus_bytes(b: &[u8]) -> Result<Self, super::NutzerFehler> {
            let mut s = Self::neu();
            s.setze(core::str::from_utf8(b).map_err(|_| super::NutzerFehler::NameUngueltig)?)?;
            Ok(s)
        }
    }

    fn zeichen_ok(c: u8) -> bool {
        c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-'
    }
}

/// Das Kontentop als Ganzes: lesen, schreiben, Konto anlegen, pruefen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kontentop {
    konten: alloc::vec::Vec<Konto>,
}

impl Kontentop {
    pub fn leer() -> Kontentop {
        Kontentop::default()
    }

    pub fn anzahl(&self) -> usize {
        self.konten.len()
    }

    pub fn konten(&self) -> &[Konto] {
        &self.konten
    }

    pub fn finde(&self, name: &str) -> Option<&Konto> {
        self.konten.iter().find(|k| k.name.als_str() == name)
    }

    /// Neues Konto: Name streng, Runden nicht unter der Kappe, Salt nicht
    /// leer — ein schwacher Datensatz wird gar nicht erst angelegt.
    pub fn fuege_hinzu(
        &mut self,
        name: &str,
        rolle: Role,
        salt: &[u8; 16],
        passwort: &[u8],
        runden: u32,
    ) -> Result<(), NutzerFehler> {
        let mut n = heapless::String::neu();
        n.setze(name)?;
        if self.konten.len() >= MAX_KONTEN {
            return Err(NutzerFehler::KontenVoll);
        }
        if self.konten.iter().any(|k| k.name == n) {
            return Err(NutzerFehler::NameVorhanden);
        }
        if !(kdf::RUNDEN_MIN..=kdf::RUNDEN_MAX).contains(&runden) || salt.iter().all(|b| *b == 0) {
            return Err(NutzerFehler::HaertungSchwach);
        }
        self.konten.push(Konto {
            name: n,
            rolle,
            salt: *salt,
            runden,
            hash: kdf::haerten(passwort, salt, runden),
        });
        Ok(())
    }

    /// Passwortpruefung gegen alle Konten (lineare Suche, konstante Zeit
    /// je Vergleich): Fund meldt Index und Rolle, nicht den Hash.
    pub fn pruefe(&self, passwort: &[u8]) -> Option<(usize, Role)> {
        for (i, k) in self.konten.iter().enumerate() {
            if kdf::gleich_kz(&kdf::haerten(passwort, &k.salt, k.runden), &k.hash) {
                return Some((i, k.rolle));
            }
        }
        None
    }

    /// Serialisierung in den Plattenblock — volle LBA, damit das
    /// Null-Reservat hinter dem CRC mitgeprueft werden kann.
    pub fn in_bytes(&self) -> [u8; rossblk::LBA_BYTES] {
        let mut b = [0u8; rossblk::LBA_BYTES];
        b[..4].copy_from_slice(&MAGIE);
        b[4] = FASSUNG;
        b[5] = self.konten.len() as u8;
        for (i, k) in self.konten.iter().enumerate() {
            let a = 8 + i * REKORD_B;
            b[a] = k.name.laenge() as u8;
            b[a + 1..a + 1 + k.name.laenge()].copy_from_slice(k.name.bytes());
            b[a + 25] = match k.rolle {
                Role::Admin => 0,
                Role::Standard => 1,
            };
            b[a + 26..a + 42].copy_from_slice(&k.salt);
            b[a + 42..a + 46].copy_from_slice(&k.runden.to_le_bytes());
            b[a + 46..a + 78].copy_from_slice(&k.hash);
        }
        let crc = rossblk::crc32(&b[..8 + MAX_KONTEN * REKORD_B]);
        let crc_feld = 8 + MAX_KONTEN * REKORD_B;
        b[crc_feld..crc_feld + 4].copy_from_slice(&crc.to_le_bytes());
        b
    }

    /// Strenge Lesung: alles Null heisst `Ok(None)` (frische Platte),
    /// jede andere Abweichung ist `Datensatz` — geraten wird nie. Das
    /// Reservat bis zur vollen LBA muss Null bleiben.
    pub fn aus_bytes(b: &[u8]) -> Result<Option<Kontentop>, NutzerFehler> {
        if b.len() != rossblk::LBA_BYTES {
            return Err(NutzerFehler::Datensatz);
        }
        if b.iter().all(|x| *x == 0) {
            return Ok(None);
        }
        if b[..4] != MAGIE || b[4] != FASSUNG {
            return Err(NutzerFehler::Datensatz);
        }
        let anzahl = b[5] as usize;
        if anzahl > MAX_KONTEN || b[6] != 0 || b[7] != 0 {
            return Err(NutzerFehler::Datensatz);
        }
        let crc_feld = 8 + MAX_KONTEN * REKORD_B;
        let crc = u32::from_le_bytes(
            b[crc_feld..crc_feld + 4]
                .try_into()
                .map_err(|_| NutzerFehler::Datensatz)?,
        );
        if rossblk::crc32(&b[..crc_feld]) != crc {
            return Err(NutzerFehler::Datensatz);
        }
        // Reservat hinter dem CRC muss Null sein — ein halber Schreib-
        // vorgang oder Datenmuell an dieser Stelle ist ein Grund.
        if b[crc_feld + 4..].iter().any(|x| *x != 0) {
            return Err(NutzerFehler::Datensatz);
        }
        let mut top = Kontentop::leer();
        for i in 0..anzahl {
            let a = 8 + i * REKORD_B;
            let l = b[a] as usize;
            if l == 0 || l > NAME_B {
                return Err(NutzerFehler::Datensatz);
            }
            let name = heapless::String::<NAME_B>::aus_bytes(&b[a + 1..a + 1 + l])?;
            if b[a + 1 + l..a + 25].iter().any(|x| *x != 0) {
                return Err(NutzerFehler::Datensatz);
            }
            let rolle = match b[a + 25] {
                0 => Role::Admin,
                1 => Role::Standard,
                _ => return Err(NutzerFehler::Datensatz),
            };
            let mut salt = [0u8; 16];
            salt.copy_from_slice(&b[a + 26..a + 42]);
            let runden = u32::from_le_bytes([b[a + 42], b[a + 43], b[a + 44], b[a + 45]]);
            if !(kdf::RUNDEN_MIN..=kdf::RUNDEN_MAX).contains(&runden)
                || salt.iter().all(|x| *x == 0)
            {
                return Err(NutzerFehler::Datensatz);
            }
            let mut hash = [0u8; 32];
            hash.copy_from_slice(&b[a + 46..a + 78]);
            if hash.iter().all(|x| *x == 0) {
                return Err(NutzerFehler::Datensatz);
            }
            if top.konten.iter().any(|k| k.name == name) {
                return Err(NutzerFehler::Datensatz);
            }
            top.konten.push(Konto {
                name,
                rolle,
                salt,
                runden,
                hash,
            });
        }
        Ok(Some(top))
    }

    /// Eine LBA schreiben und durch Ruecklesung bestaetigen — wie der
    /// Boot-Zustand gilt ein Satz erst, wenn die Bytes zurueckkommen.
    pub fn schreibe(&self, dev: &mut dyn BlockDevice, lba: u64) -> Result<(), NutzerFehler> {
        if dev.block_size() != rossblk::LBA_BYTES {
            return Err(NutzerFehler::Blockgroesse);
        }
        let puffer = self.in_bytes();
        dev.write_blocks(lba, &puffer)
            .map_err(|_| NutzerFehler::Io)?;
        let mut zurueck = [0u8; rossblk::LBA_BYTES];
        dev.read_blocks(lba, &mut zurueck)
            .map_err(|_| NutzerFehler::Io)?;
        if zurueck != puffer {
            return Err(NutzerFehler::Io);
        }
        Ok(())
    }

    pub fn lies(dev: &dyn BlockDevice, lba: u64) -> Result<Option<Kontentop>, NutzerFehler> {
        if dev.block_size() != rossblk::LBA_BYTES {
            return Err(NutzerFehler::Blockgroesse);
        }
        let mut puffer = [0u8; rossblk::LBA_BYTES];
        dev.read_blocks(lba, &mut puffer)
            .map_err(|_| NutzerFehler::Io)?;
        Self::aus_bytes(&puffer)
    }
}

/// Fehler in Blocklaenderuebersetzung (Io vom Trait) — kleine Bruecke.
impl From<BlockError> for NutzerFehler {
    fn from(_: BlockError) -> Self {
        NutzerFehler::Io
    }
}
