# Browser design review

Run the shipped browser UI with the Chromium and Playwright Core versions pinned in the UI lockfile. Use the module directory from the browser gate. The review runner reads the built UI from disk, serves bundled resources to Chromium through request interception and supplies fixed synthetic API responses. The separate browser smoke test exercises live REST/SSE, process startup and real user commands against the simulator.

```sh
node scripts/visual-boards.mjs "$BROWSER_MODULES" "$J15_UI_DIR" "${CARGO_TARGET_DIR:-target}/board-review"
```

Open `board-review/index.html`. Each of the 23 design references is fitted proportionally onto its capture canvas. The report shows reference and candidate side by side, plus the fraction of changed pixels. The PNG review and exact dimensions are independent of scaled display in this HTML page. The original board exports have different framing and synthetic map geometry, so design deltas are measurements for the owner's first review. Board 14 requires the actual in-app cliff-sensor confirmation. Boards 17–18 capture the live map component. Boards 19–20 are reference sheets assembled from computed CSS and rendered settings controls; they do not add product routes.

The state fixtures freeze the time in UTC, disable animation, load local fonts at device scale factor one, and use fixed map, path, obstacle and stats data. There are no masked regions. Pixel comparison permits five percent RGB-channel rounding. For approved baseline comparison the permitted changed pixel fraction is 1% for boards 05, 06, 15–18 and 21 (canvas/desktop) and 0.5% for the remaining boards. The report records differences from both the design and any approved baseline.

Boards 24 and 25 capture the capability-driven start sheet and its summary chips. They have no original design PNG. The initial baseline requires owner review of all 25 captures. Save the reviewed PNGs with their original names in `design/approved-screens/` and commit them together with the review commit and Chromium version. CI checks every file against that versioned set when present, rejects partial sets and never updates baselines automatically. Until approval the gate checks complete capture generation and reports the visual decision as pending.
