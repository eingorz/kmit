# Kmit: FPS overlay pro libovolné okno

> Spustíš, vybereš okno, vidíš FPS. Bez launch options, bez restartu hry, bez zásahu do jejího procesu.

**Název:** *kmit* je jeden záchvěv, stejný základ jako *kmitočet* (frekvence). Krátké, bez diakritiky, dobře se píše do terminálu.

## Context

MangoHud se musí zapnout předem a načítá se do procesu hry. Na rychlé „kolik to teď má FPS?“ je to zbytečně moc. Cílem je malá appka v Rustu, která se připojí k už běžící hře přes systémový dialog pro výběr okna (stejný jako při streamování) a ukáže nastavitelný overlay.

**„Univerzální jako MangoHud“ chápu takto:** nezáleží na desktopu, grafice ani na tom, jestli hra používá Vulkan, OpenGL, Proton nebo nativní Wayland.

## Hotovo když

1. `kmit` otevře systémový výběr okna a ukáže overlay s FPS do ±3 % od MangoHudu při 60, 120 a 180 FPS.
2. Overlay je vidět nad fullscreen hrou a propouští kliky.
3. Vzhled a metriky jdou měnit v nastavení a změna se projeví hned.

## Výsledky M0 (31. 12. 2026)

GNOME, RTX 5070 Ti, `vkcube` 2560×1440 na 180Hz monitoru, `maxFramerate 0/1`, DMA-BUF, žádné ztracené buffery.

| limit | MangoHud FPS | kmit FPS | chyba | MangoHud 1% low | kmit 1% low |
|---|---|---|---|---|---|
| 60 | 60.28 | 59.93 | -0.58 % | 59.8 | 40.2 |
| 120 | 120.24 | 118.97 | -1.06 % | 117.6 | 48.1 |
| 180 | 180.07 | 179.08 | -0.55 % | 178.5 | 82.2 |
| bez limitu | 2617.52 | 1309.49 | -49.97 % | 492.3 | 451.3 |

- Kontrola s `maxFramerate 60/1` při 180 FPS dala 59.97: strop existuje a `0/1` ho vypíná.
- Overlay nad fullscreen Wayland oknem je vidět a propustil 3 ze 3 kliků.
- CPU kmit nejvýš 0,2 % jednoho jádra (jen měření, bez overlaye).

### Omezení

- **kmit ukazuje zobrazené FPS, ne vykreslené.** Nad obnovovací frekvencí monitoru počítá méně než MangoHud. Žádný přepočítávací koeficient se nepoužívá.
- **1% low je jen přibližné.** Časová značka vzniká, když snímek zaznamená kompozitor, ne když ho hra odevzdá. MangoHud při 120 FPS vidí p99 8,4 ms, kmit 11,7 ms; zdržení kompozitoru dělají dvojice dlouhý/krátký interval (např. 37 + 1 ms) a občas sloučí dva snímky. Čas commitu hry kmit nedostává, takže poctivá oprava neexistuje. 1% low proto není v žádném presetu, je to volitelná metrika „přibl.".
- **Graf ukazuje rozestupy snímků, jak je zaznamenal kompozitor**, včetně jeho chvění, ne frametime uvnitř hry.
- Skutečná hra zatím otestovaná není.

## Jak se FPS změří

| Metoda | Zásah do hry | Verdikt |
|---|---|---|
| Vulkan layer / `LD_PRELOAD` (MangoHud) | ano, nutný restart hry | ne |
| eBPF uprobes na funkce ovladače | breakpoint v kódu hry, nutný root | ne, riziko u anticheatu |
| **ScreenCast portál + PipeWire** | **žádný** | **ano** |

Kompozitor pošle snímek pokaždé, když okno překreslí obsah. Obraz nečteme, počítáme jen časové značky. Je to stejná cesta jako u OBS.

**Ověřeno ve zdrojácích Mutteru 51.2 (tvoje verze):**
- Snímek vzniká při commitu okna s novým obsahem, ne podle obnovovací frekvence monitoru.
- Streamy oken mají výchozí strop **60 FPS**. Rozsah ale začíná na `0/1` a tato hodnota limit vypíná, takže ji musíme vyjednat. Bez toho by appka u 180Hz monitoru lhala.
- Kurzor umí vyvolat falešné snímky, proto režim kurzoru `Hidden`.

### Nevýhody ScreenCast/PipeWire

| Nevýhoda | Dopad | Co s tím |
|---|---|---|
| Vidí jen snímky, které dorazí do kompozitoru | bez V-Syncu může hra renderovat 300 FPS a kmit ukáže méně | štítek „zobrazené FPS“, rozsah změří M0 |
| Frametime je čas příchodu do kompozitoru, ne čas uvnitř hry | graf a 1% low jsou o něco méně přesné než u MangoHudu | porovnat v M0 |
| Každý snímek se kopíruje na GPU | malá ztráta výkonu, roste s rozlišením a FPS | DMA-BUF, změřit |
| Chování závisí na kompozitoru | jiný desktop může mít jiný strop FPS | test na každém desktopu |
| Portál neprozradí PID ani polohu okna | CPU/GPU jen za celý systém, overlay drží monitor | přijmout |
| Výběr okna při každém spuštění, systém ukazuje ikonu sdílení | jeden klik navíc | přijmout, je to požadované UX |

Okno, které nic nepřekresluje, ukáže `–`, ne 0. Na rychlou kontrolu FPS to stačí; na přesný benchmark zůstává lepší MangoHud.

## UX

```
kmit  →  [systémový výběr okna]  →  overlay  →  konec při zavření okna
```

- `kmit`: rovnou výběr okna. `kmit settings`: nastavení. `kmit stop`: konec. Obojí má i položku v menu aplikací.
- Tray ikona, pokud ji desktop podporuje (na GNOME jen s rozšířením).
- Zrušený výběr appku tiše ukončí. Zavřená hra ukončí i overlay.

```
 Minimal      Kompakt                  Plný
 ┌─────┐      ┌───────────────────┐    ┌──────────────────────┐
 │ 144 │      │ 144 FPS   6.9 ms  │    │ 144 FPS       6.9 ms │
 └─────┘      │ GPU 87%   CPU 34% │    │ ▁▂▁▁▃▁▁▂▁▁▇▁▁▂▁▁     │
              └───────────────────┘    │ GPU 87%  64°C  210 W │
                                       │ CPU 34%  58°C        │
                                       │ VRAM 7.2  RAM 14.1   │
                                       └──────────────────────┘
```

### Nastavení: tmavé bento, styl Linear

Celé nastavení je jedna obrazovka z dlaždic, bez postranního panelu a stránek. Velikost dlaždice odpovídá důležitosti. Největší je **skutečný overlay 1:1**, kreslený stejným kódem jako nad hrou, a dá se v něm přímo klikat.

```
┌ Kmit ─────────────── Minimal  Kompakt  Plný  Vlastní ─── ↶  ✕ ┐
│ ┌───────────────────────────────────────┐ ┌─────────────────┐ │
│ │                                       │ │ GPU             │ │
│ │     144 FPS            6.9 ms         │ │                 │ │
│ │     1% low 118                        │ │ Vytížení     ●  │ │
│ │     ▁▂▁▁▃▁▁▂▁▁▇▁▁▂▁▁                  │ │ Teplota      ●  │ │
│ │   ┃ GPU  87%   64°C            ┃ ⠿    │ │ Spotřeba     ○  │ │
│ │     CPU  34%   58°C                   │ │ VRAM         ○  │ │
│ │                                       │ │                 │ │
│ │ tmavé  světlé  obrázek                │ │ Odebrat řádek   │ │
│ └───────────────────────────────────────┘ └─────────────────┘ │
│ ┌─────────────────┐ ┌───────────────────┐ ┌─────────────────┐ │
│ │ Umístění        │ │ Vzhled            │ │ Přidat          │ │
│ │ ┌─────────┐┌──┐ │ │ Velikost       16 │ │ RAM             │ │
│ │ │▪        ││  │ │ │ Průhlednost  80 % │ │ Průměr FPS      │ │
│ │ └─────────┘└──┘ │ │ Rohy         4 px │ │                 │ │
│ │ Odsazení  16 px │ │ Barvy        ▪ ▪ ▪│ │ Interval 250 ms │ │
│ └─────────────────┘ └───────────────────┘ └─────────────────┘ │
└───────────────────────────────────────────────────────────────┘
```

| Dlaždice | Co dělá |
|---|---|
| **Náhled** | klik vybere řádek, tažení za `⠿` nebo `Alt+↑/↓` mění pořadí |
| **Vybraný řádek** | jen volby vybrané věci (FPS: prahy a barvy; graf: rozsah a výška; GPU: která karta) |
| **Umístění** | mapa monitorů ve skutečném rozložení, klik na roh nebo hranu přesune overlay |
| **Vzhled** | font, velikost, průhlednost, rohy, barvy celku |
| **Přidat** | nepoužité metriky a interval aktualizace |

Bez výběru ukazuje pravá dlaždice prahy FPS. Změny platí hned, `Ctrl+Z` je vrací, tlačítko Uložit není. Změna presetu ho přepne na Vlastní a původní zůstane. Náhled používá živé hodnoty CPU a GPU; FPS bere z běžícího měření, jinak z dat s popiskem „ukázka“.

#### Vizuální pravidla

| Prvek | Hodnota |
|---|---|
| Pozadí / dlaždice | `#0A0B0D` / `#111316` |
| Linky | 1 px `#22252A`, bez stínů |
| Text / vedlejší text | `#E8E9EB` / `#8C9199` |
| Akcent | `#8FB4D9`, jen výběr, fokus a zapnutý stav |
| Rohy | dlaždice 10 px, prvky 6 px |
| Rozestupy | násobky 4 px, mezi dlaždicemi 12 px |
| Písmo UI | Inter 13 px, nadpis dlaždice 13 px medium |
| Písmo overlaye | úzké, číslice stejné šířky; kandidát IBM Plex Sans Condensed |

- **Overlay:** téměř černý podklad, lomeně bílý text. Barva se objeví, jen když FPS klesne pod práh.
- **Z Linearu:** hustota, přesné zarovnání, tenké linky, ovládání klávesnicí. Ne fialová záře a gradienty.
- **Bento s mírou:** každá dlaždice něco ovládá. Žádné dekorativní ani marketingové dlaždice, žádná karta v kartě.
- **Zakázáno:** gradienty, záře, skleněné panely, emoji, ikona u každého nadpisu, slogany, uvítací obrazovka.
- **Pohyb:** stav prvku do 120 ms, přesun řádku při tažení. Respektuje systémové omezení animací.
- **Přístupnost:** viditelný fokus, kontrast textu aspoň 4,5:1, stav nikdy jen barvou.
- **Texty:** krátké názvy věcí, čeština a angličtina podle systému.

Technicky čisté GTK4 (`relm4`) s vlastním CSS, bez libadwaity, aby okno vypadalo stejně na všech desktopech. V1 je jen tmavá. V úzkém okně se dlaždice skládají pod sebe, náhled zůstává první.

Portál neprozrazuje polohu okna, takže overlay se drží **monitoru**, ne okna. U fullscreen her v tom není rozdíl.

## Architektura

```
portál (ashpd) → PipeWire → FrameStats ┐
NVML / amdgpu / Intel, /proc, hwmon ───┼→ renderer → X11 | layer-shell
config.toml (sleduje změny) ───────────┘
```

| Soubor | Úloha |
|---|---|
| `src/capture.rs` | portál, vyjednání formátu, `SPA_META_Header` |
| `src/stats.rs` | FPS, frametime, 1% low; čistá logika s testy |
| `src/sensors/{nvidia,amd,intel,cpu}.rs` | metriky; nedostupná se skryje |
| `src/render.rs` | kreslení overlaye (`tiny-skia`, `cosmic-text`) |
| `src/overlay/{x11,layer_shell}.rs` | zobrazení, jedno rozhraní pro oba backendy |
| `src/config.rs` | `~/.config/kmit/config.toml`, presety |
| `src/settings/{canvas,inspector,placement}.rs` | náhled s výběrem řádků, volby vybrané věci, mapa monitorů |

- **Capture:** vyžádat DMA-BUF, aby se obraz nekopíroval do RAM. Buffer hned vracet. Zahodit první, poškozené a prázdné snímky.
- **Overlay:** desktop s layer-shell (KDE, Hyprland, niri, Sway) použije vrstvu `overlay`. GNOME ho nemá, tam použijeme XWayland okno `override-redirect`, které Mutter drží ve vlastní vrstvě. Prázdná vstupní oblast propouští kliky.
- **Překreslování:** text 4× za sekundu, graf nejvýš 10×.

### Podpora

| Prostředí | v1 |
|---|---|
| GNOME (Wayland) | ano, otestováno |
| KDE, Hyprland, niri (Wayland) | cíl v1, zatím neotestováno na živé session |
| Sway a další wlroots | mělo by fungovat, neotestováno |
| NVIDIA | ano, otestováno |
| AMD | čtení senzorů otestováno na tvém iGPU |
| Intel | jen podle dokumentace, neotestováno |
| Čistá X11 session, gamescope session | až v2 |

## Milníky

- **M0, ověření (rozhoduje o zbytku):** CLI vypisuje FPS vybraného okna. Porovnat s MangoHudem na `vkcube` a jedné hře při 60/120/180 FPS. Ověřit i overlay nad fullscreen oknem. **Pokud neprojde ±3 %, práce se zastaví a přijdu s čísly a návrhem.**
- **M1:** overlay na GNOME, preset Kompakt, senzory NVIDIA a CPU.
- **M2:** layer-shell, AMD a Intel, zbylé presety, graf.
- **M3a:** kostra okna nastavení. Pošlu screenshot a **počkám na tvoje OK**, než se dodělá zbytek.
- **M3b:** celé nastavení, `.desktop` soubor, ikona, README, PKGBUILD.

**Mimo v1:** limit FPS, logování do CSV, CPU jen pro danou hru (portál neposkytuje PID), spotřeba CPU ve wattech (na tvém kernelu jen pro root).

## Rizika

| Riziko | Řešení |
|---|---|
| NVIDIA nevyjedná DMA-BUF | zkusit další modifikátory; sdílená paměť jen jako záloha s varováním |
| Overlay pravděpodobně vypne přímý výstup hry na monitor | změřit dopad a uvést v README; platí to nejspíš pro každý externí overlay |
| Fullscreen hra překryje XWayland overlay | odhalí M0; náhradou je malé rozšíření GNOME Shellu |

## Postup po schválení

1. Založit `~/Projects/kmit` jako lokální git repo a přidat ho do Orcy. Nic se nepublikuje.
2. Jeden worker udělá M0 a nahlásí čísla, po úspěchu pokračuje až k M3a, kde čeká na schválení vzhledu. Spec uloží jako `SPEC.md`.
3. Zkontroluju výsledek a pošlu důkaz sem do chatu.
4. Doplním do `SOUL.md`, že projekty zakládám v `~/Projects` a pojmenovávám je podle slovanských slov.

## Verification

- `cargo test`: statistiky na umělých časových řadách (stabilní 60/180 FPS, záseky, pauza), config, chybějící senzory.
- `cargo clippy -- -D warnings` a release build.
- Ruční test na GNOME s MangoHudem vedle: tabulka FPS při 60/120/180, okno i fullscreen, hra přes Proton i nativní.
- Nastavení jen klávesnicí, kontrast, úzké okno; náhled musí odpovídat overlayi nad hrou.
- Klik skrz overlay, změna velikosti okna, zavření hry, zrušený výběr.
- Dopad: FPS hry s kmit a bez něj, spotřeba CPU samotného kmit (cíl pod 1 % celkem).
- Spuštění v KDE, Hyprlandu a niri. Vyžaduje přihlášení do jiné session, takže tady tě poprosím o pomoc.
- Důkaz: screenshoty overlaye a nastavení plus naměřená tabulka.
