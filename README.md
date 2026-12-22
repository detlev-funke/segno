# segno

Erkennt gedruckte Notenblätter mit klassischer Bildverarbeitung und Regeln, **ohne ML**. Ziel ist MusicXML,
im Browser (WASM) und in einer App. Das Konzept steht in [docs/OMR-DESIGN.md](docs/OMR-DESIGN.md).

**Stand:** Meilenstein 1 – Binarisierung, lokale Liniensystem-Erkennung, Geraderechnen.

## Aufbau

| Pfad | Inhalt |
|---|---|
| `crates/omr-core` | Erkennung, ohne Datei-Ein-/Ausgabe, baut auch für WASM |
| `crates/omr-cli` | Kommandozeile `segno` mit Debug-Bildern |
| `crates/omr-testkit` | Testseiten laden, verzerren (Drehung, Wölbung, Perspektive, Rauschen, Schatten) |
| `testdata/fixtures` | Synthetische Seiten: MusicXML, PNG und wahre Linienpositionen |
| `testdata/private` | Echte Scans und Fotos, wegen möglicher Urheberrechte nicht eingecheckt |
| `tools/testdata` | Erzeugt die Fixtures mit Verovio: `npm install && npm run generate` |

## Benutzen

```bash
cargo run --release --bin segno -- seite.jpg out
```

Schreibt nach `out/` das Binärbild, die erkannten Linien als Overlay und jedes System gerade gerechnet.

```bash
cargo test --workspace
```
