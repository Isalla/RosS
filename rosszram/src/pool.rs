//! Der komprimierte RAM-Pool (§7: „zRAM zuerst").
//!
//! Ein Pool hat sein Byte-Budget von Geburt an — er wächst nie über es
//! hinaus. Volles Budget ist ein Ergebnis, keine Ausnahme: Der Aufrufer
//! (später der Seiten-Auslagerer) holt [`Zram::evict_candidates`] und
//! schiebt die Seiten in die Scratch-Partition ([`crate::scratch`]).

use crate::lz77;
use alloc::vec;
use alloc::vec::Vec;

/// Pool-Maße — einmal gewaehlt, nie uberschritten.
#[derive(Copy, Clone, Debug)]
pub struct Config {
    /// Hartes Byte-Budget fuer alle abgelegten (komprimierten) Datensaetze.
    pub budget_bytes: usize,
    /// Maximale Seitenzahl (Adressraum der Slot-Tabelle).
    pub max_pages: usize,
}

/// Wie eine Seite liegt.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum StoredAs {
    /// Komprimierter Rahmen — kleiner als die Seite.
    Compressed,
    /// Unkomprimiert — die Kompression hat nichts gewonnen.
    Raw,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum PoolError {
    /// Seitenzahl außerhalb des Adressraums.
    OutOfRange,
    /// Seite ist nicht belegt.
    Empty,
    /// Ausgabepuffer kleiner als die Originalseite.
    BadLength,
    /// Wuerde das Budget sprengen — erst verdraengen, dann erneut versuchen.
    OverBudget,
    /// Interner Rahmen dekodiert nicht — der Pool sollte nie so weit kommen;
    /// angegriffene Daten erreichen ihn nicht, weil er nur selbst schreibt.
    Corrupt,
}

enum Slot {
    Empty,
    Used {
        data: Vec<u8>,
        raw_len: usize,
        kind: StoredAs,
        last_use: u64,
    },
}

/// Zahlen fuer Berichte (Einstellungen, `ross top` spaeter).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Stats {
    pub pages_used: usize,
    pub stored_bytes: usize,
    pub budget_bytes: usize,
    pub raw_pages: usize,
    pub compressed_pages: usize,
    /// Summe der Originalgroessen — davon geteilt ergibt sich die Wirkung.
    pub raw_total: usize,
}

struct Belegt {
    last_use: u64,
    page: usize,
    stored: usize,
}

/// Komprimierter RAM-Swap: Seiten hinein, Rahmen heraus, LRU-Ordnung.
pub struct Zram {
    slots: Vec<Slot>,
    budget: usize,
    used: usize,
    tick: u64,
    raw_pages: usize,
    compressed_pages: usize,
    raw_total: usize,
}

impl Zram {
    pub fn new(cfg: Config) -> Self {
        Zram {
            slots: core::iter::repeat_with(|| Slot::Empty)
                .take(cfg.max_pages)
                .collect(),
            budget: cfg.budget_bytes,
            used: 0,
            tick: 0,
            raw_pages: 0,
            compressed_pages: 0,
            raw_total: 0,
        }
    }

    /// Seitengrenze des Adressraums.
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Belegte Bytes (Rahmen, nie Originalgroesse).
    pub fn used_bytes(&self) -> usize {
        self.used
    }

    /// Seite ablegen (ersetzt eine bestehende). Komprimierung wird
    /// versucht; was nicht schrumpft, liegt roh.
    pub fn store(&mut self, page: usize, data: &[u8]) -> Result<StoredAs, PoolError> {
        if page >= self.slots.len() {
            return Err(PoolError::OutOfRange);
        }
        let mut buf = vec![0u8; data.len()];
        let (buf, kind) = match lz77::encode(data, &mut buf) {
            Some(n) if n < data.len() => {
                buf.truncate(n);
                (buf, StoredAs::Compressed)
            }
            _ => {
                buf.clear();
                buf.extend_from_slice(data);
                (buf, StoredAs::Raw)
            }
        };
        let neu = buf.len();
        self.tick += 1;
        let alt = core::mem::replace(&mut self.slots[page], Slot::Empty);
        let (alt_stored, alt_raw, alt_kind) = match &alt {
            Slot::Used {
                data,
                raw_len,
                kind,
                ..
            } => (data.len(), *raw_len, Some(*kind)),
            Slot::Empty => (0, 0, None),
        };
        if self.used - alt_stored + neu > self.budget {
            self.slots[page] = alt; // unveraendert zurueck — Anfrage war unmoeglich
            return Err(PoolError::OverBudget);
        }
        self.used = self.used - alt_stored + neu;
        self.raw_total = self.raw_total - alt_raw + data.len();
        if let Some(k) = alt_kind {
            match k {
                StoredAs::Raw => self.raw_pages -= 1,
                StoredAs::Compressed => self.compressed_pages -= 1,
            }
        }
        match kind {
            StoredAs::Raw => self.raw_pages += 1,
            StoredAs::Compressed => self.compressed_pages += 1,
        }
        self.slots[page] = Slot::Used {
            data: buf,
            raw_len: data.len(),
            kind,
            last_use: self.tick,
        };
        Ok(kind)
    }

    /// Seite zurueckholen; beruehrt sie (LRU-Aktualisierung).
    pub fn load(&mut self, page: usize, out: &mut [u8]) -> Result<usize, PoolError> {
        let Slot::Used {
            data,
            raw_len,
            kind,
            last_use,
        } = self.slots.get_mut(page).ok_or(PoolError::OutOfRange)?
        else {
            return Err(PoolError::Empty);
        };
        if out.len() < *raw_len {
            return Err(PoolError::BadLength);
        }
        let geschrieben = match kind {
            StoredAs::Raw => {
                out[..*raw_len].copy_from_slice(data);
                *raw_len
            }
            StoredAs::Compressed => {
                lz77::decode(data, &mut out[..*raw_len]).map_err(|_| PoolError::Corrupt)?
            }
        };
        if geschrieben != *raw_len {
            return Err(PoolError::Corrupt);
        }
        self.tick += 1;
        *last_use = self.tick;
        Ok(geschrieben)
    }

    /// Seite vergessen; `true`, wenn sie belegt war.
    pub fn forget(&mut self, page: usize) -> bool {
        if page >= self.slots.len() {
            return false;
        }
        let alt = core::mem::replace(&mut self.slots[page], Slot::Empty);
        match alt {
            Slot::Empty => false,
            Slot::Used {
                data,
                raw_len,
                kind,
                ..
            } => {
                self.used -= data.len();
                self.raw_total -= raw_len;
                match kind {
                    StoredAs::Raw => self.raw_pages -= 1,
                    StoredAs::Compressed => self.compressed_pages -= 1,
                }
                true
            }
        }
    }

    /// LRU-Kandidaten in Vertreibungsreihenfolge (aelterste zuerst, bei
    /// Gleichstand die kleinere Seitenzahl), bis `want_bytes` frei wuerde.
    /// Veraendert nichts — der Aufrufer entscheidet und ruft
    /// [`Zram::forget`] auf.
    pub fn evict_candidates(&self, want_bytes: usize) -> Vec<usize> {
        let mut belegt: Vec<Belegt> = Vec::new();
        for (p, slot) in self.slots.iter().enumerate() {
            if let Slot::Used { data, last_use, .. } = slot {
                belegt.push(Belegt {
                    last_use: *last_use,
                    page: p,
                    stored: data.len(),
                });
            }
        }
        belegt.sort_by(|a, b| a.last_use.cmp(&b.last_use).then(a.page.cmp(&b.page)));
        let mut frei = 0usize;
        let mut out = Vec::new();
        for b in belegt {
            if frei >= want_bytes {
                break;
            }
            out.push(b.page);
            frei += b.stored;
        }
        out
    }

    pub fn stats(&self) -> Stats {
        Stats {
            pages_used: self.raw_pages + self.compressed_pages,
            stored_bytes: self.used,
            budget_bytes: self.budget,
            raw_pages: self.raw_pages,
            compressed_pages: self.compressed_pages,
            raw_total: self.raw_total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_seite(muster: &[u8]) -> Vec<u8> {
        let mut seite = Vec::new();
        while seite.len() < 4096 {
            seite.extend_from_slice(muster);
        }
        seite.truncate(4096);
        seite
    }

    #[test]
    fn store_load_forget_und_zahlen() {
        let mut pool = Zram::new(Config {
            budget_bytes: 64 * 1024,
            max_pages: 8,
        });
        assert_eq!(pool.capacity(), 8);
        let seite = text_seite(b"zram ");
        assert_eq!(pool.store(2, &seite), Ok(StoredAs::Compressed));
        assert_eq!(pool.store(5, &seite), Ok(StoredAs::Compressed));
        let s = pool.stats();
        assert_eq!(s.pages_used, 2);
        assert_eq!(s.raw_total, 8192);
        assert!(
            s.stored_bytes < 2048,
            "komprimiert muss klein sein: {}",
            s.stored_bytes
        );
        assert_eq!(pool.used_bytes(), s.stored_bytes);

        let mut raus = vec![0u8; 4096];
        assert_eq!(pool.load(2, &mut raus).expect("laedt"), 4096);
        assert_eq!(raus, seite);
        assert!(pool.forget(2));
        assert!(!pool.forget(2));
        assert_eq!(pool.load(2, &mut raus), Err(PoolError::Empty));
        assert_eq!(pool.stats().pages_used, 1);
    }

    #[test]
    fn ersatz_gleicher_seite_zaehlt_einmal() {
        let mut pool = Zram::new(Config {
            budget_bytes: 64 * 1024,
            max_pages: 4,
        });
        let a = text_seite(b"alt ");
        let b = text_seite(b"neu ");
        pool.store(1, &a).expect("passt");
        let vor = pool.used_bytes();
        pool.store(1, &b).expect("passt");
        assert_eq!(pool.stats().pages_used, 1);
        assert!(pool.used_bytes() <= vor + b.len());
        let mut raus = vec![0u8; 4096];
        pool.load(1, &mut raus).expect("laedt neu");
        assert_eq!(raus, b);
    }

    #[test]
    fn budget_ist_hart_und_luegt_nicht() {
        let mut pool = Zram::new(Config {
            budget_bytes: 4096,
            max_pages: 4,
        });
        let gut = text_seite(b"x");
        pool.store(0, &gut).expect("klein genug");
        let vor = pool.used_bytes();
        // Unkomprimierbare Zufallsseite in 4096 Budget passt nie ganz —
        // der Store muss ablehnen und den alten Zustand behalten.
        let mut zufall = vec![0u8; 4096];
        for (i, b) in zufall.iter_mut().enumerate() {
            *b = (i as u64).wrapping_mul(2654435761).wrapping_shr(13) as u8;
        }
        match pool.store(1, &zufall) {
            Err(PoolError::OverBudget) => {}
            Err(e) => panic!("erwartet OverBudget, kam {e:?}"),
            Ok(k) => {
                // Falls doch komprimiert und klein: Zustand muss trotzdem
                // gueltig sein.
                assert_eq!(k, StoredAs::Compressed);
            }
        }
        assert!(
            pool.used_bytes() <= 4096,
            "Budget uberschritten: {}",
            pool.used_bytes()
        );
        assert!(pool.used_bytes() == vor || pool.stats().pages_used == 2);
    }

    #[test]
    fn lru_reihenfolge_beruecksichtigt_beruehrung() {
        let mut pool = Zram::new(Config {
            budget_bytes: 64 * 1024,
            max_pages: 4,
        });
        pool.store(0, &text_seite(b"null ")).expect("passt");
        pool.store(1, &text_seite(b"eins ")).expect("passt");
        let mut raus = vec![0u8; 4096];
        pool.load(0, &mut raus).expect("belebt 0");
        // 1 ist jetzt die aelteste Seite — sie muss zuerst weichen.
        assert_eq!(pool.evict_candidates(1), vec![1]);
        assert_eq!(pool.evict_candidates(usize::MAX), vec![1, 0]);
        // Nach Vergessen und neuem Store ist 0 die aelteste — ein frischer
        // Store kann eine belebte Seite nicht ueberholen.
        pool.forget(1);
        pool.store(2, &text_seite(b"zwei ")).expect("passt");
        assert_eq!(pool.evict_candidates(1), vec![0]);
        assert_eq!(pool.evict_candidates(usize::MAX), vec![0, 2]);
    }

    #[test]
    fn grenzen_sind_fehler_statt_panic() {
        let mut pool = Zram::new(Config {
            budget_bytes: 8192,
            max_pages: 2,
        });
        assert_eq!(pool.store(2, b"x"), Err(PoolError::OutOfRange));
        assert_eq!(pool.load(2, &mut [0u8; 4]), Err(PoolError::OutOfRange));
        assert!(!pool.forget(2));
        assert_eq!(pool.load(0, &mut [0u8; 1]), Err(PoolError::Empty));
        pool.store(0, b"hllo").expect("klein");
        assert_eq!(pool.load(0, &mut [0u8; 3]), Err(PoolError::BadLength));
    }
}
