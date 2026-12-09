# City Architect

Generatore di città per il mondo Minecraft del progetto MMORPG. Motore in Rust,
viewer HTML/JS con vista dall'alto. Gira su un PC senza GPU e senza Minecraft.

Stato: **fase 1** (analisi del terreno), **fase 2** (nuclei, quartieri, densità, strade),
**fase 3** (mura, isolati e lotti) e **fase 4** (edifici, atlante, scrittura nel mondo) pronte.

## Requisiti

- Rust 1.82 o più recente: <https://rustup.rs> (su Windows serve anche "Desktop development with C++"
  dei Build Tools di Visual Studio, l'installer di rustup lo propone).
- Un browser qualsiasi.

## Prova veloce (terreno sintetico)

```powershell
cargo build --release
.\target\release\cityarch synth demo\terrain --seed 42 --size 1024
.\target\release\cityarch new demo\capitale --terrain ..\terrain --name Capitale --seed 7
.\target\release\cityarch run all -p demo\capitale
.\target\release\cityarch serve -p demo\capitale
```

Poi apri <http://127.0.0.1:8137>. Su Linux/macOS usa `/` al posto di `\`.
La cartella `demo/` è ignorata da Git.

## Con un terreno vero da Minecraft

1. A casa, pregenera l'area della città (es. Chunky: `/chunky center <x> <z>`, `/chunky radius 600`, `/chunky start`).
2. Esci dal mondo o lancia `/save-all flush`, così i file sono scritti su disco.
3. Copia da `<mondo>/region/` i file `r.X.Z.mca` che coprono l'area, con X = floor(x/512) e Z = floor(z/512),
   in una cartella, ad esempio `worlds/capitale/region/` (ignorata da Git).
4. Estrai il terreno:

```powershell
.\target\release\cityarch extract worlds\capitale --bbox -512,-512,511,511 -o citta\capitale\terrain
.\target\release\cityarch new citta\capitale --terrain terrain --name Capitale --seed 1
.\target\release\cityarch serve -p citta\capitale
```

`extract` legge suolo (sotto alberi e acqua), superficie dell'acqua, chiome degli alberi e biomi.
I chunk non generati vengono contati e marcati come "sconosciuti". Se una mod usa blocchi di vegetazione
che vengono presi per suolo, aggiungili con `--rules regole.json`:

```json
{ "plant": ["*_shrub", "mod:erba_alta"], "leaves": ["*_foliage"], "trunk": ["*_branch"] }
```

Se il server salva in LZ4 (`region-file-compression=lz4`), riportalo a `deflate`: LZ4 non è ancora supportato.

## Comandi

| Comando | Cosa fa |
| --- | --- |
| `cityarch synth <cartella> [--seed N] [--size N]` | Terreno sintetico per provare senza export |
| `cityarch synth-world <terreno> -o <mondo>` | File region (.mca) di un terreno: mondo di prova per l'export |
| `cityarch extract <mondo> --bbox x1,z1,x2,z2 -o <cartella>` | Dai file `.mca` al pacchetto del terreno |
| `cityarch new <progetto> --terrain <cartella>` | Crea `city.json` con i parametri predefiniti |
| `cityarch run <passo\|all> [-p progetto]` | Rigenera un passo (`terrain`, `urban`, `roads`, `walls`, `lots`, `buildings`, `atlas`, `export`), o tutti quelli non aggiornati |
| `cityarch status [-p progetto]` | Stato dei passi |
| `cityarch serve [-p progetto] [--port N] [--viewer viewer]` | Viewer locale; `--viewer` serve i file da disco (utile se modifichi il viewer) |

## Struttura

```
crates/ca-core   tipi comuni: Raster, RNG deterministico, hash, city.json, pacchetto del terreno
crates/ca-mca    lettura e scrittura dei file region .mca, estrazione del terreno
crates/ca-gen    passi della pipeline (da terrain a export) e terreno sintetico
crates/ca-cli    binario `cityarch` e server del viewer
viewer/          HTML/JS puro, Canvas 2D, incluso nel binario
docs/formato.md  formato del progetto e dei file generati
```

## Determinismo

Stesso seed, stessi parametri e stessa versione danno gli stessi byte. RNG implementato in casa
(xoshiro256**), seed derivati per passo e per quartiere, `BTreeMap` al posto di `HashMap`, funzioni
matematiche da `libm`, nessuna data nei file. `cargo test` controlla gli hash golden in
`crates/ca-gen/tests/` (`golden.rs`, `urbano.rs`, `lotti.rs`): se cambiano senza volerlo, qualcosa ha rotto il determinismo.

## Pipeline

| Passo | Cosa produce |
| --- | --- |
| `terrain` | pendenza, classi, acqua (mare/lago/fiume/stagno), piena, bosco, edificabilità, cime e terrazzi |
| `urban` | nuclei (amministrativo, commerciale, porto, religioso, artigiano; proposti in automatico se non li scrivi), quartieri, porte, campo di densità, piazza del mercato |
| `roads` | arterie tra porte e nuclei, strade secondarie e vicoli, ognuna con la sua larghezza; forma per quartiere: `organico`, `radiale`, `ortogonale` |
| `walls` | mura: `nessuna`, `centro`, `parziale` o `tutta` (`auto` sceglie dalla dimensione), con porte, torri e via di ronda |
| `lots` | isolati tra le strade, lotti con fronte su strada (dimensioni da densità e larghezza della strada), cortili, piazze e verde |
| `buildings` | un edificio per lotto: impronta con la forma del lotto e arretramenti dalla densità, piani, uso (casa, bottega, locanda, fattoria), letti e postazioni di lavoro per piano |
| `atlas` | `generated/atlante.json`: tutto ciò che la città contiene, con ID stabili, versione e hash per voce |
| `export` | scrive nei file region: strade pavimentate e spianate, ponti, mura con torri e porte, terrazzamenti, guscio degli edifici |

Ogni passo si rigenera da solo. Se cambi un parametro, `status` segna come "da rigenerare" quel passo
e quelli dopo; `run all` li rifà in ordine. Per cambiare forma o seed di un solo quartiere:

```json
"overrides": {
  "district:amministrativo": { "form": "radiale" },
  "district:religioso": { "form": "ortogonale", "seed": 99 }
}
```

Per scegliere le mura, in `city.json`:

```json
"walls": { "params": { "mode": "parziale", "districts": ["amministrativo", "religioso"] } }
```

I punti delle strade di un quartiere dipendono solo dal suo seed: rigenerarlo con un altro seed
non sposta i punti degli altri quartieri (le strade di confine possono cambiare).

## Scrivere la città nel mondo

1. **Fai un backup del mondo.**
2. In `city.json` indica il mondo (la cartella del mondo o la sua cartella `region`):
   `"export": { "params": { "world": "C:/percorso/del/mondo" } }`. Senza, `run all` salta l'export.
3. `cityarch run export -p citta\capitale`. Il mondo indicato non viene modificato: le region
   cambiate finiscono in `citta\capitale\export\region\`.
4. Con il server o il gioco chiusi, copia quei file `r.X.Z.mca` nella cartella `region` del mondo
   (sovrascrivendo). Al caricamento Minecraft ricalcola luce e heightmap dei chunk modificati.

Servono chunk già generati (pregenerazione con Chunky): dove mancano non si scrive nulla e
`export.json` li conta in `missing_chunks`. Per provare senza Minecraft:

```powershell
.\target\release\cityarch synth-world demo\terrain -o demo\capitale\world
.\target\release\cityarch run export -p demo\capitale
```

(`world` vuoto vuol dire la cartella `world` accanto a `city.json`.)

