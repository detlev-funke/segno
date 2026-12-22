# Notenblatt-Erkennung (OMR) – Design-Übergabe

Ziel: Gedruckte Notenblätter direkt im Browser und in einer App erkennen, **ohne ML-Modelle**, rein mit klassischer Bildverarbeitung und Regeln. Ausgabe als MusicXML.

## Rahmenbedingungen

- **Sprache:** Rust, ein gemeinsamer Kern (`omr-core`)
  - Browser: als WASM über `wasm-bindgen` / `wasm-pack`
  - App: nativ, z. B. Flutter über `flutter_rust_bridge` (noch offen)
- **Kein ML.** Erkennung über Bildverarbeitung, Template Matching und Regeln. Unsicherheit wird über Wahrscheinlichkeiten und Constraints aufgelöst.
- **Crates (Vorschlag):** `image`, `imageproc` (Schwellwerte, Connected Components, Template Matching), `wasm-bindgen`
- **Anzeige/Ausgabe:** MusicXML erzeugen, im Browser mit Verovio (npm-WASM-Paket) rendern

## Kernideen

1. **Liniensysteme werden lokal erkannt**, nicht global. Der Linienabstand wird entlang des Systems gemessen (s(x)), danach wird jedes System geradegerechnet.
2. **Die Taktsumme dient als Fehlerkorrektur.** Die Klassifikation liefert Kandidaten mit Wahrscheinlichkeiten statt fester Entscheidungen. Ein Solver wählt pro Takt die wahrscheinlichste Kombination, die zur Taktart passt.

## Pipeline

### 1. Vorverarbeitung
- Graustufen, dann Binarisierung: Otsu für Scans, Sauvola (adaptiv) für Fotos
- Optional für Fotos: Seitenecken erkennen und per Homographie entzerren. Alternativ in der App den Dokumentenscanner des Betriebssystems vorschalten (VisionKit / ML Kit Document Scanner).

### 2. Lokale Liniensystem-Erkennung
- Bild in schmale senkrechte Streifen teilen
- Pro Streifen: vertikale Lauflängen / Projektionsprofil, dann Gruppen von **5 etwa gleich weit auseinanderliegenden Spitzen** suchen. Die Gleichabstands-Bedingung filtert Text, Balken und Schmutz.
- Liniendicke = häufigste schwarze vertikale Lauflänge, Linienabstand = häufigste weiße (lokal pro Streifen)
- Treffer benachbarter Streifen verbinden (Tracking mit Kontinuitätsbedingung). Jede Linie wird eine Polylinie/Spline, dazu kommt s(x) pro System.

### 3. Systeme geraderechnen
- Bild entlang der Linienkurven abtasten, das ergibt ein gerades System-Bild mit konstantem Linienabstand
- Alle weiteren Schritte arbeiten auf diesen normierten System-Bildern. Größen werden immer relativ zum Linienabstand angegeben.

### 4. Linien entfernen
- Nur Pixel löschen, deren vertikaler Lauf ≤ Liniendicke (+ Toleranz) ist. Symbole, die die Linie kreuzen, bleiben erhalten.

### 5. Symbol-Segmentierung
- Connected Components liefern Bounding Boxes
- Vertikales Projektionsprofil für Hälse und Taktstriche (Taktstrich = volle Systemhöhe)

### 6. Klassifikation → Kandidaten mit Wahrscheinlichkeiten
- Notenkopf: Höhe ≈ 1 Linienabstand, ovales Seitenverhältnis. Voll/hohl über den Füllgrad.
- Balken: dicke, schräge Komponenten. Anzahl = Achtel/Sechzehntel/…
- Fähnchen, Punkte, Vorzeichen, Schlüssel, Pausen: Template Matching
- **Templates:** Glyphen aus dem SMuFL-Font **Bravura** (SIL OFL), skaliert auf den gemessenen Linienabstand
- Ergebnis ist **keine** feste Klasse, sondern z. B. `voll 0.7 / hohl 0.3`

### 7. Tonhöhe
- y-Position des Notenkopfs in halben Linienabständen, plus Schlüssel, Tonart-Vorzeichen und Versetzungszeichen (gelten bis Taktende)

### 8. Rhythmus-Solver (Taktschema-Constraint)
- Pro Takt (getrennt durch Taktstriche) und pro Stimme: Kombination der Kandidaten suchen, deren Dauern-Summe = Taktart, bei maximaler Gesamtwahrscheinlichkeit
- Suche per Backtracking oder DP, nur über unsichere Symbole
- Zusätzliche Constraints:
  - Balkengruppen fallen meist auf Schlagzeiten
  - Noten eines Akkords (gemeinsamer Hals) haben dieselbe Dauer
- Sonderfälle:
  - Mehrere Stimmen pro System: vorher Stimmtrennung, z. B. über Halsrichtung
  - Triolen (die „3“ steht oft nur bei der ersten Gruppe)
  - Auftakt- und Schlusstakt sind absichtlich unvollständig
  - Ganze Pause = voller Takt in jeder Taktart
  - Vorschläge zählen nicht mit
  - Taktwechsel
  - Zwei Fehler können sich ausgleichen. Takte mit knapper Wahrscheinlichkeit markieren.

### 9. Ausgabe
- MusicXML erzeugen
- Unsichere Stellen markieren, damit die UI sie hervorheben kann

## Datenmodell (Skizze)

```rust
struct Staff { lines: [Polyline; 5], spacing: Vec<(f32 /*x*/, f32 /*s*/)> }

enum Glyph { NoteHead, Stem, Beam, Flag, Dot, Accidental, Clef, Rest, Barline, TimeSig, /* … */ }

struct Candidate<T> { value: T, p: f32 }

struct Symbol {
    bbox: Rect,
    staff: usize,
    kind: Vec<Candidate<Glyph>>,          // Klassifikations-Kandidaten
    duration: Vec<Candidate<Duration>>,   // für Noten/Pausen
    pitch_step: Option<i32>,              // halbe Linienabstände relativ zur Mittellinie
}
```

## Meilensteine (Vorschlag)

1. **Liniensysteme:** lokale Erkennung, Tracking, s(x), Geraderechnen. Debug-Ausgabe als Overlay-Bild.
2. **Segmentierung & Notenköpfe:** Linien entfernen, Connected Components, Notenköpfe + Tonhöhe
3. **Einstimmig, ein System, gedruckt:** Hälse, Balken, Fähnchen, Pausen, Taktstriche, dann MusicXML
4. **Rhythmus-Solver** mit Wahrscheinlichkeiten und Taktsumme
5. **WASM-Build** + kleine Web-Demo (Upload → Overlay → Verovio-Rendering)
6. Erweiterungen: Akkorde, mehrere Stimmen, Triolen, Fotos/Entzerrung, App-Anbindung

## Tests

- **Synthetische Testdaten mit Ground Truth:** MusicXML-Dateien mit Verovio rendern, als Bild exportieren und optional verzerren (Rotation, Perspektive, Krümmung, Rauschen, Unschärfe). Das erkannte Ergebnis mit dem Original-MusicXML vergleichen.
- Pro Pipeline-Schritt Debug-Overlays speichern (Linien, Bounding Boxes, Klassen)
- Echte Scans gemeinfreier Noten (z. B. IMSLP) als zweiter Testsatz

## Offene Punkte

- Projektname
- App-Plattform und Anbindung (Flutter + `flutter_rust_bridge`?)
- Zielqualität für Handyfotos: nur unterstützt oder Kernfall?
- Repo-Struktur (Workspace mit `omr-core`, `omr-wasm`, ggf. `omr-cli` für Tests)
