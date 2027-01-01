#!/usr/bin/env python3
"""Ross M3-7d: Tastenfolge durch QMP in den Gast tippen.

Ein Screenshot-Beweis ist nur so gut wie seine Eingabe: der Login-Nachweis
braucht echte Zeichenfolgen (Name, Enter, Kennwort, Enter), nicht nur eine
Taste. Diese Datei schreibt eine Folge von Tokens ueber eine einzige
QMP-Verbindung und haelt zwischen den Anschlaegen eine kleine Pause — die
Firmware pollt ConIn alle 10 ms, und QEMU legt make+break sofort ab; ohne
Pause ueberliefe der Puffer.

Nutzung:
    qmp-tippen.py <qmp.sock> [--pause MS] --wort anna --ret \
                  --wort sicher-geheim --ret
    qmp-tippen.py <qmp.sock> --serial <serial.log> \
                  --pro-anschlag "ueber Ross' xHCI" --wort anna --ret

Tokens:  --wort TEXT  Zeichen fuer Zeichen tippen
         --ret         Enter
         --pause MS    Pause (setzt die Grundpause von 60 ms neu)
         --serial PFAD           Gast-Protokoll, in dem jeder Anschlag
                                 selbst bestätigt wird
         --pro-anschlag MUSTER   Zeilenmuster, dessen Zuwachs den Anschlag
                                 bestätigt (nur zusammen mit --serial)
         --bestaetigung SEK      Budget je Anschlag (Standard 10)

Unbekannte Zeichen sind ein Fehler, kein Rateversuch: lieber bricht der
Beweis ab, als dass er etwas beweist, das nicht getippt wurde.

Mit --serial kippt der Takt von blind auf kausal: Der blinde 60-ms-Takt
verliert Anschlaege, wenn der Gast langsamer abholt, als QEMU Berichte
nachlegt (beobachtet als genau ein fehlender Endanschlag im M18-Lauf) —
und der Beweis wuesste davon nichts. Stattdessen wartet jeder Anschlag
auf seine eigene Protokollzeile; bleibt sie aus, bricht das Tippen mit
dem Namen des Anschlags ab, der nie ankam.
"""
import json
import socket
import sys
import time

# QEMU-Key-Namen (QKeycode-Qcodes) fuer die Zeichen, die Ross' Konten
# kennen: a-z 0-9 _ - und die Steueraste Enter. Grossbuchstaben und der
# Unterstrich kommen uber die Shift-Kombination.
TASTEN = {
    " ": "spc",
    "-": "minus",
    ".": "dot",
    ",": "comma",
    "/": "slash",
    "=": "equal",
}


def taste(f):
    """Eine Taste als QEMU-Key-Name; None, wenn unmöglich."""
    if f.isalpha():
        return f.lower() if f.islower() else "shift-" + f.lower()
    if f.isdigit():
        return f
    if f == "_":
        return "shift-minus"
    return TASTEN.get(f)


def ruf(w, r, befehl, argumente=None):
    msg = {"execute": befehl}
    if argumente:
        msg["arguments"] = argumente
    w.write(json.dumps(msg) + "\n")
    w.flush()
    while True:
        zeile = r.readline()
        if not zeile:
            raise SystemExit(f"QMP: Verbindung vor Antwort von {befehl} beendet")
        m = json.loads(zeile)
        if m.get("event") is None and ("return" in m or "error" in m):
            return m


def sende(w, r, key):
    """Erst QMP, dann HMP — dieselbe Erfahrung wie qmp-shot.py: diese
    QEMU-Fassung kennt sendkey nicht als QMP-Befehl, human-monitor-command
    wirkt dagegen."""
    m = ruf(w, r, "sendkey", {"key": key})
    if "error" in m:
        h = ruf(
            w, r, "human-monitor-command", {"command-line": f"sendkey {key}"}
        )
        if "error" in h:
            raise SystemExit(
                f"Taste {key!r} nicht uebergeben: QMP {json.dumps(m['error'])} / "
                f"HMP {json.dumps(h['error'])}"
            )


def zaehlung(pfad, muster):
    """Wie oft das Muster schon im Gast-Protokoll steht (0, wenn die Datei
    noch nicht existiert — der Boot hat dann einfach noch nichts gemeldet)."""
    try:
        with open(pfad, "rb") as datei:
            codiert = muster.encode()
            return sum(1 for zeile in datei if codiert in zeile)
    except FileNotFoundError:
        return 0


def warte_auf_anschlag(pfad, muster, vorher, key, budget):
    """Der Anschlag gilt erst als getippt, wenn das Gast-Protokoll eine
    neue Zeile dazu sagt. Sonst: Abbruch mit dem Namen des Anschlags."""
    grenze = time.monotonic() + budget
    while time.monotonic() < grenze:
        if zaehlung(pfad, muster) > vorher:
            return
        time.sleep(0.02)
    raise SystemExit(
        f"Anschlag {key!r} wurde nicht bestaetigt: kein Zuwachs von "
        f"{muster!r} in {pfad} innerhalb {budget:g} s — der Beweis haelt "
        "nicht, was er zu zeigen scheint"
    )


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__.split("Nutzung:")[1].strip())
    sock = sys.argv[1]
    arg = sys.argv[2:]
    pause = 0.06
    serial = None
    muster = None
    bestaetigung = 10.0
    anschlaege = []
    i = 0
    while i < len(arg):
        flag = arg[i]
        if flag == "--pause":
            pause = int(arg[i + 1]) / 1000.0
            i += 2
        elif flag == "--serial":
            serial = arg[i + 1]
            i += 2
        elif flag == "--pro-anschlag":
            muster = arg[i + 1]
            i += 2
        elif flag == "--bestaetigung":
            bestaetigung = float(arg[i + 1])
            i += 2
        elif flag == "--ret":
            anschlaege.append("ret")
            i += 1
        elif flag == "--wort":
            text = arg[i + 1]
            for zeichen in text:
                key = taste(zeichen)
                if key is None:
                    raise SystemExit(
                        f"Zeichen {zeichen!r} hat keinen QEMU-Key-Namen — "
                        "Beweis abgebrochen statt geraten"
                    )
                anschlaege.append(key)
            i += 2
        else:
            raise SystemExit(f"unbekanntes Token: {flag}")
    if not anschlaege:
        raise SystemExit("nichts zu tippen")
    if (serial is None) != (muster is None):
        raise SystemExit(
            "--serial und --pro-anschlag sind ein Paar: kausales Tippen "
            "braucht Protokoll und Muster, eines von beiden ist geraten"
        )

    s = socket.socket(socket.AF_UNIX)
    s.settimeout(20)
    s.connect(sock)
    r = s.makefile("r")
    w = s.makefile("w")
    json.loads(r.readline())  # Beguessigungszeile
    ruf(w, r, "qmp_capabilities")
    for key in anschlaege:
        vorher = zaehlung(serial, muster) if serial else 0
        sende(w, r, key)
        if serial:
            warte_auf_anschlag(serial, muster, vorher, key, bestaetigung)
        else:
            time.sleep(pause)
    s.close()
    art = f" (bestaetigt durch {muster!r})" if serial else ""
    print(f"getippt: {len(anschlaege)} Anslaege ({', '.join(anschlaege)}){art}")


if __name__ == "__main__":
    main()
