//! Paketpruefung des Rescue-Builds (§9: „Pakete nachladen (signiert)").
//!
//! Der Rescue-Build lädt kein blindes Byte auf ein Medium: das Netz mag
//! die Bytes bringen, **geprüft** wird hier — Signatur, dann Struktur,
//! dann Deskriptor, in dieser Reihenfolge und ohne Seitenwirkungen. Ein
//! Fund wird erst zur Freigabe, wenn alle drei Stufen zustimmen; jeder
//! Fehlschlag benennt die Stufe.
//!
//! Die Krypto-Backend sind wie im Kernel-Depot-Pfad eingesetzt (Platzhalter
//! bis zur Krypto-Freigabe, docs/08) — die MECHANIK ist real und wird am
//! Host mit Goldproben geprueft.

use alloc::string::{String, ToString};
use rossmod::container::{Digester, Package, SignatureVerifier};
use rossmod::manifest::Version;
use rossmod::update::{parse_descriptor, Target, UpdateError};

#[derive(PartialEq, Eq, Debug)]
pub enum PaketFehler {
    /// Signatur verworfen — das Paket bindet nicht an den erklaerten Schluessel.
    Signatur,
    /// Container-Struktur unlesbar (Magie, Laengen, Eintraege).
    Struktur,
    /// Deskriptor unlesbar — der Inhalt sagt nicht, was er ist.
    Deskriptor(UpdateError),
}

/// Was eine gelungene Pruefung ergibt: Name, Version, Nonce, Ziel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Freigabe {
    pub name: String,
    pub version: Version,
    pub nonce: u64,
    pub ziel: Target,
}

/// Die drei Stufen in fester Reihenfolge: Signatur → Struktur → Deskriptor.
/// Ohne Pruefsummenstufe — die transportiert der Aufrufer (Netzweg), hier
/// geht es um Bindung und Bedeutung.
pub fn pruefen<V: SignatureVerifier, D: Digester>(
    bytes: &[u8],
    name: &str,
    verifizierer: &V,
    digest: &D,
) -> Result<Freigabe, PaketFehler> {
    Package::verify_signature(bytes, verifizierer, digest).map_err(|_| PaketFehler::Signatur)?;
    let inhalt = Package::inspect(bytes).map_err(|_| PaketFehler::Struktur)?;
    let text = core::str::from_utf8(&inhalt.manifest)
        .map_err(|_| PaketFehler::Deskriptor(UpdateError::BadSyntax { line: 0 }))?;
    let m = parse_descriptor(text).map_err(PaketFehler::Deskriptor)?;
    Ok(Freigabe {
        name: name.to_string(),
        version: m.version,
        nonce: m.nonce,
        ziel: m.target,
    })
}
