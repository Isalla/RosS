# Ross — Referenzen

Lesezugriff auf `.share/references/` (shared, unverändert lassen — nicht überschreiben).
Das Inhaltsverzeichnis dort: `.share/references/README.md` (Nummern = Katalog-Einträge,
meist `buch-<n>`-Links auf `http://localhost:8085/buch/<n>`; physisch in `books/<ordner>/`).

## Bücher-Katalog für Ross (nach Relevanz)

| Eintrag | Buch | Ross-Einsatz | ★ |
|---|---|---|---|
| os/41 | **Operating Systems: Three Easy Pieces (OSTEP)** | Kernel M0–M2: Virtualisierung, Speicher, Scheduler, I/O, Dateisysteme (Btrfs-Grundlagen) | ★★★ |
| books/rustprogramminglanguage3rdedition | The Rust Programming Language, 3rd ed. | Rust-Basis durchgehend (Kernel, Module, Apps) | ★★★ |
| dev/47 | Clean Architecture (Martin) | Modul-/Port-Grenzen, Schichten (§1/§2/§3) | ★★★ |
| books/softwarearchitecture_thehardparts | Software Architecture: The Hard Parts | Grenzentscheidungen, Konsistenz, Fehlerbehandlung (§2/§3/§5) | ★★★ |
| 51 | Learning API Styles | Design der Port-/ABI-Schnittstellen (provides/requires, §3) | ★★ |
| 58 | Generative AI in Action | KI-Modul M4 + System-Assistent (§20) + STT/TTS für §21 | ★★ |
| 50 | Real-Time 3D Graphics with WebGL2 | Render-Grundlagen für Compositor/egui + GPU (M5) | ★ |
| 62 | Hacking the Art of Reverse Engineering on ARMv8-A | späterer aarch64-/Konsole-Port (§14, nur 64-Bit) | ★ (später) |
| dev/20 | Learning Go Design Patterns | Muster-Referenz (Go-Beispiele, auf Rust übertragen) | ○ |
| 63 | Learning Game Programming with Unity/C# | kaum Ross-intern; ggf. Nützlich fürs Gaming-/Launcher-Modul (M7) | ○ |
| 57 | Docker in Action, 2nd ed. | Isolation-/Namespace-Konzepte (§6) | ○ |

Nicht relevant für Ross: `game-design/`, `comic/`, `materialbib/`, `story/`, `rollenspiel-regelnwerk.md`,
`konzept-papphocker.md`, `werkzeuge/` (andere Projekte).

## Fehlende Referenzen (optional nachrüsten)

- **UEFI/Boot**: UEFI-Spec + bootnahe Praxis-Lektüre (M0) — im Katalog nicht vorhanden.
- **Vulkan**: Vulkan-Kapitel in os/41 und 50 nur am Rand; für `gpu.compute` (M5) fehlt ein
  richtiges Vulkan-Buch. Online-Ressource: Vulkan Guide (vkguide.dev).

## Nutzung

Bücher bei Bedarf punktuell lesen (PDF/EPUB im jeweiligen Unterordner, meist `buch.pdf`).
Keine dieser Dateien verändern.
