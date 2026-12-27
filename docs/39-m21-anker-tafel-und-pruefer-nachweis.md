# 39 — M21: Anker-Tafel & Prüfer-Nachweis (S-10: Vertrauen gehört keiner einzelnen Person)

**Geöffnet 2026-12-27 — Grundsatzentscheidung, noch nicht gebaut.** Diese Notiz
legt fest, **wie Ross Vertrauen verwaltet**, wenn andere Teams eigene Pakete
beitragen: eine **Anker-Tafel mit Zweckbindung und Quorum** statt eines
einzigen eingebrannten Verlegerschlüssels, und — auf Idee des Autors —
**Prüfer-Unterschriften im Paket selbst**, damit nachvollziehbar ist, wer das
Paket gegengeprüft hat. Sie zieht die Folgerung aus dem offenen Punkt
Schlüsselverwahrung in [`docs/32`](32-m14-ereignisjournal.md) und ist die
Voraussetzung für M15 (`docs/33`), dessen „Verleger-Allowliste" genau diese
Tafel ist.

## Warum jetzt (der Befund)

RosS ist Open Source — aber die Vertrauenswurzel war zur Zeit dieses Entwurfs
eine **einzelne Person**:

```
kernel/src/main.rs   VERLAG_ANKER: [u8; 32]   ← eine eingebrannte Konstante
                     PublicKey::try_from(&VERLAG_ANKER[..])
                     Paket-Signatur gegen fremden Schlüssel ⇒ „Depot abgewiesen — KeinVerlag"
```
> Seit M21-2-A ist diese Wurzel die eingebrannte `STARTTAFEL` (ROSTAF, seq 1):
> der Verlagsanker steht als `update`-Anker darauf, der Schlüssel ist unverändert.

Andere Teams *können* heute schon bauen und signieren (`mkpaket.py` akzeptiert
jeden Secret) — ihr Paket gilt auf keinem RosS-Gerät. Das Projekt hinge an
einem Menschen und würde **mit ihm sterben**. Genau davor warnt Grundregel 5
nicht (die meldet nur Fehlwege), sondern der offene Punkt aus M14-3: **Wo
echte Geräte-Saamen leben und wer Anker ausgibt und widerruft, ist
unentschieden.** M21 entscheidet es — im Linux-Weg: bekannte Pflegepersonen,
hinterlegte Schlüssel, der Name haftet an der Signatur, und **keine Aufnahme
ohne dass andere Leute darüber geschaut und es für gut befunden haben**.

## Die drei Fragen — sauber getrennt (§17: Zweck ≠ Recht gilt auch hier)

| Frage | Wer entscheidet | Mittel |
|---|---|---|
| 1. Ist das Paket echt von Person X? | Maschine | Ed25519-Signatur (seit M13 real) |
| 2. Darf X auf diesem Gerät etwas? | **Menschen, vorher** | Anker-Tafel (diese Notiz) |
| 3. Wurde X's Code geprüft? | Reviewer (menschlich) | Prüfer-Nachweis im Paket — macht Prüfung **zuschreibbar**, nie **beweisbar** |

Ehrlich bleiben: Krypto kann Review **nicht ersetzen**. Sie kann einzig
beweisen: *„Schlüssel X hat am Kopf-Digest Y gutgeheißen"* — mehr nicht. Ob X
wirklich hingeschaut hat, bleibt Menschenverantwortlichkeit, wie `Reviewed-by:`
im Kernel — nur eben fälschungssicher und maschinell zählbar.

## Die Anker-Tafel

Eine **abgestufte, fortlaufend nummerierte Liste von Anker-Einträgen** auf der
State-Partition (direkt neben dem Journal, gleiche Rückgrat-Logik):

- **Eintrag:** Fingerabdruck (SHA-256), Public Key, **Zweck**
  (`update` · `modul` · `akte` · `pruefung` · `tafel`), gültig ab / bis,
  Quorum-flag. **Zweckbindung** nutzt die vorhandene `zweckpruefung`:
  ein Modul-Signer kann nie ein System-Update signieren, ein
  Akten-Signer (M14) nie irgendetwas freigeben.
- **Tafel-Versionen** sind als Ganzes signiert und tragen eine `seq` —
  eine **ältere** Tafel wird fail-closed abgelehnt (kein Rückspiel alter
  Vertrauensstände), jeder Tafel-Wechsel geht als Satz ins Journal (S-3:
  auch dieser Fehlweg bleibt spürbar).
- **Änderungen brauchen Quorum, nicht den Gründer:** ein Änderungs-Befehl
  (Eintrag hinzufügen / sperren / verfallen lassen) gilt nur mit **N von M**
  gültigen Signaturen von Anker-Inhabern mit Zweck `tafel` (Startvorschlag
  3 von 5, Zahl ist offener Punkt). Damit kann **auch der Autor dieser Zeilen**
  die Tafel nicht allein kippen oder kapern — das ist der eigentliche
  „überlebt den Gründer"-Schalter.
- **Widerruf** läuft über die bestehende Sperrliste (erprobter Pfad seit M13):
  Schlüssel kompromittiert ⇒ Anker wird gesperrt (Quorum), fail-closed,
  Journal-Eintrag. Ein gesperrter Anker prüft nichts mehr, seine
  **Prüfer-Unterschriften an bereits aufgenommenen Paketen bleiben lesbar**
  (Historie) gelten aber nicht mehr für neue Zulassungen.
- **Erstbefüllung:** beim Werden des Geräts liegt die Starttafel auf dem
  Medium (Werden = der eine Vertrauensmoment, wie bei Linux die
  Distro-Keyring-Presse). Kein Web-of-Trust, keine automatische Anleihe:
  **eine Signatur erzeugt niemals Vertrauen, sie verbraucht es.**
- **Unlesbare/beschädigte Tafel ⇒ alles fremde bleibt draußen** (fail-closed);
  Update aus dem Rescue-Pfad bleibt als einziger Ausweg bestehen.

## Prüfer-Nachweis im Paket (die Idee: wer hat gegengeprüft?)

Jede Gegenprüfung legt eine **Prüf-Urkunde** ans Paket (Ring von Urkunden
neben der Verleger-Signatur im Manifest):

```
ROSPRV · Paket-Digest (SHA-256 über Inhalt) · Prüfzweck · Zeitstempel · Ed25519-Signatur des Prüfers
```

Maschinell erzwungen (`BeglaubigterVerifizierer`, M13/§13: Prüfung ≠
Beglaubigung):

1. Prüfer-Signatur echt **und** Prüfer-Anker gültig mit Zweck `pruefung`;
2. **Digest passt zum Paketinhalt** — nachträgliche Änderung macht jede
   Urkunde ungültig (wie bei der Akte in M14);
3. **Der Autor zählt nicht als eigener Prüfer** — die Schlüsselpaare von
   Manifest-Verleger und Prüfern müssen verschieden sein;
4. Zählregel der Zulassung (wie viele unabhängige Prüfer ein Paket braucht,
   nach Zweck gestaffelt) ist Teil der M15-Pforte, nicht dieses Dokuments —
   hier wird nur die **Nachweisbarkeit** gelegt.

Zeitstempel-Ehrlichkeit: Ross hat **keine vertrauenswürdige Uhr**; der
Zeitstempel in einer Urkunde ist eine **Behauptung des Prüfers**, kein Beweis.
Der Beweis ist das Tripel *(Schlüssel, Digest, Signatur)*.

## Nutzer-Souveränität (S-5) — niemand importiert still Vertrauen

Der Betreiber eines Geräts kann **eigene Anker** setzen (TOFU wie bei SSH):
die Konsole zeigt den Fingerabdruck vollständig, eine Bestätigung per Taste
nimmt ihn auf — genau das Muster, das M14-3 für den Exportbefehl gebaut hat.
Eigene Anker stehen in einem **getrennten Feld** und werden durch
Tafel-Aktualisierungen nie still ersetzt oder gelöscht. Der `akte`-Anker aus
M14-3 bleibt davon unberührt: Export ist **Beweis**, nicht **Zulassung**.

## Was das ausdrücklich NICHT ist

- **Kein Netzwerk-Dienst**: keine Anker-Distribution über Netz, kein
  Auto-Update der Tafel, kein Hochladen von Prüfungen (S-5/V5 wie bei M14).
  Tafel und Urkunden sind **Dateien auf Medien**.
- **Kein Qualitätsautomat**: die Urkunde beweist Zuschreibung, nicht Sorgfalt.
- **Kein Schlüsselrotations-Protokoll** über gültig-ab/bis und Sperrung
  hinaus — wer einen Saamen verliert, scheidet aus der Tafel aus (Quorum-
  Befehl), das ist der ganze Mechanismus.

## Abnahmeumfang (spätere Meilensteinarbeit, vorgemerkt)

- **Host:** Tafel-Parser mit Quorum — 2 von 5 ⇒ abgelehnt, 3 von 5 ⇒ gilt;
  alte `seq` ⇒ abgelehnt; gesperrter Anker ⇒ abgelehnt und genannt;
  Urkunden-Prüfung: Digest-Abweichung, Prüfer == Autor, fremder Zweck ⇒ je
  benannter Grund.
- **QEMU-Boot (Doppelboot wie M14-3):** Paket von **fremdem Team-Anker**
  signiert, mit zwei echten Prüfer-Urkunden ⇒ Pforte lässt zu; ein Prüfer
  fehlt / Schlüssel widerrufen ⇒ Absage benennt den Grund und **schreibt
  Journal-Satz**. Starttafel defekt ⇒ nichts Fremdes startet (fail-closed).

## Stand — Meilensteinarbeit

| Paket | Inhalt | Abnahme | Stand |
|---|---|---|---|
| **M21-1** · **Host-Kern** | neuer Crate `rossanker` (`no_std`, `forbid(unsafe_code)`, nur `rosslib`, kein I/O): **`tafel`** — ROSTAF-Format (Kopf mit `seq`/Quorum, zweckgebundene Einträge mit Frist und Flag-Bits, Signatur-Sektion), Parser `lese_tafel` streng fail-closed (fremde Magie/Fassung, Kürzung, Restbytes, unbekannte Kennung/Bits, Duplikate, toter Briefwechsel `N > M` ⇒ Formatfehler); Geltung getrennt davon: `genesis_pruefen` (gegen eingebrannte Startliste, `seq` muss 1 sein) und `tausch_pruefen` (nur Signaturen quorumfähiger, nicht gesperrter `tafel`-Anker der **alten** Tafel, Schwelle `alt.quorum()` — die neue senkt sich nicht selbst); unechte Signatur ⇒ benannter `SignaturFalsch(j)`, nie verpuffendes „zu wenige”. **`urkunde`** — ROSPRV-Urkunde (144 B: Paket-Digest, Prüfzweck, Zeitstempel, Prüfer-Schlüssel, Ed25519 über Marker ‖ Felder); `pruefen` in beweisender Reihenfolge (Bindung → Echtheit → Autoren-Ausschluss → Grundlage Zweck `pruefung`/Sperre/Frist); `zaehle_pruefen` zählt unabhängig (Duplikat ⇒ `Doppeleintrag`, jede Absage nennt Grund und Index). Fristen **nur** bei mitgegebener echter Zeit (`Option<u64>` — Ross hat keine vertrauenswürdige Uhr) | **Host-Unit-Tests (20 grün):** 3 von 5 gilt / 2 von 5 abgelehnt; fremder Unterzeichner unterschreibt echt, zählt aber nicht; `seq`-Rücklauf benannt; Wechsel nimmt neuen Anker auf; Quorum senkt sich nicht selbst; Gesperrter zählt nicht; gekippeltes Signatur-Byte ⇒ `SignaturFalsch(2)`; Urkunden: Zweck/Digest-Bindung, Autor ≠ Prüfer, Fremd/Gesperrt/ZweckFehlt je benannt, Zeitstempel-Tausch bricht Signatur, Digest-Tausch bricht Signatur **und** Bindung; Format-Grenzen (Kürzung, Rest, Magie, Kennung, Bits, Duplikat, Frist `ab ≥ bis`) ⇒ Ablehnung. Clippy Host **und** UEFI `-D warnings` clean; UEFI-Build läuft (`no_std`-fähig bewiesen); Workspace-Tests grün; rustfmt clean | ✅ |
| **M21-2-A** · **Starttafel als Root** | eingebrannte `STARTTAFEL` (ROSTAF seq 1) ersetzt `VERLAG_ANKER` als **einzige** Wurzel: `update`-Anker = Verlagschlüssel (unverändert), `tafel`-Anker = Verwaltung (Platzhalter-Saame, s. offene Punkte); Verifizierer und Verlegerliste tafel-getrieben, Absagen benannt (§17) | Unit: `rossanker/tests/starttafel.rs` (Wurzel fest verglichen, Zweckbindung, Wechsel braucht Verwaltungssignatur); QEMU: `journal-qemu.sh` + `akte-qemu.sh` grün — fremd-signiertes Depot bleibt abgewiesen, Verkettung ok, seq-Folge über Boot 2 bewiesen | ✅ |
| **M21-2-B** · **Wechsel-Pforte + QEMU** | TOFU-Betreiber-Anker nach S-5, Pforten-Prüfung gegen Tafel + Urkunden-Zählung, Journal-Satz bei jeder Zulassung/Absage | QEMU-Doppelboot wie M14-3 (fremder Anker + zwei echte Urkunden ⇒ Einlass; ein Prüfer fehlt / widerrufen ⇒ benannte Absage + Journal-Satz; defekte Starttafel ⇒ nichts Fremdes startet) | ⬜ |

## Offene Punkte (nicht als erledigt ausgebucht)

1. **Starttafel-Besetzung**: wer sind die ersten M Anker-Inhaber, und wie ist
   ihr Saamen verwahrt (Offline-Saamen, Papier-Fingerabdruck)?
2. **Quorum-Zahlen** je Zweck (3/5-Vorschlag nur für `tafel`).
3. **Zählregel der Zulassung** (wie viele `pruefung`-Urkunden je Paketklasse)
   — gehört in die M15-Pforte.
4. Der **Platzhalter-Anlagen-Saame** aus M14-3 (`BEWEIS_GEHEIM_ANLAGE`) wird
   von M21 abgelöst: `akte`-Anker kommen dann **aus der Tafel**, nicht aus
   Quelltext-Konstanten.

## Bezug zu Bestand und Toren

`rosslib::ed25519`/`sha` (M13, S-1 ✅) · `BeglaubigterVerifizierer` (Prüfung ≠
Beglaubigung, §13-Tor M13/5) · `zweckpruefung` (M12, `docs/30`) · Sperrliste
(Revocation-Pfad seit M13) · `pruefakte --anker <hex>` (übt Anker-Fremdprüfung
seit M14-3) · `mkpaket.py` (Signier-Spur beliebig vieler Schlüssel) ·
Journal-Satz-Pflicht (S-3, M14 ✅). **Erster Verbraucher ist M15**
(Ausführungspforte): ihre Allowliste **ist** diese Tafel. Meilenstein-Gate
(§13): jede Vertrauensänderung nennt Zweck und Quorum — oder benennt die
Lücke ehrlich.
