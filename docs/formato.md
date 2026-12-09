# Formato del progetto

Un progetto è una cartella:

```
capitale/
├─ city.json                 input: lo scrivi tu (o il viewer)
├─ terrain/                  pacchetto del terreno (da `extract` o `synth`)
│  ├─ terrain.json
│  ├─ ground.u16  water.u16  canopy.u16  biome.u8  [valid.u8]
└─ generated/                output dei passi, rigenerabili
   ├─ terrain.json   terrain.<layer>.<u8|u16>
   ├─ urban.json     urban.density.u8  urban.district.u8
   └─ roads.json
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

## Fase 2: `steps.urban`

```json
"urban": {
  "params": {
    "center": [512, 512], "radius": 400,
    "density": { "center": 1.0, "edge": 0.15, "gamma": 1.6 },
    "form": "organico", "auto_nuclei": true, "gates_count": 4,
    "slope_cost": 4.0, "water_cost": 6.0, "nucleus_radius": 0.3, "min_buildable": 0.15,
    "squares": { "commerciale": [32, 22] }
  },
  "nuclei":    [ { "id": "amm", "kind": "amministrativo", "pos": [512, 480], "weight": 1.0 } ],
  "districts": [ { "id": "porto_vecchio", "nucleus": "porto", "form": "organico", "seed": 12 } ],
  "pois":      [ { "id": "castello", "kind": "monumento", "polygon": [[480,440],[545,440],[545,500],[480,500]] } ],
  "gates":     [ { "id": "porta_nord", "pos": [505, 90] } ]
}
```

- **Distanza di fatica**: la distanza dal nucleo amministrativo cresce di `1 + slope_cost x pendenza`
  e di `water_cost` volte attraverso fiumi e laghi; il mare non si attraversa. La città è l'insieme
  delle celle entro `radius` di fatica.
- **Densità**: `D = D_e + (D_c - D_e) x (1 - r/R)^γ`, con r = distanza di fatica. Ogni nucleo
  secondario aggiunge un picco `peso x D_c x (1 - r_k / (nucleus_radius x R))^γ`. Il risultato
  si moltiplica per `0,35 + 0,65 x edificabilità` ed è zero sotto `min_buildable` e dentro i POI.
- **Nuclei automatici** (con `auto_nuclei`): amministrativo sul punto più edificabile vicino a
  `center`; porto sulla riva del mare (o del fiume) più vicina al centro; religioso sul punto più
  alto entro 0,6 R; commerciale a 0,35 R verso il porto; artigiano lungo il fiume.
- **Quartieri**: ogni cella appartiene al nucleo più vicino in distanza di fatica.
- **Piazze** (`squares`): per ogni tipo di nucleo elencato, una piazza rettangolare
  `[lunghezza, larghezza]` centrata sul nucleo, col lato lungo verso il nucleo amministrativo.
  Se il terreno non basta si rimpicciolisce (fino al 55%). Diventa un POI di tipo `piazza`:
  le strade la attraversano, i lotti vi si affacciano. Per aggiungerne una al centro:
  `"squares": { "commerciale": [32, 22], "amministrativo": [24, 18] }`; `{}` = nessuna piazza.
- **Porte**: `gates_count` raggi a intervalli regolari; la porta sta dove il raggio esce dalla città,
  mai verso il mare.

`urban.json` contiene `config` (parametri risolti), `center`, `radius`, `footprint_area`, `nuclei`
(`auto: true` se proposti dal generatore), `districts` (con `form`, `seed`, `area`, `mean_density`),
`gates`, `pois` e i layer `density` (0-255) e `district` (indice, 255 = fuori città).

## Fase 2: `steps.roads`

```json
"roads": {
  "params": {
    "max_grade":   { "arteria": 0.08, "secondaria": 0.15, "vicolo": 0.4 },
    "width":       { "arteria": 5, "secondaria": 3, "vicolo": 2 },
    "width_max":   { "arteria": 8, "secondaria": 6, "vicolo": 2 },
    "market_width": 2,
    "bridge_cost": { "arteria": 20, "secondaria": 40, "vicolo": null },
    "spacing": { "center": 18, "edge": 45 },
    "alley_min_density": 0.65, "alley_spacing": 0.55,
    "grade_penalty": 30, "prune": 0.15, "grid_angle": null, "simplify": 0.75
  },
  "fixed": [ { "id": "via_regia", "level": "arteria", "points": [[505, 90], [512, 480]] } ]
}
```

- **Costo di un passo**: lunghezza x (1 + 0,3 x (pendenza/max)^2), più `grade_penalty x (pendenza/max - 1)^2`
  oltre il massimo (così nascono i tornanti); sull'acqua si aggiunge `bridge_cost` (`null` = vietato).
- **Arterie**: da ogni porta e ogni nucleo al nucleo amministrativo, più un collegamento tra nuclei
  vicini. Si fondono con quelle già tracciate.
- **Secondarie e vicoli**: punti per quartiere con passo `spacing` (dal centro alla periferia secondo
  la densità). Nella forma `organico` i punti si collegano col grafo dei vicini relativi (maglie a
  quattro o più lati, niente triangoli) e i vicoli ciechi si chiudono con un collegamento ad angolo
  largo; nelle forme `radiale` e `ortogonale` si usa il grafo di Gabriel e restano solo i
  collegamenti lungo raggi/anelli o assi. I vicoli nascono dove la densità supera `alley_min_density`.
  `prune` toglie una parte dei collegamenti non indispensabili, più in periferia che al centro.
- **Larghezza**: ogni strada ha la sua, tra `width` e `width_max` del suo livello. Per le arterie
  conta la densità media lungo il tracciato; per secondarie e vicoli anche la lunghezza (le strade
  lunghe attraversano il quartiere e sono più larghe), più una piccola variazione. Nel quartiere
  commerciale secondarie e vicoli hanno `market_width` blocchi in più, per le bancarelle.
- I tracciati vengono raddrizzati dove il terreno lo permette e semplificati con tolleranza `simplify`.

`roads.json`: `stats` per livello (numero, lunghezza, ponti), `nodes` (`porta`, `nucleo`, `incrocio`,
con `ref` all'id della porta o del nucleo) ed `edges` con `a`, `b`, `level`, `width`, `district`,
`length`, `max_grade`, `bridge` e `polyline` di punti `[x, z, y]`.

## Fase 3: `steps.walls`

```json
"walls": {
  "params": {
    "mode": "auto", "districts": [], "min_density": 0.12,
    "thickness": 3, "clearance": 3, "smooth": 8, "tower_spacing": 28,
    "secondary_gates": false, "water_margin": 3,
    "auto_min_area": 25000, "auto_partial_area": 200000
  }
}
```

- **`mode`**: `nessuna`; `centro` (il quartiere del nucleo amministrativo); `parziale` (i quartieri
  in `districts`, o se è vuoto quelli con densità media sopra la mediana, sempre col centro);
  `tutta` (tutti i quartieri); `auto` sceglie dall'area della città: sotto `auto_min_area` nessuna,
  fino a `auto_partial_area` tutta, oltre parziale. In `walls.json`, `mode` è il modo effettivo.
- **Tracciato**: le celle protette con densità almeno `min_density` vengono levigate (`smooth`),
  si tiene il pezzo più grande e si chiudono i buchi. Le strade che corrono lungo il bordo restano
  fuori (le mura si costruiscono accanto, non sopra), e le strisce più sottili di mura + ronda si
  tolgono.
- **Spazio occupato**: una fascia di mura spessa `thickness` e, all'interno, la via di ronda larga
  `clearance` (libera, fa da strada per i lotti). Entro `water_margin` blocchi dall'acqua le mura
  non si costruiscono: fiumi, laghi e mare fanno da difesa.
- **Porte**: dove un'arteria attraversa le mura (anche una secondaria, con `secondary_gates`).
  Le altre strade vengono interrotte dalle mura.
- **Torri**: ogni `tower_spacing` blocchi lungo il tracciato, non sulle porte né sull'acqua.

`walls.json`: `mode`, `protected` (quartieri), `protected_area`, `length`, `gates` (`id`, `pos`,
`level`, `width`), `towers` (`[x, z]`), `outline` (tracciato chiuso). Layer `walls.wall.u8`:
0 nessuno, 1 mura, 2 porta, 3 via di ronda.

## Fase 3: `steps.lots`

```json
"lots": {
  "params": {
    "frontage": { "center": 7, "edge": 16 },
    "depth":    { "center": 12, "edge": 24 },
    "min_area": 24, "min_frontage": 3, "min_density": 0.05,
    "min_block_area": 40, "jitter": 0.2,
    "road_influence": 0.6, "ref_width": 4, "square_width": 8
  }
}
```

- **Isolati**: le strade vengono disegnate sulla griglia con la loro larghezza; un isolato è una zona
  connessa (4-vicini) di celle della città fuori da strade, acqua, scogliere e monumenti, con densità
  almeno `min_density`. Isolati sotto `min_block_area` diventano `verde`.
- **Lotti**: lungo il fronte strada di ogni isolato si piantano semi distanti `frontage` (dal centro
  alla periferia secondo la densità, ± `jitter`); ogni seme cresce verso l'interno fino a `depth`.
  Quello che resta dentro l'isolato è cortile. Lotti sotto `min_area` o con fronte sotto
  `min_frontage` si fondono col vicino.
- **Strada e dimensione delle case**: fronte e profondità si moltiplicano per
  `(larghezza della strada / ref_width)^road_influence` (tra 0,5 e 2,5): sulle strade larghe lotti
  più grandi, sui vicoli più piccoli. I semi si piantano prima lungo le strade più larghe. Una
  piazza vale come una strada larga `square_width`, la via di ronda come una larga `ref_width`.
- Piazze e mura non sono isolati; le mura interrompono le strade (tranne alle porte).
- Nessun seed proprio: il risultato dipende solo da terreno, urban, roads, walls e parametri.

`lots.json`: `stats` (isolati, lotti, aree di lotti, cortili, verde, strade, piazze, mura), `blocks` (`id`, `kind`
`isolato`/`verde`, `district`, `area`, `lots`, `courtyard`, `density`, `polygon`) e `lots` con `id`,
`block`, `district`, `area`, `frontage` (blocchi su strada), `road_level` (su cosa si affaccia: `piazza`,
`arteria`, `secondaria`, `vicolo` o `ronda`, in quest'ordine di priorità), `facing` (direzione unitaria verso la strada), `centroid`, `y_min`/`y_max`/`y_mean`,
`slope_mean`, `density` e `polygon` (contorno a blocchi, vertici agli angoli delle celle `[x, z]`).

Layer: `lots.lot.u16` (indice in `lots` + 1, 0 = nessuno), `lots.block.u16` (indice in `blocks` + 1),
`lots.kind.u8` (0 nessuno, 1 strada, 2 lotto, 3 cortile, 4 verde, 5 monumento, 6 piazza, 7 mura).

## Fase 4: `steps.buildings`

```json
"buildings": {
  "params": {
    "front": { "center": 0, "edge": 3 }, "side": { "center": 0, "edge": 2 },
    "max_depth": { "center": 12, "edge": 10 }, "max_width": 20, "min_side": 5,
    "floors": { "center": 3.6, "edge": 1.2 }, "max_floors": 5, "floor_height": 4,
    "shop_by_front": { "piazza": 0.85, "arteria": 0.45, "secondaria": 0.2, "vicolo": 0.05, "ronda": 0.05 },
    "shop_by_district": { "commerciale": 0.3, "artigiano": 0.2, "porto": 0.1 },
    "inn_every": 60, "farm_max_density": 0.2, "farm_min_lot_area": 300,
    "bed_area": 14, "guest_bed_area": 8, "work_area": 12, "tavern_area": 30, "field_area": 150
  }
}
```

- **Impronta**: segue la forma del lotto, meno l'arretramento dalla strada (`front`), dai confini
  (`side`) e oltre la profondità massima, tutti dalla densità. Fronte oltre `max_width`: taglio
  perpendicolare alla strada, centrato. Si tengono solo le celle che stanno in un quadrato
  `min_side` x `min_side` tutto dentro (via punte e strisce sottili), e la parte connessa più grande;
  se ne resta meno di `min_side`² il lotto resta libero (orto, cortile). La porta è sul lato verso la
  strada, mai in un angolo.
- **Piani**: da `floors` secondo la densità, ± mezzo piano; al massimo 2 se il corpo è largo meno di 7.
- **Uso**: `fattoria` se la densità è bassa e il lotto grande; `bottega` con probabilità
  `shop_by_front[fronte] + shop_by_district[tipo di quartiere]`; una `locanda` ogni `inn_every`
  edifici, sulle strade principali, vicino a porte e piazze, mai due vicine; il resto `casa`.
- **Letti e postazioni** per piano, dal pavimento interno (celle dell'impronta che non sono muro):
  casa = abitazione su tutti i piani (`bed_area` blocchi per letto); bottega = bottega al piano
  terra (`work_area` per postazione, da 1 a 6) e abitazione sopra; locanda = taverna al piano
  terra e camere per ospiti sopra (`guest_bed_area`); fattoria = abitazione più postazioni nei campi
  (`field_area` blocchi di lotto libero per postazione). Ogni edificio ha almeno un letto.

`buildings.json`: `stats` (per uso, letti, letti per ospiti, postazioni, superficie) e `buildings`
con `id`, `lot`, `district`, `use`, `footprint` `[x0, z0, x1, z1]` (rettangolo che la contiene,
estremi compresi), `width`, `depth`, `area` (blocchi), `rows` (l'impronta vera: righe `[z, x0, x1]`), `facing`, `door` `[x, z]`, `base_y` (quota del pavimento), `floors`, `height`, `beds`,
`guest_beds`, `workplaces` e `floor_list` (`level`, `use`, `beds`, `guest_beds`, `workplaces`).
Layer `buildings.building.u16`: indice in `buildings` + 1.

## Fase 4: `steps.atlas` e `generated/atlante.json`

```json
"atlas": { "params": { "id": "", "kind": "città", "region": null, "faction": null,
                       "culture": null, "status": "pianificato", "include_blocks": false } }
```

`atlante.json` (formato `atlante/1`) è il file da caricare nel database del World Director:

```json
{
  "format": "atlante/1", "generator": "city-architect 0.5.0",
  "settlement": { "id": "capitale", "name": "Capitale", "kind": "città", "region": null,
                  "faction": null, "culture": null, "seed": "...", "center": [x, y, z],
                  "bbox": [x0, z0, x1, z1],
                  "capacity": { "beds": 0, "guest_beds": 0, "workplaces": 0 },
                  "counts": { "edificio": 0, "lotto": 0 } },
  "entries": [
    { "id": "capitale/edificio/512_430", "type": "edificio", "name": null,
      "parent": "capitale/lotto/512_430", "pos": [x, y, z], "bbox": [x0, z0, x1, z1],
      "orientation": "sud", "status": "pianificato", "version": "0.5.0",
      "hash": "fnv:...", "data": { "use": "bottega", "beds": 2, "workplaces": 3 } }
  ]
}
```

- **ID**: `<insediamento>/<tipo>/<chiave>`. Chiave = nome per `quartiere`, `nucleo`, `porta`,
  `piazza`, `monumento`; coordinate per il resto: `strada` dagli estremi (`x1_z1-x2_z2`),
  `lotto` ed `edificio` dalla cella del fronte da cui nasce il lotto, `torre` e `porta_mura` dalla
  posizione, `mura` è unica. Non dipendono dall'ordine di generazione: se cambia un quartiere,
  le voci degli altri restano le stesse.
- **Padre**: quartiere → insediamento; strada, lotto → quartiere; edificio → lotto; torre e
  porta delle mura → mura.
- `version` è la versione del generatore, `hash` l'impronta del contenuto: il database aggiorna
  solo le voci con hash diverso. `atlas.json` riporta le differenze rispetto all'atlante
  precedente (`changes`: nuove, tolte, cambiate).
- `pos`: per gli edifici la porta (al piano terra), per lotti e quartieri il centro o il nucleo.

## Fase 4: `steps.export`

```json
"export": {
  "params": {
    "world": "", "output": "export/region", "clear_height": 40,
    "wall_height": 8, "tower_extra": 4, "tower_size": 5, "gate_clearance": 5,
    "roads": true, "walls": true, "terraces": true, "buildings": true,
    "materials": { "arteria": "minecraft:stone_bricks", "secondaria": "minecraft:cobblestone", "...": "..." }
  }
}
```

- **Strade**: quota del suolo levigato arrotondata; sotto si riempie di terra, sopra si libera per
  `clear_height` blocchi (alberi compresi). Sull'acqua: ponte di assi un blocco sopra il pelo.
  Pavimentazione per livello (`arteria`, `secondaria`, `vicolo` misto a `vicolo_alt`, `piazza`,
  `ronda`).
- **Mura**: da due blocchi sotto il suolo fino a `wall_height` sopra la strada, con merli
  alterni; alle porte un arco alto `gate_clearance`; torri `tower_size` x `tower_size`, più alte
  di `tower_extra`.
- **Terrazzamenti**: impronta più una cella portata a `base_y`; sotto riempimento, sul bordo muro di
  contenimento (`contenimento`), sopra si libera.
- **Guscio**: pavimento, muri (piano terra `muro_terra`, o `muro_terra_bottega` per botteghe e
  locande; piani alti `muro_piani`; pilastri `angolo` dove il muro gira e prosegue dritto), solai
  ogni `floor_height`, finestre ogni 3 blocchi sulle facce dritte, porta a due blocchi verso la
  strada, scala a pioli contro un muro se ci sono più piani, tetto a padiglione di scale che segue
  l'impronta (sale di uno a ogni anello verso l'interno, piatto oltre 7; colmo in `colmo`; forme
  delle scale d'angolo calcolate come nel gioco).
- Chunk modificati: heightmap vuote e `isLightOn: 0`, così il gioco ricalcola luce e altezze;
  i block entity nelle celle cambiate vengono tolti. Chunk non toccati: copiati identici.

`export.json`: `world`, `output`, `stats` (celle di strada e di ponte, mura, torri, edifici,
blocchi scritti, `regions` scritte, `missing_chunks`).

