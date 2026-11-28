// Render the shipped UI with fixed API inputs. The live-service browser gate covers transport.
import assert from "node:assert/strict";
import { readFile, writeFile, mkdir, readdir, access } from "node:fs/promises";
import { join, resolve, extname } from "node:path";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import { execFileSync } from "node:child_process";

const [prefix, assets, output] = process.argv.slice(2).map((p) => resolve(p));
assert.ok(
  prefix && assets && output,
  "Pass browser modules, built UI and review output directory",
);
const files = (await readdir("design/screens"))
  .filter((f) => f.endsWith(".png"))
  .sort();
const referenceCount = files.length;
assert.equal(referenceCount, 23);
files.push("24-start-options.png", "25-start-summary.png");
const load = async (path) => JSON.parse(await readFile(path, "utf8"));
const strings = await load("ui/src/strings.json");
const caps = (await load("fixtures/captures/C2/capabilities.json")).ordered_ids;
const routes = await load("fixtures/captures/C3/routes.json");
const quirks = (await load("fixtures/captures/C2/quirks.json")).records;
const initialSwitches = Object.fromEntries(
  (await readFile("fixtures/captures/C12/corrected-run/switches.jsonl", "utf8"))
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line))
    .filter((v) => v.phase === "set")
    .map((v) => [v.setting + "Capability", { enabled: v.initial }]),
);
const text = (key) => strings[key]?.[0] ?? key;
const host = "http://localhost";
const require = createRequire(join(prefix, "package.json"));
process.env.AWS_LAMBDA_JS_RUNTIME = "nodejs22.x";
process.env.FONTCONFIG_PATH ??= "/etc/fonts";
const pins = (await load("ui/package.json")).devDependencies;
const major = pins["@sparticuz/chromium"].split(".")[0];
const toolsDir = join(output, "..", "visual-chromium-" + major);
await mkdir(toolsDir, { recursive: true });
process.env.TMPDIR = toolsDir;
const { default: chromium } = await import(
  pathToFileURL(require.resolve("@sparticuz/chromium"))
);
const browser = await require("playwright-core").chromium.launch({
  executablePath: await chromium.executablePath(),
  args: ["--disable-gpu", "--disable-dev-shm-usage"],
});
assert.equal(
  browser.version().split(".")[0],
  major,
  "Unexpected Chromium binary",
);
// Invented apartment measured in five-centimetre cells. Separate wall and
// doorway runs exercise the same coordinate system as public J15 layers.
const rooms = [
  [3, 3, 24, 24],
  [28, 9, 17, 18],
  [3, 28, 24, 33],
  [28, 28, 8, 33],
  [37, 28, 21, 16],
  [37, 45, 21, 16],
  [10, 62, 26, 16],
  [37, 62, 12, 16],
];
const names = [
  "Raum A",
  "Raum B",
  "Raum C",
  "Raum D",
  "Raum E",
  "Raum F",
  "Bad",
  "Raum G",
];
const walls = new Set();
for (const [x, y, w, h] of rooms) {
  for (let i = x - 1; i <= x + w; i++) {
    walls.add(i + "," + (y - 1));
    walls.add(i + "," + (y + h));
  }
  for (let j = y; j < y + h; j++) {
    walls.add(x - 1 + "," + j);
    walls.add(x + w + "," + j);
  }
}
const doors = [
  [16, 27, 4, true],
  [27, 14, 4, false],
  [27, 38, 4, false],
  [36, 34, 4, false],
  [36, 54, 4, false],
  [30, 61, 4, true],
  [41, 61, 4, true],
];
const doorway = [];
for (const [x, y, n, horizontal] of doors)
  for (let i = 0; i < n; i++) {
    const xx = x + (horizontal ? i : 0),
      yy = y + (horizontal ? 0 : i);
    walls.delete(xx + "," + yy);
    doorway.push(xx, yy, 1);
  }
const wallRuns = [];
for (let y = 0; y < 82; y++) {
  let x = 0;
  while (x < 64) {
    if (!walls.has(x + "," + y)) {
      x++;
      continue;
    }
    const start = x;
    while (walls.has(x + "," + y)) x++;
    wallRuns.push(start, y, x - start);
  }
}
const map = {
  pixelSize: 5,
  size: { x: 330, y: 410 },
  layers: [
    ...rooms.map(([x, y, w, h], i) => ({
      type: "segment",
      metaData: { segmentId: String(i + 1), name: names[i], active: i === 2 },
      compressedPixels: Array.from({ length: h }, (_, row) => [
        x,
        y + row,
        w,
      ]).flat(),
    })),
    { type: "floor", metaData: {}, compressedPixels: doorway },
    { type: "wall", metaData: {}, compressedPixels: wallRuns },
  ],
  entities: [
    {
      type: "path",
      points: [
        114, 289, 114, 155, 106, 155, 106, 292, 98, 292, 98, 157, 90, 157, 90,
        278,
      ],
      metaData: {},
    },
    {
      type: "predicted_path",
      points: [90, 278, 90, 289, 82, 289, 82, 153],
      metaData: {},
    },
    { type: "charger_location", points: [60, 32], metaData: {} },
    { type: "robot_position", points: [90, 278], metaData: { angle: 90 } },
    {
      type: "obstacle",
      points: [76, 217],
      metaData: { label: "Schuhe (93%)" },
    },
    {
      type: "obstacle",
      points: [178, 182],
      metaData: { label: "Kabel (93%)" },
    },
    {
      type: "carpet",
      points: [190, 150, 248, 150, 248, 202, 190, 202],
      metaData: {},
    },
  ],
};
const favorites = [
  {
    id: "11111111-1111-4111-8111-111111111111",
    name: "Sofa und Esstisch",
    kind: "zones",
    items: [
      { x1: 5, y1: 5, x2: 75, y2: 65, iterations: 1 },
      { x1: 90, y1: 80, x2: 140, y2: 125, iterations: 2 },
    ],
  },
  {
    id: "22222222-2222-4222-8222-222222222222",
    name: "Raum C gründlich",
    kind: "rooms",
    items: [{ segmentId: "3", iterations: 2 }],
  },
  {
    id: "33333333-3333-4333-8333-333333333333",
    name: "Unter dem Esstisch",
    kind: "zones",
    items: [{ x1: 120, y1: 55, x2: 160, y2: 90, iterations: 1 }],
  },
].map((f) => ({ ...f, haButton: true, canStart: true }));
const mime = {
  ".css": "text/css",
  ".js": "text/javascript",
  ".html": "text/html",
  ".woff2": "font/woff2",
  ".svg": "image/svg+xml",
};
const boardSize = (id) =>
  ({
    11: [390, 960],
    12: [390, 960],
    15: [1440, 1040],
    16: [900, 870],
    17: [650, 400],
    18: [280, 360],
    19: [1000, 760],
    20: [1100, 920],
    21: [390, 900],
  })[id] || [390, 844];

async function pageFor(id) {
  const [width, height] = boardSize(id);
  const page = await browser.newPage({
    viewport: { width, height },
    deviceScaleFactor: 1,
    locale: "de-DE",
    timezoneId: "UTC",
    reducedMotion: "reduce",
  });
  page.setDefaultTimeout(4000);
  await page.clock.setFixedTime(new Date("2026-11-21T16:17:55Z"));
  await page.addInitScript(() => {
    // The offline board triggers the public EventSource error callback after a successful initial read.
    window.EventSource = class extends EventTarget {
      constructor() {
        super();
        window.testStateStream = this;
      }
      close() {}
    };
  });
  const status =
    id === 2 || id >= 24 ? "docked" : id === 3 ? "error" : "cleaning";
  let stale = false;
  await page.route("**/*", async (route) => {
    const url = new URL(route.request().url());
    if (url.origin !== host) return route.abort();
    if (!url.pathname.startsWith("/api/v2/")) {
      const file = join(
        assets,
        url.pathname === "/" ? "index.html" : url.pathname,
      );
      try {
        return await route.fulfill({
          body: await readFile(file),
          contentType: mime[extname(file)] || "application/octet-stream",
        });
      } catch {
        return route.fulfill({ status: 404 });
      }
    }
    const path = url.pathname.slice(8);
    let data = null;
    if (path === "robot/state") {
      if (stale) return route.fulfill({ status: 503 });
      data = {
        map,
        attributes: [
          {
            __class: "StatusStateAttribute",
            value: status,
            metaData: {},
            error:
              status === "error"
                ? { vendorErrorCode: "3-106", message: text("tank") }
                : undefined,
          },
          { __class: "BatteryStateAttribute", level: 83, metaData: {} },
          ...[
            ["operation_mode", "vacuum_and_mop"],
            ["fan_speed", "medium"],
            ["water_grade", "medium"],
          ].map(([type, value]) => ({
            __class: "PresetSelectionStateAttribute",
            type,
            value,
            metaData: {},
          })),
        ],
      };
    } else if (routes["/" + path]) data = routes["/" + path].body;
    else if (path === "timers/properties")
      data = {
        supportedActions: ["full_cleanup", "segment_cleanup"],
        supportedPreActions: [
          "fan_speed_control",
          "water_usage_control",
          "operation_mode_control",
        ],
      };
    else if (path.endsWith("/CleanRouteControlCapability"))
      data = { route: "normal" };
    else if (path.endsWith("/MapSegmentationCapability"))
      data = names.map((name, i) => ({ id: String(i + 1), name }));
    else if (path.endsWith("/CurrentStatisticsCapability"))
      data = [
        { type: "area", value: 280000 },
        { type: "time", value: 1680 },
      ];
    else if (Object.hasOwn(initialSwitches, path.split("/").at(-1)))
      data = initialSwitches[path.split("/").at(-1)];
    else if (path.endsWith("/DoNotDisturbCapability"))
      data = {
        enabled: true,
        start: { hour: 22, minute: 0 },
        end: { hour: 8, minute: 0 },
      };
    else if (path.endsWith("/SpeakerVolumeControlCapability"))
      data = { volume: 100 };
    else if (path.endsWith("/KeyLockCapability")) data = { enabled: false };
    else if (path === "robot/capabilities") data = caps;
    else if (path.endsWith("/ZoneCleaningCapability/properties"))
      data = {
        zoneCount: { min: 1, max: 5 },
        iterationCount: { min: 1, max: 3 },
      };
    else if (path === "robot/state/attributes")
      data = [{ type: "fan_speed", value: "normal" }];
    else if (path.endsWith("/FanSpeedControlCapability"))
      data = { value: "normal" };
    else if (path.endsWith("/presets")) data = ["low", "normal", "high"];
    else if (path.endsWith("/QuirksCapability")) data = quirks;
    else if (path === "favorites") data = favorites;
    else if (path === "timers") data = {};
    else data = {};
    return route.fulfill({ json: data });
  });
  await page.goto(host);
  await page.locator(".metrics").filter({ hasText: /83 ?%/ }).waitFor();
  await page.evaluate(() => document.fonts.ready);
  if (id === 4) {
    stale = true;
    await page.evaluate(() => window.testStateStream.onerror());
    await page
      .getByText(new RegExp(text("stale")))
      .first()
      .waitFor();
  }
  return page;
}
const button = (page, key) =>
  page.getByRole("button", { name: text(key), exact: true });
const entry = (page, key) =>
  page
    .getByRole("button", {
      name: new RegExp(text(key).replace(/[.*+?^${}()|[\]\\]/g, "\\$&")),
    })
    .first();
const nav = (page, key) =>
  page
    .locator("nav")
    .getByRole("button", { name: text(key) })
    .click();
async function settings(page, section) {
  await nav(page, "settings");
  if (section) await entry(page, section).click();
}
async function setup(page, id) {
  if (id >= 24) {
    await page.getByText(text("medium"), { exact: true }).first().waitFor();
    if (id === 24) {
      await button(page, "cleanAll").click();
      await page.getByRole("dialog").getByLabel(text("applyOptions")).waitFor();
    }
  }
  if ([5, 17].includes(id)) await nav(page, "map");
  if ([6, 18].includes(id)) {
    await button(page, "choose").click();
    await page.getByRole("checkbox", { name: names[2] }).check();
    await page.getByRole("checkbox", { name: names[3] }).check();
    await page.locator(".keyboardRooms summary").click();
  }
  if (id === 7) {
    await nav(page, "schedule");
    await page.getByLabel(text("timerTarget")).waitFor();
  }
  if (id >= 8 && id <= 14) {
    const section = {
      9: "job",
      10: "sensors",
      11: "general",
      12: "station",
      13: "job",
      14: "sensors",
    }[id];
    await settings(page, section);
    if (id === 13) {
      await entry(page, "FanSpeedControlCapability").click();
      await page.getByRole("dialog").getByRole("button").nth(1).waitFor();
    }
    if (id === 14) {
      await page.getByRole("switch", { name: text("Cliff Sensors") }).click();
      // Native browser confirm is unsuitable for a design comparison. Require the app confirmation.
      await page
        .getByRole("dialog")
        .getByRole("heading", { name: text("disableCliffsTitle") })
        .waitFor();
    }
  }
  if ([21, 23].includes(id)) {
    await button(page, "zones").click();
    await entry(page, "new").click();
  }
  if (id === 21) {
    await entry(page, "new").click();
    await page.getByRole("button", { name: /^2.*Zone 2/ }).click();
  }
  if (id === 22) {
    await entry(page, "favorites").click();
    await page
      .getByRole("button", { name: text("more") + " " + favorites[1].name })
      .click();
    await button(page, "rename").click();
    await page
      .getByRole("button", { name: text("more") + " " + favorites[2].name })
      .click();
  }
  if (id === 23) {
    await entry(page, "new").click();
    await button(page, "saveFav").click();
    await page
      .getByRole("dialog")
      .getByLabel(text("name"), { exact: true })
      .fill(favorites[0].name);
  }
}

// The token and inventory boards document components rather than navigation destinations.
// Assemble a review sheet from elements rendered by the production client.
async function referenceSheet(page, id) {
  if (id === 19) {
    await page.evaluate(() => {
      const sheet = document.createElement("main");
      const header = document.createElement("h1");
      header.textContent = "Design-Tokens";
      sheet.append(header);
      for (const selector of [
        "body",
        "header",
        "article",
        ".mapCard",
        ".online",
        "button.primary",
        "nav button",
        "h1",
        "h2",
        "small",
      ]) {
        const source = document.querySelector(selector);
        const s = getComputedStyle(source);
        const sample = document.createElement("article");
        sample.textContent = [
          selector,
          s.color,
          s.backgroundColor,
          s.fontFamily,
          s.fontSize,
          s.borderRadius,
        ].join(" · ");
        Object.assign(sample.style, {
          color: s.color,
          backgroundColor: s.backgroundColor,
          font: s.font,
          borderRadius: s.borderRadius,
          padding: "12px",
          margin: "8px",
        });
        sheet.append(sample);
      }
      document.body.replaceChildren(sheet);
    });
  } else {
    await settings(page);
    const groups = [];
    for (const name of ["job", "sensors", "general", "station"]) {
      await entry(page, name).click();
      const controls = await page
        .locator(".panel button.entry")
        .allTextContents();
      assert.ok(controls.length > 0);
      groups.push([text(name), controls]);
      await entry(page, "back").click();
    }
    await page.evaluate((groups) => {
      const sheet = document.createElement("main");
      Object.assign(sheet.style, {
        display: "grid",
        gridTemplateColumns: "1fr 1fr",
        gap: "12px",
        padding: "20px",
      });
      for (const [title, items] of groups) {
        const panel = document.createElement("article");
        const heading = document.createElement("h2");
        heading.textContent = title;
        panel.append(heading);
        for (const item of items) {
          const line = document.createElement("p");
          line.textContent = item;
          panel.append(line);
        }
        sheet.append(panel);
      }
      document.body.replaceChildren(sheet);
    }, groups);
  }
}
function tolerance(id) {
  if ([5, 6, 15, 16, 17, 18, 21].includes(id)) return 0.01;
  return 0.005;
}
const command = (tool, args) =>
  execFileSync(tool, args, { encoding: "utf8" }).trim();
const dimensions = (file) =>
  command("identify", ["-ping", "-format", "%w %h", file])
    .split(" ")
    .map(Number);
function delta(reference, candidate) {
  const [width, height] = dimensions(candidate);
  assert.deepEqual(
    dimensions(reference),
    [width, height],
    "Approved baseline dimensions changed",
  );
  // ImageMagick counts differing pixels after permitting small RGB rounding variation.
  const count = Number(
    command("convert", [
      reference,
      candidate,
      "-fuzz",
      "5%",
      "-compose",
      "difference",
      "-composite",
      "-colorspace",
      "sRGB",
      "-channel",
      "RGB",
      "-separate",
      "+channel",
      "-evaluate-sequence",
      "max",
      "-threshold",
      "5%",
      "-format",
      "%[fx:mean*w*h]",
      "info:",
    ]),
  );
  assert.ok(Number.isFinite(count));
  return count / (width * height);
}
async function exists(path) {
  try {
    await access(path);
    return true;
  } catch {
    return false;
  }
}
const results = [];
const failures = [];
const baselineDir = "design/approved-screens";
try {
  const approved = await exists(baselineDir);
  if (approved)
    assert.deepEqual(
      (await readdir(baselineDir)).filter((f) => f.endsWith(".png")).sort(),
      files,
      "The approved set must cover the design review boards",
    );
  await mkdir(join(output, "design"), { recursive: true });
  for (const [i, file] of files.entries()) {
    const id = i + 1,
      page = await pageFor(id);
    try {
      await setup(page, id);
      if (id === 19 || id === 20) await referenceSheet(page, id);
      await page.evaluate(async () => {
        await document.fonts.ready;
        await new Promise((done) =>
          requestAnimationFrame(() => requestAnimationFrame(done)),
        );
      });
      const candidate = join(output, file);
      const target = [17, 18].includes(id) ? page.locator(".mapScene") : page;
      await target.screenshot({
        path: candidate,
        animations: "disabled",
        caret: "hide",
      });
      const [w, h] = dimensions(candidate);
      const design = join(output, "design", file);
      if (id <= referenceCount)
        command("convert", [
          join("design/screens", file),
          "-resize",
          w + "x" + h,
          "-background",
          "#0b0d11",
          "-gravity",
          "center",
          "-extent",
          w + "x" + h,
          design,
        ]);
      const designDelta =
        id <= referenceCount ? delta(design, candidate) : null;
      const baselineDelta = approved
        ? delta(join(baselineDir, file), candidate)
        : null;
      results.push({
        file,
        width: w,
        height: h,
        designDelta,
        baselineDelta,
        limit: tolerance(id),
      });
      console.log(
        file,
        approved ? "approved comparison" : "awaiting owner approval",
        designDelta === null
          ? "new owner-requested board"
          : Math.round(designDelta * 100) + "% design difference",
      );
    } catch (error) {
      failures.push({ file, error: error.message });
      console.error(file, error.message);
    } finally {
      await page.close();
    }
  }
  await writeFile(
    join(output, "report.json"),
    JSON.stringify({ chromium: browser.version(), results, failures }, null, 2),
  );
  const cards = results
    .map(
      (r) =>
        `<section><h2>${r.file}</h2>${r.designDelta === null ? "" : `<figure><img src="design/${r.file}" alt="Design reference"><figcaption>Design reference</figcaption></figure>`}<figure><img src="${r.file}" alt="Browser capture"><figcaption>Browser capture</figcaption></figure><p>${r.designDelta === null ? "New owner-requested board." : `Design delta ${(100 * r.designDelta).toFixed(2)}%.`} Baseline delta ${r.baselineDelta === null ? "pending owner approval" : (100 * r.baselineDelta).toFixed(2) + "%"}. Approved baseline tolerance ${100 * r.limit}%.</p></section>`,
    )
    .join("");
  await writeFile(
    join(output, "index.html"),
    `<!doctype html><html lang="en"><meta charset="utf-8"><title>J15 design review</title><style>body{background:#17191d;color:white;font:16px system-ui}section{border-top:1px solid #555}figure{display:inline-block;width:46%;margin:1%}img{max-width:100%;max-height:75vh}figcaption{margin:1em 0}</style><h1>J15 design review</h1>${cards}</html>`,
  );
  assert.equal(failures.length, 0, "Board setup failed. See report.json");
  assert.ok(
    results.every(
      (r) => r.baselineDelta === null || r.baselineDelta <= r.limit,
    ),
    "Approved visual regression thresholds exceeded; inspect review output",
  );
} finally {
  await browser.close();
}
