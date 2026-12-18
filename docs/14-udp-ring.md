# M3-4: IPv4/UDP/TCP — die Paketschicht und der Ringweg

`rossnet` trieb seit M2-15 den e1000 (Ringe, DMA, SLIRP-ARP). Dieses
Paket legt die **Schicht darüber**: `rossnet::paket` baut und liest
IPv4/UDP/TCP als reine `no_std`-Logik ohne Allokator, und das
`Steuerwerk` bekommt Datagramm-Pfade durch den echten Ring.
Der Stream-Auftritt (M3-5 `rossmedia`) kann damit kommen.

## Die Regeln der Paketschicht (`rossnet/src/paket.rs`)

* **Jede Zahl sitzt einmal richtig:** Header-Layouts nach RFC 791/768/793,
  Prüfsumme nach RFC 1071 — die Prüfung ist die Eigenschaft
  `pruefsumme(ueber dem fertigen Feld) == 0`, nicht ein Nachbau.
* **Längen werden gegeneinander geprüft:** Ethernet-Feld, IPv4-Gesamt-
  länge, UDP-Länge, Datenanfang — ein Widerspruch ist immer ein Grund
  (`LaengeWiderspruechlich`, `LaengeWiderspruchUdp`, `KopfSatzTcp`), nie
  ein Raten oder Abschneiden.
* **UDP-Prüfsumme 0 heißt „nicht berechnet“** (nur IPv4, RFC 768) — der
  Leser winkt durch und sagt es im Feld `geprueft`. Bei **TCP ist die
  Prüfsumme Pflicht** (RFC 793): 0 ist dort ein benannter Fehler.
* TCP liegt als **Segment-Schicht** bei (Bauen/Lesen mit Sequenz,
  Bestätigung, Fahnen, Fenster) — der Handshake-Zustandsautomat wohnt
  später darüber, wenn ein Verbraucher ihn braucht.

## Der Ringweg (`rossnet/src/treiber.rs`)

* `udp_abschicken(ziel_mac, marke, daten)` rechnet Köpfe und Prüfsummen
  und schiebt den Rahmen durch denselben Treibenpfad wie ARP
  (DD-Quittung inklusive). `udp_antwort_senden` dreht dafür nur die
  Marke um (`Marke::umdrehen`).
* `udp_abholen()` gibt **nur IPv4/UDP-Datagramme** heraus; ihr Inhalt
  liegt als eigenes Feld im `UdpFang` (keine Leihgabe an den Ring).
  Fremdverkehr ist Ballast und läuft still durch: andere Ether-Typen,
  ARP, **andere IPv4-Protokolle (ICMP, TCP)** und Stümper unter
  Kopflänge. Echtes UDP-Elend (Prüfsumme, Längen-Widerspruch) kommt als
  benannter `PaketFehler` heraus — der Zähler `empfangen` zählt alles.

## Beweisstufen

1. **Host-Goldproben** (`tests/paketgold.rs`, 11 Fälle): Roundtrips auf
   Byte-Ebene, Randfälle (leere Last, 1472/1473 Byte, Polster-Grenzen)
   und jede Ablehnung einzeln benannt — Schicht für Schicht.
2. **Mock-Betrieb** (`tests/mockbetrieb.rs`, 14 Fälle): Die SLIRP-Rolle
   ist um einen **Echo-Dienst auf Port 7** gewachsen — Datagramm hin,
   umgedreht zurück, durch TX- und RX-Ring, mit QEMU-Bremse
   (`flush_queue_timer`). Der Ballast-Fall legt ARP + Fremd-Typ + ICMP +
   TCP + Prüfsummen-Stümper **vor dem Anschalten** auf den Draht
   (`vorlegen`): der Leser überspringt vier, benennt den fünften.
3. **Echtes Blech** (`kernel/src/main.rs`, `udp_nachweis`): nach der
   ARP-Antwort sendet Ross ein UDP-Datagramm (10.0.2.15:5555 →
   10.0.2.2:7, 9 Byte) durch den echten Ring; die Abnahme verlangt
   `Netz (…): UDP-Rahmen draht — … DD quittiert`
   (`scripts/boot-qemu.sh`, alle drei Boote).

## Vier Lektionen

1. **Das Polster deckt die Prüfsumme nicht:** der erste Stümper-Test
   kippte „das letzte Byte“ — nach dem Polstern auf 60 Byte lag der
   Griff im Polster, die Prüfsumme blieb gültig und der Test hätte
   niemals etwas prüfen können. Datenanfang ist Offset 42
   (14+20+8); kippe **dort**. (Erst der Ring-Fall hat den Betrug
   entlarvt: „Ballast-Test findet ein Datagramm“.)
2. **Die Live-Antwort war ICMP, nicht UDP:** QEMUs User-Netz leitet
   Port 7 an den Host weiter, der Host antwortet mit *Port
   unreachable* — Ross' erster echter UDP-Empfang war Protokoll 1.
   Genau deshalb behandelt `udp_abholen` andere IPv4-Protokolle als
   Ballast: ein ICMP nebenbei darf den UDP-Leser nicht „fehlerhaft“
   machen. Regel: **wer einsortiert, verschluckt keinen Seitenverkehr.**
3. **Kein Echo-Dienst ist garantiert:** die Abnahme verlangt live nur
   Senden + DD-Quittung; Empfangstreue beweist der Mock mit Rolle.
   Eine acceptance-Kette, die von fremden Diensten abhängt, ist kein
   Beweis, sondern ein Wunsch.
4. **Leihen ist eins nach dem andern:** `Steuerwerk` hält `&mut Mock` —
   Tests, die währenddessen Rahmen einschleusen oder `gesendet` lesen,
   zerplatzen am Borrow-Checker. Muster: Verkehr **vorlegen** (trifft
   ein, sobald `RCTL.EN` geht) und Zustandsblicke erst nach
   `geraet_zurueck()` (bestehende Tests machten es genauso).

## Grenzen (bewusst)

- Kein TCP-Verbindungsaufbau (kein Zustand, kein Retransmit) — die
  Segment-Schicht ist da, der Automat folgt mit dem ersten Verbraucher.
- IPv4 ohne Fragmentierung (DF gesetzt); Rahmen > 1514 gehen nicht.
- Der 256-Byte-RX-Puffer begrenzt Datagramme auf 214 Byte Nutzdaten
  (`UDP_DATEN_MAX`); größere Ringe sind eine Ein-Zeilen-Stellschraube
  (`RCTL_SZ_2048`), wenn ein Verbraucher sie braucht.
- Keine IGMP/Multicast-Gruppe, kein DNS, kein Socket-Layer — Ross
  adressiert Marken, keine Prozesse. Der Socket-Layer gehört über die
  Domäne (`rossshell`), nicht in den Treiber-Crate.
