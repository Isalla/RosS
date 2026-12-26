//! Ross-Modul-Mechanismus (M1) — Manifest, .rpp-Container, Signatur-Kette,
//! Policy-Broker, Lifecycle, Identitäten.
//!
//! Alles host-baubar und testbar ohne Fremd-Crates; der Krypto-Backend ist
//! über Traits austauschbar (Produktion: ed25519 + BLAKE3, sobald die Crates
//! freigegeben sind — Tests nutzen ein Toy-Backend, das NUR in Tests existiert).
//! Siehe docs/00-zielbild-de.md §5 (Scope/Teilen), §6 (Konten), §15 (Signatur-
//! kette/Lifecycle), §17 (Erststart-Consent), §22 (Andocken ≠ Hochprivilegierung).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod container;
pub mod depot;
pub mod identity;
pub mod ipc;
pub mod katalog;
pub mod krypto;
pub mod lifecycle;
pub mod manifest;
pub mod policy;
pub mod update;
pub mod zweckpruefung;

pub use container::{Digester, Entry, Package, SignatureVerifier, Signer};
pub use identity::{Role, User};
pub use katalog::DateiKatalog;
pub use krypto::{BeglaubigterVerifizierer, Ed25519Signer, Ed25519Verifier, Sha256Digester};
pub use lifecycle::{Module, State};
pub use manifest::{Manifest, Version};
pub use policy::{AllowList, Grant};
