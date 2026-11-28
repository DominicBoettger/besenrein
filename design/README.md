# Design: J15 UI

Screens for the new web UI and the map. Dark, phone first, warm amber accent. Rules, tokens and map parameters: the versioned design sources. Every user-visible number is a **sample value** except battery 83 %, the two obstacles (Schuhe, Kabel) and the "Frischwassertank leer" message.

- The reference scenes use invented room geometry and neutral labels. Run `node scripts/render-design.mjs` after installing the locked UI dependencies to reproduce all 23 reference PNGs offline.
- `screens/` PNG of every board (rendered from the canvas on 2026-11-21).
- `artifact/` the source of every board plus `canvas.json` (board positions and sizes). The `.dc.html` files use a small custom wrapper (`<x-dc>`, `<dc-import>`) and need the design canvas runtime; they are **not** openable standalone. The HTML/CSS/SVG inside is plain and meant to be read as the spec (exact sizes, colors, 2.5D map geometry).

## Screens
| # | Screen | Source | Image |
|---|---|---|---|
| 01 | Start, cleaning running | `Main.dc.html` | `screens/01-start-running.png` |
| 02 | Start, robot idle at dock | `StateIdle.dc.html` | `screens/02-start-idle.png` |
| 03 | Start, error (water tank) | `StateError.dc.html` | `screens/03-start-error.png` |
| 04 | Start, robot not responding (stale map, diagnosis) | `StateOffline.dc.html` | `screens/04-start-not-responding.png` |
| 05 | Map, running job (2.5D), obstacles, zoom | `Map.dc.html` | `screens/05-map-running-2_5d.png` |
| 06 | Select rooms (2D, tap rooms, passes per room) | `MapSelect.dc.html` | `screens/06-select-rooms-2d.png` |
| 07 | Schedule (empty state, new schedule) | `Schedule.dc.html` | `screens/07-schedule.png` |
| 08 | Settings overview | `Settings.dc.html` | `screens/08-settings-overview.png` |
| 09 | Settings: cleaning | `SetClean.dc.html` | `screens/09-settings-cleaning.png` |
| 10 | Settings: carpet and obstacles | `SetSense.dc.html` | `screens/10-settings-carpet-obstacles.png` |
| 11 | Settings: general, sound, Wi-Fi, map and rooms | `SetGeneral.dc.html` | `screens/11-settings-general.png` |
| 12 | Settings: station and mop | `SetStation.dc.html` | `screens/12-settings-station-mop.png` |
| 13 | Picker sheet (one choice, locked option) | `Picker.dc.html` | `screens/13-picker-sheet.png` |
| 14 | Danger confirmation (cliff sensors) | `Confirm.dc.html` | `screens/14-confirm-danger.png` |
| 15 | Desktop overview (1440 px) | `Desktop.dc.html` | `screens/15-desktop-1440.png` |
| 16 | Desktop at tablet width (fluid layout) | `Desktop.dc.html` | `screens/16-desktop-fill-tablet-width.png` |
| 17 | Map component, 2.5D (modes run/idle/error/stale) | `MapScene.dc.html` | `screens/17-component-map-2_5d.png` |
| 18 | Map component, 2D selection | `MapFlat.dc.html` | `screens/18-component-map-2d.png` |
| 19 | Design tokens | `Tokens.dc.html` | `screens/19-design-tokens.png` |
| 20 | Function catalog of the Midea J15 (incl. favorites as a project extension) | `Catalog.dc.html` | `screens/20-function-catalog.png` |
| 21 | Zones: draw rectangles on the 2D map, passes per zone, start, save as favorite | `ZoneDraw.dc.html` | `screens/21-zones-draw-2d.png` |
| 22 | Favorites: list, quick start, inline rename, overflow menu | `Favorites.dc.html` | `screens/22-favorites.png` |
| 23 | Save as favorite: name, passes, Home Assistant button | `FavoriteSave.dc.html` | `screens/23-favorite-save.png` |
| 24 | Start options before whole-home cleaning | Owner demo feedback | Generated `24-start-options.png` |
| 25 | Docked start card with current setting chips | Owner demo feedback | Generated `25-start-summary.png` |

## Navigation
Bottom tabs on the Start screens: Start, Karte (05), Zeitplan (07), Einstellungen (08). Idle screen "Räume wählen" opens 06; its favorite cards start a favorite and "Alle ansehen" opens 22. Running screen "2D" opens 06. Screen 06 has the tabs Räume and Zonen (Zonen opens 21) and a star button to 22. Screen 21 "Als Favorit speichern" opens 23; saving returns to 22. Requirements: the [UI contract](../specs/08-interface-freeze/contract.md). Settings rows open 09 to 12; danger toggles open 14; multi-choice rows open 13.

## Known gaps in the design
No 2D view of a running job; no zoom/rotate gestures spec; no empty state or "needs review" state for favorites, no "job already running" prompt, no zone-limit error messages; no schedule list with entries; picker values for seven robot options (loading bars shown), see [the capability matrix](../specs/PARITY.md); the desktop has no dedicated settings layout.
