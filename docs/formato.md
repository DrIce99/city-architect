# Formato del progetto

Un progetto è una cartella:

```
capitale/
├─ city.json                 input: lo scrivi tu (o il viewer)
├─ terrain/                  pacchetto del terreno (da `extract` o `synth`)
│  ├─ terrain.json
│  ├─ ground.u16  water.u16  canopy.u16  biome.u8  [valid.u8]
└─ generated/                output dei passi, rigenerabili
   ├─ terrain.json
   └─ terrain.<layer>.<u8|u16>
```

Coordinate: blocchi assoluti di Minecraft. Nei raster la cella (0,0) è l'angolo nord-ovest
`origin = [x, z]`; indice = `z * width + x`, x verso est, z verso sud. I raster sono binari
little-endian senza intestazione.

## terrain/terrain.json

| Campo | Significato |
| --- | --- |
| `origin`, `width`, `depth` | angolo nord-ovest e dimensioni in blocchi |
| `min_y`, `max_y`, `sea_level` | quote del mondo |
| `layers` | file, tipo e codifica di ogni raster |
| `biomes` | palette: `biome.u8` contiene indici in questa lista |
| `missing_chunks` | chunk non generati nell'area (marcati 0 in `valid.u8`) |

Codifica delle quote: `valore = y - min_y`. In `water` e `canopy` 0 vuol dire "assente".
`water` è la quota del blocco d'acqua più alto, `ground` il primo blocco di suolo sotto alberi,
piante e acqua, `canopy` il blocco più alto di foglie o tronco.

## city.json

```json
{
  "format": "city-architect/1",
  "name": "Capitale",
  "seed": 7,
  "terrain": { "path": "../terrain" },
  "steps": {
    "terrain": { "params": { "smoothing": 3, "max_build_slope": 0.35, "...": "..." } },
    "urban":   { "params": { "center": [512, 512], "radius": 410, "density": { "center": 1.0, "edge": 0.15, "gamma": 1.6 }, "form": "radiale" },
                 "nuclei": [], "districts": [], "pois": [], "gates": [] },
    "roads":   { "params": { "max_grade": { "arteria": 0.08, "secondaria": 0.15, "vicolo": 0.4 }, "width": { "arteria": 5, "secondaria": 3, "vicolo": 2 } }, "fixed": [] },
    "lots":    { "params": { "area_center": [40, 90], "area_edge": [120, 300], "min_frontage": 5 } }
  },
  "overrides": {}
}
```

Tieni `seed` sotto 2^53, così il viewer (JavaScript) lo legge esatto. I campi che il codice
non usa ancora (urban, roads, lots) vengono conservati.

### Parametri della fase 1 (`steps.terrain.params`)

| Parametro | Predefinito | Significato |
| --- | --- | --- |
| `smoothing` | 3 | raggio in blocchi della levigatura prima della pendenza (toglie la scalettatura) |
| `flat_max` | 0.05 | sotto questa pendenza: pianura |
| `hill_max` | 0.15 | sotto questa: collina; sopra: ripido |
| `cliff_slope` | 1.0 | da qui: scogliera (1.0 = 45 gradi) |
| `max_build_slope` | 0.35 | oltre questa pendenza l'edificabilità è zero |
| `wide_water_radius` | 10 | acqua più larga di 2x questo raggio = mare o lago |
| `pond_max_area` | 64 | acque più piccole: stagni |
| `river_elongation` | 4 | allungamento minimo di un'acqua stretta per essere fiume |
| `flood_safe` | 3 | blocchi sopra l'acqua da cui la piena non pesa più |
| `forest_radius` | 8 | raggio della densità del bosco |
| `forest_weight` | 0.3 | quanto il bosco abbassa l'edificabilità |
| `peak_radius`, `peak_min_relief`, `max_peaks` | 24, 8, 12 | ricerca delle cime |
| `plateau_min_area`, `max_plateaus` | 400, 16 | ricerca dei terrazzi pianeggianti |

## generated/<passo>.json

Intestazione comune:

| Campo | Significato |
| --- | --- |
| `step` | nome del passo |
| `generator` | versione del generatore |
| `seed` | seed derivato del passo (esadecimale) |
| `inputs_hash` | hash di versione + parametri + `upstream` |
| `upstream` | hash degli input a monte (per `terrain`: il pacchetto del terreno) |
| `data` | contenuto del passo |

Un passo è "da rigenerare" se il suo `inputs_hash` non corrisponde più agli input attuali,
o se è cambiato un passo a monte.

### Layer della fase 1

| Layer | Tipo | Valori |
| --- | --- | --- |
| `slope` | u8 | pendenza in % (dislivello/distanza x 100), saturata a 255 |
| `class` | u8 | 0 pianura, 1 collina, 2 ripido, 3 scogliera, 4 acqua, 255 sconosciuto |
| `water_kind` | u8 | 0 nessuna, 1 mare, 2 lago, 3 fiume, 4 stagno |
| `water_dist` | u16 | distanza dall'acqua (stagni esclusi) in blocchi, 65535 = nessuna acqua |
| `flood` | u8 | quota sopra la superficie dell'acqua più vicina, in blocchi |
| `forest` | u8 | frazione di chioma nel raggio, 0-255 |
| `buildable` | u8 | edificabilità 0-255: pendenza x piena x bosco |

`data.summary` contiene il conteggio per classe, gli specchi d'acqua (mare, laghi, fiumi con
area, quota e bounding box) e i punti notevoli (`cima`, `terrazzo`) con posizione e quota.
