# Testdaten

- `fixtures/`: synthetische Seiten aus `tools/testdata/generate.mjs`.
- `private/<name>/`: echte Scans und Fotos. Sie liegen im privaten Repo `segno-testdata`, weil Notenausgaben
  geschützt sein können. Wer Zugriff hat, klont es neben dieses Repo und verlinkt es:

```bash
ln -s ../../segno-testdata testdata/private
```

## Echte Seite aufnehmen

`page.jpg` und `truth.txt` in `private/<name>/` ablegen, dann:

```bash
cd tools/testdata && npm install && node build-truth.mjs <name>
```

Das prüft Taktsummen, Bögen und Silbenzahl und erzeugt:

| Datei | Inhalt |
|---|---|
| `truth.musicxml` | Ground Truth als MusicXML |
| `positions.json` | Lage jedes Notenkopfs und Taktstrichs auf dem Foto |
| `review.html` | Prüfansicht: Foto mit Overlay, darunter der Neusatz, mit Abspielfunktion |

`align.py` braucht Python mit numpy und Pillow.

## Format von `truth.txt`

```
key: -1                 Vorzeichen (negativ = b)
time: 2/2 cut           Taktart, optional Symbol
clefs: G F              Schlüssel von oben nach unten
system 435 715          neue Notenzeile, oberer und unterer Bildrand in Pixeln
measure 5 partial       Takt; Zusätze: partial, repeat-start, repeat-end
  R1: a3+f4/2u          Stimme: R = oberes, L = unteres System, dann die Nummer
```

Note: `Tonhöhen/Wert`, z. B. `f4+a4/4.` (Akkord, punktierte Viertel), Pause `r/4`. Dahinter in beliebiger Reihenfolge:

| Zeichen | Bedeutung |
|---|---|
| `u` `d` | Hals nach oben / unten |
| `~` | Haltebogen zur nächsten Note, auch an einzelnen Akkordtönen (`d4+g4~/4`) |
| `(1` `)1` | Bogen 1 beginnt / endet; ungerade oben, gerade unten |
| `[` `]` | Balken beginnt / endet |
| `^` | Fermate |
| `*` | Kleinstich |
| `&` | Kopf steht im Druck rechts neben dem gleichzeitigen Kopf der anderen Stimme |
| `<` `>` `\|` | Crescendo-, Diminuendo-Gabel, Gabelende |
| `@mf` | Dynamik |

Vorzeichen immer als klingender Ton angeben (`bb4` = B♭ auch bei b-Tonart); `n` steht für ein gedrucktes Auflösungszeichen.
Handschriftliche Zusätze gehören nicht in die Ground Truth.
